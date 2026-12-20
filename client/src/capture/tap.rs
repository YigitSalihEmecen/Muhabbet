//! Core Audio process tap (macOS 14.2+): one app's audio through a private aggregate device,
//! with no screen capture involved.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{NonNull, null};

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp};
use objc2_core_foundation::{CFDictionary, CFRetained, CFString};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};

use super::{AudioApp, AudioFn};

fn addr(sel: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: sel, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain }
}

fn ok(st: i32, what: &str) -> Result<(), String> {
    if st == 0 { Ok(()) } else { Err(format!("{what} failed ({st})")) }
}

/// Reads a fixed-size property into `T`.
unsafe fn get<T: Copy>(obj: u32, sel: u32) -> Result<T, String> {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    let mut size = size_of::<T>() as u32;
    let a = addr(sel);
    ok(
        unsafe { AudioObjectGetPropertyData(obj, NonNull::from(&a), 0, null(), NonNull::from(&mut size), NonNull::new_unchecked(v.as_mut_ptr().cast())) },
        "AudioObjectGetPropertyData",
    )?;
    Ok(unsafe { v.assume_init() })
}

/// The Core Audio process objects belonging to `app`: its own pid plus helpers sharing its bundle id.
fn processes(app: &AudioApp) -> Result<Vec<u32>, String> {
    let sys = kAudioObjectSystemObject as u32;
    let a = addr(kAudioHardwarePropertyProcessObjectList);
    let mut size = 0u32;
    ok(unsafe { AudioObjectGetPropertyDataSize(sys, NonNull::from(&a), 0, null(), NonNull::from(&mut size)) }, "process list size")?;
    let mut ids = vec![0u32; size as usize / size_of::<u32>()];
    ok(
        unsafe { AudioObjectGetPropertyData(sys, NonNull::from(&a), 0, null(), NonNull::from(&mut size), NonNull::new_unchecked(ids.as_mut_ptr().cast())) },
        "process list",
    )?;
    Ok(ids
        .into_iter()
        .filter(|&id| {
            let pid = unsafe { get::<i32>(id, kAudioProcessPropertyPID) }.unwrap_or(-1);
            let bundle = unsafe { get::<*const CFString>(id, kAudioProcessPropertyBundleID) }
                .ok()
                .and_then(|p| NonNull::new(p as *mut CFString))
                .map(|p| unsafe { CFRetained::from_raw(p) }.to_string())
                .unwrap_or_default();
            pid == app.pid || (!app.bundle.is_empty() && bundle.starts_with(&app.bundle))
        })
        .collect())
}

/// The callback plus the left/right buffers the IOProc deinterleaves into, reused so the
/// real-time thread never allocates.
type Sink = (AudioFn, Vec<f32>, Vec<f32>);

pub struct Tap {
    tap: u32,
    device: u32,
    proc_id: AudioDeviceIOProcID,
    on: *mut Sink,
}
// SAFETY: the ids are plain integers; `on` is only touched by the IOProc and freed after it stops.
unsafe impl Send for Tap {}

unsafe extern "C-unwind" fn io_proc(
    _: u32,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    _: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    data: *mut c_void,
) -> i32 {
    // SAFETY: `data` is the `Sink` owned by the `Tap`; only this IOProc, one call at a time, touches it.
    let (on, left, right) = unsafe { &mut *(data as *mut Sink) };
    let list = unsafe { input.as_ref() };
    let bufs = unsafe { std::slice::from_raw_parts(list.mBuffers.as_ptr(), list.mNumberBuffers as usize) };
    let samples = |b: &objc2_core_audio_types::AudioBuffer| -> &[f32] {
        if b.mData.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(b.mData.cast(), b.mDataByteSize as usize / 4) } }
    };
    match bufs {
        [b] if b.mNumberChannels == 2 => {
            left.clear();
            right.clear();
            for c in samples(b).chunks_exact(2) {
                left.push(c[0]);
                right.push(c[1]);
            }
            on(left, right);
        }
        [b] => on(samples(b), samples(b)),
        [l, r, ..] => on(samples(l), samples(r)),
        [] => {}
    }
    0
}

impl Tap {
    pub fn start(app: &AudioApp, on: AudioFn) -> Result<(Tap, u32), String> {
        let procs = processes(app)?;
        if procs.is_empty() {
            return Err(format!("{} has no audio process yet", app.name));
        }
        let nums: Vec<Retained<NSNumber>> = procs.iter().map(|&p| NSNumber::new_u32(p)).collect();
        let desc = unsafe { CATapDescription::initStereoMixdownOfProcesses(CATapDescription::alloc(), &NSArray::from_retained_slice(&nums)) };
        unsafe { desc.setPrivate(true) };
        let tap_uid = unsafe { desc.UUID() }.UUIDString();
        let mut tap = 0u32;
        ok(unsafe { AudioHardwareCreateProcessTap(Some(&desc), &mut tap) }, "AudioHardwareCreateProcessTap")?;
        let mut me = Tap { tap, device: 0, proc_id: None, on: std::ptr::null_mut() };
        let rate = unsafe { get::<AudioStreamBasicDescription>(tap, kAudioTapPropertyFormat) }?.mSampleRate as u32;

        let key = |k: &std::ffi::CStr| NSString::from_str(k.to_str().unwrap());
        let sub = NSDictionary::<NSString, AnyObject>::from_slices(&[&*key(kAudioSubTapUIDKey)], &[&*tap_uid as &AnyObject]);
        let taps = NSArray::from_retained_slice(&[sub]);
        let uid = NSUUID::new().UUIDString();
        let name = NSString::from_str("Muhabbet music");
        let yes = NSNumber::new_bool(true);
        let keys = [kAudioAggregateDeviceUIDKey, kAudioAggregateDeviceNameKey, kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey].map(key);
        let vals: [&AnyObject; 5] = [&uid, &name, &yes, &yes, &taps];
        let dict = NSDictionary::<NSString, AnyObject>::from_slices(&keys.each_ref().map(|k| &**k), &vals);
        // SAFETY: NSDictionary is toll-free bridged to CFDictionary.
        let cf = unsafe { &*(Retained::as_ptr(&dict) as *const CFDictionary) };
        ok(unsafe { AudioHardwareCreateAggregateDevice(cf, NonNull::from(&mut me.device)) }, "AudioHardwareCreateAggregateDevice")?;

        me.on = Box::into_raw(Box::new((on, Vec::with_capacity(4096), Vec::with_capacity(4096))));
        ok(
            unsafe { AudioDeviceCreateIOProcID(me.device, Some(io_proc), me.on.cast(), NonNull::from(&mut me.proc_id)) },
            "AudioDeviceCreateIOProcID",
        )?;
        ok(unsafe { AudioDeviceStart(me.device, me.proc_id) }, "AudioDeviceStart")?;
        Ok((me, rate))
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: tearing down objects this Tap created, IOProc first so `on` is no longer in use.
        unsafe {
            if self.proc_id.is_some() {
                AudioDeviceStop(self.device, self.proc_id);
                AudioDeviceDestroyIOProcID(self.device, self.proc_id);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            AudioHardwareDestroyProcessTap(self.tap);
            if !self.on.is_null() {
                drop(Box::from_raw(self.on));
            }
        }
    }
}
