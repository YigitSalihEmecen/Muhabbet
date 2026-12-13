//! Plays a sound with afplay and checks the process tap hears it: `cargo run --example tap_check`.
use std::sync::{Arc, Mutex};

pub type AudioFn = Arc<dyn Fn(&[f32], &[f32]) + Send + Sync>;
pub struct AudioApp {
    pub pid: i32,
    pub name: String,
    pub bundle: String,
}
#[path = "../src/capture/tap.rs"]
mod tap;

fn main() {
    let mut child = std::process::Command::new("afplay").args(["-v", "0.05", "/System/Library/Sounds/Submarine.aiff"]).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let peak = Arc::new(Mutex::new((0usize, 0f32)));
    let p = peak.clone();
    let app = AudioApp { pid: child.id() as i32, name: "afplay".into(), bundle: String::new() };
    let (t, rate) = tap::Tap::start(&app, Arc::new(move |l, r| {
        let mut g = p.lock().unwrap();
        g.0 += l.len();
        g.1 = l.iter().chain(r).fold(g.1, |m, v| m.max(v.abs()));
    }))
    .expect("tap");
    std::thread::sleep(std::time::Duration::from_millis(600));
    drop(t);
    let _ = child.kill();
    let (n, pk) = *peak.lock().unwrap();
    println!("rate={rate} samples={n} peak={pk}");
    assert!(n > 0 && pk > 0.0, "tap delivered no audio");
}
