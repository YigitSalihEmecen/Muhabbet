//! Checks the capture → WebRTC ownership contract that `call::feed` relies on: webrtc's
//! `from_cv_pixel_buffer` consumes one reference, so the caller must retain first.
//! Run: cargo run --release -p muhabbet --example pixelbuffer_refcount

use std::ffi::c_void;

use livekit::webrtc::prelude::*;
use livekit::webrtc::video_frame::native::NativeBuffer;
use livekit::webrtc::video_source::native::NativeVideoSource;

#[link(name = "CoreVideo", kind = "framework")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferCreate(alloc: *const c_void, w: usize, h: usize, fmt: u32, attrs: *const c_void, out: *mut *mut c_void) -> i32;
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFGetRetainCount(cf: *const c_void) -> isize;
}

#[tokio::main]
async fn main() {
    let source = NativeVideoSource::new(VideoResolution { width: 640, height: 360 }, true);
    let mut pb = std::ptr::null_mut();
    assert_eq!(unsafe { CVPixelBufferCreate(std::ptr::null(), 640, 360, u32::from_be_bytes(*b"420v"), std::ptr::null(), &mut pb) }, 0);
    for i in 0..200 {
        let buffer = unsafe {
            CFRetain(pb);
            NativeBuffer::from_cv_pixel_buffer(pb)
        };
        source.capture_frame(&VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us: i * 33_000, frame_metadata: None, buffer });
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    let rc = unsafe { CFGetRetainCount(pb) };
    assert_eq!(rc, 1, "capture owner should hold the only reference after frames drop");

    // Remote frames: reading the CVPixelBuffer back autoreleases webrtc's wrapper, so a pool
    // must drain per frame on threads that have none (tokio workers, plain threads).
    let addr = pb as usize;
    let rc = std::thread::spawn(move || {
        let pb = addr;
        for _ in 0..200 {
            objc2::rc::autoreleasepool(|_| {
                let buffer = unsafe {
                    CFRetain(pb as *mut c_void);
                    NativeBuffer::from_cv_pixel_buffer(pb as *mut c_void)
                };
                assert!(!buffer.get_cv_pixel_buffer().is_null());
            });
        }
        // Checked before the thread exits: a worker thread never does, so its implicit pool never drains.
        unsafe { CFGetRetainCount(pb as *mut c_void) }
    })
    .join()
    .unwrap();
    assert_eq!(rc, 1, "decoded frames must not outlive their pool");
    unsafe { CFRelease(pb) };
    println!("ok: 200 frames fed and 200 read back, retain count balanced ({rc})");
}
