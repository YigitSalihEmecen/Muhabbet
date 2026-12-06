//! The call engine: one task owns the LiveKit rooms (you, and your music-bot when sharing music),
//! the platform audio device module, capturers and remote video pumps. The UI talks to it with
//! `Cmd`s and hears back through `Report`s.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use futures_util::StreamExt;
use livekit::options::{AudioEncoding, VideoCodec, VideoEncoding};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::AudioSourceOptions;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::prelude::{RtcVideoSource, VideoBuffer, VideoFrame, VideoResolution, VideoRotation};
use livekit::webrtc::rtp_parameters::DegradationPreference;
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::video_frame::native::NativeBuffer;
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use rune::NativeSurface;
use rune::native_surface::{ByteFrame, ColorInfo, Format};
use tokio::sync::mpsc;

use crate::api::RT;
use crate::capture;

pub struct ScreenOpts {
    pub src: capture::Source,
    pub height: u32,
    pub fps: u32,
}

pub enum Cmd {
    Join { channel: i64, me: i64, url: String, token: String, mic: Option<String>, speaker: Option<String> },
    Leave,
    Mute(bool),
    Deafen(bool),
    Camera(bool),
    Screen(Option<ScreenOpts>),
    Music(Option<(capture::AudioApp, String, String)>),
    Mic(String),
    Speaker(String),
    Devices,
}

#[derive(Clone)]
pub struct Tile {
    pub key: String,
    pub identity: String,
    pub name: String,
    pub screen: bool,
    pub local: bool,
    pub surface: NativeSurface,
}

pub enum Report {
    Joined(i64),
    Left(Option<String>),
    Tiles(Vec<Tile>),
    Speaking(Vec<String>),
    Screen(Option<String>),
    Music(Option<String>),
    Camera(bool),
    Devices { mics: Vec<(String, String)>, speakers: Vec<(String, String)> },
    Error(String),
}

type ReportFn = Arc<dyn Fn(Report) + Send + Sync>;
static TX: OnceLock<mpsc::UnboundedSender<Cmd>> = OnceLock::new();

pub fn send(cmd: Cmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(cmd);
    }
}

pub fn start(report: impl Fn(Report) + Send + Sync + 'static) {
    let (tx, rx) = mpsc::unbounded_channel();
    if TX.set(tx).is_ok() {
        RT.spawn(run(rx, Arc::new(report)));
    }
}

struct Live {
    channel: i64,
    room: Room,
    audio: PlatformAudio,
    mic: Option<LocalTrackPublication>,
    deaf: bool,
    camera: Option<(capture::Camera, LocalTrackPublication)>,
    screen: Option<(capture::Stream, LocalTrackPublication)>,
    music: Option<(capture::Stream, Room)>,
    remote: HashMap<String, (Tile, tokio::task::JoinHandle<()>)>,
    local: Vec<Tile>,
    bot: String,
}

impl Live {
    fn tiles(&self) -> Vec<Tile> {
        let mut t: Vec<Tile> = self.local.iter().cloned().chain(self.remote.values().map(|(t, _)| t.clone())).collect();
        t.sort_by(|a, b| (b.screen, !a.local, &a.name).cmp(&(a.screen, !b.local, &b.name)));
        t
    }
}

fn devices(audio: &PlatformAudio) -> Report {
    Report::Devices {
        mics: audio.recording_devices().map(|d| (d.id.as_str().to_owned(), d.name.clone())).collect(),
        speakers: audio.playout_devices().map(|d| (d.id.as_str().to_owned(), d.name.clone())).collect(),
    }
}

async fn run(mut rx: mpsc::UnboundedReceiver<Cmd>, report: ReportFn) {
    let mut live: Option<Live> = None;
    let mut events: Option<mpsc::UnboundedReceiver<RoomEvent>> = None;
    loop {
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { return };
                if let Err(e) = handle(cmd, &mut live, &mut events, &report).await {
                    report(Report::Error(e));
                }
            }
            ev = async { match events.as_mut() { Some(r) => r.recv().await, None => std::future::pending().await } } => {
                match ev {
                    Some(ev) => if let Some(l) = live.as_mut() { on_event(ev, l, &report) },
                    None => {
                        events = None;
                        if let Some(l) = live.take() { teardown(l).await }
                        report(Report::Tiles(vec![]));
                        report(Report::Left(Some("Call dropped".into())));
                    }
                }
            }
        }
    }
}

async fn teardown(mut l: Live) {
    for (_, (_, task)) in l.remote.drain() {
        task.abort();
    }
    drop(l.camera.take());
    drop(l.screen.take());
    if let Some((s, bot)) = l.music.take() {
        drop(s);
        let _ = bot.close().await;
    }
    let _ = l.room.close().await;
    drop(l.audio);
}

async fn handle(cmd: Cmd, live: &mut Option<Live>, events: &mut Option<mpsc::UnboundedReceiver<RoomEvent>>, report: &ReportFn) -> Result<(), String> {
    match cmd {
        Cmd::Devices => {
            match live {
                Some(l) => report(devices(&l.audio)),
                None => {
                    let audio = PlatformAudio::new().map_err(|e| e.to_string())?;
                    report(devices(&audio));
                }
            }
        }
        Cmd::Join { channel, me, url, token, mic, speaker } => {
            if let Some(l) = live.take() {
                teardown(l).await;
            }
            let audio = PlatformAudio::new().map_err(|e| format!("Audio devices: {e}"))?;
            if let Some(id) = mic {
                let _ = audio.set_recording_device(&RecordingDeviceId::from_unchecked_guid(&id));
            }
            if let Some(id) = speaker {
                let _ = audio.set_playout_device(&PlayoutDeviceId::from_unchecked_guid(&id));
            }
            let _ = audio.configure_audio_processing(AudioProcessingOptions::default());
            let mut opts = RoomOptions::default();
            opts.auto_subscribe = true;
            opts.adaptive_stream = false;
            opts.dynacast = true;
            let (room, rx) = Room::connect(&url, &token, opts).await.map_err(|e| format!("Couldn't join the call: {e}"))?;
            let track = LocalAudioTrack::create_audio_track("mic", audio.rtc_source());
            let pub_opts = TrackPublishOptions { source: TrackSource::Microphone, dtx: true, red: true, ..Default::default() };
            let mic = room.local_participant().publish_track(LocalTrack::Audio(track), pub_opts).await.ok();
            let mut l = Live {
                channel,
                room,
                audio,
                mic,
                deaf: false,
                camera: None,
                screen: None,
                music: None,
                remote: HashMap::new(),
                local: vec![],
                bot: format!("music-u{me}"),
            };
            for p in l.room.remote_participants().values() {
                for publ in p.track_publications().values() {
                    if p.identity().as_str() == l.bot {
                        publ.set_subscribed(false);
                    }
                }
            }
            report(devices(&l.audio));
            *live = Some(l);
            *events = Some(rx);
            report(Report::Joined(channel));
        }
        Cmd::Leave => {
            *events = None;
            if let Some(l) = live.take() {
                teardown(l).await;
            }
            report(Report::Tiles(vec![]));
            report(Report::Screen(None));
            report(Report::Music(None));
            report(Report::Camera(false));
            report(Report::Left(None));
        }
        Cmd::Mute(m) => {
            if let Some(p) = live.as_ref().and_then(|l| l.mic.as_ref()) {
                if m { p.mute() } else { p.unmute() }
            }
        }
        Cmd::Deafen(d) => {
            if let Some(l) = live.as_mut() {
                l.deaf = d;
                for p in l.room.remote_participants().values() {
                    for publ in p.track_publications().values() {
                        if publ.kind() == TrackKind::Audio {
                            publ.set_enabled(!d);
                        }
                    }
                }
            }
        }
        Cmd::Mic(id) => {
            if let Some(l) = live.as_ref() {
                l.audio.switch_recording_device(&RecordingDeviceId::from_unchecked_guid(&id)).map_err(|e| e.to_string())?;
            }
        }
        Cmd::Speaker(id) => {
            if let Some(l) = live.as_ref() {
                l.audio.switch_playout_device(&PlayoutDeviceId::from_unchecked_guid(&id)).map_err(|e| e.to_string())?;
            }
        }
        Cmd::Camera(on) => {
            let Some(l) = live.as_mut() else { return Ok(()) };
            if let Some((cam, publ)) = l.camera.take() {
                drop(cam);
                let _ = l.room.local_participant().unpublish_track(&publ.sid()).await;
                l.local.retain(|t| t.key != "local:camera");
            }
            if on {
                let source = NativeVideoSource::new(VideoResolution { width: 1280, height: 720, ..Default::default() }, false);
                let preview = NativeSurface::new();
                preview.set_mirrored(true);
                let (src, pv) = (source.clone(), preview.clone());
                let t0 = Instant::now();
                let cam = capture::Camera::start(Arc::new(move |pb, _| feed(&src, Some(&pv), pb, t0)))?;
                let track = LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source));
                let opts = TrackPublishOptions {
                    source: TrackSource::Camera,
                    video_codec: VideoCodec::H264,
                    video_encoder: VideoEncoderBackend::Hardware,
                    simulcast: false,
                    video_encoding: Some(VideoEncoding { max_bitrate: 1_700_000, max_framerate: 30.0 }),
                    ..Default::default()
                };
                let publ = l.room.local_participant().publish_track(LocalTrack::Video(track), opts).await.map_err(|e| e.to_string())?;
                l.camera = Some((cam, publ));
                let name = l.room.local_participant().name().to_string();
                l.local.push(Tile { key: "local:camera".into(), identity: l.room.local_participant().identity().to_string(), name, screen: false, local: true, surface: preview });
            }
            report(Report::Camera(on));
            report(Report::Tiles(l.tiles()));
        }
        Cmd::Screen(opts) => {
            let Some(l) = live.as_mut() else { return Ok(()) };
            if let Some((stream, publ)) = l.screen.take() {
                drop(stream);
                let _ = l.room.local_participant().unpublish_track(&publ.sid()).await;
                l.local.retain(|t| t.key != "local:screen");
            }
            let Some(o) = opts else {
                report(Report::Screen(None));
                report(Report::Tiles(l.tiles()));
                return Ok(());
            };
            let (h, fps) = (o.height, o.fps);
            let (w0, h0) = capture::scaled(&o.src, h);
            let source = NativeVideoSource::new(VideoResolution { width: w0, height: h0 }, true);
            let preview = NativeSurface::new();
            let (src, pv) = (source.clone(), preview.clone());
            let t0 = Instant::now();
            let (stream, size) = capture::screen(&o.src, h, fps, Arc::new(move |pb, _| feed(&src, Some(&pv), pb, t0)))?;
            let px = size.0 as f64 * size.1 as f64;
            let bitrate = (px * fps as f64 * 0.075).clamp(1_500_000.0, 16_000_000.0) as u64;
            let track = LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(source));
            let publish = TrackPublishOptions {
                source: TrackSource::Screenshare,
                video_codec: VideoCodec::H264,
                video_encoder: VideoEncoderBackend::Hardware,
                simulcast: false,
                video_encoding: Some(VideoEncoding { max_bitrate: bitrate, max_framerate: fps as f64 }),
                degradation_preference: Some(if fps >= 50 { DegradationPreference::Balanced } else { DegradationPreference::MaintainResolution }),
                ..Default::default()
            };
            let publ = l.room.local_participant().publish_track(LocalTrack::Video(track), publish).await.map_err(|e| e.to_string())?;
            l.screen = Some((stream, publ));
            let name = l.room.local_participant().name().to_string();
            l.local.push(Tile { key: "local:screen".into(), identity: l.room.local_participant().identity().to_string(), name, screen: true, local: true, surface: preview });
            let label = format!("{} · {}p · {} fps", o.src.title, size.1, fps);
            report(Report::Screen(Some(label)));
            report(Report::Tiles(l.tiles()));
        }
        Cmd::Music(opts) => {
            let Some(l) = live.as_mut() else { return Ok(()) };
            if let Some((s, bot)) = l.music.take() {
                drop(s);
                let _ = bot.close().await;
            }
            let Some((app, url, token)) = opts else {
                report(Report::Music(None));
                return Ok(());
            };
            let mut ro = RoomOptions::default();
            ro.auto_subscribe = false;
            let (bot, _rx) = Room::connect(&url, &token, ro).await.map_err(|e| format!("music-bot couldn't join: {e}"))?;
            let off = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
            let source = NativeAudioSource::new(off, 48_000, 2, 200);
            let track = LocalAudioTrack::create_audio_track("music", RtcAudioSource::Native(source.clone()));
            let opts = TrackPublishOptions {
                source: TrackSource::ScreenshareAudio,
                dtx: false,
                red: false,
                audio_encoding: Some(AudioEncoding { max_bitrate: 192_000 }),
                ..Default::default()
            };
            bot.local_participant().publish_track(LocalTrack::Audio(track), opts).await.map_err(|e| e.to_string())?;
            let (ftx, mut frx) = mpsc::channel::<Vec<i16>>(64);
            RT.spawn(async move {
                let mut pending: Vec<i16> = Vec::with_capacity(1920 * 4);
                while let Some(chunk) = frx.recv().await {
                    pending.extend_from_slice(&chunk);
                    while pending.len() >= 960 {
                        let data: Vec<i16> = pending.drain(..960).collect();
                        let frame = AudioFrame { data: data.into(), sample_rate: 48_000, num_channels: 2, samples_per_channel: 480 };
                        if source.capture_frame(&frame).await.is_err() {
                            return;
                        }
                    }
                }
            });
            let stream = capture::app_audio(app.pid, Arc::new(move |left, right| {
                let n = left.len().min(right.len());
                let mut out = Vec::with_capacity(n * 2);
                for i in 0..n {
                    out.push((left[i].clamp(-1.0, 1.0) * 32767.0) as i16);
                    out.push((right[i].clamp(-1.0, 1.0) * 32767.0) as i16);
                }
                let _ = ftx.try_send(out);
            }))?;
            l.music = Some((stream, bot));
            report(Report::Music(Some(app.name)));
        }
    }
    Ok(())
}

/// Hands a captured CVPixelBuffer to the encoder (and optionally a local preview) without copying.
fn feed(source: &NativeVideoSource, preview: Option<&NativeSurface>, pb: *mut std::ffi::c_void, t0: Instant) {
    unsafe extern "C" {
        fn CFRetain(cf: *const std::ffi::c_void) -> *const std::ffi::c_void;
    }
    // SAFETY: `pb` is a live CVPixelBuffer for the duration of the capture callback.
    // webrtc's wrapper releases the buffer it is given, so hand it its own reference.
    let buffer = unsafe {
        CFRetain(pb);
        NativeBuffer::from_cv_pixel_buffer(pb)
    };
    let frame = VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us: t0.elapsed().as_micros() as i64, frame_metadata: None, buffer };
    source.capture_frame(&frame);
    if let Some(p) = preview {
        // SAFETY: as above.
        if let Ok(b) = unsafe { rune::native_surface::macos::PixelBuffer::from_raw(pb) } {
            let _ = p.push(b, frame.timestamp_us as u64);
        }
    }
}

fn on_event(ev: RoomEvent, l: &mut Live, report: &ReportFn) {
    match ev {
        RoomEvent::TrackSubscribed { track, publication, participant } => {
            if participant.identity().as_str() == l.bot {
                publication.set_subscribed(false);
                return;
            }
            match track {
                RemoteTrack::Audio(_) => {
                    if l.deaf {
                        publication.set_enabled(false);
                    }
                }
                RemoteTrack::Video(v) => {
                    let surface = NativeSurface::new();
                    let key = format!("{}:{}", participant.identity(), publication.sid());
                    let tile = Tile {
                        key: key.clone(),
                        identity: participant.identity().to_string(),
                        name: participant.name().to_string(),
                        screen: publication.source() == TrackSource::Screenshare,
                        local: false,
                        surface: surface.clone(),
                    };
                    let task = RT.spawn(pump(v, surface));
                    l.remote.insert(key, (tile, task));
                    report(Report::Tiles(l.tiles()));
                }
            }
        }
        RoomEvent::TrackPublished { publication, participant } => {
            if participant.identity().as_str() == l.bot {
                publication.set_subscribed(false);
            }
        }
        RoomEvent::TrackUnsubscribed { publication, participant, .. } => {
            if let Some((_, task)) = l.remote.remove(&format!("{}:{}", participant.identity(), publication.sid())) {
                task.abort();
                report(Report::Tiles(l.tiles()));
            }
        }
        RoomEvent::ParticipantDisconnected(p) => {
            let prefix = format!("{}:", p.identity());
            let before = l.remote.len();
            l.remote.retain(|k, (_, task)| {
                let keep = !k.starts_with(&prefix);
                if !keep {
                    task.abort();
                }
                keep
            });
            if l.remote.len() != before {
                report(Report::Tiles(l.tiles()));
            }
        }
        RoomEvent::ActiveSpeakersChanged { speakers } => {
            report(Report::Speaking(speakers.iter().map(|p| p.identity().to_string()).collect()));
        }
        RoomEvent::Reconnecting => report(Report::Error("Reconnecting…".into())),
        _ => {}
    }
    let _ = l.channel;
}

/// Moves decoded frames of one remote track onto a surface: VideoToolbox output stays a
/// CVPixelBuffer end to end; software-decoded I420 is repacked to NV12 once.
async fn pump(track: RemoteVideoTrack, surface: NativeSurface) {
    let mut stream = NativeVideoStream::new(track.rtc_track());
    let mut id = 0u64;
    while let Some(frame) = stream.next().await {
        id += 1;
        // webrtc hands the decoded RTCCVPixelBuffer back autoreleased, and tokio threads have
        // no pool of their own: without this every frame (and its IOSurface) lives forever.
        objc2::rc::autoreleasepool(|_| show(&frame.buffer, &surface, id));
    }
}

fn show(buf: &livekit::webrtc::video_frame::BoxVideoBuffer, surface: &NativeSurface, id: u64) {
    if let Some(native) = buf.as_native() {
        let pb = native.get_cv_pixel_buffer();
        if !pb.is_null() {
            // SAFETY: the decoder hands over a complete, immutable pixel buffer.
            if let Ok(b) = unsafe { rune::native_surface::macos::PixelBuffer::from_raw(pb) } {
                let _ = surface.push(b, id);
                return;
            }
        }
    }
    let i420 = buf.to_i420();
    let (w, h) = (i420.width(), i420.height());
    if w < 2 || h < 2 {
        return;
    }
    let (w2, h2) = (w & !1, h & !1);
    let (sy, su, sv) = i420.strides();
    let (y, u, v) = i420.data();
    let mut py = vec![0u8; (w2 * h2) as usize];
    let mut puv = vec![0u8; (w2 * h2 / 2) as usize];
    livekit::webrtc::native::yuv_helper::i420_to_nv12(y, sy, u, su, v, sv, &mut py, w2, &mut puv, w2, w2 as i32, h2 as i32);
    let frame = ByteFrame { width: w2, height: h2, format: Format::Nv12Video, color: ColorInfo::default(), planes: [py, puv] };
    let _ = surface.push_bytes(frame, id);
}
