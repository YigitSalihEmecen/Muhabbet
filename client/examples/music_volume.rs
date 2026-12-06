//! End-to-end check of per-listener music volume against a real LiveKit server: a fake
//! music-bot publishes a tone; a listener mutes the track in webrtc's mixer (as the app does)
//! and must still receive its PCM for its own player.
//! Run: LK_URL=ws://… LK_BOT=<token for music-test> LK_LISTENER=<token> cargo run --release -p muhabbet --example music_volume

#[path = "../src/player.rs"]
mod player;

use std::time::Duration;

use futures_util::StreamExt;
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::AudioSourceOptions;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::prelude::RtcAudioSource;

#[tokio::main]
async fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let url = env("LK_URL");

    let (bot, _bot_rx) = Room::connect(&url, &env("LK_BOT"), RoomOptions::default()).await.expect("bot joins");
    let off = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
    let source = NativeAudioSource::new(off, 48_000, 2, 200);
    let track = LocalAudioTrack::create_audio_track("music", RtcAudioSource::Native(source.clone()));
    let opts = TrackPublishOptions { source: TrackSource::ScreenshareAudio, ..Default::default() };
    bot.local_participant().publish_track(LocalTrack::Audio(track), opts).await.expect("bot publishes");
    tokio::spawn(async move {
        let mut n = 0u64;
        loop {
            let data: Vec<i16> = (0..480).flat_map(|i| {
                let v = ((n + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 3000.0;
                [v as i16, v as i16]
            }).collect();
            n += 480;
            let _ = source.capture_frame(&AudioFrame { data: data.into(), sample_rate: 48_000, num_channels: 2, samples_per_channel: 480 }).await;
        }
    });

    let audio = livekit::PlatformAudio::new().expect("audio device module");
    let mut ro = RoomOptions::default();
    ro.auto_subscribe = true;
    let (listener, mut rx) = Room::connect(&url, &env("LK_LISTENER"), ro).await.expect("listener joins");
    let track = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(ev) = rx.recv().await {
            if let RoomEvent::TrackSubscribed { track: RemoteTrack::Audio(a), participant, .. } = ev
                && participant.identity().as_str().starts_with("music-")
            {
                return a;
            }
        }
        panic!("room closed");
    })
    .await
    .expect("music track arrives");

    track.disable();
    let player = player::Player::new(0.0).expect("audio queue");
    let mut stream = NativeAudioStream::new(track.rtc_track(), 48_000, 2);
    let (mut frames, mut sum, mut count) = (0u32, 0f64, 0u64);
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(f) = stream.next().await {
            player.push(&f.data);
            frames += 1;
            for &s in f.data.iter() {
                sum += (s as f64).powi(2);
                count += 1;
            }
        }
    })
    .await;
    let rms = (sum / count.max(1) as f64).sqrt();
    println!("frames={frames} rms={rms:.0} track_enabled={}", track.is_enabled());
    assert!(!track.is_enabled());
    assert!(frames > 100, "the muted track must keep delivering PCM");
    assert!(rms > 500.0, "PCM must carry the tone, not silence");
    let _ = listener.close().await;
    let _ = bot.close().await;
    drop(audio);
    println!("ok: muted in the mixer, still delivered for the listener's own player");
}
