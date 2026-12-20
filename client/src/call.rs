//! The call engine: one task owns the LiveKit rooms (you, and your music-bot when sharing music),
//! the platform audio device module, capturers and remote video pumps. The UI talks to it with
//! `Cmd`s and hears back through `Report`s.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use livekit::options::{AudioEncoding, VideoCodec, VideoEncoding};
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::AudioSourceOptions;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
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
use crate::player::Player;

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
    Camera { on: bool },
    /// Low data mode: about a quarter of the usual bitrate for camera, half for screen, less for voice.
    Low(bool),
    MusicVolume(f32),
    Screen(Option<ScreenOpts>),
    Music(Option<(capture::AudioApp, String, String)>),
    /// The Claude desktop app's voice, joined as a "Claude" seat (url, token).
    Claude(Option<(String, String)>),
    Mic(String),
    Speaker(String),
    Devices,
    /// A drawing packet (see `ink.rs`) for everyone in the call.
    Ink(Vec<u8>),
    Stats(tokio::sync::oneshot::Sender<Option<Net>>),
    /// Stops (true) or restarts (false) mic capture, so a default-input change doesn't hit webrtc mid-capture.
    Hold(bool, tokio::sync::oneshot::Sender<String>),
    /// Whether anyone can see the window. While nobody can, the server stops sending us video
    /// at all, so nothing is received or decoded for a picture no one is looking at.
    Visible(bool),
    /// The tiles on screen right now (None: all of them). Video for any other tile is not
    /// sent to us, and with nobody else watching its sender stops encoding it.
    Watch(Option<HashSet<String>>),
}

static LOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Totals since the call began, as WebRTC counts them.
#[derive(Clone, Default)]
pub struct Net {
    pub sent: u64,
    pub received: u64,
    pub rtt_ms: Option<f64>,
    pub audio_buffer_ms: Option<f64>,
}

/// The call's network numbers right now, or None outside a call.
pub async fn stats() -> Option<Net> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    send(Cmd::Stats(tx));
    rx.await.ok().flatten()
}

#[derive(Clone)]
pub struct Tile {
    pub key: String,
    pub identity: String,
    pub name: String,
    pub screen: bool,
    pub local: bool,
    pub surface: NativeSurface,
    pub meter: Arc<Meter>,
}

/// Frames seen and their size since the last read: what the quality tag shows.
#[derive(Default)]
pub struct Meter {
    frames: AtomicU32,
    size: AtomicU64,
}

impl Meter {
    fn tick(&self, w: u32, h: u32) {
        self.frames.fetch_add(1, Relaxed);
        self.size.store((w as u64) << 32 | h as u64, Relaxed);
    }

    /// The last frame's pixel size, once one arrived.
    pub fn size(&self) -> Option<(u32, u32)> {
        let s = self.size.load(Relaxed);
        let (w, h) = ((s >> 32) as u32, s as u32);
        (w > 0 && h > 0).then_some((w, h))
    }

    fn label(&self) -> String {
        let (h, fps) = (self.size.load(Relaxed) as u32, self.frames.swap(0, Relaxed));
        if h == 0 { "waiting…".into() } else { format!("{h}p · {fps} fps") }
    }
}

static MUSIC_VOLUME: AtomicU32 = AtomicU32::new(0x3F4C_CCCD);

fn music_volume() -> f32 {
    f32::from_bits(MUSIC_VOLUME.load(Relaxed))
}

pub enum Report {
    Joined(i64),
    Left(Option<String>),
    Tiles(Vec<Tile>),
    Quality(HashMap<String, String>),
    Speaking(Vec<String>),
    Screen(Option<String>),
    Music(Option<String>),
    Claude(bool),
    /// Your own Claude seat started or stopped talking (you don't subscribe to it, so the call's
    /// speaker list leaves it out for you).
    ClaudeTalking(bool),
    Camera(bool),
    Devices { mics: Vec<(String, String)>, speakers: Vec<(String, String)> },
    Ink { from: String, data: Arc<Vec<u8>> },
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
    music: Option<(capture::AppAudio, Room)>,
    remote: HashMap<String, (Tile, tokio::task::JoinHandle<()>)>,
    players: HashMap<String, (Arc<Player>, tokio::task::JoinHandle<()>)>,
    local: Vec<Tile>,
    bot: String,
    claude: Option<(capture::AppAudio, Room)>,
    claude_id: String,
    /// While Claude is in: each person's voice, also played into the feed device Claude listens to.
    feeds: Option<HashMap<String, (Arc<Player>, tokio::task::JoinHandle<()>)>>,
    watch: Option<HashSet<String>>,
}

pub const CLAUDE_BUNDLE: &str = "com.anthropic.claudefordesktop";
/// BlackHole 2ch: the Claude bridge makes it the default mic and adds your own voice to it.
pub const FEED_DEVICE: &str = "BlackHole2ch_UID";

/// A person in the call: not a music-bot or anyone's Claude seat.
fn is_person(identity: &str) -> bool {
    !is_bot(identity) && !identity.starts_with("claude-")
}

fn voice_feed(track: &RemoteAudioTrack) -> Option<(Arc<Player>, tokio::task::JoinHandle<()>)> {
    let player = Arc::new(Player::new(1.0, Some(FEED_DEVICE)).ok()?);
    let mut stream = NativeAudioStream::new(track.rtc_track(), 48_000, 2);
    let p = player.clone();
    Some((player, RT.spawn(async move {
        while let Some(frame) = stream.next().await {
            p.push(&frame.data);
        }
    })))
}

fn stop_feeds(l: &mut Live) {
    for (_, (_, task)) in l.feeds.take().into_iter().flatten() {
        task.abort();
    }
}
static CLAUDE_PEAK: AtomicU32 = AtomicU32::new(0);

/// The loudest sample the Claude seat captured since the last call (0 to 1).
pub fn claude_peak() -> f32 {
    f32::from_bits(CLAUDE_PEAK.swap(0, Relaxed))
}

/// Joins a bot seat with `token` and publishes one app's audio on it, captured by a process tap.
async fn app_seat(url: &str, token: &str, app: &capture::AudioApp, name: &str, processing: AudioSourceOptions, opts: TrackPublishOptions) -> Result<((capture::AppAudio, Room), mpsc::UnboundedReceiver<RoomEvent>), String> {
    let mut ro = RoomOptions::default();
    ro.auto_subscribe = false;
    let (bot, events) = Room::connect(url, token, ro).await.map_err(|e| e.to_string())?;
    let (ftx, mut frx) = mpsc::channel::<Vec<i16>>(64);
    let metered = name == "claude";
    let (stream, rate) = capture::app_audio(app, Arc::new(move |left, right| {
        let n = left.len().min(right.len());
        if metered {
            let peak = left.iter().chain(right).fold(0f32, |m, v| m.max(v.abs()));
            CLAUDE_PEAK.fetch_max(peak.to_bits(), Relaxed);
        }
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            out.push((left[i].clamp(-1.0, 1.0) * 32767.0) as i16);
            out.push((right[i].clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        let _ = ftx.try_send(out);
    }))?;
    let source = NativeAudioSource::new(processing, rate, 2, 200);
    let track = LocalAudioTrack::create_audio_track(name, RtcAudioSource::Native(source.clone()));
    bot.local_participant().publish_track(LocalTrack::Audio(track), opts).await.map_err(|e| e.to_string())?;
    let per = (rate / 100) as usize;
    RT.spawn(async move {
        let mut pending: Vec<i16> = Vec::with_capacity(per * 8);
        while let Some(chunk) = frx.recv().await {
            pending.extend_from_slice(&chunk);
            while pending.len() >= per * 2 {
                let data: Vec<i16> = pending.drain(..per * 2).collect();
                let frame = AudioFrame { data: data.into(), sample_rate: rate, num_channels: 2, samples_per_channel: per as u32 };
                if source.capture_frame(&frame).await.is_err() {
                    return;
                }
            }
        }
    });
    Ok(((stream, bot), events))
}

fn is_bot(identity: &str) -> bool {
    identity.starts_with("music-")
}

impl Live {
    fn tiles(&self) -> Vec<Tile> {
        let mut t: Vec<Tile> = self.local.iter().cloned().chain(self.remote.values().map(|(t, _)| t.clone())).collect();
        t.sort_by(|a, b| (b.screen, !a.local, &a.name).cmp(&(a.screen, !b.local, &b.name)));
        t
    }

    fn quality(&self) -> HashMap<String, String> {
        self.local.iter().chain(self.remote.values().map(|(t, _)| t)).map(|t| (t.key.clone(), t.meter.label())).collect()
    }

    fn apply_watch(&self) {
        let hidden = HIDDEN.load(Relaxed);
        for p in self.room.remote_participants().into_values() {
            for publ in p.track_publications().values().filter(|publ| publ.kind() == TrackKind::Video) {
                let key = format!("{}:{}", p.identity(), publ.sid());
                publ.set_enabled(!hidden && self.watch.as_ref().is_none_or(|w| w.contains(&key)));
            }
        }
    }

    fn set_music_level(&self) {
        let v = if self.deaf { 0.0 } else { music_volume() };
        for (p, _) in self.players.values() {
            p.set_volume(v);
        }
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
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut shown = HashMap::new();
    // Space swipes flap visibility; only the state it settles on is sent to the server.
    let mut settle: Option<tokio::time::Instant> = None;
    loop {
        tokio::select! {
            _ = async { match settle { Some(t) => tokio::time::sleep_until(t).await, None => std::future::pending().await } } => {
                settle = None;
                if let Some(l) = live.as_ref() { l.apply_watch() }
            }
            _ = tick.tick(), if live.is_some() => {
                let q = live.as_ref().map(Live::quality).unwrap_or_default();
                if q != shown {
                    report(Report::Quality(q.clone()));
                    shown = q;
                }
            }
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { return };
                if let Cmd::Visible(v) = cmd {
                    HIDDEN.store(!v, Relaxed);
                    settle = Some(tokio::time::Instant::now() + Duration::from_millis(300));
                    continue;
                }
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
    for (_, (_, task)) in l.players.drain() {
        task.abort();
    }
    drop(l.camera.take());
    drop(l.screen.take());
    if let Some((s, bot)) = l.music.take() {
        drop(s);
        let _ = bot.close().await;
    }
    if let Some((s, bot)) = l.claude.take() {
        drop(s);
        let _ = bot.close().await;
    }
    stop_feeds(&mut l);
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
            // RNNoise (denoise.rs) cleans the mic before this; WebRTC's own suppressor would stack on it.
            let _ = audio.configure_audio_processing(AudioProcessingOptions { noise_suppression: false, ..Default::default() });
            let mut opts = RoomOptions::default();
            opts.auto_subscribe = true;
            opts.adaptive_stream = false;
            opts.dynacast = true;
            let (room, rx) = Room::connect(&url, &token, opts).await.map_err(|e| format!("Couldn't join the call: {e}"))?;
            let track = LocalAudioTrack::create_audio_track("mic", audio.rtc_source());
            // Opus at 32 kbit/s is transparent for speech; DTX sends next to nothing in silence and
            // RED rides out packet loss without retransmission delay. Sharing a stream id with the
            // camera lets receivers lip-sync the two.
            let pub_opts = TrackPublishOptions {
                source: TrackSource::Microphone,
                dtx: true,
                red: true,
                audio_encoding: Some(AudioEncoding { max_bitrate: if LOW.load(Relaxed) { 20_000 } else { 32_000 } }),
                stream: AV_STREAM.into(),
                ..Default::default()
            };
            let mic = room.local_participant().publish_track(LocalTrack::Audio(track), pub_opts).await.ok();
            let l = Live {
                channel,
                room,
                audio,
                mic,
                deaf: false,
                camera: None,
                screen: None,
                music: None,
                remote: HashMap::new(),
                players: HashMap::new(),
                local: vec![],
                bot: format!("music-u{me}"),
                claude: None,
                claude_id: format!("claude-u{me}"),
                feeds: None,
                watch: None,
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
            report(Report::Claude(false));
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
                for p in l.room.remote_participants().values().filter(|p| !is_bot(p.identity().as_str())) {
                    for publ in p.track_publications().values() {
                        if publ.kind() == TrackKind::Audio {
                            publ.set_enabled(!d);
                        }
                    }
                }
                l.set_music_level();
            }
        }
        Cmd::Visible(_) => {}
        Cmd::Watch(w) => {
            if let Some(l) = live.as_mut() {
                l.watch = w;
                l.apply_watch();
            }
        }
        Cmd::MusicVolume(v) => {
            MUSIC_VOLUME.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
            if let Some(l) = live.as_ref() {
                l.set_music_level();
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
        Cmd::Low(v) => LOW.store(v, Relaxed),
        Cmd::Camera { on } => {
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
                let meter = Arc::new(Meter::default());
                let (src, pv, m) = (source.clone(), preview.clone(), meter.clone());
                let t0 = Instant::now();
                let cam = capture::Camera::start(Arc::new(move |pb, _| feed(&src, Some(&pv), &m, pb, t0)))?;
                let track = LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source));
                // HEVC in the media engine: still backgrounds cost almost nothing between frames,
                // so 720p30 looks clean well under a megabit. Low data mode gives it a quarter of
                // that at 15 fps and lets the encoder pick the resolution that fits.
                let low = LOW.load(Relaxed);
                let opts = TrackPublishOptions {
                    source: TrackSource::Camera,
                    video_codec: VideoCodec::H265,
                    video_encoder: VideoEncoderBackend::Hardware,
                    simulcast: false,
                    video_encoding: Some(if low { VideoEncoding { max_bitrate: 240_000, max_framerate: 15.0 } } else { VideoEncoding { max_bitrate: 950_000, max_framerate: 30.0 } }),
                    degradation_preference: low.then_some(DegradationPreference::Balanced),
                    stream: AV_STREAM.into(),
                    ..Default::default()
                };
                let publ = publish_video(&l.room, track, opts).await?;
                l.camera = Some((cam, publ));
                let name = l.room.local_participant().name().to_string();
                l.local.push(Tile { key: "local:camera".into(), identity: l.room.local_participant().identity().to_string(), name, screen: false, local: true, surface: preview, meter });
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
            let meter = Arc::new(Meter::default());
            let (src, pv, m) = (source.clone(), preview.clone(), meter.clone());
            let t0 = Instant::now();
            let (stream, size) = capture::screen(&o.src, h, fps, Arc::new(move |pb, _| feed(&src, Some(&pv), &m, pb, t0)))?;
            let px = size.0 as f64 * size.1 as f64;
            let bitrate = (px * fps as f64 * 0.05).clamp(1_000_000.0, 12_000_000.0) as u64 / if LOW.load(Relaxed) { 2 } else { 1 };
            let track = LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(source));
            let publish = TrackPublishOptions {
                source: TrackSource::Screenshare,
                video_codec: VideoCodec::H265,
                video_encoder: VideoEncoderBackend::Hardware,
                simulcast: false,
                video_encoding: Some(VideoEncoding { max_bitrate: bitrate, max_framerate: fps as f64 }),
                degradation_preference: Some(if fps >= 50 { DegradationPreference::Balanced } else { DegradationPreference::MaintainResolution }),
                ..Default::default()
            };
            let publ = publish_video(&l.room, track, publish).await?;
            l.screen = Some((stream, publ));
            let name = l.room.local_participant().name().to_string();
            l.local.push(Tile { key: "local:screen".into(), identity: l.room.local_participant().identity().to_string(), name, screen: true, local: true, surface: preview, meter });
            let label = format!("{} · {}p · {} fps", o.src.title, size.1, fps);
            report(Report::Screen(Some(label)));
            report(Report::Tiles(l.tiles()));
        }
        Cmd::Ink(payload) => {
            if let Some(l) = live.as_ref() {
                let packet = DataPacket { payload, topic: Some("ink".into()), reliable: true, ..Default::default() };
                let _ = l.room.local_participant().publish_data(packet).await;
            }
        }
        Cmd::Hold(hold, reply) => {
            let r = match live.as_ref() {
                Some(l) if hold => l.audio.stop_recording(),
                Some(l) => l.audio.start_recording(),
                None => Ok(()),
            };
            let _ = reply.send(r.map_or_else(|e| format!("err {e}"), |_| "ok".into()));
        }
        Cmd::Stats(reply) => {
            let net = match live.as_ref() {
                Some(l) => l.room.get_stats().await.ok().map(|st| net_of(st.publisher_stats.iter().chain(&st.subscriber_stats))),
                None => None,
            };
            let _ = reply.send(net);
        }
        Cmd::Claude(seat) => {
            let Some(l) = live.as_mut() else { return Ok(()) };
            if let Some((s, bot)) = l.claude.take() {
                drop(s);
                let _ = bot.close().await;
            }
            stop_feeds(l);
            let Some((url, token)) = seat else {
                report(Report::Claude(false));
                return Ok(());
            };
            let app = capture::AudioApp { pid: -1, name: "Claude".into(), bundle: CLAUDE_BUNDLE.into() };
            let off = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
            let opts = TrackPublishOptions {
                source: TrackSource::Microphone,
                dtx: true,
                red: true,
                audio_encoding: Some(AudioEncoding { max_bitrate: 48_000 }),
                ..Default::default()
            };
            let (seat, mut events) = app_seat(&url, &token, &app, "claude", off, opts).await.map_err(|e| format!("Claude couldn't join: {e}"))?;
            let (me, talk) = (l.claude_id.clone(), report.clone());
            RT.spawn(async move {
                while let Some(ev) = events.recv().await {
                    if let RoomEvent::ActiveSpeakersChanged { speakers } = ev {
                        talk(Report::ClaudeTalking(speakers.iter().any(|p| p.identity().as_str() == me)));
                    }
                }
            });
            l.claude = Some(seat);
            let mut feeds = HashMap::new();
            for (id, p) in l.room.remote_participants() {
                if !is_person(id.as_str()) {
                    continue;
                }
                for (sid, publication) in p.track_publications() {
                    if let Some(RemoteTrack::Audio(a)) = publication.track() {
                        feeds.extend(voice_feed(&a).map(|f| (sid.to_string(), f)));
                    }
                }
            }
            l.feeds = Some(feeds);
            report(Report::Claude(true));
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
            let off = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
            let opts = TrackPublishOptions {
                source: TrackSource::ScreenshareAudio,
                dtx: false,
                red: false,
                audio_encoding: Some(AudioEncoding { max_bitrate: 128_000 }),
                ..Default::default()
            };
            let ((stream, bot), _) = app_seat(&url, &token, &app, "music", off, opts).await.map_err(|e| format!("music-bot couldn't join: {e}"))?;
            l.music = Some((stream, bot));
            report(Report::Music(Some(app.name)));
        }
    }
    Ok(())
}

const AV_STREAM: &str = "av";

/// Publishes in HEVC where the room takes it, else falls back to hardware H.264.
async fn publish_video(room: &Room, track: LocalVideoTrack, opts: TrackPublishOptions) -> Result<LocalTrackPublication, String> {
    match room.local_participant().publish_track(LocalTrack::Video(track.clone()), opts.clone()).await {
        Ok(p) => Ok(p),
        Err(e) if opts.video_codec == VideoCodec::H265 => {
            log::warn!("HEVC publish failed ({e}), using H.264");
            let bits = opts.video_encoding.as_ref().map(|v| VideoEncoding { max_bitrate: v.max_bitrate * 3 / 2, max_framerate: v.max_framerate });
            let opts = TrackPublishOptions { video_codec: VideoCodec::H264, video_encoding: bits, ..opts };
            room.local_participant().publish_track(LocalTrack::Video(track), opts).await.map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn net_of<'a>(stats: impl Iterator<Item = &'a livekit::webrtc::stats::RtcStats>) -> Net {
    use livekit::webrtc::stats::RtcStats as S;
    let mut n = Net::default();
    let (mut delay, mut emitted) = (0.0, 0u64);
    for st in stats {
        match st {
            S::Transport(t) => {
                n.sent += t.transport.bytes_sent;
                n.received += t.transport.bytes_received;
            }
            S::CandidatePair(c) if c.candidate_pair.nominated && c.candidate_pair.current_round_trip_time > 0.0 => {
                n.rtt_ms = Some(c.candidate_pair.current_round_trip_time * 1000.0);
            }
            S::InboundRtp(i) if i.stream.kind == "audio" => {
                delay += i.inbound.jitter_buffer_delay;
                emitted += i.inbound.jitter_buffer_emitted_count;
            }
            _ => {}
        }
    }
    if emitted > 0 {
        n.audio_buffer_ms = Some(delay / emitted as f64 * 1000.0);
    }
    n
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(cf: *const std::ffi::c_void) -> *const std::ffi::c_void;
    fn CVPixelBufferGetWidth(pb: *mut std::ffi::c_void) -> usize;
    fn CVPixelBufferGetHeight(pb: *mut std::ffi::c_void) -> usize;
}

/// Hands a captured CVPixelBuffer to the encoder (and optionally a local preview) without copying.
fn feed(source: &NativeVideoSource, preview: Option<&NativeSurface>, meter: &Meter, pb: *mut std::ffi::c_void, t0: Instant) {
    // SAFETY: `pb` is a live CVPixelBuffer for the duration of the capture callback.
    meter.tick(unsafe { CVPixelBufferGetWidth(pb) } as u32, unsafe { CVPixelBufferGetHeight(pb) } as u32);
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
            // Your own bots are already playing on this Mac; hearing them again would echo.
            if participant.identity().as_str() == l.bot || participant.identity().as_str() == l.claude_id {
                publication.set_subscribed(false);
                return;
            }
            match track {
                RemoteTrack::Audio(a) if is_bot(participant.identity().as_str()) => {
                    // Muted in webrtc's mixer, played on our own queue at this listener's level.
                    let Ok(player) = Player::new(if l.deaf { 0.0 } else { music_volume() }, None) else { return };
                    let player = Arc::new(player);
                    a.disable();
                    let mut stream = NativeAudioStream::new(a.rtc_track(), 48_000, 2);
                    let p = player.clone();
                    let task = RT.spawn(async move {
                        while let Some(frame) = stream.next().await {
                            p.push(&frame.data);
                        }
                    });
                    if let Some((_, old)) = l.players.insert(publication.sid().to_string(), (player, task)) {
                        old.abort();
                    }
                }
                RemoteTrack::Audio(a) => {
                    if let Some(feeds) = l.feeds.as_mut().filter(|_| is_person(participant.identity().as_str())) {
                        feeds.extend(voice_feed(&a).map(|f| (publication.sid().to_string(), f)));
                    }
                    if l.deaf {
                        publication.set_enabled(false);
                    }
                }
                RemoteTrack::Video(v) => {
                    let surface = NativeSurface::new();
                    let meter = Arc::new(Meter::default());
                    let key = format!("{}:{}", participant.identity(), publication.sid());
                    let tile = Tile {
                        key: key.clone(),
                        identity: participant.identity().to_string(),
                        name: participant.name().to_string(),
                        screen: publication.source() == TrackSource::Screenshare,
                        local: false,
                        surface: surface.clone(),
                        meter: meter.clone(),
                    };
                    let task = RT.spawn(pump(v, surface, meter));
                    l.remote.insert(key, (tile, task));
                    l.apply_watch();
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
            if let Some((_, task)) = l.players.remove(&publication.sid().to_string()) {
                task.abort();
            }
            if let Some((_, task)) = l.feeds.as_mut().and_then(|f| f.remove(&publication.sid().to_string())) {
                task.abort();
            }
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
        RoomEvent::DataReceived { payload, topic, participant: Some(p), .. } if topic.as_deref() == Some("ink") => {
            report(Report::Ink { from: p.identity().to_string(), data: payload });
        }
        RoomEvent::Reconnecting => report(Report::Error("Reconnecting…".into())),
        _ => {}
    }
    let _ = l.channel;
}

/// Moves decoded frames of one remote track onto a surface: VideoToolbox output stays a
/// CVPixelBuffer end to end; software-decoded I420 is repacked to NV12 once.
async fn pump(track: RemoteVideoTrack, surface: NativeSurface, meter: Arc<Meter>) {
    let mut stream = NativeVideoStream::new(track.rtc_track());
    let mut id = 0u64;
    while let Some(frame) = stream.next().await {
        id += 1;
        meter.tick(frame.buffer.width(), frame.buffer.height());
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
