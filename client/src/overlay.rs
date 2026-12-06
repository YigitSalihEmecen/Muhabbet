//! The streamer's side of drawing on a shared screen: a transparent, click-through window over
//! the shared display or window that capture leaves out, with one Core Animation shape per
//! stroke. Main thread only (rune's update callbacks).
//!
//! Strokes arrive top-left based (as viewers drew them); the window's layer is bottom-left
//! based whatever `geometryFlipped` says (AppKit owns a window root layer's geometry), so y is
//! turned over here, once, and checked against a real screenshot by `examples/ink_overlay.rs`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use objc2::encode::{Encode, Encoding};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// Stroke width as a share of the picture's width, the same on every viewer's tile and here.
pub fn stroke_width(picture_w: f32) -> f32 {
    (picture_w * 0.0042).max(2.0)
}

/// Lets screenshots see the overlay (tests); in use it is left out of every capture.
pub static CAPTURABLE: AtomicBool = AtomicBool::new(false);

const FADE: f64 = 0.6;

#[repr(transparent)]
#[derive(Clone, Copy)]
struct CgColor(*const c_void);
// SAFETY: a `CGColorRef`, as Core Animation's colour setters take it.
unsafe impl Encode for CgColor {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

#[repr(transparent)]
#[derive(Clone, Copy)]
struct CgPath(*const c_void);
// SAFETY: a `CGPathRef`, as `-[CAShapeLayer setPath:]` takes it.
unsafe impl Encode for CgPath {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGPath", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorCreateSRGB(r: f64, g: f64, b: f64, a: f64) -> *const c_void;
    fn CGColorRelease(c: *const c_void);
    fn CGPathCreateMutable() -> *mut c_void;
    fn CGPathMoveToPoint(p: *mut c_void, m: *const c_void, x: f64, y: f64);
    fn CGPathAddLineToPoint(p: *mut c_void, m: *const c_void, x: f64, y: f64);
    fn CGPathRelease(p: *const c_void);
    fn CGDisplayBounds(id: u32) -> NSRect;
    fn CGMainDisplayID() -> u32;
}
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

struct Overlay {
    window: Retained<AnyObject>,
    host: Retained<AnyObject>,
    size: (f64, f64),
    strokes: HashMap<String, Retained<AnyObject>>,
    fading: Vec<(Instant, Retained<AnyObject>)>,
}

thread_local! {
    static REGION: RefCell<Option<NSRect>> = const { RefCell::new(None) };
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// The shared area: a display by id, or a window's frame (x, y, w, h in global points from the
/// top-left). Both None hides the overlay.
pub fn set_region(display: Option<u32>, window_frame: Option<[f64; 4]>) {
    let frame = window_frame.map(|[x, y, w, h]| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    // SAFETY: a plain CoreGraphics query.
    let r = frame.or_else(|| display.map(|d| unsafe { CGDisplayBounds(d) }));
    REGION.with(|g| *g.borrow_mut() = r);
    OVERLAY.with(|o| {
        if let Some(o) = o.borrow_mut().take() {
            // SAFETY: AppKit on the main thread.
            unsafe {
                let _: () = msg_send![&*o.window, orderOut: None::<&AnyObject>];
            }
        }
    });
}

/// The main display, for tests.
#[allow(dead_code)]
pub fn main_display() -> u32 {
    // SAFETY: a plain CoreGraphics query.
    unsafe { CGMainDisplayID() }
}

/// The overlay window's frame in AppKit's global coordinates (origin bottom-left), for tests.
#[allow(dead_code)]
pub fn window_frame() -> Option<NSRect> {
    // SAFETY: AppKit on the main thread.
    OVERLAY.with(|o| o.borrow().as_ref().map(|o| unsafe { msg_send![&*o.window, frame] }))
}

fn ensure() -> bool {
    let Some(r) = REGION.with(|g| *g.borrow()) else { return false };
    OVERLAY.with(|o| {
        if o.borrow().is_some() {
            return;
        }
        // SAFETY: AppKit and Core Animation on the main thread.
        unsafe {
            let main_h = CGDisplayBounds(CGMainDisplayID()).size.height;
            let frame = NSRect::new(NSPoint::new(r.origin.x, main_h - r.origin.y - r.size.height), r.size);
            let w: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
            let w: Retained<AnyObject> = msg_send![w, initWithContentRect: frame, styleMask: 0usize, backing: 2usize, defer: false];
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let _: () = msg_send![&*w, setReleasedWhenClosed: false];
            let _: () = msg_send![&*w, setOpaque: false];
            let _: () = msg_send![&*w, setHasShadow: false];
            let _: () = msg_send![&*w, setBackgroundColor: clear];
            let _: () = msg_send![&*w, setIgnoresMouseEvents: true];
            let _: () = msg_send![&*w, setLevel: 1000isize];
            // All spaces, stationary, out of the window cycle, over full-screen apps.
            let _: () = msg_send![&*w, setCollectionBehavior: (1usize | 16 | 64 | 256)];
            // Left out of every capture, so viewers don't see the ink twice.
            let _: () = msg_send![&*w, setSharingType: if CAPTURABLE.load(Relaxed) { 1usize } else { 0 }];
            // Exactly where the region is, even over the menu bar.
            let _: () = msg_send![&*w, setFrame: frame, display: false];
            let host: Retained<AnyObject> = msg_send![class!(CALayer), new];
            let view: *mut AnyObject = msg_send![&*w, contentView];
            let _: () = msg_send![view, setLayer: &*host];
            let _: () = msg_send![view, setWantsLayer: true];
            let _: () = msg_send![&*w, orderFrontRegardless];
            *o.borrow_mut() = Some(Overlay { window: w, host, size: (r.size.width, r.size.height), strokes: HashMap::new(), fading: vec![] });
        }
    });
    true
}

/// Draws (or extends) stroke `key` through all its points so far (0–1 of the shared picture).
pub fn draw(key: &str, color: u32, pts: &[[f32; 2]]) {
    if pts.is_empty() || !ensure() {
        return;
    }
    OVERLAY.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut() else { return };
        let (w, h) = o.size;
        let host = o.host.clone();
        // SAFETY: Core Animation on the main thread; every CG object made here is released here.
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let layer = o.strokes.entry(key.to_owned()).or_insert_with(|| {
                let l: Retained<AnyObject> = msg_send![class!(CAShapeLayer), new];
                let ch = |s: u32| ((color >> s) & 255) as f64 / 255.0;
                let c = CGColorCreateSRGB(ch(16), ch(8), ch(0), 1.0);
                let shadow = CGColorCreateSRGB(0.0, 0.0, 0.0, 1.0);
                let _: () = msg_send![&*l, setFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h))];
                let _: () = msg_send![&*l, setStrokeColor: CgColor(c)];
                let _: () = msg_send![&*l, setFillColor: CgColor(std::ptr::null())];
                let _: () = msg_send![&*l, setLineWidth: stroke_width(w as f32) as f64];
                let _: () = msg_send![&*l, setLineCap: &*NSString::from_str("round")];
                let _: () = msg_send![&*l, setLineJoin: &*NSString::from_str("round")];
                let _: () = msg_send![&*l, setShadowColor: CgColor(shadow)];
                let _: () = msg_send![&*l, setShadowOpacity: 0.5f32];
                let _: () = msg_send![&*l, setShadowRadius: 2.5f64];
                let _: () = msg_send![&*l, setShadowOffset: NSSize::new(0.0, 0.0)];
                CGColorRelease(c);
                CGColorRelease(shadow);
                let _: () = msg_send![&*host, addSublayer: &*l];
                l
            });
            let path = CGPathCreateMutable();
            let at = |[x, y]: [f32; 2]| (x as f64 * w, (1.0 - y as f64) * h);
            let (x0, y0) = at(pts[0]);
            CGPathMoveToPoint(path, std::ptr::null(), x0, y0);
            if pts.len() == 1 {
                CGPathAddLineToPoint(path, std::ptr::null(), x0 + 0.1, y0);
            }
            for &p in &pts[1..] {
                let (x, y) = at(p);
                CGPathAddLineToPoint(path, std::ptr::null(), x, y);
            }
            let _: () = msg_send![&**layer, setPath: CgPath(path)];
            CGPathRelease(path);
            let _: () = msg_send![class!(CATransaction), commit];
        }
        sweep(o);
    });
}

/// Fades stroke `key` out; it is dropped on a later call once the fade has run.
pub fn fade(key: &str) {
    OVERLAY.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut() else { return };
        if let Some(l) = o.strokes.remove(key) {
            // SAFETY: Core Animation on the main thread.
            unsafe {
                let _: () = msg_send![class!(CATransaction), begin];
                let _: () = msg_send![class!(CATransaction), setAnimationDuration: FADE];
                let _: () = msg_send![&*l, setOpacity: 0.0f32];
                let _: () = msg_send![class!(CATransaction), commit];
            }
            o.fading.push((Instant::now(), l));
        }
        sweep(o);
    });
}

fn sweep(o: &mut Overlay) {
    let done = Duration::from_secs_f64(FADE + 0.2);
    o.fading.retain(|(at, l)| {
        let keep = at.elapsed() < done;
        if !keep {
            // SAFETY: Core Animation on the main thread.
            unsafe {
                let _: () = msg_send![&**l, removeFromSuperlayer];
            }
        }
        keep
    });
}
