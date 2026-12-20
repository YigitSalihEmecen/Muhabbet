mod api;
mod bridge;
mod call;
mod denoise;
mod capture;
mod fx;
mod ink;
mod overlay;
mod perf;
mod player;
mod sfx;
mod ui;
mod views;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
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
    #[serde(default)]
    pub low_data: bool,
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
    pub claude: bool,
    pub claude_talking: bool,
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
    /// Channels whose history is loaded all the way back.
    pub oldest: HashSet<i64>,
    pub toast: Option<(String, u64)>,
    pub toast_seq: u64,
    pub shimmer_until: Option<Instant>,
    pub drop_hover: bool,
    /// The video filling the window, if any.
    pub full: Option<String>,
    /// The shared screen being drawn on, if any.
    pub pen: Option<String>,
    /// The full-screen picture-in-picture's corner (bit 0: right, bit 1: bottom).
    pub pip_corner: u8,
    /// How far the picture-in-picture is being dragged from its corner.
    pub pip_drag: Option<[f32; 2]>,
    pub full_cams_hidden: bool,
    /// The bridge helper's stdin while it runs: dropping it tells the helper to undo and exit.
    pub claude_bridge: Option<std::process::ChildStdin>,
    pub chat_hidden: bool,
    pub ink: Vec<ink::Stroke>,
    pub ink_seq: u32,
    pub settings_tab: usize,
    pub perf: Vec<perf::Sample>,
    pub perf_running: bool,
    /// Who else is typing in the open channel, and when they last said so.
    /// A dropped call we are trying to get back into: channel, muted, deafened, attempts so far.
    rejoin: Option<(i64, bool, bool, u32)>,
    watch: Option<HashSet<String>>,
    pub typing: HashMap<i64, Instant>,
    typing_sent: Option<Instant>,
    /// Messages from others that arrived while nobody was looking.
    pub unread: u32,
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
            oldest: HashSet::new(),
            toast: None,
            toast_seq: 0,
            shimmer_until: None,
            drop_hover: false,
            full: None,
            pen: None,
            pip_corner: 3,
            pip_drag: None,
            full_cams_hidden: false,
            claude_bridge: None,
            chat_hidden: false,
            ink: vec![],
            ink_seq: 0,
            settings_tab: 0,
            perf: vec![],
            perf_running: false,
            rejoin: None,
            watch: None,
            typing: HashMap::new(),
            typing_sent: None,
            unread: 0,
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
            "video": c.camera, "screen": c.screen.is_some(), "music": c.music.is_some(), "claude": c.claude,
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
    bridge::listen(h.clone());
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
    call::send(call::Cmd::Low(s.cfg.low_data));
}

pub fn logout(s: &mut State, tx: &mut Tx) {
    leave_call(s);
    s.cfg.token = None;
    s.cfg.save();
    s.ws = None;
    s.session = None;
    s.me = None;
    s.messages.clear();
    s.oldest.clear();
    s.thumbs.clear();
    s.loading.clear();
    s.typing.clear();
    clear_unread(s);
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
            catch_up(s);
            if let Some(ch) = s.call.channel {
                s.ws_send(serde_json::json!({ "t": "voice_join", "channel_id": ch }));
                s.send_voice_state();
            }
        }
        Event::Message { message } => {
            let ch = message.channel_id;
            fetch_images(s, std::slice::from_ref(&message));
            let mine = s.me.as_ref().is_some_and(|me| me.id == message.author.id);
            let author = message.author.id;
            let fresh = match s.messages.get_mut(&ch) {
                Some(list) if list.iter().any(|m| m.id == message.id) => false,
                Some(list) => {
                    list.push(message);
                    true
                }
                None => true,
            };
            if fresh {
                s.typing.remove(&author);
                if !mine {
                    sfx::play(sfx::Sfx::Message);
                    if ch != s.current || !tx.window_visible() {
                        s.unread += 1;
                        set_badge(s.unread);
                    }
                }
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
                let others = |v: &[VoiceMember]| v.iter().filter(|m| !m.bot && !m.claude && m.user_id != me).map(|m| m.user_id).collect::<HashSet<_>>();
                let (before, after) = (others(s.voice.get(&channel_id).map_or(&[][..], |v| v)), others(&members));
                if after.difference(&before).next().is_some() {
                    sfx::play(sfx::Sfx::Join);
                } else if before.difference(&after).next().is_some() {
                    sfx::play(sfx::Sfx::Leave);
                }
            }
            s.voice.insert(channel_id, members);
        }
        Event::Typing { channel_id, user_id } => {
            if channel_id != s.current {
                return;
            }
            s.typing.insert(user_id, Instant::now());
            let h = s.handle.clone();
            RT.spawn(async move {
                tokio::time::sleep(TYPING_SHOWN + Duration::from_millis(50)).await;
                h.update_if(|s, _| {
                    let n = s.typing.len();
                    s.typing.retain(|_, at| at.elapsed() < TYPING_SHOWN);
                    s.typing.len() != n
                });
            });
        }
        Event::MessageDeleted { channel_id, id } => {
            if let Some(list) = s.messages.get_mut(&channel_id) {
                list.retain(|m| m.id != id);
            }
        }
        Event::Pong | Event::Unknown => {}
    }
}

const TYPING_SHOWN: Duration = Duration::from_secs(5);

/// Call from the composer's change handler: tells the others, at most once every 3 s.
pub fn note_typing(s: &mut State) {
    if s.draft.text.is_empty() || s.typing_sent.is_some_and(|at| at.elapsed() < Duration::from_secs(3)) {
        return;
    }
    s.typing_sent = Some(Instant::now());
    s.ws_send(serde_json::json!({ "t": "typing", "channel_id": s.current }));
}

/// Names of the others typing in the open channel right now.
pub fn typing_names(s: &State) -> Vec<String> {
    let mut v: Vec<String> = s.online.iter().filter(|u| s.typing.get(&u.id).is_some_and(|at| at.elapsed() < TYPING_SHOWN)).map(|u| u.name.clone()).collect();
    v.sort();
    v
}

/// Deletes one of this user's own messages in the open channel.
pub fn delete_message(s: &mut State, id: i64) {
    let Some(c) = s.session.clone() else { return };
    let ch = s.current;
    s.spawn(async move { c.delete_message(ch, id).await }, move |s, r, tx| match r {
        Ok(()) => {
            if let Some(list) = s.messages.get_mut(&ch) {
                list.retain(|m| m.id != id);
            }
        }
        Err(e) => s.toast(e, tx),
    });
}

/// Main thread only (AppKit).
fn set_badge(n: u32) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    let label = (n > 0).then(|| objc2_foundation::NSString::from_str(&n.to_string()));
    // SAFETY: plain AppKit messages on the main thread; a nil label clears the badge.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let tile: *mut AnyObject = msg_send![app, dockTile];
        let _: () = msg_send![tile, setBadgeLabel: label.as_deref()];
    }
}

fn clear_unread(s: &mut State) {
    if s.unread > 0 {
        s.unread = 0;
        set_badge(0);
    }
}

fn recolor(s: &mut State, u: &User) {
    for m in s.messages.values_mut().flatten().filter(|m| m.author.id == u.id) {
        m.author.color = u.color.clone();
    }
    if let Some(me) = s.me.as_mut().filter(|me| me.id == u.id) {
        me.color = u.color.clone();
    }
}

/// Picks this user's chrome tint; everyone sees it as soon as the server broadcasts it.
pub fn toggle_camera(s: &mut State) {
    call::send(call::Cmd::Camera { on: !s.call.camera });
}

pub fn set_low(s: &mut State, i: usize) {
    s.cfg.low_data = i == 1;
    call::send(call::Cmd::Low(s.cfg.low_data));
    s.cfg.save();
    if s.call.camera {
        call::send(call::Cmd::Camera { on: true });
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
    s.typing.clear();
    clear_unread(s);
    tx.scroll_to_bottom("messages");
    if s.messages.contains_key(&id) || !s.loading.insert(id) {
        return;
    }
    let Some(c) = s.session.clone() else { return };
    s.spawn(async move { c.messages(id, None).await }, move |s, r, tx| {
        s.loading.remove(&id);
        match r {
            Ok(list) => {
                if list.len() < api::PAGE {
                    s.oldest.insert(id);
                }
                fetch_images(s, &list);
                s.messages.insert(id, list);
                tx.scroll_to_bottom("messages");
            }
            Err(e) => s.toast(e, tx),
        }
    });
}

/// After every (re)connect: pull what was said while the socket was down.
fn catch_up(s: &mut State) {
    let Some(c) = s.session.clone() else { return };
    for id in s.messages.keys().copied().collect::<Vec<_>>() {
        let c = c.clone();
        s.spawn(async move { c.messages(id, None).await }, move |s, r, tx| {
            let Ok(fresh) = r else { return };
            fetch_images(s, &fresh);
            let list = s.messages.entry(id).or_default();
            if fresh.len() == api::PAGE && list.iter().all(|m| m.id < fresh[0].id) {
                *list = fresh;
                s.oldest.remove(&id);
            } else {
                let from = if fresh.len() < api::PAGE { 0 } else { fresh[0].id };
                list.retain(|m| m.id < from || fresh.iter().any(|f| f.id == m.id));
                let have: HashSet<i64> = list.iter().map(|m| m.id).collect();
                let kept = list.len();
                list.extend(fresh.into_iter().filter(|m| !have.contains(&m.id)));
                if list.len() == kept {
                    return;
                }
                list.sort_by_key(|m| m.id);
            }
            if id == s.current {
                tx.scroll_to_bottom("messages");
            }
        });
    }
}

/// Fetches the page of history above the oldest message on screen.
pub fn load_older(s: &mut State) {
    let ch = s.current;
    let (Some(c), Some(first)) = (s.session.clone(), s.messages.get(&ch).and_then(|l| l.first()).map(|m| m.id)) else { return };
    if s.oldest.contains(&ch) || !s.loading.insert(ch) {
        return;
    }
    s.spawn(async move { c.messages(ch, Some(first)).await }, move |s, r, tx| {
        s.loading.remove(&ch);
        match r {
            Ok(older) => {
                let Some(list) = s.messages.get_mut(&ch).filter(|l| l.first().is_some_and(|m| m.id == first)) else { return };
                list.splice(0..0, older.iter().cloned());
                if older.len() < api::PAGE {
                    s.oldest.insert(ch);
                }
                fetch_images(s, &older);
            }
            Err(e) => s.toast(e, tx),
        }
    });
}

/// Chat pictures are drawn at most this wide; decoding them any larger only burns shared memory.
const THUMB_PT: f32 = 420.0;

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
                        let img = cache.load_scaled_with_limits(bytes, THUMB_PT, 2.0, rune::ImageLimits::new().with_stream_animations_over(8 << 20));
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
    s.typing_sent = None;
    let uploads = std::mem::take(&mut s.uploads);
    sfx::play(sfx::Sfx::Send);
    tx.scroll_to_bottom("messages");
    let unsent = text.clone();
    s.spawn(async move { c.send(ch, text, files).await }, move |s, r, tx| {
        if let Ok(m) = &r {
            // The socket normally delivers our own message too; with it down, this is the only copy.
            if let Some(list) = s.messages.get_mut(&ch).filter(|l| !l.iter().any(|x| x.id == m.id)) {
                list.push(m.clone());
            }
        }
        if let Err(e) = r {
            if s.uploads.is_empty() {
                s.uploads = uploads;
            }
            if s.current == ch && s.draft.text.is_empty() {
                s.draft.insert(&unsent);
            }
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
    s.spawn(async move { c.voice_token(channel, "token").await }, move |s, r, tx| match r {
        Ok(t) => call::send(call::Cmd::Join { channel, me, url: t.url, token: t.token, mic, speaker }),
        Err(e) => {
            s.call.joining = None;
            s.toast(e, tx);
        }
    });
    let _ = tx;
}

const REJOIN_TRIES: u32 = 7;

/// After a call drops on its own: tries to get back in with growing pauses (2 s … 30 s, about
/// two minutes in all), unless the user left or rejoined by hand meanwhile.
fn rejoin_later(s: &mut State) {
    let Some((_, _, _, tries)) = s.rejoin else { return };
    let wait = Duration::from_secs((2u64 << tries.min(4)).min(30));
    s.spawn(tokio::time::sleep(wait), move |s, _, tx| {
        let Some((ch, _, _, n)) = s.rejoin.as_mut() else { return };
        if *n != tries || s.call.channel.is_some() {
            return;
        }
        *n += 1;
        let ch = *ch;
        if *n > REJOIN_TRIES {
            s.rejoin = None;
            s.toast("Couldn't get back into the call", tx);
            return;
        }
        if s.call.joining.is_none() {
            join(s, ch, tx);
        }
        rejoin_later(s);
    });
}

/// Tells the call engine which tiles are on screen (None: all), so nothing else is received.
pub fn set_watch(s: &mut State, keys: Option<HashSet<String>>) {
    if s.watch != keys {
        s.watch = keys.clone();
        call::send(call::Cmd::Watch(keys));
    }
}

pub fn leave_call(s: &mut State) {
    s.claude_bridge = None;
    s.rejoin = None;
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
    overlay::set_region((!src.window).then_some(src.id), src.window.then_some(src.frame));
    call::send(call::Cmd::Screen(Some(call::ScreenOpts { src, height: RESOLUTIONS[s.cfg.res].1, fps: FRAMERATES[s.cfg.fps] })));
}

/// Puts the Claude desktop app's voice in the call. `mic` names the microphone you speak into:
/// the bridge is about to make its own device the system default, so ours is pinned first.
pub fn claude_on(s: &mut State, mic: &str) -> Result<(), String> {
    let (Some(c), Some(ch)) = (s.session.clone(), s.call.channel) else { return Err("join a voice channel first".into()) };
    // Never the "default (…)" entry: the default input is about to become the Claude feed.
    let named = |n: &str| n == mic || (!n.starts_with("default") && n.contains(mic));
    if let Some((id, _)) = s.mics.iter().find(|(_, n)| n == mic).or_else(|| s.mics.iter().find(|(_, n)| named(n))) {
        call::send(call::Cmd::Mic(id.clone()));
    }
    s.spawn(async move { c.voice_token(ch, "claude-token").await }, |s, r, tx| match r {
        Ok(t) => call::send(call::Cmd::Claude(Some((t.url, t.token)))),
        Err(e) => s.toast(e, tx),
    });
    Ok(())
}

pub fn claude_off(_: &mut State) {
    call::send(call::Cmd::Claude(None));
}

/// Whether this Mac has the Claude desktop app, whose voice mode the Claude button brings in.
pub fn claude_installed() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| ["/Applications/Claude.app", &format!("{}/Applications/Claude.app", std::env::var("HOME").unwrap_or_default())].iter().any(|p| std::path::Path::new(p).exists()))
}

/// Starts or stops the bridge helper bundled next to this binary (see bridge/Bridge.swift).
pub fn toggle_claude(s: &mut State, tx: &mut Tx) {
    if s.claude_bridge.take().is_some() || s.call.claude {
        call::send(call::Cmd::Claude(None));
        return;
    }
    let helper = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("ClaudeBridge")));
    let spawned = helper.ok_or_else(|| "the Claude bridge is missing from this build".to_owned()).and_then(|p| {
        std::process::Command::new(p).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())
    });
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return s.toast(format!("Couldn't start the Claude bridge: {e}"), tx),
    };
    s.claude_bridge = child.stdin.take();
    let (h, out) = (s.handle.clone(), child.stdout.take());
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in out.into_iter().flat_map(|o| std::io::BufReader::new(o).lines().map_while(Result::ok)) {
            if let Some(e) = line.strip_prefix("err ") {
                let e = e.to_owned();
                h.update(move |s, tx| s.toast(format!("Claude couldn't join: {e}"), tx));
            }
        }
        let _ = child.wait();
        h.update(|s, _| s.claude_bridge = None);
    });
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
    s.spawn(async move { c.voice_token(ch, "music-token").await }, move |s, r, tx| match r {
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
            s.watch = None;
            if let Some((_, muted, deafened, _)) = s.rejoin.take() {
                s.call.muted = muted;
                s.call.deafened = deafened;
                call::send(call::Cmd::Deafen(deafened));
                call::send(call::Cmd::Mute(muted || deafened));
            }
            sfx::play(sfx::Sfx::Join);
            s.ws_send(serde_json::json!({ "t": "voice_join", "channel_id": ch }));
            s.send_voice_state();
            s.shimmer();
        }
        Left(reason) => {
            let dropped = s.call.channel.filter(|_| reason.is_some()).map(|ch| (ch, s.call.muted, s.call.deafened, 0));
            let was = s.call.channel.take().is_some();
            s.call = CallUi::default();
            s.stage = None;
            s.pen = None;
            s.ink.clear();
            overlay::set_region(None, None);
            if s.full.take().is_some() {
                tx.set_full_screen(false);
            }
            if was {
                s.ws_send(serde_json::json!({ "t": "voice_leave" }));
                sfx::play(sfx::Sfx::Leave);
            }
            if let Some(r) = reason {
                s.toast(if dropped.is_some() { "Call dropped, reconnecting…".into() } else { r }, tx);
            }
            if dropped.is_some() && s.rejoin.is_none() {
                s.rejoin = dropped;
                rejoin_later(s);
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
            // Every tile wakes the window through one pacer: two 30 fps feeds out of step would
            // otherwise redraw and present the whole window 60 times a second.
            let pace = if t.iter().any(|x| x.screen) { 15 } else { 30 };
            let waker = paced(waker_of(s), Duration::from_millis(pace));
            for tile in &t {
                tile.surface.set_waker(waker.clone());
            }
            s.call.tiles = t;
            let shown = views::watched(s);
            set_watch(s, shown);
        }
        Speaking(ids) => s.call.speaking = ids.into_iter().collect(),
        Quality(q) => s.call.quality = q,
        Screen(v) => {
            if v.is_some() != s.call.screen.is_some() {
                sfx::play(if v.is_some() { sfx::Sfx::ScreenOn } else { sfx::Sfx::ScreenOff });
            }
            if v.is_none() {
                overlay::set_region(None, None);
            }
            s.call.screen = v;
            s.send_voice_state();
        }
        Music(v) => {
            s.call.music = v;
            s.send_voice_state();
        }
        ClaudeTalking(on) => s.call.claude_talking = on && s.call.claude,
        Claude(on) => {
            s.call.claude = on;
            s.call.claude_talking &= on;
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

/// A waker that passes on at most one wake per `gap`; a wake that comes sooner is held until
/// the gap is over, never dropped, so the newest frame always reaches the screen.
fn paced(inner: Waker, gap: Duration) -> Waker {
    let state = Arc::new(std::sync::Mutex::new((Instant::now() - gap, false)));
    Arc::new(move || {
        let mut st = state.lock().unwrap();
        let due = st.0 + gap;
        if Instant::now() >= due {
            st.0 = Instant::now();
            drop(st);
            inner();
        } else if !st.1 {
            st.1 = true;
            let (state, inner) = (state.clone(), inner.clone());
            RT.spawn(async move {
                tokio::time::sleep_until(due.into()).await;
                *state.lock().unwrap() = (Instant::now(), false);
                inner();
            });
        }
    })
}

#[cfg(test)]
mod pace_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[test]
    fn a_burst_of_wakes_becomes_one_per_gap_and_the_last_is_kept() {
        let n = Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        let w = paced(Arc::new(move || { n2.fetch_add(1, Relaxed); }), Duration::from_millis(40));
        for _ in 0..50 {
            w();
        }
        assert_eq!(n.load(Relaxed), 1);
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(n.load(Relaxed), 2);
    }
}

fn waker_of(_: &State) -> Waker {
    WAKER.with(|w| w.borrow().clone()).expect("waker set in setup")
}

fn setup(s: &mut State, waker: Waker) {
    WAKER.with(|w| *w.borrow_mut() = Some(waker.clone()));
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
        .on_visibility(|s, shown, _| {
            call::send(call::Cmd::Visible(shown));
            if shown {
                clear_unread(s);
            }
        })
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
