mod api;
mod call;
mod denoise;
mod capture;
mod fx;
mod ink;
mod perf;
mod player;
mod retro;
mod sfx;
mod ui;
mod views;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use api::{Channel, Event, Message, RT, Session, User, VoiceMember};
use rune::{App, AppHandle, AppSpec, Image, ImageCache, MacWindowOptions, TextEdit, Titlebar, Tx, Waker};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

pub const DEFAULT_SERVER: &str = match option_env!("MUHABBET_SERVER") {
    Some(s) => s,
    None => "http://localhost:7700",
};

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Config {
    pub server: String,
    pub token: Option<String>,
    pub mic: Option<String>,
    pub speaker: Option<String>,
    #[serde(default)]
    pub res: usize,
    #[serde(default)]
    pub fps: usize,
    #[serde(default)]
    pub dark: bool,
    /// 0 off, otherwise 1 + index into `retro::Retro::ALL`.
    #[serde(default)]
    pub low: usize,
    #[serde(default = "full")]
    pub music_volume: f32,
    #[serde(default = "yes")]
    pub denoise: bool,
}

fn full() -> f32 {
    0.8
}

fn yes() -> bool {
    true
}

impl Config {
    pub fn retro(&self) -> Option<retro::Retro> {
        self.low.checked_sub(1).and_then(|i| retro::Retro::ALL.get(i).copied())
    }
}

fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("Muhabbet").join("config.json")
}

impl Config {
    fn load() -> Config {
        let mut c: Config = std::fs::read(config_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::from_str(r#"{"server":""}"#).unwrap());
        if c.server.is_empty() {
            c.server = DEFAULT_SERVER.into();
        }
        if c.res == 0 && c.fps == 0 {
            c.res = 1;
            c.fps = 2;
        }
        c
    }
    fn save(&self) {
        let c = self.clone();
        RT.spawn_blocking(move || {
            let p = config_path();
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(p, serde_json::to_vec_pretty(&c).unwrap());
        });
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum Screen {
    Boot,
    Login,
    Main,
}

pub struct Login {
    pub signup: bool,
    pub user: TextEdit,
    pub pass: TextEdit,
    pub invite: TextEdit,
    pub server: TextEdit,
    pub show_server: bool,
    pub busy: bool,
    pub error: Option<String>,
}

pub enum UploadState {
    Sending,
    Done(api::Attachment),
    Failed(String),
}

pub struct Upload {
    pub id: u64,
    pub name: String,
    pub state: UploadState,
}

#[derive(Default)]
pub struct CallUi {
    pub channel: Option<i64>,
    pub joining: Option<i64>,
    pub muted: bool,
    pub deafened: bool,
    pub camera: bool,
    pub screen: Option<String>,
    pub music: Option<String>,
    pub tiles: Vec<call::Tile>,
    pub quality: HashMap<String, String>,
    pub speaking: HashSet<String>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Modal {
    None,
    Settings,
    Screen,
    Music,
}

pub const RESOLUTIONS: [(&str, u32); 4] = [("720p", 720), ("1080p", 1080), ("1440p", 1440), ("Native", 0)];
pub const FRAMERATES: [u32; 4] = [15, 30, 60, 120];

pub struct State {
    pub handle: AppHandle<State>,
    pub cfg: Config,
    pub screen: Screen,
    pub login: Login,
    pub session: Option<Session>,
    pub me: Option<User>,
    pub ws: Option<UnboundedSender<String>>,
    pub channels: Vec<Channel>,
    pub current: i64,
    pub messages: HashMap<i64, Vec<Message>>,
    pub loading: HashSet<i64>,
    pub draft: TextEdit,
    pub uploads: Vec<Upload>,
    pub online: Vec<User>,
    pub voice: HashMap<i64, Vec<VoiceMember>>,
    pub call: CallUi,
    pub stage: Option<String>,
    pub modal: Modal,
    pub menu: Option<&'static str>,
    pub sources: Result<Vec<capture::Source>, String>,
    pub apps: Result<Vec<capture::AudioApp>, String>,
    pub pick: Option<usize>,
    pub mics: Vec<(String, String)>,
    pub speakers: Vec<(String, String)>,
    pub images: Option<ImageCache>,
    pub thumbs: HashMap<String, Image>,
    pub toast: Option<(String, u64)>,
    pub toast_seq: u64,
    pub shimmer_until: Option<Instant>,
    pub drop_hover: bool,
    /// The video filling the window, if any.
    pub full: Option<String>,
    /// The shared screen being drawn on, if any.
    pub pen: Option<String>,
    pub ink: Vec<ink::Stroke>,
    pub ink_seq: u32,
    pub settings_tab: usize,
    pub perf: Vec<perf::Sample>,
    pub perf_running: bool,
    next_upload: u64,
}

impl State {
    fn new(handle: AppHandle<State>) -> State {
        let cfg = Config::load();
        ui::set_dark(cfg.dark);
        let server = TextEdit::new(&cfg.server);
        State {
            handle,
            cfg,
            screen: Screen::Boot,
            login: Login {
                signup: false,
                user: TextEdit::new(""),
                pass: TextEdit::new(""),
                invite: TextEdit::new(""),
                server,
                show_server: false,
                busy: false,
                error: None,
            },
            session: None,
            me: None,
            ws: None,
            channels: vec![],
            current: 0,
            messages: HashMap::new(),
            loading: HashSet::new(),
            draft: TextEdit::new(""),
            uploads: vec![],
            online: vec![],
            voice: HashMap::new(),
            call: CallUi::default(),
            stage: None,
            modal: Modal::None,
            menu: None,
            sources: Ok(vec![]),
            apps: Ok(vec![]),
            pick: None,
            mics: vec![],
            speakers: vec![],
            images: None,
            thumbs: HashMap::new(),
            toast: None,
            toast_seq: 0,
            shimmer_until: None,
            drop_hover: false,
            full: None,
            pen: None,
            ink: vec![],
            ink_seq: 0,
            settings_tab: 0,
            perf: vec![],
            perf_running: false,
            next_upload: 0,
        }
    }

    /// Runs `fut` on the network runtime and applies its answer on the UI thread.
    pub fn spawn<T: Send + 'static>(&self, fut: impl Future<Output = T> + Send + 'static, then: impl FnOnce(&mut State, T, &mut Tx) + Send + 'static) {
        let h = self.handle.clone();
        RT.spawn(async move {
            let v = fut.await;
            h.update(move |s, tx| then(s, v, tx));
        });
    }

    pub fn toast(&mut self, msg: impl Into<String>, tx: &mut Tx) {
        self.toast_seq += 1;
        self.toast = Some((msg.into(), self.toast_seq));
        let (h, seq) = (self.handle.clone(), self.toast_seq);
        RT.spawn(async move {
            tokio::time::sleep(Duration::from_millis(3600)).await;
            h.update_if(move |s, _| {
                let hit = s.toast.as_ref().is_some_and(|t| t.1 == seq);
                if hit {
                    s.toast = None;
                }
                hit
            });
        });
        let _ = tx;
    }

    pub fn shimmer(&mut self) {
        self.shimmer_until = Some(Instant::now() + Duration::from_millis(1600));
    }

    fn ws_send(&self, v: serde_json::Value) {
        if let Some(ws) = &self.ws {
            let _ = ws.send(v.to_string());
        }
    }

    pub fn send_voice_state(&self) {
        let c = &self.call;
        self.ws_send(serde_json::json!({
            "t": "voice_state", "muted": c.muted || c.deafened, "deafened": c.deafened,
            "video": c.camera, "screen": c.screen.is_some(), "music": c.music.is_some(),
        }));
    }

    pub fn me_id(&self) -> i64 {
        self.me.as_ref().map_or(0, |u| u.id)
    }
}

// ---------- session ----------

pub fn submit_login(s: &mut State, _: &mut Tx) {
    if s.login.busy {
        return;
    }
    let server = s.login.server.text.trim().trim_end_matches('/').to_owned();
    let user = s.login.user.text.trim().to_owned();
    let pass = s.login.pass.text.clone();
    if user.is_empty() || pass.is_empty() {
        s.login.error = Some("Username and password, please.".into());
        return;
    }
    let (path, body) = if s.login.signup {
        ("/api/register", serde_json::json!({ "username": user, "password": pass, "invite": s.login.invite.text.trim() }))
    } else {
        ("/api/login", serde_json::json!({ "username": user, "password": pass }))
    };
    s.login.busy = true;
    s.login.error = None;
    s.spawn(async move { api::auth(&server, path, body).await }, |s, r, tx| {
        s.login.busy = false;
        match r {
            Ok((session, user)) => {
                s.cfg.server = session.base.clone();
                s.cfg.token = Some(session.token.clone());
                s.cfg.save();
                s.login.pass.clear();
                enter(s, session, user, tx);
            }
            Err(e) => s.login.error = Some(e),
        }
    });
}

fn restore(s: &mut State) {
    let Some(token) = s.cfg.token.clone() else {
        s.screen = Screen::Login;
        return;
    };
    let session = Session::restore(s.cfg.server.clone(), token);
    let probe = session.clone();
    s.spawn(async move { probe.me().await }, move |s, r, tx| {
        tx.instant();
        match r {
            Ok(user) => enter(s, session, user, tx),
            Err(e) => {
                if !e.contains("reach") {
                    s.cfg.token = None;
                    s.cfg.save();
                } else {
                    s.login.error = Some(e);
                }
                s.screen = Screen::Login;
            }
        }
    });
}

fn enter(s: &mut State, session: Session, user: User, _tx: &mut Tx) {
    s.me = Some(user);
    s.screen = Screen::Main;
    s.shimmer();
    let h = s.handle.clone();
    s.ws = Some(session.connect(move |ev| h.update(move |s, tx| on_event(s, ev, tx))));
    let c = session.clone();
    s.session = Some(session);
    s.spawn(async move { c.channels().await }, |s, r, tx| match r {
        Ok(ch) => {
            s.channels = ch;
            if let Some(first) = s.channels.iter().find(|c| c.kind == "text") {
                open_channel(s, first.id, tx);
            }
        }
        Err(e) => s.toast(e, tx),
    });
    call::send(call::Cmd::Devices);
    call::send(call::Cmd::MusicVolume(s.cfg.music_volume));
}

pub fn logout(s: &mut State, tx: &mut Tx) {
    leave_call(s);
    s.cfg.token = None;
    s.cfg.save();
    s.ws = None;
    s.session = None;
    s.me = None;
    s.messages.clear();
    s.voice.clear();
    s.modal = Modal::None;
    s.screen = Screen::Login;
    let _ = tx;
}

fn on_event(s: &mut State, ev: Event, tx: &mut Tx) {
    match ev {
        Event::Hello { user, online, voice } => {
            s.me = Some(user);
            s.online = online;
            s.voice = voice.into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect();
            if let Some(ch) = s.call.channel {
                s.ws_send(serde_json::json!({ "t": "voice_join", "channel_id": ch }));
                s.send_voice_state();
            }
        }
        Event::Message { message } => {
            let ch = message.channel_id;
            fetch_images(s, std::slice::from_ref(&message));
            let mine = s.me.as_ref().is_some_and(|me| me.id == message.author.id);
            let list = s.messages.entry(ch).or_default();
            if !list.iter().any(|m| m.id == message.id) {
                if !mine {
                    sfx::play(sfx::Sfx::Message);
                }
                list.push(message);
            }
            if ch == s.current {
                tx.scroll_to_bottom("messages");
            }
        }
        Event::Online { users } => s.online = users,
        Event::User { user } => recolor(s, &user),
        Event::Voice { channel_id, members } => {
            if s.call.channel == Some(channel_id) {
                let me = s.me_id();
                let others = |v: &[VoiceMember]| v.iter().filter(|m| !m.bot && m.user_id != me).map(|m| m.user_id).collect::<HashSet<_>>();
                let (before, after) = (others(s.voice.get(&channel_id).map_or(&[][..], |v| v)), others(&members));
                if after.difference(&before).next().is_some() {
                    sfx::play(sfx::Sfx::Join);
                } else if before.difference(&after).next().is_some() {
                    sfx::play(sfx::Sfx::Leave);
                }
            }
            s.voice.insert(channel_id, members);
        }
        Event::Pong | Event::Unknown => {}
    }
}

fn recolor(s: &mut State, u: &User) {
    for m in s.messages.values_mut().flatten().filter(|m| m.author.id == u.id) {
        m.author.color = u.color.clone();
    }
    if s.me.as_ref().is_some_and(|me| me.id == u.id) {
        s.me = Some(u.clone());
    }
}

/// Picks this user's chrome tint; everyone sees it as soon as the server broadcasts it.
pub fn toggle_camera(s: &mut State) {
    call::send(call::Cmd::Camera { on: !s.call.camera, low: s.cfg.retro() });
}

pub fn set_low(s: &mut State, i: usize) {
    s.cfg.low = i;
    s.cfg.save();
    if s.call.camera {
        call::send(call::Cmd::Camera { on: true, low: s.cfg.retro() });
    }
}

pub fn open_settings(s: &mut State) {
    s.modal = Modal::Settings;
    if s.settings_tab == 1 {
        perf::start(s);
    }
}

pub fn settings_tab(s: &mut State, i: usize) {
    s.settings_tab = i;
    if i == 1 {
        perf::start(s);
    }
}

pub fn set_denoise(s: &mut State, i: usize) {
    s.cfg.denoise = i == 1;
    s.cfg.save();
    denoise::set(s.cfg.denoise);
}

pub fn set_music_volume(s: &mut State, v: f32) {
    s.cfg.music_volume = v;
    s.cfg.save();
    call::send(call::Cmd::MusicVolume(v));
}

pub fn set_tint(s: &mut State, color: &str) {
    let Some(c) = s.session.clone() else { return };
    if let Some(me) = s.me.clone() {
        recolor(s, &User { color: color.to_owned(), ..me });
    }
    s.shimmer();
    let color = color.to_owned();
    s.spawn(async move { c.set_color(color).await }, |s, r, tx| match r {
        Ok(u) => recolor(s, &u),
        Err(e) => s.toast(e, tx),
    });
}

// ---------- chat ----------

pub fn open_channel(s: &mut State, id: i64, tx: &mut Tx) {
    s.current = id;
    s.stage = None;
    tx.scroll_to_bottom("messages");
    if s.messages.contains_key(&id) || !s.loading.insert(id) {
        return;
    }
    let Some(c) = s.session.clone() else { return };
    s.spawn(async move { c.messages(id, None).await }, move |s, r, tx| {
        s.loading.remove(&id);
        match r {
            Ok(list) => {
                fetch_images(s, &list);
                s.messages.insert(id, list);
                tx.scroll_to_bottom("messages");
            }
            Err(e) => s.toast(e, tx),
        }
    });
}

fn fetch_images(s: &mut State, list: &[Message]) {
    let Some(c) = s.session.clone() else { return };
    for a in list.iter().flat_map(|m| &m.attachments) {
        if !api::is_image(&a.mime) || s.thumbs.contains_key(&a.id) || a.size > 40 * 1024 * 1024 {
            continue;
        }
        let (c, a) = (c.clone(), a.clone());
        let h = s.handle.clone();
        RT.spawn(async move {
            if let Ok(bytes) = c.fetch(&a.url).await {
                h.update(move |s, _| {
                    if let Some(cache) = &s.images {
                        let img = cache.load(bytes);
                        s.thumbs.insert(a.id, img);
                    }
                });
            }
        });
    }
}

pub fn send_message(s: &mut State, tx: &mut Tx) {
    let text = s.draft.text.trim().to_owned();
    if s.uploads.iter().any(|u| matches!(u.state, UploadState::Sending)) {
        s.toast("Still uploading…", tx);
        return;
    }
    let files: Vec<String> = s.uploads.iter().filter_map(|u| if let UploadState::Done(a) = &u.state { Some(a.id.clone()) } else { None }).collect();
    if text.is_empty() && files.is_empty() {
        return;
    }
    let Some(c) = s.session.clone() else { return };
    let ch = s.current;
    s.draft.clear();
    s.uploads.clear();
    sfx::play(sfx::Sfx::Send);
    tx.scroll_to_bottom("messages");
    s.spawn(async move { c.send(ch, text, files).await }, |s, r, tx| {
        if let Err(e) = r {
            s.toast(e, tx);
        }
    });
}

pub fn upload(s: &mut State, paths: Vec<PathBuf>) {
    let Some(c) = s.session.clone() else { return };
    for p in paths.into_iter().filter(|p| p.is_file()).take(10) {
        s.next_upload += 1;
        let id = s.next_upload;
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        s.uploads.push(Upload { id, name, state: UploadState::Sending });
        let c = c.clone();
        s.spawn(async move { c.upload(p).await }, move |s, r, _| {
            if let Some(u) = s.uploads.iter_mut().find(|u| u.id == id) {
                u.state = match r {
                    Ok(a) => UploadState::Done(a),
                    Err(e) => UploadState::Failed(e),
                };
            }
        });
    }
}

pub fn open_file(s: &mut State, url: &str, tx: &mut Tx) {
    if let Some(c) = &s.session {
        let _ = tx.open_url(&c.file_url(url));
    }
}

// ---------- voice ----------

pub fn join(s: &mut State, channel: i64, tx: &mut Tx) {
    if s.call.channel == Some(channel) || s.call.joining.is_some() {
        if s.call.channel == Some(channel) && !s.call.tiles.is_empty() {
            s.stage = s.call.tiles.first().map(|t| t.key.clone());
        }
        return;
    }
    let Some(c) = s.session.clone() else { return };
    s.call.joining = Some(channel);
    let (me, mic, speaker) = (s.me_id(), s.cfg.mic.clone(), s.cfg.speaker.clone());
    s.spawn(async move { c.voice_token(channel, false).await }, move |s, r, tx| match r {
        Ok(t) => call::send(call::Cmd::Join { channel, me, url: t.url, token: t.token, mic, speaker }),
        Err(e) => {
            s.call.joining = None;
            s.toast(e, tx);
        }
    });
    let _ = tx;
}

pub fn leave_call(s: &mut State) {
    if s.call.channel.is_some() || s.call.joining.is_some() {
        call::send(call::Cmd::Leave);
        s.ws_send(serde_json::json!({ "t": "voice_leave" }));
    }
}

pub fn toggle_mute(s: &mut State) {
    if s.call.deafened {
        s.call.deafened = false;
        call::send(call::Cmd::Deafen(false));
        s.call.muted = false;
    } else {
        s.call.muted = !s.call.muted;
    }
    call::send(call::Cmd::Mute(s.call.muted));
    s.send_voice_state();
}

pub fn toggle_deafen(s: &mut State) {
    s.call.deafened = !s.call.deafened;
    call::send(call::Cmd::Deafen(s.call.deafened));
    call::send(call::Cmd::Mute(s.call.deafened || s.call.muted));
    s.send_voice_state();
}

pub fn open_screen_picker(s: &mut State) {
    if s.call.screen.is_some() {
        call::send(call::Cmd::Screen(None));
        return;
    }
    s.modal = Modal::Screen;
    s.pick = None;
    s.sources = Ok(vec![]);
    s.spawn(async {
        tokio::task::spawn_blocking(|| {
            if !capture::screen_access() {
                capture::request_screen_access();
            }
            capture::sources()
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    }, |s, r, _| {
        s.pick = r.as_ref().ok().filter(|v| !v.is_empty()).map(|_| 0);
        s.sources = r;
    });
}

/// Restarts the app bundle; macOS applies a new screen-recording grant only to a fresh process.
pub fn relaunch() {
    if let Some(app) = std::env::current_exe().ok().and_then(|p| p.ancestors().nth(3).map(|a| a.to_path_buf())) {
        let _ = std::process::Command::new("/bin/sh").arg("-c").arg("sleep 0.6; open \"$0\"").arg(app).spawn();
    }
    std::process::exit(0);
}

pub fn start_screen(s: &mut State) {
    let Some(src) = s.pick.and_then(|i| s.sources.as_ref().ok()?.get(i).cloned()) else { return };
    s.modal = Modal::None;
    s.cfg.save();
    ink::overlay::set_region((!src.window).then_some(src.id), src.window.then_some(src.frame));
    call::send(call::Cmd::Screen(Some(call::ScreenOpts { src, height: RESOLUTIONS[s.cfg.res].1, fps: FRAMERATES[s.cfg.fps] })));
}

pub fn open_music_picker(s: &mut State) {
    if s.call.music.is_some() {
        call::send(call::Cmd::Music(None));
        return;
    }
    s.modal = Modal::Music;
    s.pick = None;
    s.apps = Ok(vec![]);
    s.spawn(async { tokio::task::spawn_blocking(capture::audio_apps).await.unwrap_or_else(|e| Err(e.to_string())) }, |s, r, _| {
        s.pick = r.as_ref().ok().filter(|v| !v.is_empty()).map(|_| 0);
        s.apps = r;
    });
}

pub fn start_music(s: &mut State, tx: &mut Tx) {
    let Some(app) = s.pick.and_then(|i| s.apps.as_ref().ok()?.get(i).cloned()) else { return };
    let (Some(c), Some(ch)) = (s.session.clone(), s.call.channel) else { return };
    s.modal = Modal::None;
    s.spawn(async move { c.voice_token(ch, true).await }, move |s, r, tx| match r {
        Ok(t) => call::send(call::Cmd::Music(Some((app, t.url, t.token)))),
        Err(e) => s.toast(e, tx),
    });
    let _ = tx;
}

fn on_call(s: &mut State, r: call::Report, tx: &mut Tx) {
    use call::Report::*;
    match r {
        Joined(ch) => {
            s.call = CallUi { channel: Some(ch), ..CallUi::default() };
            sfx::play(sfx::Sfx::Join);
            s.ws_send(serde_json::json!({ "t": "voice_join", "channel_id": ch }));
            s.send_voice_state();
            s.shimmer();
        }
        Left(reason) => {
            let was = s.call.channel.take().is_some();
            s.call = CallUi::default();
            s.stage = None;
            s.pen = None;
            s.ink.clear();
            ink::overlay::set_region(None, None);
            if s.full.take().is_some() {
                tx.set_full_screen(false);
            }
            if was {
                s.ws_send(serde_json::json!({ "t": "voice_leave" }));
                sfx::play(sfx::Sfx::Leave);
            }
            if let Some(r) = reason {
                s.toast(r, tx);
            }
        }
        Tiles(t) => {
            if s.full.as_ref().is_some_and(|k| !t.iter().any(|x| &x.key == k)) {
                tx.set_full_screen(false);
            }
            for slot in [&mut s.stage, &mut s.full, &mut s.pen] {
                if slot.as_ref().is_some_and(|k| !t.iter().any(|x| &x.key == k)) {
                    *slot = None;
                }
            }
            for tile in &t {
                tile.surface.set_waker(waker_of(s));
            }
            s.call.tiles = t;
        }
        Speaking(ids) => s.call.speaking = ids.into_iter().collect(),
        Quality(q) => s.call.quality = q,
        Screen(v) => {
            if v.is_some() != s.call.screen.is_some() {
                sfx::play(if v.is_some() { sfx::Sfx::ScreenOn } else { sfx::Sfx::ScreenOff });
            }
            if v.is_none() {
                ink::overlay::set_region(None, None);
            }
            s.call.screen = v;
            s.send_voice_state();
        }
        Music(v) => {
            s.call.music = v;
            s.send_voice_state();
        }
        Camera(on) => {
            if on != s.call.camera {
                sfx::play(if on { sfx::Sfx::CameraOn } else { sfx::Sfx::CameraOff });
            }
            s.call.camera = on;
            s.send_voice_state();
        }
        Devices { mics, speakers } => {
            s.mics = mics;
            s.speakers = speakers;
        }
        Ink { from, data } => ink::received(s, &from, &data),
        Error(e) => {
            if s.call.joining.take().is_some() {
                s.call.channel = None;
            }
            s.toast(e, tx);
        }
    }
}

thread_local! {
    static WAKER: std::cell::RefCell<Option<Waker>> = const { std::cell::RefCell::new(None) };
}

fn waker_of(_: &State) -> Waker {
    WAKER.with(|w| w.borrow().clone()).expect("waker set in setup")
}

fn setup(s: &mut State, waker: Waker) {
    WAKER.with(|w| *w.borrow_mut() = Some(waker.clone()));
    ink::HANDLE.with(|h| *h.borrow_mut() = Some(s.handle.clone()));
    s.images = Some(ImageCache::new(waker));
}

fn main() {
    if std::env::args().any(|a| a == "--diag-screen") {
        let report = capture::diagnose();
        let _ = std::fs::write(std::env::temp_dir().join("muhabbet-diag.txt"), &report);
        print!("{report}");
        return;
    }
    rune::prewarm_gpu();
    denoise::install();
    denoise::set(Config::load().denoise);
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).try_init();
    let spec = AppSpec { min_size: Some((980.0, 640.0)), setup: Some(setup), ..AppSpec::new("Muhabbet", (1280.0, 820.0), || unreachable!(), views::view) };
    let app = App::new(spec)
        .titlebar(Titlebar::new(52.0).traffic_lights(20.0, 20.0))
        .macos_window(MacWindowOptions::default())
        .compositor(fx::Chrome::default());
    let handle = app.handle();
    let report_handle = handle.clone();
    call::start(move |r| report_handle.update(move |s, tx| on_call(s, r, tx)));
    let boot = app.handle();
    boot.update(|s, _| restore(s));
    app.init(move || State::new(handle))
        .settle_ready(Duration::from_secs(10), |s| match s.screen {
            Screen::Boot => false,
            Screen::Login => true,
            Screen::Main => s.messages.contains_key(&s.current),
        })
        .run();
}
