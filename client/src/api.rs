use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMsg;

pub static RT: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().thread_name("net").build().unwrap()
});

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub url: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Message {
    pub id: i64,
    pub channel_id: i64,
    pub author: User,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct VoiceMember {
    pub user_id: i64,
    pub name: String,
    pub color: String,
    pub muted: bool,
    pub deafened: bool,
    pub video: bool,
    pub screen: bool,
    pub bot: bool,
    /// A Claude seat (its owner is `-user_id - 1_000_000`), not a music-bot.
    #[serde(default)]
    pub claude: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Event {
    Hello { user: User, online: Vec<User>, voice: HashMap<String, Vec<VoiceMember>> },
    Message { message: Message },
    Online { users: Vec<User> },
    User { user: User },
    Voice { channel_id: i64, members: Vec<VoiceMember> },
    Typing { channel_id: i64, user_id: i64 },
    MessageDeleted { channel_id: i64, id: i64 },
    Pong,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
pub struct Auth {
    pub token: String,
    pub user: User,
}

#[derive(Deserialize)]
pub struct VoiceToken {
    pub url: String,
    pub token: String,
}

#[derive(Clone)]
pub struct Session {
    pub base: String,
    pub token: String,
    http: reqwest::Client,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().connect_timeout(Duration::from_secs(6)).build().unwrap()
}

async fn check(r: reqwest::Response) -> Result<reqwest::Response, String> {
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status();
    let body: serde_json::Value = r.json().await.unwrap_or_default();
    Err(body["error"].as_str().map(str::to_owned).unwrap_or_else(|| format!("Server said {status}")))
}

pub const PAGE: usize = 60;
pub const UNREACHABLE: &str = "Can't reach the server. Is Tailscale on?";
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// We ping every 10 s and the server answers each one; this long without a frame means the
/// link died without saying so (Wi-Fi change, sleep), and waiting longer only shows stale chat.
const SILENCE: Duration = Duration::from_secs(16);

fn jitter_seed() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

fn net_err(e: reqwest::Error) -> String {
    if e.is_connect() || e.is_timeout() {
        UNREACHABLE.into()
    } else {
        e.to_string()
    }
}

pub async fn auth(base: &str, path: &str, body: serde_json::Value) -> Result<(Session, User), String> {
    let http = client();
    let r = http.post(format!("{base}{path}")).json(&body).send().await.map_err(net_err)?;
    let a: Auth = check(r).await?.json().await.map_err(|e| e.to_string())?;
    Ok((Session { base: base.to_owned(), token: a.token, http }, a.user))
}

impl Session {
    pub fn restore(base: String, token: String) -> Self {
        Session { base, token, http: client() }
    }

    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(m, format!("{}{path}", self.base)).bearer_auth(&self.token)
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, rb: reqwest::RequestBuilder) -> Result<T, String> {
        check(rb.timeout(CALL_TIMEOUT).send().await.map_err(net_err)?).await?.json().await.map_err(|e| e.to_string())
    }

    pub async fn me(&self) -> Result<User, String> {
        self.json(self.req(reqwest::Method::GET, "/api/me")).await
    }

    pub async fn set_color(&self, color: String) -> Result<User, String> {
        self.json(self.req(reqwest::Method::POST, "/api/me/color").json(&serde_json::json!({ "color": color }))).await
    }

    pub async fn channels(&self) -> Result<Vec<Channel>, String> {
        self.json(self.req(reqwest::Method::GET, "/api/channels")).await
    }

    pub async fn messages(&self, channel: i64, before: Option<i64>) -> Result<Vec<Message>, String> {
        let q = before.map(|b| format!("&before={b}")).unwrap_or_default();
        self.json(self.req(reqwest::Method::GET, &format!("/api/channels/{channel}/messages?limit={PAGE}{q}"))).await
    }

    /// Posts a message, trying again through a short outage. The nonce lets the server spot a
    /// retry of something it already stored, so a lost reply never posts twice.
    pub async fn send(&self, channel: i64, text: String, attachments: Vec<String>) -> Result<Message, String> {
        let body = serde_json::json!({ "text": text, "attachments": attachments, "nonce": format!("{:x}", jitter_seed()) });
        let mut wait = 1;
        loop {
            let r = self.json(self.req(reqwest::Method::POST, &format!("/api/channels/{channel}/messages")).json(&body)).await;
            match r {
                Err(e) if e == UNREACHABLE && wait <= 4 => {
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    wait *= 2;
                }
                r => return r,
            }
        }
    }

    pub async fn delete_message(&self, channel: i64, id: i64) -> Result<(), String> {
        let rb = self.req(reqwest::Method::DELETE, &format!("/api/channels/{channel}/messages/{id}"));
        check(rb.timeout(CALL_TIMEOUT).send().await.map_err(net_err)?).await.map(|_| ())
    }

    pub async fn upload(&self, path: PathBuf) -> Result<Attachment, String> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let mime = mime_for(&name);
        let file = tokio::fs::File::open(&path).await.map_err(|e| e.to_string())?;
        let len = file.metadata().await.map_err(|e| e.to_string())?.len();
        if len > 200 * 1024 * 1024 {
            return Err(format!("{name} is over 200 MB"));
        }
        let body = reqwest::Body::wrap_stream(tokio_util_stream(file));
        let rb = self
            .req(reqwest::Method::POST, "/api/files")
            .header("X-Filename", urlencoding::encode(&name).into_owned())
            .header("Content-Type", mime)
            .header("Content-Length", len)
            .body(body);
        check(rb.send().await.map_err(net_err)?).await?.json().await.map_err(|e| e.to_string())
    }

    pub async fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        let r = self.req(reqwest::Method::GET, url).send().await.map_err(net_err)?;
        Ok(check(r).await?.bytes().await.map_err(|e| e.to_string())?.to_vec())
    }

    pub fn file_url(&self, url: &str) -> String {
        format!("{}{url}?t={}", self.base, self.token)
    }

    /// `kind`: "token" for you, "music-token" or "claude-token" for a bot seat beside you.
    pub async fn voice_token(&self, channel: i64, kind: &str) -> Result<VoiceToken, String> {
        self.json(self.req(reqwest::Method::POST, &format!("/api/voice/{channel}/{kind}"))).await
    }

    /// Keeps the event socket open, reconnecting with backoff, and hands every event to `on`.
    pub fn connect(&self, on: impl Fn(Event) + Send + Sync + 'static) -> mpsc::UnboundedSender<String> {
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let url = format!("{}/ws?t={}", self.base.replacen("http", "ws", 1), self.token);
        RT.spawn(async move {
            let mut wait = 1u64;
            loop {
                if let Ok((ws, _)) = tokio_tungstenite::connect_async(&url).await {
                    wait = 1;
                    let (mut sink, mut stream) = ws.split();
                    let mut ping = tokio::time::interval(Duration::from_secs(10));
                    let mut heard = tokio::time::Instant::now();
                    loop {
                        tokio::select! {
                            msg = stream.next() => match msg {
                                Some(Ok(WsMsg::Text(t))) => {
                                    heard = tokio::time::Instant::now();
                                    if let Ok(ev) = serde_json::from_str::<Event>(&t) { on(ev) }
                                }
                                Some(Ok(_)) => heard = tokio::time::Instant::now(),
                                _ => break,
                            },
                            _ = tokio::time::sleep_until(heard + SILENCE) => break,
                            out = rx.recv() => match out {
                                Some(text) => if sink.send(WsMsg::text(text)).await.is_err() { break },
                                None => return,
                            },
                            _ = ping.tick() => if sink.send(WsMsg::text(r#"{"t":"ping"}"#)).await.is_err() { break },
                        }
                    }
                }
                if rx.is_closed() {
                    return;
                }
                // Spread out so everyone doesn't knock at the same instant after a server restart.
                tokio::time::sleep(Duration::from_millis(wait * 1000 + (jitter_seed() / 1000 % 1000) as u64)).await;
                wait = (wait * 2).min(15);
            }
        });
        tx
    }
}

fn tokio_util_stream(file: tokio::fs::File) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> {
    use tokio::io::AsyncReadExt;
    futures_util::stream::unfold(file, |mut f| async move {
        let mut buf = vec![0u8; 256 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(buf), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    })
}

pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" | "md" | "rs" | "log" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub fn is_image(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml")
}
