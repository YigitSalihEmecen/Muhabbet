use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::ws::{Message as WsMsg, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State};
use axum::http::{header, request::Parts, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use parking_lot::Mutex;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{channel, Sender};
use tokio::sync::Notify;
use tower::ServiceExt;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::services::ServeFile;

const MAX_FILE: usize = 200 * 1024 * 1024;
/// Events one socket may have waiting. A client further behind than this is cut loose and
/// catches up when it reconnects, so one stalled connection can never grow the server's memory.
const QUEUE: usize = 256;
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const BACKUPS_KEPT: usize = 7;
const DAY_MS: i64 = 86_400_000;
const NAME_SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.');

#[derive(Serialize, Clone)]
struct User {
    id: i64,
    name: String,
    color: String,
}

#[derive(Serialize, Clone)]
struct Channel {
    id: i64,
    name: String,
    kind: String,
}

#[derive(Serialize)]
struct Attachment {
    id: String,
    name: String,
    size: u64,
    mime: String,
    url: String,
}

#[derive(Serialize)]
struct Message {
    id: i64,
    channel_id: i64,
    author: User,
    text: String,
    attachments: Vec<Attachment>,
    created_at: i64,
}

struct Voice {
    ch: i64,
    seq: u64,
    muted: bool,
    deafened: bool,
    video: bool,
    screen: bool,
    music: bool,
    claude: bool,
}

struct Sock {
    user: User,
    tx: Sender<Utf8Bytes>,
    kick: Arc<Notify>,
    voice: Option<Voice>,
}

impl Sock {
    fn push(&self, m: Utf8Bytes) {
        if self.tx.try_send(m).is_err() {
            tracing::warn!("dropping stalled socket of {}", self.user.name);
            self.kick.notify_one();
        }
    }
}

#[derive(Default)]
struct Hub {
    socks: HashMap<u64, Sock>,
    next: u64,
    seq: u64,
}

impl Hub {
    fn online(&self) -> Vec<User> {
        let mut m: HashMap<i64, User> = HashMap::new();
        for s in self.socks.values() {
            m.entry(s.user.id).or_insert_with(|| s.user.clone());
        }
        let mut v: Vec<User> = m.into_values().collect();
        v.sort_by_key(|u| u.id);
        v
    }

    fn members(&self, ch: i64) -> Vec<Value> {
        let mut v: Vec<(&Sock, &Voice)> = self
            .socks
            .values()
            .filter_map(|s| s.voice.as_ref().filter(|x| x.ch == ch).map(|x| (s, x)))
            .collect();
        v.sort_by_key(|(_, x)| x.seq);
        let mut out = vec![];
        for (s, x) in v {
            out.push(json!({"user_id": s.user.id, "name": s.user.name, "color": s.user.color,
                "muted": x.muted, "deafened": x.deafened, "video": x.video, "screen": x.screen, "bot": false}));
            if x.music {
                out.push(json!({"user_id": -s.user.id, "name": "music-bot", "color": "#1db954",
                    "muted": false, "deafened": false, "video": false, "screen": false, "bot": true}));
            }
            if x.claude {
                out.push(json!({"user_id": -(s.user.id + 1_000_000), "name": format!("Claude · {}", s.user.name), "color": "#d4a27f",
                    "muted": false, "deafened": false, "video": false, "screen": false, "bot": false, "claude": true}));
            }
        }
        out
    }

    fn bcast(&self, v: &Value) {
        let s = Utf8Bytes::from(v.to_string());
        for k in self.socks.values() {
            k.push(s.clone());
        }
    }

    fn bcast_voice(&self, chans: &[i64]) {
        let set: HashSet<i64> = chans.iter().copied().collect();
        for ch in set {
            self.bcast(&json!({"t": "voice", "channel_id": ch, "members": self.members(ch)}));
        }
    }

    fn bcast_online(&self) {
        self.bcast(&json!({"t": "online", "users": self.online()}));
    }
}

struct App {
    db: Mutex<Connection>,
    hub: Mutex<Hub>,
    channels: Vec<Channel>,
    lk_key: String,
    lk_secret: String,
    lk_url: String,
    invite: String,
    files: PathBuf,
}

struct ApiErr(StatusCode, String);

impl ApiErr {
    fn new(c: StatusCode, m: &str) -> Self {
        ApiErr(c, m.into())
    }
    fn bad(m: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, m)
    }
    fn unauth() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "not logged in")
    }
    fn nf() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not found")
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<rusqlite::Error> for ApiErr {
    fn from(e: rusqlite::Error) -> Self {
        tracing::error!("db: {e}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "database error")
    }
}

type Res<T> = Result<T, ApiErr>;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn color(name: &str) -> String {
    let mut h: u32 = 2166136261;
    for b in name.to_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b3c6d);
    h ^= h >> 13;
    let hue = (h % 360) as f32 / 60.0;
    let (s, l) = (0.55f32, 0.62f32);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (hue % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match hue as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", f(r), f(g), f(b))
}

fn mk_user(id: i64, name: String, tint: Option<String>) -> User {
    let color = tint.unwrap_or_else(|| color(&name));
    User { id, name, color }
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn bearer(h: &HeaderMap) -> Option<&str> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

impl App {
    fn user_by_token(&self, tok: &str) -> Option<User> {
        self.db
            .lock()
            .query_row(
                "select u.id, u.name, u.color from sessions s join users u on u.id = s.user_id where s.token = ?1",
                [tok],
                |r| Ok(mk_user(r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()
    }

    fn new_session(&self, uid: i64) -> Res<String> {
        let tok = hex(&rand::random::<[u8; 32]>());
        self.db.lock().execute("insert into sessions (token, user_id) values (?1, ?2)", params![tok, uid])?;
        Ok(tok)
    }
}

struct Auth(User);

impl FromRequestParts<Arc<App>> for Auth {
    type Rejection = ApiErr;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Res<Self> {
        bearer(&parts.headers).and_then(|t| app.user_by_token(t)).map(Auth).ok_or_else(ApiErr::unauth)
    }
}

fn init_db(db: &Connection) -> rusqlite::Result<Vec<Channel>> {
    db.execute_batch(
        "pragma journal_mode = wal; pragma synchronous = normal; pragma busy_timeout = 5000;
         create table if not exists users (id integer primary key, name text not null, name_lc text not null unique, pw text not null, created_at integer not null);
         create table if not exists sessions (token text primary key, user_id integer not null references users(id) on delete cascade);
         create table if not exists channels (id integer primary key, name text not null, kind text not null);
         create table if not exists messages (id integer primary key, channel_id integer not null, user_id integer not null references users(id) on delete cascade, text text not null, created_at integer not null);
         create index if not exists messages_ch on messages (channel_id, id);
         create table if not exists files (id text primary key, name text not null, size integer not null, mime text not null, user_id integer not null, message_id integer);",
    )?;
    db.execute_batch("pragma foreign_keys = on;")?;
    let n: i64 = db.query_row("select count(*) from channels", [], |r| r.get(0))?;
    if n == 0 {
        for (name, kind) in [("chat", "text"), ("voice", "voice")] {
            db.execute("insert into channels (name, kind) values (?1, ?2)", params![name, kind])?;
        }
    }
    db.execute_batch(
        "delete from channels where id not in (select min(id) from channels group by kind);
         update channels set name = case kind when 'text' then 'chat' else 'voice' end;",
    )?;
    if db.prepare("select color from users limit 0").is_err() {
        db.execute_batch("alter table users add column color text")?;
    }
    if db.prepare("select nonce from messages limit 0").is_err() {
        db.execute_batch("alter table messages add column nonce text")?;
    }
    db.execute_batch(
        "create unique index if not exists messages_nonce on messages (user_id, nonce);
         create table if not exists message_ids (top integer not null);
         insert into message_ids select 0 where not exists (select 1 from message_ids);",
    )?;
    let mut st = db.prepare("select id, name, kind from channels order by id")?;
    let v = st.query_map([], |r| Ok(Channel { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)? }))?.collect();
    v
}

fn attachment(id: String, name: String, size: i64, mime: String) -> Attachment {
    let url = format!("/files/{id}/{}", utf8_percent_encode(&name, NAME_SET));
    Attachment { id, name, size: size as u64, mime, url }
}

fn query_messages(db: &Connection, sql: &str, p: impl rusqlite::Params) -> Res<Vec<Message>> {
    let mut st = db.prepare(sql)?;
    let rows: Vec<Message> = st
        .query_map(p, |r| {
            Ok(Message {
                id: r.get(0)?,
                channel_id: r.get(1)?,
                text: r.get(2)?,
                created_at: r.get(3)?,
                author: mk_user(r.get(4)?, r.get(5)?, r.get(6)?),
                attachments: vec![],
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut ast = db.prepare("select id, name, size, mime from files where message_id = ?1 order by rowid")?;
    let mut out = vec![];
    for mut m in rows {
        m.attachments = ast
            .query_map([m.id], |r| Ok(attachment(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        out.push(m);
    }
    Ok(out)
}

const MSG_SQL: &str = "select m.id, m.channel_id, m.text, m.created_at, u.id, u.name, u.color from messages m join users u on u.id = m.user_id";

#[derive(Deserialize)]
struct Reg {
    username: String,
    password: String,
    invite: Option<String>,
}

async fn register(State(a): State<Arc<App>>, Json(r): Json<Reg>) -> Res<Json<Value>> {
    if r.invite.as_deref() != Some(a.invite.as_str()) {
        return Err(ApiErr::new(StatusCode::FORBIDDEN, "invalid invite code"));
    }
    let n = r.username.chars().count();
    if !(2..=24).contains(&n) || !r.username.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
        return Err(ApiErr::bad("username must be 2-24 characters: letters, digits, _ . -"));
    }
    if r.password.chars().count() < 6 || r.password.len() > 256 {
        return Err(ApiErr::bad("password must be at least 6 characters"));
    }
    let pw = r.password;
    let hash = tokio::task::spawn_blocking(move || {
        Argon2::default().hash_password(pw.as_bytes(), &SaltString::encode_b64(&rand::random::<[u8; 16]>()).unwrap()).map(|h| h.to_string())
    })
    .await
    .unwrap()
    .map_err(|_| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, "hashing failed"))?;
    let id = {
        let db = a.db.lock();
        db.execute(
            "insert into users (name, name_lc, pw, created_at) values (?1, ?2, ?3, ?4)",
            params![r.username, r.username.to_lowercase(), hash, now_ms()],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                ApiErr::new(StatusCode::CONFLICT, "username already taken")
            }
            e => e.into(),
        })?;
        db.last_insert_rowid()
    };
    let token = a.new_session(id)?;
    Ok(Json(json!({"token": token, "user": mk_user(id, r.username, None)})))
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

async fn login(State(a): State<Arc<App>>, Json(r): Json<Login>) -> Res<Json<Value>> {
    let bad = || ApiErr::unauth_msg("wrong username or password");
    let row: Option<(i64, String, String, Option<String>)> = a
        .db
        .lock()
        .query_row("select id, name, pw, color from users where name_lc = ?1", [r.username.to_lowercase()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .ok();
    let (id, name, hash, tint) = row.ok_or_else(bad)?;
    let pw = r.password;
    let ok = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
    })
    .await
    .unwrap();
    if !ok {
        return Err(bad());
    }
    let token = a.new_session(id)?;
    Ok(Json(json!({"token": token, "user": mk_user(id, name, tint)})))
}

impl ApiErr {
    fn unauth_msg(m: &str) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, m)
    }
}

async fn me(Auth(u): Auth) -> Json<User> {
    Json(u)
}

#[derive(Deserialize)]
struct Tint {
    color: String,
}

async fn set_color(State(a): State<Arc<App>>, Auth(mut u): Auth, Json(t): Json<Tint>) -> Res<Json<User>> {
    let c = t.color.to_lowercase();
    if !valid_color(&c) {
        return Err(ApiErr::new(StatusCode::BAD_REQUEST, "color must look like #rrggbb"));
    }
    a.db.lock().execute("update users set color = ?1 where id = ?2", params![c, u.id])?;
    u.color = c;
    let mut h = a.hub.lock();
    let mut chans = vec![];
    for s in h.socks.values_mut().filter(|s| s.user.id == u.id) {
        s.user.color = u.color.clone();
        chans.extend(s.voice.as_ref().map(|v| v.ch));
    }
    h.bcast(&json!({"t": "user", "user": u}));
    h.bcast_online();
    h.bcast_voice(&chans);
    Ok(Json(u))
}

async fn list_channels(State(a): State<Arc<App>>, _: Auth) -> Json<Vec<Channel>> {
    Json(a.channels.clone())
}

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
    limit: Option<i64>,
}

fn channel_exists(a: &App, id: i64) -> Res<()> {
    a.channels.iter().any(|c| c.id == id).then_some(()).ok_or_else(ApiErr::nf)
}

async fn list_messages(State(a): State<Arc<App>>, _: Auth, Path(ch): Path<i64>, Query(p): Query<Page>) -> Res<Json<Vec<Message>>> {
    channel_exists(&a, ch)?;
    let limit = p.limit.unwrap_or(50).clamp(1, 100);
    let sql = format!("{MSG_SQL} where m.channel_id = ?1 and (?2 is null or m.id < ?2) order by m.id desc limit ?3");
    let mut v = query_messages(&a.db.lock(), &sql, params![ch, p.before, limit])?;
    v.reverse();
    Ok(Json(v))
}

/// Ids only ever grow, even past a deleted newest message: clients tell messages apart by id.
const NEW_MSG_SQL: &str = "insert into messages (id, channel_id, user_id, text, created_at, nonce)
    select max(top, coalesce((select max(id) from messages), 0)) + 1, ?1, ?2, ?3, ?4, ?5 from message_ids";

#[derive(Deserialize)]
struct NewMsg {
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
    /// Chosen by the client per message, so a retry after a lost reply is not posted twice.
    nonce: Option<String>,
}

async fn post_message(State(a): State<Arc<App>>, Auth(u): Auth, Path(ch): Path<i64>, Json(b): Json<NewMsg>) -> Res<Json<Message>> {
    channel_exists(&a, ch)?;
    if b.text.chars().count() > 4000 {
        return Err(ApiErr::bad("message too long (max 4000 characters)"));
    }
    if b.text.trim().is_empty() && b.attachments.is_empty() {
        return Err(ApiErr::bad("message is empty"));
    }
    if b.nonce.as_ref().is_some_and(|n| n.is_empty() || n.len() > 64) {
        return Err(ApiErr::bad("bad nonce"));
    }
    let msg = {
        let mut db = a.db.lock();
        if let Some(n) = &b.nonce {
            let sent = query_messages(&db, &format!("{MSG_SQL} where m.user_id = ?1 and m.nonce = ?2"), params![u.id, n])?;
            if let Some(m) = sent.into_iter().next() {
                return Ok(Json(m));
            }
        }
        let tx = db.transaction()?;
        tx.execute(NEW_MSG_SQL, params![ch, u.id, b.text, now_ms(), b.nonce])?;
        let id = tx.last_insert_rowid();
        for f in &b.attachments {
            let n = tx.execute(
                "update files set message_id = ?1 where id = ?2 and user_id = ?3 and message_id is null",
                params![id, f, u.id],
            )?;
            if n == 0 {
                return Err(ApiErr::bad("unknown or already used attachment"));
            }
        }
        tx.commit()?;
        query_messages(&db, &format!("{MSG_SQL} where m.id = ?1"), [id])?.remove(0)
    };
    a.hub.lock().bcast(&json!({"t": "message", "message": msg}));
    Ok(Json(msg))
}

/// Removes a message its author owns and returns the ids of the files that went with it.
fn remove_message(db: &mut Connection, ch: i64, id: i64, uid: i64) -> Res<Vec<String>> {
    let tx = db.transaction()?;
    let author: Option<i64> =
        tx.query_row("select user_id from messages where id = ?1 and channel_id = ?2", params![id, ch], |r| r.get(0)).optional()?;
    if author.ok_or_else(ApiErr::nf)? != uid {
        return Err(ApiErr::new(StatusCode::FORBIDDEN, "not your message"));
    }
    let files: Vec<String> = tx.prepare("select id from files where message_id = ?1")?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    tx.execute("delete from files where message_id = ?1", [id])?;
    tx.execute("update message_ids set top = max(top, ?1)", [id])?;
    tx.execute("delete from messages where id = ?1", [id])?;
    tx.commit()?;
    Ok(files)
}

async fn delete_message(State(a): State<Arc<App>>, Auth(u): Auth, Path((ch, id)): Path<(i64, i64)>) -> Res<StatusCode> {
    let files = remove_message(&mut a.db.lock(), ch, id, u.id)?;
    for f in files {
        let _ = tokio::fs::remove_file(a.files.join(f)).await;
    }
    a.hub.lock().bcast(&json!({"t": "message_deleted", "channel_id": ch, "id": id}));
    Ok(StatusCode::NO_CONTENT)
}

async fn upload(State(a): State<Arc<App>>, Auth(u): Auth, req: Request) -> Res<Json<Attachment>> {
    let (parts, mut body) = req.into_parts();
    let raw = parts.headers.get("x-filename").and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut name: String = percent_decode_str(raw)
        .decode_utf8_lossy()
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c })
        .take(200)
        .collect();
    if name.trim().is_empty() {
        name = "file".into();
    }
    let mime = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|m| m.len() <= 100 && m.parse::<mime::Mime>().is_ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let id = hex(&rand::random::<[u8; 8]>());
    let path = a.files.join(format!("{id}.part"));
    let fail = |m: &'static str| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, m);
    let mut f = tokio::fs::File::create(&path).await.map_err(|_| fail("cannot store file"))?;
    let mut size = 0u64;
    let res: Result<(), ApiErr> = async {
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| ApiErr::new(StatusCode::PAYLOAD_TOO_LARGE, "upload too large or interrupted"))?;
            if let Ok(d) = frame.into_data() {
                size += d.len() as u64;
                f.write_all(&d).await.map_err(|_| fail("cannot store file"))?;
            }
        }
        f.sync_all().await.map_err(|_| fail("cannot store file"))?;
        tokio::fs::rename(&path, a.files.join(&id)).await.map_err(|_| fail("cannot store file"))
    }
    .await;
    drop(f);
    let stored = a.files.join(&id);
    if let Err(e) = res {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(e);
    }
    let ins = a.db.lock().execute(
        "insert into files (id, name, size, mime, user_id) values (?1, ?2, ?3, ?4, ?5)",
        params![id, name, size as i64, mime, u.id],
    );
    if let Err(e) = ins {
        let _ = tokio::fs::remove_file(&stored).await;
        return Err(e.into());
    }
    Ok(Json(attachment(id, name, size as i64, mime)))
}

async fn download(State(a): State<Arc<App>>, Path((id, _)): Path<(String, String)>, Query(q): Query<HashMap<String, String>>, req: Request) -> Res<Response> {
    let tok = bearer(req.headers()).or_else(|| q.get("t").map(String::as_str));
    tok.and_then(|t| a.user_by_token(t)).ok_or_else(ApiErr::unauth)?;
    let mime: String = a
        .db
        .lock()
        .query_row("select mime from files where id = ?1", [&id], |r| r.get(0))
        .map_err(|_| ApiErr::nf())?;
    let m: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    let mut resp = ServeFile::new_with_mime(a.files.join(&id), &m).oneshot(req).await.unwrap().into_response();
    resp.headers_mut().insert(header::CONTENT_DISPOSITION, "inline".parse().unwrap());
    Ok(resp)
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    sub: String,
    name: String,
    nbf: u64,
    exp: u64,
    metadata: String,
    video: Video,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Video {
    room_join: bool,
    room: String,
    can_publish: bool,
    can_subscribe: bool,
    can_publish_data: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Seat {
    You,
    Music,
    Claude,
}

fn lk_token(a: &App, u: &User, ch: i64, seat: Seat) -> Res<Json<Value>> {
    if !a.channels.iter().any(|c| c.id == ch && c.kind == "voice") {
        return Err(ApiErr::nf());
    }
    let now = now_ms() as u64 / 1000;
    let claims = Claims {
        iss: &a.lk_key,
        sub: match seat { Seat::You => format!("u{}", u.id), Seat::Music => format!("music-u{}", u.id), Seat::Claude => format!("claude-u{}", u.id) },
        name: match seat { Seat::You => u.name.clone(), Seat::Music => "music-bot".into(), Seat::Claude => format!("Claude · {}", u.name) },
        nbf: now,
        exp: now + 12 * 3600,
        metadata: if seat == Seat::You { json!({"color": u.color}) } else { json!({"bot": true, "owner": u.id}) }.to_string(),
        video: Video { room_join: true, room: format!("voice-{ch}"), can_publish: true, can_subscribe: seat == Seat::You, can_publish_data: true },
    };
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(a.lk_secret.as_bytes()),
    )
    .map_err(|_| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, "token error"))?;
    Ok(Json(json!({"url": a.lk_url, "token": token})))
}

async fn voice_token(State(a): State<Arc<App>>, Auth(u): Auth, Path(ch): Path<i64>) -> Res<Json<Value>> {
    lk_token(&a, &u, ch, Seat::You)
}

async fn music_token(State(a): State<Arc<App>>, Auth(u): Auth, Path(ch): Path<i64>) -> Res<Json<Value>> {
    lk_token(&a, &u, ch, Seat::Music)
}

async fn claude_token(State(a): State<Arc<App>>, Auth(u): Auth, Path(ch): Path<i64>) -> Res<Json<Value>> {
    lk_token(&a, &u, ch, Seat::Claude)
}

async fn ws(State(a): State<Arc<App>>, Query(q): Query<HashMap<String, String>>, up: WebSocketUpgrade) -> Response {
    match q.get("t").and_then(|t| a.user_by_token(t)) {
        Some(u) => up.on_upgrade(move |s| run_ws(a, u, s)),
        None => ApiErr::unauth().into_response(),
    }
}

async fn run_ws(a: Arc<App>, user: User, mut s: WebSocket) {
    let (tx, mut rx) = channel::<Utf8Bytes>(QUEUE);
    let kick = Arc::new(Notify::new());
    let id = {
        let mut h = a.hub.lock();
        let id = h.next;
        h.next += 1;
        let first = !h.socks.values().any(|k| k.user.id == user.id);
        h.socks.insert(id, Sock { user: user.clone(), tx: tx.clone(), kick: kick.clone(), voice: None });
        let voice: serde_json::Map<String, Value> =
            a.channels.iter().filter(|c| c.kind == "voice").map(|c| (c.id.to_string(), json!(h.members(c.id)))).collect();
        let _ = tx.try_send(json!({"t": "hello", "user": user, "online": h.online(), "voice": voice}).to_string().into());
        if first {
            h.bcast_online();
        }
        id
    };
    let mut tick = tokio::time::interval(Duration::from_secs(20));
    let mut seen = Instant::now();
    loop {
        tokio::select! {
            Some(m) = rx.recv() => if !matches!(tokio::time::timeout(SEND_TIMEOUT, s.send(WsMsg::Text(m))).await, Ok(Ok(()))) { break },
            _ = kick.notified() => break,
            r = s.recv() => match r {
                Some(Ok(WsMsg::Text(t))) => { seen = Instant::now(); on_frame(&a, id, &t); }
                Some(Ok(WsMsg::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => seen = Instant::now(),
            },
            _ = tick.tick() => {
                if seen.elapsed() > Duration::from_secs(60) || !matches!(tokio::time::timeout(SEND_TIMEOUT, s.send(WsMsg::Ping(Default::default()))).await, Ok(Ok(()))) { break }
            }
        }
    }
    let mut h = a.hub.lock();
    if let Some(sock) = h.socks.remove(&id) {
        if let Some(v) = sock.voice {
            h.bcast_voice(&[v.ch]);
        }
        if !h.socks.values().any(|k| k.user.id == sock.user.id) {
            h.bcast_online();
        }
    }
}

fn on_frame(a: &App, id: u64, text: &str) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return };
    let flag = |k: &str, cur: bool| v.get(k).and_then(Value::as_bool).unwrap_or(cur);
    let mut h = a.hub.lock();
    let h = &mut *h;
    let Some(uid) = h.socks.get(&id).map(|s| s.user.id) else { return };
    let mut touched = vec![];
    match v.get("t").and_then(Value::as_str) {
        Some("ping") => {
            h.socks[&id].push(json!({"t": "pong"}).to_string().into());
        }
        Some("typing") => {
            let Some(ch) = v.get("channel_id").and_then(Value::as_i64) else { return };
            if !a.channels.iter().any(|c| c.id == ch) {
                return;
            }
            let m = Utf8Bytes::from(json!({"t": "typing", "channel_id": ch, "user_id": uid, "name": h.socks[&id].user.name}).to_string());
            for s in h.socks.values().filter(|s| s.user.id != uid) {
                s.push(m.clone());
            }
        }
        Some("voice_join") => {
            let Some(ch) = v.get("channel_id").and_then(Value::as_i64) else { return };
            if !a.channels.iter().any(|c| c.id == ch && c.kind == "voice") {
                return;
            }
            for s in h.socks.values_mut().filter(|s| s.user.id == uid) {
                if let Some(old) = s.voice.take() {
                    touched.push(old.ch);
                }
            }
            h.seq += 1;
            let seq = h.seq;
            h.socks.get_mut(&id).unwrap().voice =
                Some(Voice { ch, seq, muted: false, deafened: false, video: false, screen: false, music: false, claude: false });
            touched.push(ch);
        }
        Some("voice_leave") => {
            if let Some(old) = h.socks.get_mut(&id).and_then(|s| s.voice.take()) {
                touched.push(old.ch);
            }
        }
        Some("voice_state") => {
            if let Some(x) = h.socks.get_mut(&id).and_then(|s| s.voice.as_mut()) {
                x.muted = flag("muted", x.muted);
                x.deafened = flag("deafened", x.deafened);
                x.video = flag("video", x.video);
                x.screen = flag("screen", x.screen);
                x.music = flag("music", x.music);
                x.claude = flag("claude", x.claude);
                touched.push(x.ch);
            }
        }
        _ => {}
    }
    h.bcast_voice(&touched);
}

fn db_files(db: &FsPath) -> [PathBuf; 3] {
    let with = |suffix: &str| PathBuf::from(format!("{}{suffix}", db.display()));
    [db.to_owned(), with("-wal"), with("-shm")]
}

fn backups(dir: &FsPath) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "db")).collect();
    v.sort();
    v
}

/// Some(true) for a sound database, Some(false) for a proven-corrupt one, None when it could
/// not be checked at all (full disk, permissions): that must never count as corruption.
fn sound(path: &FsPath) -> Option<bool> {
    if path.metadata().is_ok_and(|m| m.len() == 0) {
        return Some(false);
    }
    match Connection::open(path).and_then(|db| db.query_row("pragma quick_check", [], |r| r.get::<_, String>(0))) {
        Ok(r) => Some(r == "ok"),
        Err(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => Some(false),
        Err(e) => {
            tracing::error!("cannot check {}: {e}", path.display());
            None
        }
    }
}

/// Opens the database; one that fails its integrity check is set aside (never deleted) and the
/// newest good backup takes its place, so a bad disk block costs at most a day of chat.
fn open_db(data: &FsPath) -> Connection {
    let path = data.join("muhabbet.db");
    if path.exists() && sound(&path) == Some(false) {
        tracing::error!("database failed its integrity check, setting it aside");
        let aside = data.join(format!("corrupt-{}", now_ms()));
        std::fs::create_dir_all(&aside).expect("make room for the broken database");
        for f in db_files(&path).iter().filter(|f| f.exists()) {
            std::fs::rename(f, aside.join(f.file_name().unwrap())).expect("set the broken database aside");
        }
        match backups(&data.join("backups")).into_iter().rev().find(|b| sound(b) == Some(true)) {
            Some(b) => {
                tracing::error!("restoring {}", b.display());
                let tmp = path.with_extension("restore");
                std::fs::copy(b, &tmp).and_then(|_| std::fs::rename(&tmp, &path)).expect("restore backup");
            }
            None => tracing::error!("no usable backup, starting empty"),
        }
    }
    Connection::open(path).expect("open database")
}

/// Hourly housekeeping: fold the write-ahead log into the main file, keep one consistent
/// snapshot per day, and clear uploads that never made it into a message.
fn maintain(a: &App) {
    let dir = a.files.parent().unwrap().join("backups");
    let _ = std::fs::create_dir_all(&dir);
    let snapshot = dir.join(format!("muhabbet-{:06}.db", now_ms() / DAY_MS));
    let stale: Vec<String> = {
        let db = a.db.lock();
        if let Err(e) = db.execute_batch("pragma wal_checkpoint(truncate);") {
            tracing::warn!("checkpoint: {e}");
        }
        if !snapshot.exists() {
            let tmp = snapshot.with_extension("tmp");
            let _ = std::fs::remove_file(&tmp);
            match db.execute("vacuum into ?1", [tmp.to_string_lossy()]).map_err(|e| e.to_string()).and_then(|_| std::fs::rename(&tmp, &snapshot).map_err(|e| e.to_string())) {
                Ok(_) => tracing::info!("backup written: {}", snapshot.display()),
                Err(e) => tracing::error!("backup failed: {e}"),
            }
        }
        db.prepare("select id from files where message_id is null")
            .and_then(|mut st| st.query_map([], |r| r.get(0))?.collect())
            .unwrap_or_default()
    };
    let all = backups(&dir);
    for old in all.iter().rev().skip(BACKUPS_KEPT) {
        let _ = std::fs::remove_file(old);
    }
    let old = |p: &FsPath, age: Duration| p.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > age));
    for id in stale {
        let p = a.files.join(&id);
        if (!p.exists() || old(&p, Duration::from_secs(24 * 3600)))
            && matches!(a.db.lock().execute("delete from files where id = ?1 and message_id is null", [&id]), Ok(1))
        {
            let _ = std::fs::remove_file(&p);
        }
    }
    for e in std::fs::read_dir(&a.files).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "part") && old(&p, Duration::from_secs(3600)) {
            let _ = std::fs::remove_file(p);
        }
    }
}

async fn health(State(a): State<Arc<App>>) -> Res<&'static str> {
    a.db.lock().query_row("select 1", [], |_| Ok(()))?;
    Ok("ok")
}

async fn shutdown(a: Arc<App>) {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).unwrap();
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    tracing::info!("shutting down");
    for s in a.hub.lock().socks.values() {
        s.kick.notify_one();
    }
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("missing env {k}"));
    let data = PathBuf::from(env("DATA_DIR"));
    let files = data.join("files");
    std::fs::create_dir_all(&files).unwrap();
    let db = open_db(&data);
    let channels = init_db(&db).unwrap();
    let app = Arc::new(App {
        db: Mutex::new(db),
        hub: Mutex::default(),
        channels,
        lk_key: env("LIVEKIT_KEY"),
        lk_secret: env("LIVEKIT_SECRET"),
        lk_url: env("LIVEKIT_URL"),
        invite: env("INVITE_CODE"),
        files,
    });
    let upload_route = post(upload).layer::<_, std::convert::Infallible>(DefaultBodyLimit::disable()).layer::<_, std::convert::Infallible>(RequestBodyLimitLayer::new(MAX_FILE));
    let router = Router::new()
        .route("/api/register", post(register))
        .route("/api/login", post(login))
        .route("/api/me", get(me))
        .route("/api/me/color", post(set_color))
        .route("/api/channels", get(list_channels))
        .route("/api/channels/{id}/messages", get(list_messages).post(post_message))
        .route("/api/channels/{ch}/messages/{id}", delete(delete_message))
        .route("/api/files", upload_route)
        .route("/files/{id}/{name}", get(download))
        .route("/api/voice/{id}/token", post(voice_token))
        .route("/api/voice/{id}/music-token", post(music_token))
        .route("/api/voice/{id}/claude-token", post(claude_token))
        .route("/ws", get(ws))
        .route("/healthz", get(health))
        .with_state(app.clone());
    let keeper = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let a = keeper.clone();
            let _ = tokio::task::spawn_blocking(move || maintain(&a)).await;
        }
    });
    let l = tokio::net::TcpListener::bind("0.0.0.0:7700").await.unwrap();
    tracing::info!("listening on {}", l.local_addr().unwrap());
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let stopper = app.clone();
    let serve = axum::serve(l, router).with_graceful_shutdown(async move {
        shutdown(stopper).await;
        let _ = stop_tx.send(());
    });
    tokio::select! {
        r = serve => r.unwrap(),
        _ = async { let _ = stop_rx.await; tokio::time::sleep(Duration::from_secs(5)).await } => tracing::warn!("connections still open after 5 s, closing anyway"),
    }
    let last = app.db.lock().execute_batch("pragma wal_checkpoint(truncate);");
    if let Err(e) = last {
        tracing::warn!("final checkpoint: {e}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn color_validation() {
        assert!(super::valid_color("#1a2B3c"));
        for bad in ["1a2b3c", "#1a2b3", "#1a2b3g", "#1a2b3c0", ""] {
            assert!(!super::valid_color(bad), "{bad}");
        }
    }

    #[test]
    fn a_broken_database_is_set_aside_and_the_backup_restored() {
        let dir = std::env::temp_dir().join(format!("muhabbet-test-{}", super::now_ms()));
        std::fs::create_dir_all(dir.join("backups")).unwrap();
        let db = super::open_db(&dir);
        super::init_db(&db).unwrap();
        db.execute("insert into users (name, name_lc, pw, created_at) values ('a', 'a', 'x', 0)", []).unwrap();
        db.execute("vacuum into ?1", [dir.join("backups/muhabbet-000001.db").to_string_lossy()]).unwrap();
        drop(db);
        for f in super::db_files(&dir.join("muhabbet.db")) {
            let _ = std::fs::remove_file(f);
        }
        std::fs::write(dir.join("muhabbet.db"), vec![7u8; 8192]).unwrap();
        let db = super::open_db(&dir);
        let n: i64 = db.query_row("select count(*) from users", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("corrupt-")));
        assert_eq!(super::sound(&dir.join("nowhere/x.db")), None, "an unreadable path is not proof of corruption");
    }

    #[test]
    fn only_the_author_deletes_a_message_and_its_files() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        super::init_db(&db).unwrap();
        db.execute_batch(
            "insert into users (id, name, name_lc, pw, created_at) values (1, 'a', 'a', 'x', 0), (2, 'b', 'b', 'x', 0);
             insert into messages (id, channel_id, user_id, text, created_at) values (5, 1, 1, 'hi', 0);
             insert into files (id, name, size, mime, user_id, message_id) values ('f1', 'n', 1, 'm', 1, 5), ('f2', 'n', 1, 'm', 1, null);",
        )
        .unwrap();
        let code = |r: super::Res<Vec<String>>| r.err().map(|e| e.0.as_u16());
        assert_eq!(code(super::remove_message(&mut db, 1, 5, 2)), Some(403));
        assert_eq!(code(super::remove_message(&mut db, 2, 5, 1)), Some(404));
        assert_eq!(super::remove_message(&mut db, 1, 5, 1).ok(), Some(vec!["f1".to_string()]));
        assert_eq!(code(super::remove_message(&mut db, 1, 5, 1)), Some(404));
        let left: i64 = db.query_row("select count(*) from files", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1);
        db.execute(super::NEW_MSG_SQL, rusqlite::params![1, 1, "again", 0, None::<String>]).unwrap();
        assert_eq!(db.last_insert_rowid(), 6, "a deleted id is never handed out again");
    }

    #[test]
    fn color_is_stable_hex() {
        let c = super::color("Alice");
        assert_eq!(c, super::color("alice"));
        assert!(c.len() == 7 && c.starts_with('#') && u32::from_str_radix(&c[1..], 16).is_ok());
    }
}
