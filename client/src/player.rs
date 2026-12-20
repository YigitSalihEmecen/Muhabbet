//! Plays one remote audio track on its own AudioQueue so each listener can set its level.
//! webrtc's playout mixer has no per-track gain in this SDK, so the track is muted there
//! and its decoded PCM comes here instead.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const RATE: f64 = 48_000.0;
const CHANNELS: u32 = 2;
const FRAMES_PER_BUFFER: u32 = 960;
/// Anything older than this is dropped, so a hiccup never turns into lasting delay.
const MAX_QUEUED: usize = (RATE as usize) * CHANNELS as usize / 4;

#[repr(C)]
struct Asbd {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AqBuffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    user: *mut c_void,
    desc_capacity: u32,
    descs: *mut c_void,
    desc_count: u32,
}

type Aq = *mut c_void;
type Callback = extern "C" fn(*mut c_void, Aq, *mut AqBuffer);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(fmt: *const Asbd, cb: Callback, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut Aq) -> i32;
    fn AudioQueueAllocateBuffer(q: Aq, bytes: u32, out: *mut *mut AqBuffer) -> i32;
    fn AudioQueueEnqueueBuffer(q: Aq, b: *mut AqBuffer, n: u32, descs: *const c_void) -> i32;
    fn AudioQueueStart(q: Aq, at: *const c_void) -> i32;
    fn AudioQueueDispose(q: Aq, immediate: u8) -> i32;
    fn AudioQueueSetParameter(q: Aq, id: u32, value: f32) -> i32;
    fn AudioQueueSetProperty(q: Aq, id: u32, data: *const c_void, size: u32) -> i32;
}

type Queue = Mutex<VecDeque<i16>>;

extern "C" fn pull(user: *mut c_void, q: Aq, b: *mut AqBuffer) {
    // SAFETY: `user` is the `Queue` kept alive by `Player` until the AudioQueue is disposed, and
    // `b` is one of this queue's buffers, sized for `FRAMES_PER_BUFFER` stereo i16 frames.
    unsafe {
        let queue = &*(user as *const Queue);
        let b = &mut *b;
        let out = std::slice::from_raw_parts_mut(b.data as *mut i16, (b.capacity / 2) as usize);
        let mut src = queue.lock().unwrap();
        let n = out.len().min(src.len());
        for (o, s) in out.iter_mut().zip(src.drain(..n)) {
            *o = s;
        }
        out[n..].fill(0);
        b.size = b.capacity;
        AudioQueueEnqueueBuffer(q, b, 0, std::ptr::null());
    }
}

pub struct Player {
    aq: Aq,
    queue: Arc<Queue>,
}

// SAFETY: AudioQueue calls are thread-safe; the PCM queue is behind a mutex.
unsafe impl Send for Player {}
unsafe impl Sync for Player {}

impl Player {
    /// `device`: a Core Audio device UID to play to instead of the default output.
    pub fn new(volume: f32, device: Option<&str>) -> Result<Player, String> {
        let fmt = Asbd {
            sample_rate: RATE,
            format_id: u32::from_be_bytes(*b"lpcm"),
            format_flags: 4 | 8,
            bytes_per_packet: 2 * CHANNELS,
            frames_per_packet: 1,
            bytes_per_frame: 2 * CHANNELS,
            channels_per_frame: CHANNELS,
            bits_per_channel: 16,
            reserved: 0,
        };
        let queue: Arc<Queue> = Arc::default();
        let mut aq: Aq = std::ptr::null_mut();
        // SAFETY: `fmt` describes packed interleaved stereo i16; the queue pointer outlives `aq` (see Drop).
        unsafe {
            let st = AudioQueueNewOutput(&fmt, pull, Arc::as_ptr(&queue) as *mut c_void, std::ptr::null(), std::ptr::null(), 0, &mut aq);
            if st != 0 {
                return Err(format!("AudioQueueNewOutput: {st}"));
            }
            if let Some(uid) = device {
                let uid = objc2_core_foundation::CFString::from_str(uid);
                let ptr: *const objc2_core_foundation::CFString = &*uid;
                // kAudioQueueProperty_CurrentDevice takes a CFStringRef.
                let st = AudioQueueSetProperty(aq, u32::from_be_bytes(*b"aqcd"), &ptr as *const _ as *const c_void, size_of::<*const c_void>() as u32);
                if st != 0 {
                    AudioQueueDispose(aq, 1);
                    return Err(format!("{uid} isn't available ({st})"));
                }
            }
            for _ in 0..3 {
                let mut b = std::ptr::null_mut();
                if AudioQueueAllocateBuffer(aq, FRAMES_PER_BUFFER * 2 * CHANNELS, &mut b) == 0 {
                    pull(Arc::as_ptr(&queue) as *mut c_void, aq, b);
                }
            }
        }
        let p = Player { aq, queue };
        p.set_volume(volume);
        // SAFETY: `aq` is a fully set up output queue.
        let st = unsafe { AudioQueueStart(p.aq, std::ptr::null()) };
        if st != 0 {
            return Err(format!("AudioQueueStart: {st}"));
        }
        Ok(p)
    }

    pub fn set_volume(&self, v: f32) {
        // SAFETY: kAudioQueueParam_Volume (1) on a live queue.
        unsafe { AudioQueueSetParameter(self.aq, 1, v.clamp(0.0, 1.0)) };
    }

    /// Queues interleaved stereo 48 kHz samples.
    pub fn push(&self, pcm: &[i16]) {
        let mut q = self.queue.lock().unwrap();
        q.extend(pcm);
        if q.len() > MAX_QUEUED {
            let extra = q.len() - MAX_QUEUED / 2;
            q.drain(..extra);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: immediate dispose stops callbacks before returning, so `queue` can go after.
        unsafe { AudioQueueDispose(self.aq, 1) };
    }
}
