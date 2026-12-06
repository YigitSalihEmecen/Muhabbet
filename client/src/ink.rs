//! Drawing over someone's shared screen. Viewers draw on the stream's tile; strokes go to the
//! room as small data packets in the video's own 0–1 coordinates. Everyone watching sees them on
//! the tile, and the streamer sees them on their real screen in a click-through overlay that the
//! capture leaves out. Each stroke fades shortly after the pen lifts.

use std::time::Duration;

use rune::{Color, Drag, Phase};
use serde::{Deserialize, Serialize};

use crate::api::RT;
use crate::{State, call, ui};

/// How long a finished stroke stays before it fades.
const LINGER: Duration = Duration::from_millis(1400);

pub struct Stroke {
    pub key: String,
    pub target: String,
    pub color: Color,
    pub pts: Vec<[f32; 2]>,
}

/// One packet: new points of stroke `s` by the sender, on `t`'s screen.
#[derive(Serialize, Deserialize)]
pub struct Msg {
    t: String,
    s: u32,
    c: u32,
    p: Vec<[f32; 2]>,
    e: bool,
}

/// The video's rectangle inside a `w × h` element when letterboxed to `aspect` (w / h).
pub fn fit(w: f32, h: f32, aspect: Option<f32>) -> [f32; 4] {
    let a = aspect.unwrap_or(w / h.max(1.0));
    if w / h.max(1.0) > a {
        let cw = h * a;
        [(w - cw) / 2.0, 0.0, cw, h]
    } else {
        let ch = w / a;
        [0.0, (h - ch) / 2.0, w, ch]
    }
}

pub fn drag(s: &mut State, target: &str, aspect: Option<f32>, d: &Drag) {
    let [x0, y0, cw, ch] = fit(d.w, d.h, aspect);
    let p = [((d.x - x0) / cw).clamp(0.0, 1.0), ((d.y - y0) / ch).clamp(0.0, 1.0)];
    if matches!(d.phase, Phase::Down) {
        s.ink_seq += 1;
    }
    let m = Msg { t: target.to_owned(), s: s.ink_seq, c: ui::hex_u32(&s.me.as_ref().map(|u| u.color.clone()).unwrap_or_default()), p: vec![p], e: matches!(d.phase, Phase::Up) };
    if let Ok(bytes) = serde_json::to_vec(&m) {
        call::send(call::Cmd::Ink(bytes));
    }
    let me = format!("u{}", s.me_id());
    apply(s, &me, m);
}

/// A packet from `from` (or our own pen).
pub fn received(s: &mut State, from: &str, bytes: &[u8]) {
    if let Ok(m) = serde_json::from_slice::<Msg>(bytes) {
        apply(s, from, m);
    }
}

fn apply(s: &mut State, from: &str, m: Msg) {
    let key = format!("{from}:{}", m.s);
    let mine = m.t == format!("u{}", s.me_id());
    let at = match s.ink.iter().position(|k| k.key == key) {
        Some(i) => i,
        None => {
            // A stroke that never got its pen-up still fades.
            if s.ink.len() > 64 {
                let old = s.ink.remove(0);
                overlay::fade(&old.key);
            }
            s.ink.push(Stroke { key: key.clone(), target: m.t.clone(), color: ui::rgb(m.c), pts: vec![] });
            s.ink.len() - 1
        }
    };
    let k = &mut s.ink[at];
    k.pts.extend(m.p.iter().map(|&[x, y]| [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)]));
    if mine {
        overlay::draw(&key, m.c, &k.pts);
    }
    if m.e {
        let h = s.handle.clone();
        RT.spawn(async move {
            tokio::time::sleep(LINGER).await;
            h.update(move |s, _| {
                s.ink.retain(|k| k.key != key);
                overlay::fade(&key);
            });
        });
    }
}

/// The streamer's side: a transparent, click-through window over the shared display or window.
pub mod overlay {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::c_void;

    use objc2::encode::{Encode, Encoding};
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct CgRef(*const c_void);
    // SAFETY: a CoreGraphics object pointer, as AppKit's `CGColorRef` / `CGPathRef` arguments.
    unsafe impl Encode for CgRef {
        const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
    }
    #[repr(transparent)]
    #[derive(Clone, Copy)]
    struct CgPath(*const c_void);
    // SAFETY: as above, for `CGPathRef`.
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
        root: Retained<AnyObject>,
        size: (f64, f64),
        strokes: HashMap<String, Retained<AnyObject>>,
    }

    thread_local! {
        static REGION: RefCell<Option<NSRect>> = const { RefCell::new(None) };
        static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    }

    /// The shared area in CoreGraphics global points (origin top-left), or None to hide.
    pub fn set_region(display: Option<u32>, window_frame: Option<[f64; 4]>) {
        let window_frame = window_frame.map(|[x, y, w, h]| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
        // SAFETY: plain CoreGraphics queries.
        let r = window_frame.or_else(|| display.map(|d| unsafe { CGDisplayBounds(d) }));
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

    fn ensure() -> bool {
        let Some(r) = REGION.with(|g| *g.borrow()) else { return false };
        OVERLAY.with(|o| {
            if o.borrow().is_some() {
                return;
            }
            // SAFETY: AppKit and Core Animation on the main thread (rune's update callbacks).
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
                // Never part of any capture, so viewers don't see the ink twice.
                let _: () = msg_send![&*w, setSharingType: 0usize];
                let view: *mut AnyObject = msg_send![&*w, contentView];
                let _: () = msg_send![view, setWantsLayer: true];
                let root: *mut AnyObject = msg_send![view, layer];
                let _: () = msg_send![root, setGeometryFlipped: true];
                let root = Retained::retain(root).expect("layer-backed view");
                let _: () = msg_send![&*w, orderFrontRegardless];
                *o.borrow_mut() = Some(Overlay { window: w, root, size: (r.size.width, r.size.height), strokes: HashMap::new() });
            }
        });
        true
    }

    /// Draws (or extends) stroke `key` from all its points so far.
    pub fn draw(key: &str, color: u32, pts: &[[f32; 2]]) {
        if pts.is_empty() || !ensure() {
            return;
        }
        OVERLAY.with(|o| {
            let mut o = o.borrow_mut();
            let Some(o) = o.as_mut() else { return };
            let (w, h) = o.size;
            // SAFETY: Core Animation on the main thread; every CG object made here is released here.
            unsafe {
                let _: () = msg_send![class!(CATransaction), begin];
                let _: () = msg_send![class!(CATransaction), setDisableActions: true];
                let layer = o.strokes.entry(key.to_owned()).or_insert_with(|| {
                    let l: Retained<AnyObject> = msg_send![class!(CAShapeLayer), new];
                    let rgb = |s: u32| ((color >> s) & 255) as f64 / 255.0;
                    let c = CGColorCreateSRGB(rgb(16), rgb(8), rgb(0), 1.0);
                    let shadow = CGColorCreateSRGB(0.0, 0.0, 0.0, 1.0);
                    let _: () = msg_send![&*l, setFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h))];
                    let _: () = msg_send![&*l, setStrokeColor: CgRef(c)];
                    let _: () = msg_send![&*l, setFillColor: CgRef(std::ptr::null())];
                    let _: () = msg_send![&*l, setLineWidth: 5.0f64];
                    let _: () = msg_send![&*l, setLineCap: &*NSString::from_str("round")];
                    let _: () = msg_send![&*l, setLineJoin: &*NSString::from_str("round")];
                    let _: () = msg_send![&*l, setShadowColor: CgRef(shadow)];
                    let _: () = msg_send![&*l, setShadowOpacity: 0.5f32];
                    let _: () = msg_send![&*l, setShadowRadius: 2.5f64];
                    let _: () = msg_send![&*l, setShadowOffset: NSSize::new(0.0, 0.0)];
                    CGColorRelease(c);
                    CGColorRelease(shadow);
                    let _: () = msg_send![&*o.root, addSublayer: &*l];
                    l
                });
                let path = CGPathCreateMutable();
                let [x, y] = pts[0];
                CGPathMoveToPoint(path, std::ptr::null(), x as f64 * w, y as f64 * h);
                if pts.len() == 1 {
                    CGPathAddLineToPoint(path, std::ptr::null(), x as f64 * w + 0.1, y as f64 * h);
                }
                for &[x, y] in &pts[1..] {
                    CGPathAddLineToPoint(path, std::ptr::null(), x as f64 * w, y as f64 * h);
                }
                let _: () = msg_send![&**layer, setPath: CgPath(path)];
                CGPathRelease(path);
                let _: () = msg_send![class!(CATransaction), commit];
            }
        });
    }

    /// Fades stroke `key` out and drops it.
    pub fn fade(key: &str) {
        OVERLAY.with(|o| {
            let mut o = o.borrow_mut();
            let Some(o) = o.as_mut() else { return };
            let Some(l) = o.strokes.remove(key) else { return };
            // SAFETY: Core Animation on the main thread. The layer is kept until it has faded.
            unsafe {
                let _: () = msg_send![class!(CATransaction), begin];
                let _: () = msg_send![class!(CATransaction), setAnimationDuration: 0.6f64];
                let _: () = msg_send![&*l, setOpacity: 0.0f32];
                let _: () = msg_send![class!(CATransaction), commit];
            }
            let h = crate::ink::HANDLE.with(|h| h.borrow().clone());
            if let Some(h) = h {
                let l = std::sync::Mutex::new(Some(SendLayer(l)));
                crate::api::RT.spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                    h.update(move |_, _| {
                        if let Some(SendLayer(l)) = l.lock().unwrap().take() {
                            // SAFETY: main thread, as above.
                            unsafe {
                                let _: () = msg_send![&*l, removeFromSuperlayer];
                            }
                        }
                    });
                });
            }
        });
    }

    struct SendLayer(Retained<AnyObject>);
    // SAFETY: the layer is only touched again on the main thread, inside `h.update`; it merely
    // rides along through the timer task.
    unsafe impl Send for SendLayer {}
}

thread_local! {
    pub static HANDLE: std::cell::RefCell<Option<rune::AppHandle<State>>> = const { std::cell::RefCell::new(None) };
}
