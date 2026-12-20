//! Short UI sounds (synthesised by `assets/make_sounds.py`), embedded and played with NSSound.

use std::cell::RefCell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSData;

#[derive(Clone, Copy)]
pub enum Sfx {
    Join,
    Leave,
    CameraOn,
    CameraOff,
    ScreenOn,
    ScreenOff,
    Message,
    Send,
}

const COUNT: usize = 8;

fn wav(s: Sfx) -> &'static [u8] {
    match s {
        Sfx::Join => include_bytes!("../assets/sounds/join.wav"),
        Sfx::Leave => include_bytes!("../assets/sounds/leave.wav"),
        Sfx::CameraOn => include_bytes!("../assets/sounds/camera_on.wav"),
        Sfx::CameraOff => include_bytes!("../assets/sounds/camera_off.wav"),
        Sfx::ScreenOn => include_bytes!("../assets/sounds/screen_on.wav"),
        Sfx::ScreenOff => include_bytes!("../assets/sounds/screen_off.wav"),
        Sfx::Message => include_bytes!("../assets/sounds/message.wav"),
        Sfx::Send => include_bytes!("../assets/sounds/send.wav"),
    }
}

thread_local! {
    static LOADED: RefCell<[Option<Retained<AnyObject>>; COUNT]> = const { RefCell::new([const { None }; COUNT]) };
}

/// Plays `s` from the start. Main thread only (NSSound).
pub fn play(s: Sfx) {
    LOADED.with(|l| {
        let mut l = l.borrow_mut();
        let slot = &mut l[s as usize];
        if slot.is_none() {
            let bytes = wav(s);
            // SAFETY: the bytes are a static in the binary, so the NSData may borrow them forever;
            // NSSound's initWithData: takes an NSData and returns nil on bad input.
            *slot = unsafe {
                let data = NSData::dataWithBytesNoCopy_length_freeWhenDone(std::ptr::NonNull::from(bytes).cast(), bytes.len(), false);
                let a: Allocated<AnyObject> = msg_send![class!(NSSound), alloc];
                msg_send![a, initWithData: &*data]
            };
        }
        if let Some(snd) = slot {
            // SAFETY: `snd` is a live NSSound; stop/play are plain messages returning BOOL.
            unsafe {
                let _: bool = msg_send![&**snd, stop];
                let _: bool = msg_send![&**snd, play];
            }
        }
    });
}
