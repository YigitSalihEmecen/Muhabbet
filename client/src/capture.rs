//! macOS capture: ScreenCaptureKit for screens, windows and one app's audio; AVFoundation for the
//! camera. Frames stay in IOSurface-backed CVPixelBuffers so the hardware encoder reads them
//! without a copy.

use std::ffi::c_void;
use std::sync::Arc;

use screencapturekit::prelude::*;

pub type FrameFn = Arc<dyn Fn(*mut c_void, i64) + Send + Sync>;
pub type AudioFn = Arc<dyn Fn(&[f32], &[f32]) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: u32,
    pub window: bool,
    pub title: String,
    pub app: String,
    /// Pixel size at native resolution.
    pub size: (u32, u32),
    /// Where a window sits, in global points from the top-left (x, y, w, h).
    pub frame: [f64; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioApp {
    pub pid: i32,
    pub name: String,
    pub bundle: String,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// Whether macOS currently lets this process capture the screen.
pub fn screen_access() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Asks macOS for screen capture access, registering this exact build with the privacy list.
pub fn request_screen_access() -> bool {
    unsafe { CGRequestScreenCaptureAccess() }
}

fn content() -> Result<SCShareableContent, String> {
    SCShareableContent::get().map_err(|e| {
        if screen_access() {
            format!("Screen capture failed: {e:?}")
        } else {
            "Muhabbet isn't allowed to record the screen yet. Turn it on in System Settings → Privacy & Security → Screen & System Audio Recording, then reopen Muhabbet.".into()
        }
    })
}

/// `--diag-screen`: reports what screen capture sees from inside the app bundle.
pub fn diagnose() -> String {
    let mut out = format!("preflight={}\n", screen_access());
    match SCShareableContent::get() {
        Err(e) => out += &format!("shareable_content=Err({e:?})\n"),
        Ok(c) => {
            out += &format!("displays={} windows={} apps={}\n", c.displays().len(), c.windows().len(), c.applications().len());
            match sources() {
                Err(e) => out += &format!("sources=Err({e})\n"),
                Ok(v) => {
                    out += &format!("sources={}\n", v.len());
                    if let Some(src) = v.first() {
                        let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                        let n2 = n.clone();
                        match screen(src, 720, 30, Arc::new(move |_, _| {
                            n2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        })) {
                            Err(e) => out += &format!("capture=Err({e})\n"),
                            Ok((stream, size)) => {
                                std::thread::sleep(std::time::Duration::from_millis(1500));
                                drop(stream);
                                out += &format!("capture={}x{} frames={}\n", size.0, size.1, n.load(std::sync::atomic::Ordering::Relaxed));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn sources() -> Result<Vec<Source>, String> {
    let c = content()?;
    let mut out: Vec<Source> = c
        .displays()
        .iter()
        .enumerate()
        .map(|(i, d)| Source {
            id: d.display_id(),
            window: false,
            title: if i == 0 { "Main display".into() } else { format!("Display {}", i + 1) },
            app: String::new(),
            size: (d.width() as u32 * 2, d.height() as u32 * 2),
            frame: [0.0; 4],
        })
        .collect();
    let me = std::process::id() as i32;
    for w in c.windows() {
        let Some(title) = w.title().filter(|t| !t.is_empty()) else { continue };
        let app = w.owning_application();
        if !w.is_on_screen() || app.as_ref().is_some_and(|a| a.process_id() == me) {
            continue;
        }
        let f = w.frame();
        if f.size.width < 120.0 || f.size.height < 80.0 {
            continue;
        }
        out.push(Source {
            id: w.window_id(),
            window: true,
            title,
            app: app.map(|a| a.application_name()).unwrap_or_default(),
            size: (f.size.width as u32 * 2, f.size.height as u32 * 2),
            frame: [f.origin.x, f.origin.y, f.size.width, f.size.height],
        });
    }
    Ok(out)
}

pub fn audio_apps() -> Result<Vec<AudioApp>, String> {
    let c = content()?;
    let me = std::process::id() as i32;
    let mut apps: Vec<AudioApp> = c
        .applications()
        .iter()
        .filter(|a| a.process_id() != me && !a.application_name().is_empty())
        .map(|a| AudioApp { pid: a.process_id(), name: a.application_name(), bundle: a.bundle_identifier() })
        .collect();
    apps.sort_by_key(|a| (!a.name.to_lowercase().contains("spotify"), a.name.to_lowercase()));
    apps.dedup_by(|a, b| a.name == b.name);
    Ok(apps)
}

struct Video(FrameFn);
impl SCStreamOutputTrait for Video {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, _: SCStreamOutputType) {
        let pb = sample.image_buffer_ptr_borrowed();
        if !pb.is_null() {
            let t = sample.presentation_timestamp();
            let us = if t.timescale > 0 { t.value * 1_000_000 / t.timescale as i64 } else { 0 };
            (self.0)(pb, us);
        }
    }
}

struct Audio(AudioFn);
impl SCStreamOutputTrait for Audio {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, _: SCStreamOutputType) {
        let Ok(list) = sample.audio_buffer_list() else { return };
        let as_f32 = |b: &[u8]| -> Vec<f32> { b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect() };
        match (list.buffer(0), list.buffer(1)) {
            (Some(l), Some(r)) => (self.0)(&as_f32(l.data()), &as_f32(r.data())),
            (Some(l), None) => {
                let l = as_f32(l.data());
                (self.0)(&l, &l)
            }
            _ => {}
        }
    }
}

pub struct Stream(SCStream);
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.0.stop_capture();
    }
}

fn even(v: f32) -> u32 {
    ((v.round() as u32) / 2 * 2).max(2)
}

/// Captures `src` scaled to fit `max_h` lines (0 = native) at up to `fps`, as NV12.
/// The capture size for `src` scaled down to at most `max_h` rows (0 = native).
pub fn scaled(src: &Source, max_h: u32) -> (u32, u32) {
    let (nw, nh) = (src.size.0 as f32, src.size.1 as f32);
    let k = if max_h == 0 || max_h as f32 >= nh { 1.0 } else { max_h as f32 / nh };
    (even(nw * k), even(nh * k))
}

pub fn screen(src: &Source, max_h: u32, fps: u32, on: FrameFn) -> Result<(Stream, (u32, u32)), String> {
    let c = content()?;
    let filter = if src.window {
        let w = c.windows().into_iter().find(|w| w.window_id() == src.id).ok_or("That window closed")?;
        SCContentFilter::create().with_window(&w).build()
    } else {
        let d = c.displays().into_iter().find(|d| d.display_id() == src.id).ok_or("That display is gone")?;
        let me = std::process::id() as i32;
        let mine: Vec<_> = c.applications().into_iter().filter(|a| a.process_id() == me).collect();
        let mine: Vec<&_> = mine.iter().collect();
        SCContentFilter::create().with_display(&d).with_excluding_applications(&mine, &[]).build()
    }
    .map_err(|e| format!("{e:?}"))?;
    let size = scaled(src, max_h);
    let config = SCStreamConfiguration::new()
        .with_width(size.0)
        .with_height(size.1)
        .with_pixel_format(PixelFormat::YCbCr_420v)
        .with_shows_cursor(true)
        .with_scales_to_fit(true)
        .with_queue_depth(5)
        .with_minimum_frame_interval(&CMTime::new(1, fps.max(1) as i32));
    let mut stream = SCStream::new(&filter, &config).map_err(|e| format!("{e:?}"))?;
    stream.add_output_handler(Video(on), SCStreamOutputType::Screen).map_err(|e| format!("{e:?}"))?;
    stream.start_capture().map_err(|e| format!("Couldn't start capture: {e:?}"))?;
    Ok((Stream(stream), size))
}

/// Held only so dropping it stops the capture.
#[allow(dead_code)]
pub enum AppAudio {
    Tap(tap::Tap),
    Screen(Stream),
}

/// Captures only `app`'s audio as stereo float, returning the sample rate. Prefers a Core Audio
/// process tap (no screen capture at all); falls back to ScreenCaptureKit before macOS 14.2.
pub fn app_audio(app: &AudioApp, on: AudioFn) -> Result<(AppAudio, u32), String> {
    match tap::Tap::start(app, on.clone()) {
        Ok((t, rate)) => Ok((AppAudio::Tap(t), rate)),
        Err(e) => {
            log::warn!("process tap unavailable ({e}), falling back to ScreenCaptureKit");
            Ok((AppAudio::Screen(sck_audio(app.pid, on)?), 48_000))
        }
    }
}

fn sck_audio(pid: i32, on: AudioFn) -> Result<Stream, String> {
    let c = content()?;
    let app = c.applications().into_iter().find(|a| a.process_id() == pid).ok_or("That app quit")?;
    let d = c.displays().into_iter().next().ok_or("No display")?;
    let filter = SCContentFilter::create()
        .with_display(&d)
        .with_including_applications(&[&app], &[])
        .build()
        .map_err(|e| format!("{e:?}"))?;
    let config = SCStreamConfiguration::new()
        .with_width(2)
        .with_height(2)
        .with_minimum_frame_interval(&CMTime::new(1, 1))
        .with_captures_audio(true)
        .with_excludes_current_process_audio(true)
        .with_sample_rate(48000)
        .with_channel_count(2);
    let mut stream = SCStream::new(&filter, &config).map_err(|e| format!("{e:?}"))?;
    stream.add_output_handler(Audio(on), SCStreamOutputType::Audio).map_err(|e| format!("{e:?}"))?;
    stream.start_capture().map_err(|e| format!("Couldn't start audio capture: {e:?}"))?;
    Ok(Stream(stream))
}

pub use camera::Camera;

mod tap;

mod camera {
    use super::FrameFn;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
    use objc2_av_foundation::*;
    use objc2_core_media::CMSampleBuffer;
    use objc2_foundation::{NSDictionary, NSNumber, NSString};

    pub struct Ivars {
        on: FrameFn,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "MuhabbetCameraSink"]
        #[ivars = Ivars]
        struct Sink;

        unsafe impl NSObjectProtocol for Sink {}

        unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Sink {
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            fn did_output(&self, _o: &AVCaptureOutput, sb: &CMSampleBuffer, _c: &AVCaptureConnection) {
                // SAFETY: the sample buffer is live for this call; the pixel buffer is retained by the consumer.
                if let Some(pb) = unsafe { sb.image_buffer() } {
                    let ptr = objc2_core_foundation::CFRetained::as_ptr(&pb).as_ptr().cast();
                    (self.ivars().on)(ptr, 0);
                }
            }
        }
    );

    pub struct Camera {
        session: Retained<AVCaptureSession>,
        _sink: Retained<Sink>,
        _queue: dispatch2::DispatchRetained<dispatch2::DispatchQueue>,
    }
    // SAFETY: AVCaptureSession start/stop are thread-safe; the sink only holds a Send+Sync closure.
    unsafe impl Send for Camera {}

    impl Camera {
        pub fn start(on: FrameFn) -> Result<Camera, String> {
            // SAFETY: plain AVFoundation setup calls on objects we own.
            unsafe {
                let media = AVMediaTypeVideo.ok_or("No video media type")?;
                let device = AVCaptureDevice::defaultDeviceWithMediaType(media).ok_or("No camera found")?;
                let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                    .map_err(|_| "Camera access was denied (System Settings → Privacy & Security → Camera).")?;
                let session = AVCaptureSession::new();
                session.beginConfiguration();
                if !session.canAddInput(&input) {
                    return Err("Camera is busy".into());
                }
                session.addInput(&input);
                let output = AVCaptureVideoDataOutput::new();
                output.setAlwaysDiscardsLateVideoFrames(true);
                // Size is pinned on the output too: the preset alone left recent cameras at 1080p.
                let keys = [NSString::from_str("PixelFormatType"), NSString::from_str("Width"), NSString::from_str("Height")];
                let vals = [NSNumber::new_u32(u32::from_be_bytes(*b"420v")), NSNumber::new_u32(1280), NSNumber::new_u32(720)];
                let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[&*keys[0], &*keys[1], &*keys[2]], &[&*vals[0] as &AnyObject, &*vals[1], &*vals[2]]);
                output.setVideoSettings(Some(&settings));
                let sink: Retained<Sink> = {
                    let this = Sink::alloc().set_ivars(Ivars { on });
                    msg_send![super(this), init]
                };
                let queue = dispatch2::DispatchQueue::new("muhabbet.camera", None);
                output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*sink)), Some(&queue));
                if !session.canAddOutput(&output) {
                    return Err("Camera output unavailable".into());
                }
                session.addOutput(&output);
                if session.canSetSessionPreset(AVCaptureSessionPreset1280x720) {
                    session.setSessionPreset(AVCaptureSessionPreset1280x720);
                }
                session.commitConfiguration();
                session.startRunning();
                Ok(Camera { session, _sink: sink, _queue: queue })
            }
        }
    }

    impl Drop for Camera {
        fn drop(&mut self) {
            // SAFETY: stopping a session we started.
            unsafe { self.session.stopRunning() };
        }
    }
}
