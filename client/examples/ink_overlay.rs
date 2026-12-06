//! Puts the streamer overlay over the main display, draws an "L" whose corner sits at 10 % from
//! the left and 40 % from the top, checks the window covers the display exactly, then screenshots.
//! Run: cargo run --release -p muhabbet --example ink_overlay -- /path/shot.png
#[path = "../src/overlay.rs"]
mod overlay;

use std::sync::atomic::Ordering::Relaxed;

use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSRect;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayBounds(id: u32) -> NSRect;
}

fn pump(secs: f64) {
    // SAFETY: AppKit run loop on the main thread.
    unsafe {
        let date: *mut AnyObject = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: secs];
        let rl: *mut AnyObject = msg_send![class!(NSRunLoop), currentRunLoop];
        let _: () = msg_send![rl, runUntilDate: date];
    }
}

fn main() {
    let shot = std::env::args().nth(1).expect("screenshot path");
    // SAFETY: AppKit setup on the main thread.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: 1isize];
        let _: () = msg_send![app, finishLaunching];
    }
    overlay::CAPTURABLE.store(true, Relaxed);
    let d = overlay::main_display();
    overlay::set_region(Some(d), None);
    overlay::draw("l", 0xFF2D2D, &[[0.1, 0.1], [0.1, 0.4], [0.3, 0.4]]);
    overlay::draw("dot", 0x2DFF6A, &[[0.8, 0.8]]);
    pump(0.6);
    let f = overlay::window_frame().expect("overlay window");
    // SAFETY: plain CoreGraphics query.
    let b = unsafe { CGDisplayBounds(d) };
    println!("window {:?} display {:?}", (f.origin.x, f.origin.y, f.size.width, f.size.height), (b.origin.x, b.origin.y, b.size.width, b.size.height));
    assert_eq!((f.origin.x, f.origin.y, f.size.width, f.size.height), (0.0, 0.0, b.size.width, b.size.height), "overlay must cover the display exactly");
    let ok = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-m", &shot]).status().map(|s| s.success()).unwrap_or(false);
    println!("screenshot {ok}");
    overlay::fade("l");
    pump(0.9);
    overlay::draw("after", 0xFFFFFF, &[[0.5, 0.5]]);
    println!("ok");
}
