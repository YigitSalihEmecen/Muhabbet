//! A local socket for the Claude bridge app: one line in, one line out.
//! `status` answers `ok idle|call|claude`; `on <mic name>` and `off` join or drop the Claude seat;
//! `hold` and `release` stop and restart mic capture around a default-input change.

use std::sync::Once;

use rune::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::oneshot;

use crate::State;
use crate::api::RT;

pub fn path() -> std::path::PathBuf {
    dirs::config_dir().unwrap_or_default().join("Muhabbet").join("bridge.sock")
}

pub fn listen(h: AppHandle<State>) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        RT.spawn(async move {
            let p = path();
            let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
            let _ = std::fs::remove_file(&p);
            let Ok(listener) = UnixListener::bind(&p) else { return };
            while let Ok((sock, _)) = listener.accept().await {
                let h = h.clone();
                RT.spawn(async move {
                    let (r, mut w) = sock.into_split();
                    let mut lines = BufReader::new(r).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let (otx, orx) = oneshot::channel::<String>();
                        if let Some(hold) = match line.trim() { "hold" => Some(true), "release" => Some(false), _ => None } {
                            crate::call::send(crate::call::Cmd::Hold(hold, otx));
                            let answer = orx.await.unwrap_or_else(|_| "err no call".into());
                            if w.write_all(format!("{answer}\n").as_bytes()).await.is_err() {
                                break;
                            }
                            continue;
                        }
                        h.update(move |s, _| {
                            let (cmd, arg) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
                            let answer = match cmd {
                                "status" => match (s.call.claude, s.call.channel.is_some()) {
                                    (true, _) => format!("ok claude {:.3}", crate::call::claude_peak()),
                                    (_, true) => "ok call".into(),
                                    _ => "ok idle".into(),
                                },
                                "on" => crate::claude_on(s, arg).map_or_else(|e| format!("err {e}"), |_| "ok".into()),
                                "off" => {
                                    crate::claude_off(s);
                                    "ok".into()
                                }
                                _ => "err unknown command".into(),
                            };
                            let _ = otx.send(answer);
                        });
                        let answer = orx.await.unwrap_or_else(|_| "err muhabbet is busy".into());
                        if w.write_all(format!("{answer}\n").as_bytes()).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
    });
}
