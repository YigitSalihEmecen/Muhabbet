use rune::text::{Link, Span};
use rune::{Cx, El, FileDialogOptions, ScrollSpec, Shadow, SurfaceFit, Transition, Tx, col, el, icon, row, text, text_input};

use crate::api::{self, Message, VoiceMember};
use crate::ui::{self, *};
use crate::{FRAMERATES, Modal, RESOLUTIONS, Screen, State, UploadState};

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let body = match s.screen {
        Screen::Boot => boot(),
        Screen::Login => login(s),
        Screen::Main => shell(s),
    };
    el().key("root")
        .w_full()
        .h_full()
        .child(ui::backdrop())
        .child(body)
        .children(modal(s))
        .children(s.toast.as_ref().map(|(msg, seq)| toast(msg, *seq)))
}

fn boot() -> El {
    col().key("boot").w_full().h_full().center().window_drag().child(logo(56.0)).transition(Transition::opacity())
}

fn logo(size: f32) -> El {
    ui::chrome(el().key(format!("logo-{size}")).size(size, size).center(), size / 2.0)
        .child(chrome_fill(size / 2.0))
        .child(text("m").font(serif(size * 0.62, 700.0)).color(INK()).offset(0.0, -size * 0.04))
}

// ---------- login ----------

fn field(key: &str, label: &str, edit: &rune::TextEdit, secure: bool, on: fn(&mut State) -> &mut rune::TextEdit) -> El {
    let input = text_input(edit, font(15.0, 500.0))
        .key(key)
        .label(label)
        .placeholder(label, FAINT())
        .color(INK())
        .w_full()
        .h(46.0)
        .px(14.0)
        .radius(10.0)
        .fill(IVORY())
        .border(2.0, INK())
        .on_edit(on)
        .on_submit(|s: &mut State, tx: &mut Tx| crate::submit_login(s, tx));
    if secure { input.secure() } else { input }
}

fn login(s: &State) -> El {
    let l = &s.login;
    let title = col()
        .gap(6.0)
        .child(row().center_y().gap(14.0).child(logo(44.0)).child(text("muhabbet.").font(serif(40.0, 600.0)).color(INK())))
        .child(text(if l.signup { "Make an account. You'll need the invite code." } else { "Welcome back. Pull up a chair." }).font(font(14.5, 450.0)).color(MUTED()));
    let mut form = col()
        .gap(12.0)
        .w_full()
        .child(field("login-user", "Username", &l.user, false, |s| &mut s.login.user))
        .child(field("login-pass", "Password", &l.pass, true, |s| &mut s.login.pass));
    if l.signup {
        form = form.child(field("login-invite", "Invite code", &l.invite, false, |s| &mut s.login.invite).transition(Transition::offset(0.0, -8.0)));
    }
    if l.show_server {
        form = form.child(field("login-server", "Server", &l.server, false, |s| &mut s.login.server).transition(Transition::offset(0.0, -8.0)));
    }
    let err = l.error.as_ref().map(|e| {
        row().key("login-err").w_full().padding(10.0).radius(8.0).fill(RED().alpha(0.12)).border(1.5, RED())
            .child(text(e.clone()).font(font(13.0, 550.0)).color(RED()).wrap().w_full())
            .transition(Transition::scale(0.97))
    });
    let go = button("login-go", if l.busy { "One sec…" } else if l.signup { "Create account" } else { "Sign in" }, Tone::Clay)
        .w_full()
        .h(48.0)
        .disabled(l.busy)
        .on_press_tx(crate::submit_login);
    let switch = row()
        .gap(6.0)
        .center()
        .w_full()
        .child(text(if l.signup { "Have an account?" } else { "New here?" }).font(font(13.5, 450.0)).color(MUTED()))
        .child(
            text(if l.signup { "Sign in" } else { "Create an account" })
                .key("login-switch")
                .role("button")
                .focusable(true)
                .hit()
                .font(font(13.5, 650.0))
                .color(CLAY_DEEP())
                .on_press(|s: &mut State| {
                    s.login.signup = !s.login.signup;
                    s.login.error = None;
                }),
        );
    let server = text(if l.show_server { "Hide server" } else { "Server settings" })
        .key("login-server-toggle")
        .role("button")
        .focusable(true)
        .hit()
        .font(mono(10.5, 600.0))
        .color(FAINT())
        .on_press(|s: &mut State| s.login.show_server = !s.login.show_server);
    let card = glass(col().key("login-card").w(420.0).padding(34.0).gap(22.0), 26.0)
        .child(title)
        .child(form)
        .children(err)
        .child(go)
        .child(switch)
        .child(row().w_full().center().child(server))
        .transition(Transition::scale(0.96))
        .motion(GLIDE);
    col().key("login").w_full().h_full().center().window_drag().child(card)
}

// ---------- main shell ----------

fn shell(s: &State) -> El {
    if let Some(t) = s.full.as_ref().and_then(|k| s.call.tiles.iter().find(|t| &t.key == k)) {
        return full(s, t);
    }
    let split = row().key("split").w_full().h(0.0).grow(1.0).min_h(0.0).gap(12.0).animate_layout()
        .child(center(s))
        .children((!s.call.tiles.is_empty()).then(|| wall(s)));
    col().key("shell").w_full().h_full().padding(12.0).gap(12.0).child(split).child(bar(s)).transition(Transition::opacity())
}

/// One video filling the window (and the screen, in macOS full screen); Esc or the key leaves.
fn full(s: &State, t: &crate::call::Tile) -> El {
    let exit = |s: &mut State, tx: &mut Tx| {
        s.full = None;
        tx.set_full_screen(false);
    };
    el().key("full").w_full().h_full().fill(rgb(0x000000))
        .native_surface(&t.surface, SurfaceFit::Fit)
        .matched(format!("tile-{}", t.key))
        .focusable(true)
        .on_escape(exit)
        .children(ink_layer(s, t))
        .child(row().pin(None, Some(18.0), Some(18.0), None).gap(8.0)
            .children(t.screen.then(|| tag(s.call.quality.get(&t.key).cloned().unwrap_or_else(|| "…".into()), false)))
            .children(pen_button(s, t))
            .child(tile_button(&format!("unfull-{}", t.key), "Exit full screen", &ic::SHRINK, false).on_press_tx(exit)))
        .child(row().pin(Some(18.0), None, None, Some(18.0)).child(tag(if t.local { format!("{} (you)", t.name) } else { t.name.clone() }, true)))
        .transition(Transition::opacity())
        .motion(GLIDE)
}

fn icon_button(key: &str, label: &str, i: &'static rune::Icon) -> El {
    el().key(key).role("button").label(label).help(label).focusable(true).hit().size(30.0, 30.0).radius(8.0).center()
        .hover_fill(INK().alpha(0.08)).press_scale(0.9).press_motion(SNAP, POP).child(icon(i, 16.0).color(INK()))
}

// ---------- center: chat or stage ----------

fn center(s: &State) -> El {
    let panel = slab(col().key("center").w(0.0).grow(1.0).min_w(340.0).h_full().min_h(0.0).clip_rounded(20.0), 20.0, 4.0).motion(GLIDE);
    let header = row().key("chat-head").w_full().h(52.0).pl(84.0).pr(22.0).gap(10.0).center_y().window_drag()
        .child(spacer())
        .child(text("muhabbet.").font(serif(17.0, 650.0)).color(MUTED()))
        .child(spacer())
        .child(el().w(62.0));
    let list = s.messages.get(&s.current);
    let mut feed = col().key("feed").w_full().max_w(940.0).px(28.0).pt(8.0).pb(20.0).gap(2.0);
    match list {
        None => feed = feed.child(text("Loading…").font(font(14.0, 500.0)).color(FAINT())),
        Some(v) if v.is_empty() => {
            feed = feed.child(col().w_full().py(60.0).center().gap(8.0)
                .child(text("Quiet in here.").font(serif(26.0, 600.0)).color(INK()))
                .child(text("Say something, drop a file or paste a link below.").font(font(14.0, 450.0)).color(MUTED())))
        }
        Some(v) => {
            let mut prev: Option<&Message> = None;
            for m in v {
                let grouped = prev.is_some_and(|p| p.author.id == m.author.id && m.created_at - p.created_at < 5 * 60 * 1000);
                feed = feed.child(message(s, m, !grouped));
                prev = Some(m);
            }
        }
    }
    let messages = col().key("messages").w_full().grow(1.0).shrink().min_h(0.0).items_center().scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(18.0).child(feed);
    let drop = s.drop_hover.then(|| {
        col().key("drop").absolute(10.0, 10.0).pin(Some(10.0), Some(10.0), Some(10.0), Some(10.0)).radius(16.0).center().gap(6.0)
            .fill(INK().alpha(0.06)).border(2.5, INK()).border_dash(10.0, 6.0)
            .child(text("Drop to attach").font(serif(26.0, 650.0)).color(CLAY_DEEP()))
            .transition(Transition::scale(0.98))
    });
    panel
        .on_drop_files(|s: &mut State, paths: &[std::path::PathBuf], _: &mut Tx| {
            s.drop_hover = false;
            crate::upload(s, paths.to_vec());
        })
        .on_drop_hover(|s: &mut State, over: bool, _: &mut Tx| s.drop_hover = over)
        .child(header)
        .child(messages)
        .children(drop)
}

fn time(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

fn linked(body: &str) -> El {
    let mut spans = vec![];
    let mut links = vec![];
    let mut i = 0;
    while let Some(off) = body[i..].find("http") {
        let start = i + off;
        let rest = &body[start..];
        if !(rest.starts_with("http://") || rest.starts_with("https://")) {
            i = start + 4;
            continue;
        }
        let len = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
        let end = start + len;
        let url = body[start..end].trim_end_matches(['.', ',', ')', '!', '?']).to_owned();
        let end = start + url.len();
        spans.push(Span { color: Some(CLAY_DEEP()), underline: Some(INK().alpha(0.35)), ..Span::new(start, end) });
        links.push(Link::new(start..end, url));
        i = end;
    }
    let mut t = text(body.to_owned()).font(font(14.5, 430.0)).color(INK()).wrap().w_full().selectable(true).spans(spans);
    for l in links {
        t = t.link(l);
    }
    t.on_link(|_: &mut State, url: &str, tx: &mut Tx| {
        let _ = tx.open_url(url);
    })
}

fn message(s: &State, m: &Message, head: bool) -> El {
    let mut body = col().grow(1.0).shrink().gap(6.0);
    if head {
        body = body.child(row().gap(8.0).center_y().child(text(m.author.name.clone()).font(font(14.5, 750.0)).color(INK())).child(text(time(m.created_at)).font(mono(10.5, 500.0)).color(FAINT())));
    }
    if !m.text.is_empty() {
        body = body.child(linked(&m.text));
    }
    for a in &m.attachments {
        body = body.child(attachment(s, a));
    }
    let gutter = if head { ball(&m.author.color, 36.0) } else { el().w(36.0) };
    row().key(format!("m-{}", m.id)).w_full().gap(12.0).pt(if head { 14.0 } else { 2.0 }).child(gutter).child(body).transition(Transition::offset(0.0, 10.0))
}

fn attachment(s: &State, a: &api::Attachment) -> El {
    let url = a.url.clone();
    if api::is_image(&a.mime) {
        if let Some(img) = s.thumbs.get(&a.id) {
            let (w, h) = img.intrinsic_size().map(|[w, h]| (w, h)).unwrap_or((360.0, 240.0));
            let k = (420.0 / w).min(300.0 / h).min(1.0);
            return el().key(format!("img-{}", a.id)).size((w * k).max(40.0), (h * k).max(40.0)).radius(12.0).border(2.0, INK()).box_shadow(hard(3.0))
                .clip_rounded(12.0).pixels_fit(img.pixels(), rune::SurfaceFit::Fill).hit().cursor(rune::Cursor::Pointer).press_scale(0.985)
                .on_press_tx(move |s: &mut State, tx| crate::open_file(s, &url, tx))
                .transition(Transition::scale(0.96));
        }
        return el().key(format!("img-{}", a.id)).size(280.0, 180.0).radius(12.0).fill(PAPER()).border(2.0, INK().alpha(0.2));
    }
    row().key(format!("file-{}", a.id))
        .w(340.0)
        .padding(12.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(IVORY())
        .border(2.0, INK())
        .box_shadow(hard(3.0))
        .hit()
        .role("button")
        .label(format!("Open {}", a.name))
        .press_offset(3.0, 3.0)
        .press_motion(SNAP, POP)
        .child(el().size(40.0, 40.0).radius(9.0).center().fill(CLAY()).border(2.0, INK()).child(icon(&ic::FILE, 20.0).color(INK())))
        .child(col().grow(1.0).shrink().gap(2.0).child(text(a.name.clone()).font(font(14.0, 650.0)).color(INK()).truncate()).child(text(size_label(a.size)).font(mono(10.5, 500.0)).color(MUTED())))
        .on_press_tx(move |s: &mut State, tx| crate::open_file(s, &url, tx))
}

fn size_label(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} B"),
    }
}

fn chips(s: &State) -> Option<El> {
    let chips = s.uploads.iter().map(|u| {
        let (label, color) = match &u.state {
            UploadState::Sending => ("uploading", FAINT()),
            UploadState::Done(_) => ("ready", INK()),
            UploadState::Failed(_) => ("failed", RED()),
        };
        let id = u.id;
        row().key(format!("up-{id}")).h(30.0).pl(10.0).pr(4.0).gap(8.0).center_y().radius(8.0).fill(IVORY()).border(1.5, INK())
            .child(el().size(8.0, 8.0).radius(4.0).fill(color))
            .child(text(u.name.clone()).font(font(12.5, 600.0)).color(INK()).max_w(180.0).truncate())
            .child(text(label).font(mono(10.0, 600.0)).color(MUTED()))
            .child(icon_button(&format!("up-x-{id}"), "Remove", &ic::X).size(22.0, 22.0).on_press(move |s: &mut State| s.uploads.retain(|u| u.id != id)))
            .transition(Transition::scale(0.9))
    });
    (!s.uploads.is_empty()).then(|| row().key("chips").gap(8.0).flex_wrap().children(chips))
}

fn composer(s: &State) -> El {
    let ink = rgb(0x111111);
    let input = text_input(&s.draft, font(15.0, 450.0))
        .key("composer")
        .label("Message")
        .placeholder("Message everyone…", ink.alpha(0.45))
        .color(ink)
        .grow(1.0)
        .shrink()
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(crate::send_message);
    let attach = key_button("attach", "Attach files", &ic::CLIP, false, false).on_press_tx(|_: &mut State, tx| {
        tx.open_files(FileDialogOptions { title: "Attach files".into(), ..Default::default() }, |s: &mut State, r, _| {
            if let Ok(Some(paths)) = r {
                crate::upload(s, paths);
            }
        });
    });
    let ready = !s.draft.text.trim().is_empty() || s.uploads.iter().any(|u| matches!(u.state, UploadState::Done(_)));
    let send = key_button("send", "Send", &ic::SEND, ready, false).on_press_tx(crate::send_message);
    row().key("composer-box").grow(1.0).shrink().min_w(220.0).h(52.0).pl(4.0).pr(4.0).gap(6.0).center_y().radius(26.0)
        .fill(rgb(0xFAFAFA))
        .border(1.0, ink.alpha(0.35))
        .box_shadow(Shadow { x: 0.0, y: 2.0, blur: 5.0, spread: 0.0, color: rgb(0).alpha(0.28), inset: true })
        .child(attach).child(input).child(send)
}

// ---------- video wall ----------

/// Cameras and screens, laid out to fill the right half. A pressed tile takes the wall,
/// the others line up beneath it.
fn wall(s: &State) -> El {
    let tiles = &s.call.tiles;
    let focus = s.stage.as_ref().and_then(|k| tiles.iter().find(|t| &t.key == k));
    let body = match focus {
        Some(t) => col().w_full().grow(1.0).min_h(0.0).gap(10.0)
            .child(vtile(s, t).grow(1.0))
            .children((tiles.len() > 1).then(|| row().key("filmstrip").w_full().h(96.0).gap(10.0)
                .animate_layout().children(tiles.iter().filter(|o| o.key != t.key).map(|o| vtile(s, o).w(0.0).grow(1.0).max_w(170.0))))),
        None => {
            let cols = match tiles.len() {
                0..=2 => 1,
                3..=6 => 2,
                _ => 3,
            };
            col().w_full().grow(1.0).min_h(0.0).gap(10.0).children(tiles.chunks(cols).enumerate().map(|(i, chunk)| {
                row().key(format!("wall-row-{i}")).w_full().h(0.0).grow(1.0).gap(10.0).animate_layout().motion(GLIDE).children(chunk.iter().map(|t| vtile(s, t).w(0.0).grow(1.0)))
            }))
        }
    };
    col().key("wall").w(0.0).grow(1.35).h_full().min_h(0.0).padding(10.0).radius(20.0).fill(rgb(0x0B0B0B)).border(2.0, rgb(0x111111)).box_shadow(hard(4.0))
        .child(body)
        .transition(Transition::offset(40.0, 0.0))
        .motion(GLIDE)
}

fn tag(text_: String, light: bool) -> El {
    row().h(20.0).px(7.0).gap(5.0).center_y().radius(6.0).fill(if light { rgb(0xF2F2F2).alpha(0.9) } else { rgb(0x0B0B0B).alpha(0.72) })
        .child(text(text_).font(mono(9.5, 650.0)).color(if light { rgb(0x111111) } else { rgb(0xF2F2F2) }))
}

fn tile_button(key: &str, label: &str, i: &'static rune::Icon, on: bool) -> El {
    el().key(key).role("button").label(label).help(label).focusable(true).hit().size(30.0, 30.0).radius(15.0).center()
        .fill(if on { rgb(0xF2F2F2) } else { rgb(0x0B0B0B).alpha(0.62) })
        .border(1.0, rgb(0xFFFFFF).alpha(0.22))
        .hover_brightness(1.2)
        .press_scale(0.88)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(i, 14.0).color(if on { rgb(0x111111) } else { rgb(0xF2F2F2) }))
}

/// The pen for drawing over someone else's shared screen.
fn pen_button(s: &State, t: &crate::call::Tile) -> Option<El> {
    (t.screen && !t.local).then(|| {
        let key = t.key.clone();
        let on = s.pen.as_ref() == Some(&t.key);
        tile_button(&format!("pen-{}", t.key), if on { "Stop drawing" } else { "Draw on their screen" }, &ic::PEN, on)
            .on_press(move |s: &mut State| s.pen = if s.pen.as_ref() == Some(&key) { None } else { Some(key.clone()) })
    })
}

/// Strokes over a shared screen, in the video's own picture (letterboxed like the video), plus
/// the drawing pad while the pen is on.
fn ink_layer(s: &State, t: &crate::call::Tile) -> Vec<El> {
    if !t.screen {
        return vec![];
    }
    let size = t.meter.size();
    let mut out: Vec<El> = s.ink.iter().filter(|k| k.target == t.identity).map(|k| {
        let (pts, color) = (k.pts.clone(), k.color);
        rune::canvas_with(move |[w, h], _| {
            let [x0, y0, cw, ch] = crate::ink::fit(w, h, size);
            let mut p: Vec<[f32; 2]> = pts.iter().map(|&[x, y]| [x0 + x * cw, y0 + y * ch]).collect();
            if p.len() == 1 {
                p.push([p[0][0] + 0.1, p[0][1]]);
            }
            rune::Shape::new().stroke(p, crate::overlay::stroke_width(cw), color)
        })
        .key(format!("ink-{}-{}", t.key, k.key))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .transition(Transition::opacity())
    }).collect();
    if s.pen.as_ref() == Some(&t.key) {
        let target = t.identity.clone();
        out.push(el().key(format!("pad-{}", t.key)).absolute(0.0, 0.0).w_full().h_full().hit().cursor(rune::Cursor::Crosshair)
            .on_drag(move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| crate::ink::drag(s, &target, size, d)));
    }
    out
}

fn vtile(s: &State, t: &crate::call::Tile) -> El {
    let speaking = s.call.speaking.contains(&t.identity);
    let key = t.key.clone();
    let focused = s.stage.as_ref() == Some(&t.key);
    let quality = t.screen.then(|| s.call.quality.get(&t.key).cloned().unwrap_or_else(|| "…".into()));
    let fk = t.key.clone();
    el().key(format!("tile-{}", t.key))
        .h_full()
        .min_h(0.0)
        .radius(12.0)
        .fill(rgb(0x000000))
        .border(2.0, if speaking { rgb(0xF2F2F2) } else { rgb(0x262626) })
        .clip_rounded(12.0)
        .native_surface(&t.surface, if t.screen || t.low.is_some() { SurfaceFit::Fit } else { SurfaceFit::Fill })
        .matched(format!("tile-{}", t.key))
        .hit()
        .role("button")
        .label(if focused { "Back to all videos".to_owned() } else { format!("Focus {}", t.name) })
        .press_scale(0.985)
        .press_motion(SNAP, POP)
        .motion(GLIDE)
        .on_press(move |s: &mut State| s.stage = if s.stage.as_ref() == Some(&key) { None } else { Some(key.clone()) })
        .children(ink_layer(s, t))
        .children(quality.map(|q| tag(q, false).key(format!("q-{}", t.key)).pin(None, Some(8.0), Some(8.0), None)))
        .child(row().pin(Some(8.0), None, None, Some(8.0)).gap(6.0)
            .child(tag(if t.local { format!("{} (you)", t.name) } else { t.name.clone() }, true))
            .children(t.screen.then(|| tag("SCREEN".into(), false))))
        .child(row().pin(None, None, Some(8.0), Some(8.0)).gap(6.0)
            .children(pen_button(s, t))
            .child(tile_button(&format!("full-{}", t.key), "Full screen", &ic::EXPAND, false).on_press_tx(move |s: &mut State, tx| {
                s.full = Some(fk.clone());
                tx.set_full_screen(true);
            })))
        .transition(Transition::scale(0.92))
}

// ---------- bar ----------

fn face(s: &State, m: &VoiceMember) -> El {
    let speaking = !m.bot && s.call.speaking.contains(&format!("u{}", m.user_id));
    let ink = rgb(0x111111);
    let f = el().size(30.0, 30.0).radius(15.0).center()
        .border(if speaking { 2.0 } else { 0.0 }, ink)
        .box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: if speaking { 4.0 } else { 0.0 }, color: ink.alpha(0.22), inset: false })
        .motion(POP)
        .child(ball(&m.color, 30.0).absolute(0.0, 0.0))
        .children(m.bot.then(|| icon(&ic::MUSIC, 13.0).color(rgb(0xFFFFFF))));
    let muted = m.muted || m.deafened;
    let tip = if m.bot { "music-bot".to_owned() } else { format!("{}{}", m.name, if muted { " (muted)" } else { "" }) };
    el().key(format!("face-{}-{}", m.user_id, m.bot)).help(tip).child(f)
        .children(muted.then(|| el().absolute(19.0, 19.0).size(13.0, 13.0).radius(6.5).center().fill(rgb(0xB8473C)).child(icon(&ic::MIC_OFF, 8.0).color(rgb(0xFFFFFF)))))
        .transition(Transition::scale(0.6))
}

/// The music-bot's level for this listener only: a speaker key and five steps.
fn music_level(s: &State) -> El {
    let ink = rgb(0x111111);
    let v = s.cfg.music_volume;
    let level = (v * 5.0).round() as usize;
    row().key("music-level").h(44.0).px(6.0).gap(3.0).center_y().radius(12.0).help(format!("music-bot volume · {}%", (v * 100.0).round()))
        .child(el().key("music-mute").role("button").label(if v > 0.0 { "Mute music-bot" } else { "Unmute music-bot" }).hit().size(26.0, 30.0).center()
            .press_scale(0.88).press_motion(SNAP, POP)
            .child(icon(if v > 0.0 { &ic::VOLUME } else { &ic::VOLUME_X }, 15.0).color(ink))
            .on_press(|s: &mut State| crate::set_music_volume(s, if s.cfg.music_volume > 0.0 { 0.0 } else { 0.8 })))
        .children((1..=5).map(|i| {
            let on = i <= level;
            el().key(format!("music-step-{i}")).role("button").label(format!("music-bot volume {}%", i * 20)).hit().w(9.0).h(30.0).items_center().justify_end()
                .press_scale(0.85).press_motion(SNAP, POP)
                .child(el().w(5.0).h(8.0 + 3.5 * i as f32).radius(2.5).fill(if on { ink } else { ink.alpha(0.18) })
                    .box_shadow(Shadow { x: 0.0, y: 1.0, blur: 0.0, spread: 0.0, color: rgb(0xFFFFFF).alpha(0.6), inset: false }).motion(SNAP))
                .on_press(move |s: &mut State| crate::set_music_volume(s, i as f32 / 5.0))
        }))
        .transition(Transition::scale(0.8))
}

fn bar(s: &State) -> El {
    let c = &s.call;
    let ink = rgb(0x111111);
    let room = s.channels.iter().find(|c| c.kind == "voice").map(|c| c.id);
    let members = room.and_then(|id| s.voice.get(&id)).cloned().unwrap_or_default();
    let faces = row().key("faces").gap(4.0).center_y().children(members.iter().take(6).map(|m| face(s, m)))
        .children((members.len() > 6).then(|| text(format!("+{}", members.len() - 6)).font(mono(11.0, 700.0)).color(ink)));
    let groove = || el().w(1.5).h(30.0).radius(1.0).fill(ink.alpha(0.22)).border_sides([0.0, 1.0, 0.0, 0.0], rgb(0xFFFFFF).alpha(0.6));
    let keys = match (c.channel, room) {
        (Some(_), _) => {
            let screen_on = c.screen.is_some();
            let music_on = c.music.is_some();
            row().key("call-keys").gap(6.0).center_y()
                .child(key_button("k-mic", if c.muted { "Unmute" } else { "Mute" }, if c.muted || c.deafened { &ic::MIC_OFF } else { &ic::MIC }, c.muted || c.deafened, false).on_press(|s: &mut State| crate::toggle_mute(s)))
                .child(key_button("k-deaf", if c.deafened { "Undeafen" } else { "Deafen" }, if c.deafened { &ic::DEAF } else { &ic::HEADPHONES }, c.deafened, false).on_press(|s: &mut State| crate::toggle_deafen(s)))
                .child(key_button("k-cam", if c.camera { "Stop camera" } else { "Camera" }, &ic::VIDEO, c.camera, false).on_press(|s: &mut State| crate::toggle_camera(s)))
                .child(key_button("k-screen", &c.screen.as_ref().map_or("Share screen".to_owned(), |l| format!("Stop sharing · {l}")), &ic::SCREEN, screen_on, false).on_press(|s: &mut State| crate::open_screen_picker(s)))
                .child(key_button("k-music", &c.music.as_ref().map_or("Share music".to_owned(), |l| format!("Stop music · {l}")), &ic::MUSIC, music_on, false).on_press(|s: &mut State| crate::open_music_picker(s)))
                .child(key_button("k-leave", "Leave call", &ic::LEAVE, false, true).on_press(|s: &mut State| crate::leave_call(s)))
                .transition(Transition::offset(12.0, 0.0))
        }
        (None, Some(id)) => {
            let joining = c.joining.is_some();
            row().key("join").role("button").label("Join voice").focusable(true).hit().h(44.0).px(16.0).gap(8.0).center_y().radius(22.0)
                .border(1.0, ink.alpha(0.6)).box_shadow(Shadow { x: 0.0, y: 1.0, blur: 0.0, spread: 0.5, color: rgb(0xFFFFFF).alpha(0.55), inset: false })
                .hover_brightness(1.08).press_scale(0.95).press_motion(SNAP, POP)
                .child(rune::effect(crate::fx::KEY).absolute(0.0, 0.0).w_full().h_full().radius(22.0))
                .child(engraved(&ic::VOLUME, 17.0, false))
                .child(engraved_text(if joining { "Joining…" } else { "Join voice" }, font(14.0, 700.0), false))
                .on_press_tx(move |s: &mut State, tx| crate::join(s, id, tx))
                .transition(Transition::offset(-12.0, 0.0))
        }
        _ => el(),
    };
    let strip = ui::chrome(row().key("bar").w_full().max_w(940.0).h(68.0).px(8.0).gap(10.0).center_y().animate_layout().motion(GLIDE), 34.0)
        .child(chrome_fill(34.0))
        .child(composer(s))
        .child(groove())
        .children((!members.is_empty()).then(|| faces))
        .children(members.iter().any(|m| m.bot && m.user_id != -s.me_id()).then(|| music_level(s)))
        .child(keys)
        .child(groove())
        .child(key_button("k-settings", "Settings", &ic::GEAR, false, false).on_press(crate::open_settings));
    col().key("bar-wrap").w_full().px(28.0).pb(10.0).gap(10.0).items_center()
        .children(chips(s).map(|c| row().key("chips-row").w_full().max_w(940.0).gap(10.0).child(c).child(spacer()).transition(Transition::offset(0.0, 8.0))))
        .child(strip)
}

// ---------- modals ----------

fn modal(s: &State) -> Option<El> {
    let card = match s.modal {
        Modal::None => return None,
        Modal::Settings => settings(s),
        Modal::Screen => screen_picker(s),
        Modal::Music => music_picker(s),
    };
    Some(
        col().key("scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(INK().alpha(0.28)).backdrop_blur(4.0)
            .modal(true, |s: &mut State| s.modal = Modal::None)
            .on_escape(|s: &mut State, _| s.modal = Modal::None)
            .child(card)
            .transition(Transition::opacity()),
    )
}

fn sheet(key: &str, title: &str, sub: &str, w: f32) -> El {
    slab(col().key(key).w(w).max_h(640.0).padding(26.0).gap(18.0), 20.0, 6.0)
        .child(row().w_full().center_y()
            .child(col().gap(4.0).grow(1.0).child(text(title).font(serif(28.0, 650.0)).color(INK())).child(text(sub).font(font(13.5, 450.0)).color(MUTED()).wrap().w_full()))
            .child(icon_button("modal-close", "Close", &ic::X).on_press(|s: &mut State| s.modal = Modal::None)))
        .transition(Transition::scale(0.95).springs(rune::SpringPair::new(POP, SNAP)))
}

fn choice(key: String, label: &str, sub: Option<&str>, on: bool, i: Option<&'static rune::Icon>) -> El {
    row().key(key).role("radio").checked(on).focusable(true).hit().w_full().min_h(42.0).px(12.0).py(8.0).gap(10.0).center_y().radius(10.0)
        .fill(if on { INK() } else { IVORY() })
        .border(2.0, INK())
        .hover_brightness(if on { 1.0 } else { 0.97 })
        .press_scale(0.985)
        .motion(SNAP)
        .children(i.map(|i| icon(i, 16.0).color(if on { IVORY().alpha(0.7) } else { INK() })))
        .child(col().grow(1.0).shrink().gap(1.0)
            .child(text(label.to_owned()).font(font(13.5, 650.0)).color(if on { IVORY() } else { INK() }).truncate())
            .children(sub.map(|t| text(t.to_owned()).font(mono(10.0, 500.0)).color(if on { IVORY().alpha(0.6) } else { MUTED() }).truncate())))
        .children(on.then(|| icon(&ic::CHECK, 16.0).color(IVORY())))
}

fn dropdown(s: &State, key: &'static str, label: &str, i: &'static rune::Icon, items: &[(String, String)], current: Option<&String>, pick: fn(&mut State, String)) -> El {
    let open = s.menu == Some(key);
    let selected = current.and_then(|c| items.iter().find(|(id, _)| id == c)).or(items.first());
    let name = selected.map_or("None found".to_owned(), |(_, n)| n.clone());
    let head = row().key(format!("{key}-head")).role("button").label(label).focusable(true).hit().w_full().h(44.0).px(12.0).gap(10.0).center_y().radius(11.0)
        .fill(IVORY()).border(2.0, INK()).box_shadow(hard(if open { 0.0 } else { 3.0 })).offset(if open { 3.0 } else { 0.0 }, if open { 3.0 } else { 0.0 })
        .press_motion(SNAP, POP).motion(SNAP)
        .child(icon(i, 16.0).color(INK()))
        .child(text(name).font(font(13.5, 650.0)).color(INK()).grow(1.0).shrink().truncate())
        .child(icon(&ic::CHEVRON, 16.0).color(MUTED()).rotate(if open { std::f32::consts::PI } else { 0.0 }).motion(SNAP))
        .on_press(move |s: &mut State| s.menu = if s.menu == Some(key) { None } else { Some(key) });
    let list = open.then(|| {
        let sel = selected.map(|(id, _)| id.clone());
        col().key(format!("{key}-list")).w_full().padding(4.0).gap(2.0).radius(11.0).fill(IVORY()).border(2.0, INK())
            .children(items.iter().map(|(id, n)| {
                let on = sel.as_ref() == Some(id);
                let id2 = id.clone();
                row().key(format!("{key}-{id}")).role("radio").checked(on).focusable(true).hit().w_full().h(36.0).px(10.0).gap(8.0).center_y().radius(8.0)
                    .fill(if on { INK() } else { INK().alpha(0.0) }).hover_fill(if on { INK() } else { INK().alpha(0.06) }).motion(SNAP)
                    .child(text(n.clone()).font(font(13.0, if on { 650.0 } else { 500.0 })).color(if on { IVORY() } else { INK() }).grow(1.0).shrink().truncate())
                    .children(on.then(|| icon(&ic::CHECK, 14.0).color(IVORY())))
                    .on_press(move |s: &mut State| {
                        pick(s, id2.clone());
                        s.menu = None;
                    })
            }))
            .transition(Transition::offset(0.0, -8.0))
    });
    col().key(key).w_full().gap(6.0).child(label_caps(label)).child(head).children(list)
}

fn settings(s: &State) -> El {
    let body = if s.settings_tab == 1 { performance(s) } else { general(s) };
    sheet("settings", "Settings", "How you look, what you talk into and listen through, and what the app is using.", 460.0)
        .child(segmented("settings-tab", ["General".to_owned(), "Performance".to_owned()], s.settings_tab, crate::settings_tab))
        .child(col().key("settings-scroll").w_full().max_h(470.0).scroll(ScrollSpec { stick_bottom: false }).child(body))
}

fn general(s: &State) -> El {
    col().key("settings-body").w_full().gap(18.0)
            .child(col().gap(8.0).child(label_caps("Appearance")).child(segmented("theme", ["Light".to_owned(), "Dark".to_owned()], s.cfg.dark as usize, |s, i| {
                s.cfg.dark = i == 1;
                crate::ui::set_dark(s.cfg.dark);
                s.cfg.save();
                s.shimmer();
            })))
            .child(col().gap(8.0).child(label_caps("Your chrome")).child(tints(s)))
            .child(col().gap(8.0).child(label_caps("Low data mode"))
                .child(segmented("low", ["Off".to_owned(), "Dither".to_owned(), "Diffuse".to_owned(), "Handheld".to_owned()], s.cfg.low, crate::set_low))
                .child(text("Your camera goes out as a tiny 160×90 gray picture, a few dozen kbit/s, and everyone sees it as retro pixels.").font(font(12.5, 450.0)).color(MUTED()).wrap().w_full()))
            .child(col().gap(8.0).child(label_caps("Noise suppression"))
                .child(segmented("denoise", ["Off".to_owned(), "On".to_owned()], s.cfg.denoise as usize, crate::set_denoise))
                .child(text("Cleans fans, hum and keyboard noise out of your mic on this Mac before it's sent. Your voice stays untouched.").font(font(12.5, 450.0)).color(MUTED()).wrap().w_full()))
            .child(dropdown(s, "mic", "Microphone", &ic::MIC, &s.mics, s.cfg.mic.as_ref(), |s, id| {
                s.cfg.mic = Some(id.clone());
                s.cfg.save();
                crate::call::send(crate::call::Cmd::Mic(id));
            }))
            .child(dropdown(s, "spk", "Speaker", &ic::VOLUME, &s.speakers, s.cfg.speaker.as_ref(), |s, id| {
                s.cfg.speaker = Some(id.clone());
                s.cfg.save();
                crate::call::send(crate::call::Cmd::Speaker(id));
            }))
            .child(row().w_full().pt(4.0).child(spacer()).child(button("logout", "Sign out", Tone::Paper).h(36.0).on_press_tx(|s: &mut State, tx| {
                s.modal = Modal::None;
                crate::logout(s, tx);
            })))
}

/// A live figure with a sparkline of its last minute.
fn stat(key: &str, label: &str, value: String, sub: Option<String>, history: Vec<f32>) -> El {
    let max = history.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
    let n = history.len();
    let line = INK();
    col().key(key).w(0.0).grow(1.0).min_w(180.0).padding(12.0).gap(4.0).radius(12.0).fill(IVORY()).border(2.0, INK()).box_shadow(hard(2.0))
        .child(label_caps(label))
        .child(text(value).font(font(20.0, 650.0)).color(INK()))
        .child(text(sub.unwrap_or_default()).font(mono(10.0, 500.0)).color(MUTED()).truncate())
        .child(rune::canvas_with(move |[w, h], _| {
            if n < 2 {
                return rune::Shape::new();
            }
            let pts: Vec<[f32; 2]> = history.iter().enumerate().map(|(i, v)| [i as f32 / (crate::perf::HISTORY - 1) as f32 * w, h - v / max * (h - 2.0) - 1.0]).collect();
            rune::Shape::new().stroke(pts, 1.5, line)
        }).w_full().h(30.0))
}

fn performance(s: &State) -> El {
    let p = &s.perf;
    let Some(now) = p.last() else {
        return col().key("perf").w_full().py(40.0).center().child(text("Measuring…").font(font(14.0, 500.0)).color(FAINT()));
    };
    let mb = |b: u64| format!("{:.0} MB", b as f64 / 1048576.0);
    let hist = |f: fn(&crate::perf::Sample) -> f32| p.iter().map(f).collect::<Vec<f32>>();
    let peak = p.iter().map(|x| x.ram).max().unwrap_or(0);
    let mut cards = vec![
        stat("perf-ram", "Memory", mb(now.ram), Some(format!("peak this minute {}", mb(peak))), hist(|x| x.ram as f32)),
        stat("perf-cpu", "CPU", format!("{:.0}%", now.cpu), Some("of one core".into()), hist(|x| x.cpu)),
        stat("perf-gpu", "GPU (whole Mac)", now.gpu.map_or("—".into(), |g| format!("{g:.0}%")), now.gpu_mem.map(|m| format!("{} in use", mb(m))), hist(|x| x.gpu.unwrap_or(0.0))),
    ];
    match &now.net {
        Some(n) => {
            cards.push(stat("perf-up", "Upload", format!("{:.0} kbit/s", now.up_kbps), Some(format!("{} sent", mb(n.sent))), hist(|x| x.up_kbps)));
            cards.push(stat("perf-down", "Download", format!("{:.0} kbit/s", now.down_kbps), Some(format!("{} received", mb(n.received))), hist(|x| x.down_kbps)));
            cards.push(stat("perf-lat", "Latency", n.rtt_ms.map_or("—".into(), |r| format!("{r:.0} ms")), Some(n.audio_buffer_ms.map_or("round trip".into(), |b| format!("round trip · audio buffer {b:.0} ms"))),
                hist(|x| x.net.as_ref().and_then(|n| n.rtt_ms).unwrap_or(0.0) as f32)));
        }
        None => cards.push(stat("perf-net", "Network", "—".into(), Some("join a call to see it".into()), vec![])),
    }
    let videos = s.call.tiles.iter().map(|t| format!("{}{}: {}", t.name, if t.screen { " screen" } else { "" }, s.call.quality.get(&t.key).cloned().unwrap_or_default())).collect::<Vec<_>>();
    col().key("perf").w_full().gap(12.0)
        .child(row().w_full().gap(10.0).flex_wrap().children(cards))
        .children((!videos.is_empty()).then(|| col().gap(4.0).child(label_caps("Videos")).children(videos.into_iter().map(|v| text(v).font(mono(11.0, 500.0)).color(INK())))))
        .child(row().w_full().pt(4.0).gap(10.0).center_y()
            .child(text("Sampled once a second, only while this tab is open.").font(font(12.0, 450.0)).color(MUTED()).grow(1.0).shrink().wrap())
            .child(button("mem-report", "Save memory report", Tone::Paper).h(36.0).on_press(crate::perf::save_report)))
}

pub const TINTS: [(&str, &str); 8] = [
    ("#e9ecf0", "Silver"),
    ("#e8c27a", "Gold"),
    ("#e9a2a0", "Rose"),
    ("#e0574b", "Ember"),
    ("#5fc49a", "Jade"),
    ("#8ec5ff", "Ice"),
    ("#a78bfa", "Violet"),
    ("#6b7078", "Graphite"),
];

fn tints(s: &State) -> El {
    let mine = s.me.as_ref().map(|u| u.color.to_lowercase()).unwrap_or_default();
    row().key("tints").w_full().gap(10.0).center_y().children(TINTS.iter().map(|&(hex, name)| {
        let on = mine == hex;
        el().key(format!("tint-{}", &hex[1..])).role("radio").label(name).help(name).checked(on).focusable(true).hit()
            .size(38.0, 38.0).radius(19.0).center()
            .border(2.0, if on { INK() } else { INK().alpha(0.0) })
            .press_scale(0.88).press_motion(SNAP, POP).motion(SNAP)
            .child(ball(hex, 30.0))
            .on_press(move |s: &mut State| crate::set_tint(s, hex))
    }))
}

fn segmented<const N: usize>(key: &str, labels: [String; N], at: usize, set: fn(&mut State, usize)) -> El {
    let k = key.to_owned();
    row().key(key).w_full().h(38.0).padding(3.0).gap(3.0).radius(11.0).fill(PAPER()).border(2.0, INK()).children(labels.into_iter().enumerate().map(move |(i, l)| {
        let on = i == at;
        el().key(format!("{k}-{i}")).role("radio").checked(on).focusable(true).hit().grow(1.0).h_full().center().radius(8.0)
            .children(on.then(|| el().key(format!("{k}-thumb")).absolute(0.0, 0.0).w_full().h_full().radius(8.0).fill(INK()).matched(format!("{k}-thumb")).matched_in_place()))
            .child(text(l).font(mono(11.5, 650.0)).color(if on { IVORY() } else { INK() }))
            .on_press(move |s: &mut State| set(s, i))
    }))
}

fn screen_picker(s: &State) -> El {
    let list: El = match &s.sources {
        Err(e) => permission_help(e),
        Ok(v) if v.is_empty() => text("Looking for screens and windows…").font(font(13.5, 500.0)).color(FAINT()),
        Ok(v) => col().gap(6.0).w_full().children(v.iter().enumerate().map(|(i, src)| {
            let sub = format!("{}{} × {}", if src.app.is_empty() { String::new() } else { format!("{} · ", src.app) }, src.size.0, src.size.1);
            choice(format!("src-{i}"), &src.title, Some(&sub), s.pick == Some(i), Some(if src.window { &ic::CHAT } else { &ic::SCREEN }))
                .on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("screen-picker", "Share your screen", "Choose a screen or window. Hardware-encoded H.264, straight from the GPU.", 600.0)
        .child(col().key("src-list").w_full().h(300.0).scroll(ScrollSpec { stick_bottom: false }).child(list))
        .child(row().w_full().gap(14.0)
            .child(col().grow(1.0).gap(8.0).child(label_caps("Resolution")).child(segmented("res", RESOLUTIONS.map(|r| r.0.to_owned()), s.cfg.res, |s, i| s.cfg.res = i)))
            .child(col().grow(1.0).gap(8.0).child(label_caps("Frame rate")).child(segmented("fps", FRAMERATES.map(|f| f.to_string()), s.cfg.fps, |s, i| s.cfg.fps = i))))
        .child(row().w_full().gap(10.0).child(spacer())
            .child(button("screen-cancel", "Cancel", Tone::Ghost).on_press(|s: &mut State| s.modal = Modal::None))
            .child(button("screen-go", "Start sharing", Tone::Clay).disabled(s.pick.is_none()).opacity(if s.pick.is_none() { 0.4 } else { 1.0 }).on_press(|s: &mut State| crate::start_screen(s))))
}

fn permission_help(e: &str) -> El {
    col().key("perm").w_full().gap(12.0)
        .child(text(e.to_owned()).font(font(13.5, 550.0)).color(RED()).wrap().w_full())
        .child(text("If Muhabbet already looks switched on there, remove it with the − button, add it again, then reopen.").font(font(12.5, 450.0)).color(MUTED()).wrap().w_full())
        .child(row().gap(10.0)
            .child(button("open-privacy", "Open Privacy settings", Tone::Paper).on_press_tx(|_: &mut State, tx| {
                let _ = tx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
            }))
            .child(button("relaunch", "Reopen Muhabbet", Tone::Paper).on_press(|_: &mut State| crate::relaunch())))
}

fn music_picker(s: &State) -> El {
    let list: El = match &s.apps {
        Err(e) => permission_help(e),
        Ok(v) if v.is_empty() => text("Looking for apps…").font(font(13.5, 500.0)).color(FAINT()),
        Ok(v) => col().gap(6.0).w_full().children(v.iter().enumerate().map(|(i, a)| {
            choice(format!("app-{i}"), &a.name, None, s.pick == Some(i), Some(&ic::MUSIC)).on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("music-picker", "Share music", "Only this app's sound goes out, in stereo, as a separate “music-bot” in the call.", 460.0)
        .child(col().key("app-list").w_full().h(300.0).scroll(ScrollSpec { stick_bottom: false }).child(list))
        .child(row().w_full().gap(10.0).child(spacer())
            .child(button("music-cancel", "Cancel", Tone::Ghost).on_press(|s: &mut State| s.modal = Modal::None))
            .child(button("music-go", "Start music-bot", Tone::Olive).disabled(s.pick.is_none()).on_press_tx(crate::start_music)))
}

fn toast(msg: &str, seq: u64) -> El {
    col().key("toast-layer").absolute(0.0, 0.0).w_full().h_full().items_center().justify_end().pb(28.0)
        .child(row().key(format!("toast-{seq}")).h(42.0).px(18.0).center().radius(21.0).fill(INK()).border(2.0, INK()).box_shadow(hard(3.0))
            .child(text(msg.to_owned()).font(font(13.5, 600.0)).color(IVORY()))
            .transition(Transition::offset(0.0, 30.0).springs(rune::SpringPair::new(POP, SNAP))))
}
