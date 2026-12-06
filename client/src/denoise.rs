//! Microphone noise suppression: RNNoise (via nnnoiseless) on raw 48 kHz frames, hooked into
//! LiveKit's audio device proxy before WebRTC's echo canceller and gain control.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use nnnoiseless::DenoiseState;

static ON: AtomicBool = AtomicBool::new(true);
static STATES: Mutex<Vec<Channel>> = Mutex::new(Vec::new());

/// RNNoise's state for one channel, plus the previous input frame: its output lags the input by
/// exactly one frame, so the dry floor is mixed from there to stay in phase.
struct Channel {
    rnn: Box<DenoiseState<'static>>,
    prev: [f32; DenoiseState::FRAME_SIZE],
}
/// How much of the untouched signal stays in: a floor of about -22 dB keeps breaths, room tone
/// and consonants natural instead of gated.
const KEEP: f32 = 0.08;

unsafe extern "C" {
    fn muhabbet_set_capture_filter(f: Option<extern "C" fn(*mut i16, usize, usize, u32)>);
}

pub fn install() {
    // SAFETY: registers a plain function with the static ADM hook; it stays valid for the process.
    unsafe { muhabbet_set_capture_filter(Some(filter)) };
}

pub fn set(on: bool) {
    ON.store(on, Relaxed);
    STATES.lock().unwrap().clear();
}

extern "C" fn filter(samples: *mut i16, frames: usize, channels: usize, rate: u32) {
    if !ON.load(Relaxed) || rate != 48_000 || frames % DenoiseState::FRAME_SIZE != 0 || channels == 0 {
        return;
    }
    // SAFETY: the hook hands over `frames * channels` interleaved samples it owns for this call.
    let pcm = unsafe { std::slice::from_raw_parts_mut(samples, frames * channels) };
    let Ok(mut states) = STATES.try_lock() else { return };
    process(&mut states, pcm, channels);
}

fn process(states: &mut Vec<Channel>, pcm: &mut [i16], channels: usize) {
    while states.len() < channels {
        states.push(Channel { rnn: DenoiseState::new(), prev: [0.0; DenoiseState::FRAME_SIZE] });
    }
    let n = DenoiseState::FRAME_SIZE;
    let (mut input, mut output) = ([0f32; DenoiseState::FRAME_SIZE], [0f32; DenoiseState::FRAME_SIZE]);
    for block in pcm.chunks_exact_mut(n * channels) {
        for (ch, st) in states.iter_mut().enumerate().take(channels) {
            for i in 0..n {
                input[i] = block[i * channels + ch] as f32;
            }
            st.rnn.process_frame(&mut output, &input);
            for i in 0..n {
                block[i * channels + ch] = (output[i] + KEEP * st.prev[i]).clamp(-32768.0, 32767.0) as i16;
            }
            st.prev = input;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[i16]) -> f64 {
        (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn hushes_noise_and_keeps_a_voice_like_tone() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) as f32 / 65_536.0 - 0.5) * 1_600.0
        };
        let secs = 48_000 * 2;
        for smooth in [0.9f32, 0.98] {
            let mut y = 0f32;
            let mut fan: Vec<i16> = (0..secs).map(|_| {
                y = smooth * y + (1.0 - smooth) * noise() * 4.0 * (1.0 + 4.0 * smooth);
                y as i16
            }).collect();
            let before = rms(&fan[secs / 2..]);
            process(&mut Vec::new(), &mut fan, 1);
            let after = rms(&fan[secs / 2..]);
            assert!(after < before * 0.25, "fan-like noise should drop by 12 dB or more: {before:.0} -> {after:.0}");
        }
        let mut voice: Vec<i16> = (0..secs)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let f0 = 140.0 + 20.0 * (t * 3.0).sin();
                let v: f32 = (1..12).map(|k| (std::f32::consts::TAU * f0 * k as f32 * t).sin() / k as f32).sum();
                (v * 5_000.0 * (0.6 + 0.4 * (t * 4.0 * std::f32::consts::TAU).sin().abs()) + noise() * 0.2) as i16
            })
            .collect();
        let before = rms(&voice[secs / 2..]);
        process(&mut Vec::new(), &mut voice, 1);
        let after = rms(&voice[secs / 2..]);
        println!("voice-like: {before:.0} -> {after:.0}");
        assert!(after > before * 0.3, "a loud harmonic signal must mostly survive: {before:.0} -> {after:.0}");
    }
}
