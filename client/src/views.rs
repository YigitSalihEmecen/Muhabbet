use rune::text::{Link, Span};
use rune::{Cx, Drag, El, FileDialogOptions, Phase, ScrollSpec, SurfaceFit, TextStyle, Transition, Tx, col, el, icon, row, text, text_input};

use crate::api::{self, Message, VoiceMember};
use crate::call::Tile;
use crate::ui::{self, *};
use std::collections::HashSet;

use crate::{FRAMERATES, Modal, RESOLUTIONS, Screen, State, UploadState};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    ui::set_video(!s.call.tiles.is_empty());
    let body = match s.screen {
        Screen::Boot => boot(),
        Screen::Login => login(s),
        Screen::Main => shell(s, cx.window_size()),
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
    col().key("boot").w_full().h_full().center().window_drag().child(logo(64.0)).transition(Transition::opacity())
}

fn caption(t: impl Into<String>) -> El {
    text(t.into()).font(font(12.0, 400.0)).color(SECONDARY()).wrap().w_full()
}

fn tnum(size: f32, weight: f32) -> TextStyle {
    TextStyle { features: "'tnum' 1", ..font(size, weight) }
}

// ---------- login ----------

fn field(key: &str, label: &str, edit: &rune::TextEdit, secure: bool, on: fn(&mut State) -> &mut rune::TextEdit) -> El {
    let input = text_input(edit, font(14.0, 400.0))
        .key(key)
        .label(label)
        .placeholder(label, TERTIARY())
        .color(LABEL())
        .w_full()
        .h(38.0)
        .px(12.0)
        .radius(10.0)
        .continuous_corners()
        .fill(tint(0.05))
        .border(1.0, tint(0.07))
        .on_edit(on)
        .on_submit(|s: &mut State, tx: &mut Tx| crate::submit_login(s, tx));
    if secure { input.secure() } else { input }
}

fn login(s: &State) -> El {
    let l = &s.login;
    let title = col()
        .gap(6.0)
        .items_center()
        .child(logo(68.0))
        .child(text("Muhabbet").font(font(24.0, 700.0)).color(LABEL()).mt(10.0))
        .child(text(if l.signup { "Create an account with your invite code." } else { "Sign in to pick up where you left off." }).font(font(13.0, 400.0)).color(SECONDARY()));
    let mut form = col()
        .gap(10.0)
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
        row().key("login-err").w_full().px(12.0).py(9.0).radius(10.0).continuous_corners().fill(RED().alpha(0.12))
            .child(text(e.clone()).font(font(12.5, 500.0)).color(RED()).wrap().w_full())
            .transition(Transition::scale(0.97))
    });
    let go = button("login-go", if l.busy { "One sec…" } else if l.signup { "Create Account" } else { "Sign In" }, Tone::Primary)
        .w_full()
        .h(38.0)
        .radius(19.0)
        .disabled(l.busy)
        .on_press_tx(crate::submit_login);
    let link = |key: &str, label: &str| text(label.to_owned()).key(key).role("button").focusable(true).hit().font(font(12.5, 590.0)).color(ACCENT());
    let switch = row()
        .gap(5.0)
        .center()
        .w_full()
        .child(text(if l.signup { "Have an account?" } else { "New here?" }).font(font(12.5, 400.0)).color(SECONDARY()))
        .child(link("login-switch", if l.signup { "Sign in" } else { "Create an account" }).on_press(|s: &mut State| {
            s.login.signup = !s.login.signup;
            s.login.error = None;
        }));
    let server = text(if l.show_server { "Hide server" } else { "Server settings" })
        .key("login-server-toggle")
        .role("button")
        .focusable(true)
        .hit()
        .font(font(11.5, 500.0))
        .color(TERTIARY())
        .on_press(|s: &mut State| s.login.show_server = !s.login.show_server);
    let card = glass(col().key("login-card").w(372.0).px(32.0).pt(34.0).pb(24.0).gap(20.0).items_center(), 26.0)
        .child(title)
        .child(form)
        .children(err)
        .child(go)
        .child(col().w_full().gap(10.0).items_center().child(switch).child(server))
        .transition(Transition::scale(0.96))
        .motion(GLIDE);
    col().key("login").w_full().h_full().center().window_drag().child(card)
}

// ---------- main shell ----------

fn shell(s: &State, win: (f32, f32)) -> El {
    if let Some(t) = s.full.as_ref().and_then(|k| s.call.tiles.iter().find(|t| &t.key == k)) {
        return full(s, t, win);
    }
    let stage = s.chat_hidden && !s.call.tiles.is_empty();
    let split = row().key("split").w_full().h(0.0).grow(1.0).min_h(0.0).gap(10.0).animate_layout()
        .children((!stage).then(|| center(s)))
        .children((!s.call.tiles.is_empty()).then(|| wall(s)));
    // With the sidebar gone the toolbar starts under the window's traffic lights.
    let content = col().key("content").w(0.0).grow(1.0).h_full().min_w(0.0).pr(8.0).child(el().w_full().pl(if stage { 68.0 } else { 0.0 }).child(toolbar(s))).child(split);
    row().key("shell").w_full().h_full().pl(8.0).py(8.0).gap(8.0).animate_layout().children((!stage).then(|| sidebar(s))).child(content).transition(Transition::opacity())
}

fn member_of<'a>(s: &'a State, identity: &str) -> Option<&'a VoiceMember> {
    s.voice.values().flatten().find(|m| !m.bot && format!("u{}", m.user_id) == identity)
}

// ---------- sidebar ----------

fn side_row(key: String, i: &'static rune::Icon, label: &str, selected: bool) -> El {
    row().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .continuous_corners()
        .fill(if selected { tint(0.075) } else { tint(0.0) })
        .hover_fill(tint(if selected { 0.075 } else { 0.04 }))
        .press_scale(0.98)
        .motion(SNAP)
        .child(icon(i, 15.0).color(if selected { ACCENT() } else { SECONDARY() }))
        .child(text(label.to_owned()).font(font(13.0, if selected { 590.0 } else { 500.0 })).color(LABEL()).grow(1.0).shrink().truncate())
}

fn sidebar(s: &State) -> El {
    let mut list = col().key("side-list").w_full().gap(2.0).pb(8.0).child(heading("Channels").ml(8.0).mb(4.0));
    for c in s.channels.iter().filter(|c| c.kind == "text") {
        let id = c.id;
        list = list.child(side_row(format!("ch-{id}"), &ic::HASH, &c.name, s.current == id).on_press_tx(move |s: &mut State, tx| crate::open_channel(s, id, tx)));
    }
    list = list.child(heading("Voice").ml(8.0).mt(14.0).mb(4.0));
    for c in s.channels.iter().filter(|c| c.kind == "voice") {
        let id = c.id;
        let connected = s.call.channel == Some(id);
        let status = if connected {
            Some(el().size(7.0, 7.0).radius(3.5).fill(GREEN()))
        } else {
            (s.call.joining == Some(id)).then(|| el().child(text("Joining…").font(font(11.0, 500.0)).color(TERTIARY())))
        };
        list = list
            .child(side_row(format!("voice-{id}"), &ic::VOLUME, &c.name, connected).children(status).on_press_tx(move |s: &mut State, tx| crate::join(s, id, tx)))
            .children(s.voice.get(&id).into_iter().flatten().map(|m| member(s, m)));
    }
    let online = &s.online;
    list = list.child(heading(&format!("Online — {}", online.len())).ml(8.0).mt(14.0).mb(4.0)).children(online.iter().map(|u| {
        row().key(format!("online-{}", u.id)).w_full().h(30.0).px(8.0).gap(9.0).center_y()
            .child(ball(&u.color, 20.0))
            .child(text(u.name.clone()).font(font(13.0, 500.0)).color(SECONDARY()).grow(1.0).shrink().truncate())
            .transition(Transition::opacity())
    }));
    let scroll = col().key("side-scroll").w_full().h(0.0).grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(12.0).child(list);
    glass(col().key("sidebar").w(236.0).h_full().px(8.0).pb(8.0), 18.0)
        .child(el().key("side-drag").w_full().h(46.0).window_drag())
        .child(scroll)
        .child(me_card(s))
}

fn me_card(s: &State) -> El {
    let (name, color) = s.me.as_ref().map_or((String::new(), String::new()), |u| (u.name.clone(), u.color.clone()));
    let (status, dot) = if s.call.channel.is_some() { ("In voice", GREEN()) } else { ("Online", TERTIARY()) };
    row().key("me").w_full().h(48.0).pl(8.0).pr(6.0).gap(10.0).center_y().radius(12.0).continuous_corners().fill(tint(0.045))
        .child(ball(&color, 30.0))
        .child(col().grow(1.0).shrink().gap(1.0)
            .child(text(name).font(font(13.0, 600.0)).color(LABEL()).truncate())
            .child(row().gap(5.0).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(dot)).child(text(status).font(font(11.0, 450.0)).color(SECONDARY()))))
        .child(icon_button("k-settings", "Settings", &ic::GEAR, 30.0).on_press(crate::open_settings))
}

fn member(s: &State, m: &VoiceMember) -> El {
    let identity = if m.claude { format!("claude-u{}", -m.user_id - 1_000_000) } else { format!("u{}", m.user_id) };
    let mine = m.claude && -m.user_id - 1_000_000 == s.me_id();
    let speaking = (!m.bot || m.claude) && (s.call.speaking.contains(&identity) || (mine && s.call.claude_talking));
    let muted = m.muted || m.deafened;
    let music = m.bot && !m.claude;
    let label = if music { "music-bot".to_owned() } else { m.name.clone() };
    let tip = if music { label.clone() } else { format!("{}{}", m.name, if muted { " (muted)" } else { "" }) };
    let orb = el().size(22.0, 22.0).center()
        .child(el().absolute(-3.0, -3.0).size(28.0, 28.0).radius(14.0).border(2.0, GREEN().alpha(if speaking { 1.0 } else { 0.0 }))
            .box_shadow(rune::Shadow { x: 0.0, y: 0.0, blur: 8.0, spread: 0.0, color: GREEN().alpha(if speaking { 0.55 } else { 0.0 }), inset: false })
            .motion(POP))
        .child(ball(&m.color, 22.0).absolute(0.0, 0.0))
        .children((m.bot || m.claude).then(|| icon(if m.claude { &ic::SPARKLES } else { &ic::MUSIC }, 11.0).color(rgb(0xFFFFFF))));
    let mut r = row().key(format!("face-{}-{}", m.user_id, m.bot)).help(tip).w_full().h(30.0).pl(30.0).pr(6.0).gap(8.0).center_y()
        .child(orb)
        .child(text(label).font(font(12.5, if speaking { 600.0 } else { 500.0 })).color(if speaking { LABEL() } else { SECONDARY() }).grow(1.0).shrink().truncate());
    if music {
        r = r.children((m.user_id != -s.me_id()).then(|| music_level(s)));
    } else if m.claude {
    } else {
        r = r
            .children(m.screen.then(live_pill))
            .children(m.video.then(|| icon(&ic::VIDEO, 13.0).color(TERTIARY())))
            .children(muted.then(|| icon(if m.deafened { &ic::DEAF } else { &ic::MIC_OFF }, 13.0).color(RED())));
    }
    r.transition(Transition::offset(0.0, -6.0))
}

fn live_pill() -> El {
    row().h(16.0).px(5.0).center().radius(4.0).fill(RED()).child(text("LIVE").font(font(9.5, 750.0)).color(rgb(0xFFFFFF)))
}

/// The music-bot's level for this listener only: a speaker key and five steps.
fn music_level(s: &State) -> El {
    let v = s.cfg.music_volume;
    let level = (v * 5.0).round() as usize;
    row().key("music-level").h(24.0).gap(2.0).center_y().help(format!("music-bot volume · {}%", (v * 100.0).round()))
        .child(el().key("music-mute").role("button").label(if v > 0.0 { "Mute music-bot" } else { "Unmute music-bot" }).hit().size(20.0, 24.0).center()
            .press_scale(0.85).press_motion(SNAP, POP)
            .child(icon(if v > 0.0 { &ic::VOLUME } else { &ic::VOLUME_X }, 13.0).color(SECONDARY()))
            .on_press(|s: &mut State| crate::set_music_volume(s, if s.cfg.music_volume > 0.0 { 0.0 } else { 0.8 })))
        .children((1..=5).map(|i| {
            el().key(format!("music-step-{i}")).role("button").label(format!("music-bot volume {}%", i * 20)).hit().w(7.0).h(24.0).items_center().justify_center()
                .press_scale(0.85).press_motion(SNAP, POP)
                .child(el().w(4.0).h(5.0 + 2.0 * i as f32).radius(2.0).fill(if i <= level { ACCENT() } else { tint(0.14) }).motion(SNAP))
                .on_press(move |s: &mut State| crate::set_music_volume(s, i as f32 / 5.0))
        }))
        .transition(Transition::scale(0.8))
}

// ---------- toolbar ----------

fn toolbar(s: &State) -> El {
    let c = &s.call;
    let name = s.channels.iter().find(|ch| ch.id == s.current).map_or_else(String::new, |ch| ch.name.clone());
    let room = s.channels.iter().find(|c| c.kind == "voice").map(|c| c.id);
    let controls = match (c.channel, room) {
        (Some(_), _) => {
            let divider = || el().w(1.0).h(18.0).mx(3.0).fill(tint(0.1));
            Some(glass(row().key("call-keys").h(44.0).px(5.0).gap(2.0).center_y(), 22.0)
                .children((!c.tiles.is_empty()).then(|| key_button("k-chat", if s.chat_hidden { "Show chat" } else { "Hide chat" }, &ic::CHAT, if s.chat_hidden { Key::Off } else { Key::On }).on_press(|s: &mut State| s.chat_hidden = !s.chat_hidden)))
                .children((!c.tiles.is_empty()).then(divider))
                .child(key_button("k-mic", if c.muted { "Unmute" } else { "Mute" }, if c.muted || c.deafened { &ic::MIC_OFF } else { &ic::MIC }, if c.muted || c.deafened { Key::Alert } else { Key::Off }).on_press(|s: &mut State| crate::toggle_mute(s)))
                .child(key_button("k-deaf", if c.deafened { "Undeafen" } else { "Deafen" }, if c.deafened { &ic::DEAF } else { &ic::HEADPHONES }, if c.deafened { Key::Alert } else { Key::Off }).on_press(|s: &mut State| crate::toggle_deafen(s)))
                .child(divider())
                .child(key_button("k-cam", if c.camera { "Stop camera" } else { "Camera" }, &ic::VIDEO, if c.camera { Key::On } else { Key::Off }).on_press(|s: &mut State| crate::toggle_camera(s)))
                .child(key_button("k-screen", &c.screen.as_ref().map_or("Share screen".to_owned(), |l| format!("Stop sharing · {l}")), &ic::SCREEN, if c.screen.is_some() { Key::On } else { Key::Off }).on_press(|s: &mut State| crate::open_screen_picker(s)))
                .children(crate::claude_installed().then(|| {
                    let on = c.claude || s.claude_bridge.is_some();
                    key_button("k-claude", if on { "Take Claude out" } else { "Bring in Claude" }, &ic::SPARKLES, if on { Key::On } else { Key::Off }).on_press_tx(|s: &mut State, tx| crate::toggle_claude(s, tx))
                }))
                .child(key_button("k-music", &c.music.as_ref().map_or("Share music".to_owned(), |l| format!("Stop music · {l}")), &ic::MUSIC, if c.music.is_some() { Key::On } else { Key::Off }).on_press(|s: &mut State| crate::open_music_picker(s)))
                .child(divider())
                .child(key_button("k-leave", "Leave call", &ic::LEAVE, Key::Leave).on_press(|s: &mut State| crate::leave_call(s)))
                .transition(Transition::offset(12.0, 0.0)))
        }
        (None, Some(id)) => {
            let joining = c.joining.is_some();
            Some(glass(row().key("join").role("button").label("Join voice").focusable(true).hit().h(36.0).pl(12.0).pr(15.0).gap(7.0).center_y(), 18.0)
                .hover_fill(if is_dark() { rgb(0x3A3A3F).alpha(0.7) } else { rgb(0xFFFFFF).alpha(0.85) })
                .press_scale(0.96)
                .press_motion(SNAP, POP)
                .child(icon(&ic::VOLUME, 15.0).color(ACCENT()))
                .child(text(if joining { "Joining…" } else { "Join Voice" }).font(font(13.0, 590.0)).color(LABEL()))
                .on_press_tx(move |s: &mut State, tx| crate::join(s, id, tx))
                .transition(Transition::offset(-12.0, 0.0)))
        }
        _ => None,
    };
    row().key("chat-head").w_full().h(44.0).pl(10.0).mb(6.0).gap(8.0).center_y().window_drag()
        .child(icon(&ic::HASH, 17.0).color(TERTIARY()))
        .child(text(name).font(font(15.0, 650.0)).color(LABEL()).shrink().truncate())
        .child(spacer())
        .children(controls)
}

// ---------- center: chat ----------

fn center(s: &State) -> El {
    let typing = typing_line(&crate::typing_names(s));
    let dock_h = 72.0 + if s.uploads.is_empty() { 0.0 } else { 38.0 } + if typing.is_some() { 20.0 } else { 0.0 };
    let mut feed = col().key("feed").w_full().max_w(900.0).px(12.0).pt(4.0).pb(dock_h);
    match s.messages.get(&s.current) {
        None => feed = feed.child(row().w_full().py(60.0).center().child(text("Loading…").font(font(13.0, 500.0)).color(TERTIARY()))),
        Some(v) if v.is_empty() => {
            feed = feed.child(col().w_full().py(90.0).center().gap(8.0)
                .child(icon(&ic::CHAT, 34.0).color(TERTIARY()))
                .child(text("No messages yet").font(font(17.0, 650.0)).color(LABEL()).mt(4.0))
                .child(text("Say something, drop a file or paste a link.").font(font(13.0, 400.0)).color(SECONDARY())))
        }
        Some(v) => {
            if !s.oldest.contains(&s.current) {
                feed = feed.child(older(s.loading.contains(&s.current)));
            }
            let mut prev: Option<&Message> = None;
            for m in v {
                let grouped = prev.is_some_and(|p| p.author.id == m.author.id && m.created_at - p.created_at < 5 * 60 * 1000);
                feed = feed.child(message(s, m, !grouped));
                prev = Some(m);
            }
        }
    }
    let messages = col().key("messages").w_full().h_full().min_h(0.0).scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(16.0).child(feed);
    let dock = col().key("bar-wrap").pin(Some(0.0), None, Some(0.0), Some(0.0)).px(12.0).gap(8.0)
        .children(chips(s).map(|c| row().key("chips-row").w_full().max_w(876.0).child(c).transition(Transition::offset(0.0, 8.0))))
        .children(typing)
        .child(composer(s));
    let drop = s.drop_hover.then(|| {
        col().key("drop").pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0)).radius(18.0).continuous_corners().center().gap(8.0)
            .fill(ACCENT().alpha(0.07)).border(2.0, ACCENT().alpha(0.55)).border_dash(9.0, 6.0)
            .child(icon(&ic::CLIP, 26.0).color(ACCENT()))
            .child(text("Drop to attach").font(font(17.0, 650.0)).color(ACCENT()))
            .transition(Transition::scale(0.98))
    });
    col().key("center").w(0.0).grow(1.0).min_w(340.0).h_full().min_h(0.0).motion(GLIDE)
        .on_drop_files(|s: &mut State, paths: &[std::path::PathBuf], _: &mut Tx| {
            s.drop_hover = false;
            crate::upload(s, paths.to_vec());
        })
        .on_drop_hover(|s: &mut State, over: bool, _: &mut Tx| s.drop_hover = over)
        .child(messages)
        .child(dock)
        .children(drop)
}

fn typing_line(names: &[String]) -> Option<El> {
    let line = match names {
        [] => return None,
        [a] => format!("{a} is typing…"),
        [a, b] => format!("{a} and {b} are typing…"),
        _ => "Several people are typing…".to_owned(),
    };
    Some(row().key("typing").w_full().max_w(876.0).h(12.0).pl(18.0).center_y()
        .child(text(line).font(font(11.5, 500.0)).color(SECONDARY()).truncate())
        .transition(Transition::offset(0.0, 6.0)))
}

fn older(loading: bool) -> El {
    let label = if loading { "Loading…" } else { "Load earlier messages" };
    row().w_full().pt(6.0).pb(4.0).center().child(
        row().key("older").role("button").label(label).focusable(true).hit().disabled(loading).h(26.0).px(12.0).gap(6.0).center_y().radius(13.0)
            .fill(tint(0.05))
            .hover_fill(tint(0.08))
            .press_scale(0.96)
            .press_motion(SNAP, POP)
            .motion(SNAP)
            .child(text(label).font(font(12.0, 500.0)).color(if loading { TERTIARY() } else { SECONDARY() }))
            .on_press(|s: &mut State| crate::load_older(s)),
    )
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
        spans.push(Span { color: Some(ACCENT()), underline: Some(ACCENT().alpha(0.35)), ..Span::new(start, end) });
        links.push(Link::new(start..end, url));
        i = end;
    }
    let mut t = text(body.to_owned()).font(TextStyle { line_height: 20.0, ..font(14.0, 400.0) }).color(LABEL()).wrap().w_full().selectable(true).spans(spans);
    for l in links {
        t = t.link(l);
    }
    t.on_link(|_: &mut State, url: &str, tx: &mut Tx| {
        let _ = tx.open_url(url);
    })
}

fn message(s: &State, m: &Message, head: bool) -> El {
    let mut body = col().grow(1.0).shrink().gap(4.0);
    if head {
        body = body.child(row().gap(8.0).center_y()
            .child(text(m.author.name.clone()).font(font(13.5, 650.0)).color(LABEL()))
            .child(text(time(m.created_at)).font(tnum(11.0, 450.0)).color(TERTIARY())));
    }
    if !m.text.is_empty() {
        body = body.child(linked(&m.text));
    }
    for a in &m.attachments {
        body = body.child(attachment(s, a));
    }
    let gutter = if head {
        ball(&m.author.color, 34.0)
    } else {
        row().w(34.0).h(20.0).center().child(text(time(m.created_at)).font(tnum(10.0, 450.0)).color(TERTIARY())).group_opacity(0.0, 1.0)
    };
    let id = m.id;
    let delete = (m.author.id == s.me_id()).then(|| {
        icon_button(&format!("del-{id}"), "Delete message", &ic::TRASH, 26.0).pin(None, Some(2.0), Some(6.0), None).group_opacity(0.0, 1.0)
            .on_press(move |s: &mut State| crate::delete_message(s, id))
    });
    row().key(format!("m-{}", m.id)).w_full().gap(12.0).mt(if head { 10.0 } else { 0.0 }).px(8.0).py(3.0).radius(10.0).continuous_corners()
        .hover_group_pointer()
        .hover_fill(tint(0.03))
        .child(gutter)
        .child(body)
        .children(delete)
        .transition(Transition::offset(0.0, 10.0))
}

fn attachment(s: &State, a: &api::Attachment) -> El {
    let url = a.url.clone();
    if api::is_image(&a.mime) {
        if let Some(img) = s.thumbs.get(&a.id) {
            let (w, h) = img.intrinsic_size().map(|[w, h]| (w, h)).unwrap_or((360.0, 240.0));
            let k = (420.0 / w).min(300.0 / h).min(1.0);
            return el().key(format!("img-{}", a.id)).size((w * k).max(40.0), (h * k).max(40.0)).radius(12.0).continuous_corners()
                .border(1.0, tint(0.08))
                .box_shadow(rune::Shadow { x: 0.0, y: 2.0, blur: 10.0, spread: 0.0, color: rgb(0).alpha(0.12), inset: false })
                .clip_rounded(12.0).pixels_fit(img.pixels(), SurfaceFit::Fill).hit().cursor(rune::Cursor::Pointer).press_scale(0.985)
                .on_press_tx(move |s: &mut State, tx| crate::open_file(s, &url, tx))
                .transition(Transition::scale(0.96));
        }
        return el().key(format!("img-{}", a.id)).size(280.0, 180.0).radius(12.0).continuous_corners().fill(tint(0.05));
    }
    row().key(format!("file-{}", a.id))
        .w(320.0)
        .padding(10.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .continuous_corners()
        .fill(tint(0.045))
        .border(1.0, tint(0.06))
        .hover_fill(tint(0.07))
        .hit()
        .role("button")
        .label(format!("Open {}", a.name))
        .press_scale(0.98)
        .press_motion(SNAP, POP)
        .child(el().size(38.0, 38.0).radius(9.0).continuous_corners().center().fill(ACCENT().alpha(0.14)).child(icon(&ic::FILE, 19.0).color(ACCENT())))
        .child(col().grow(1.0).shrink().gap(2.0)
            .child(text(a.name.clone()).font(font(13.5, 590.0)).color(LABEL()).truncate())
            .child(text(size_label(a.size)).font(tnum(11.5, 400.0)).color(SECONDARY())))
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
            UploadState::Sending => ("Uploading", TERTIARY()),
            UploadState::Done(_) => ("Ready", GREEN()),
            UploadState::Failed(_) => ("Failed", RED()),
        };
        let id = u.id;
        glass(row().key(format!("up-{id}")).h(30.0).pl(11.0).pr(4.0).gap(7.0).center_y(), 15.0)
            .child(el().size(7.0, 7.0).radius(3.5).fill(color))
            .child(text(u.name.clone()).font(font(12.5, 590.0)).color(LABEL()).max_w(180.0).truncate())
            .child(text(label).font(font(11.5, 450.0)).color(SECONDARY()))
            .child(icon_button(&format!("up-x-{id}"), "Remove", &ic::X, 22.0).on_press(move |s: &mut State| s.uploads.retain(|u| u.id != id)))
            .transition(Transition::scale(0.9))
    });
    (!s.uploads.is_empty()).then(|| row().key("chips").gap(8.0).flex_wrap().children(chips))
}

/// The message field: a capsule of real Liquid Glass floating over the feed's last lines (plain
/// frosted glass during video, so the compositor stays idle while frames stream).
fn composer(s: &State) -> El {
    let channel = s.channels.iter().find(|c| c.id == s.current).map_or("everyone", |c| c.name.as_str());
    let input = text_input(&s.draft, font(14.0, 400.0))
        .key("composer")
        .label("Message")
        .placeholder(format!("Message #{channel}"), TERTIARY())
        .color(LABEL())
        .grow(1.0)
        .shrink()
        .on_edit(|s: &mut State| &mut s.draft)
        .on_input_change(|s: &mut State, _| crate::note_typing(s))
        .on_submit(crate::send_message);
    let attach = icon_button("attach", "Attach files", &ic::CLIP, 34.0).on_press_tx(|_: &mut State, tx| {
        tx.open_files(FileDialogOptions { title: "Attach files".into(), ..Default::default() }, |s: &mut State, r, _| {
            if let Ok(Some(paths)) = r {
                crate::upload(s, paths);
            }
        });
    });
    let ready = !s.draft.text.trim().is_empty() || s.uploads.iter().any(|u| matches!(u.state, UploadState::Done(_)));
    let send = el().key("send").role("button").label("Send").help("Send").focusable(true).hit().size(30.0, 30.0).radius(15.0).center()
        .fill(if ready { ACCENT() } else { tint(0.07) })
        .press_scale(0.88)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(&ic::SEND, 16.0).color(if ready { rgb(0xFFFFFF) } else { TERTIARY() }))
        .on_press_tx(crate::send_message);
    let bar = row().key("composer-box").w_full().max_w(876.0).h(48.0).pl(7.0).pr(9.0).gap(6.0).center_y();
    let bar = if ui::video() {
        frosted(bar, 24.0)
    } else {
        bar.radius(24.0)
            .box_shadow(rune::Shadow { x: 0.0, y: 8.0, blur: 28.0, spread: -6.0, color: rgb(0).alpha(if is_dark() { 0.5 } else { 0.16 }), inset: false })
            .child(rune::effect(crate::fx::GLASS).effect_backdrop(true).absolute(0.0, 0.0).w_full().h_full().radius(24.0))
    };
    bar.child(attach)
        .child(input)
        .child(send)
}

// ---------- video wall ----------

/// Cameras and screens beside the chat. A pressed tile takes the wall and every other video,
/// cameras included, lines up beneath it.
fn wall(s: &State) -> El {
    let tiles = &s.call.tiles;
    let focus = s.stage.as_ref().and_then(|k| tiles.iter().find(|t| &t.key == k));
    let body = match focus {
        Some(t) => {
            let mut others: Vec<&Tile> = tiles.iter().filter(|o| o.key != t.key).collect();
            others.sort_by_key(|o| o.screen);
            col().w_full().grow(1.0).min_h(0.0).gap(10.0)
                .child(vtile(s, t).grow(1.0))
                .children((!others.is_empty()).then(|| row().key("filmstrip").w_full().h(108.0).gap(10.0)
                    .animate_layout().children(others.into_iter().map(|o| vtile(s, o).w(0.0).grow(1.0).max_w(192.0)))))
        }
        None => {
            let cols = match tiles.len() {
                2 if s.chat_hidden => 2,
                0..=2 => 1,
                3..=6 => 2,
                _ => 3,
            };
            col().w_full().grow(1.0).min_h(0.0).gap(10.0).children(tiles.chunks(cols).enumerate().map(|(i, chunk)| {
                row().key(format!("wall-row-{i}")).w_full().h(0.0).grow(1.0).gap(10.0).animate_layout().motion(GLIDE).children(chunk.iter().map(|t| vtile(s, t).w(0.0).grow(1.0)))
            }))
        }
    };
    col().key("wall").w(0.0).grow(1.35).h_full().min_h(0.0).pb(4.0)
        .child(body)
        .transition(Transition::offset(40.0, 0.0))
        .motion(GLIDE)
}

fn tag(text_: String) -> El {
    hud(row().h(24.0).px(9.0).gap(5.0).center_y(), 12.0).child(text(text_).font(font(11.5, 600.0)).color(rgb(0xFFFFFF)))
}

fn name_tag(s: &State, t: &Tile) -> El {
    let muted = member_of(s, &t.identity).is_some_and(|m| m.muted || m.deafened);
    tag(if t.local { format!("{} (you)", t.name) } else { t.name.clone() })
        .children((muted && !t.screen).then(|| icon(&ic::MIC_OFF, 12.0).color(rgb(0xFF6961))))
}

fn quality_tag(s: &State, t: &Tile) -> El {
    hud(row().key(format!("q-{}", t.key)).h(24.0).px(8.0).center_y(), 12.0)
        .child(text(s.call.quality.get(&t.key).cloned().unwrap_or_else(|| "…".into())).font(mono(10.5, 500.0)).color(rgb(0xFFFFFF).alpha(0.9)))
}

fn tile_button(key: &str, label: &str, i: &'static rune::Icon, on: bool) -> El {
    let b = el().key(key).role("button").label(label).help(label).focusable(true).hit().size(30.0, 30.0).center();
    let b = if on { b.radius(15.0).fill(rgb(0xFFFFFF)).box_shadow(rune::Shadow { x: 0.0, y: 2.0, blur: 8.0, spread: 0.0, color: rgb(0).alpha(0.3), inset: false }) } else { hud(b, 15.0) };
    b.hover_brightness(1.25)
        .press_scale(0.88)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(i, 14.0).color(if on { rgb(0x1D1D1F) } else { rgb(0xFFFFFF) }))
}

/// The pen for drawing over someone else's shared screen.
fn pen_button(s: &State, t: &Tile) -> Option<El> {
    (t.screen && !t.local).then(|| {
        let key = t.key.clone();
        let on = s.pen.as_ref() == Some(&t.key);
        tile_button(&format!("pen-{}", t.key), if on { "Stop drawing" } else { "Draw on their screen" }, &ic::PEN, on)
            .on_press(move |s: &mut State| s.pen = if s.pen.as_ref() == Some(&key) { None } else { Some(key.clone()) })
    })
}

/// Strokes over a shared screen, in the video's own picture (letterboxed like the video), plus
/// the drawing pad while the pen is on.
fn ink_layer(s: &State, t: &Tile) -> Vec<El> {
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
            .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| crate::ink::drag(s, &target, size, d)));
    }
    out
}

fn fit(t: &Tile) -> SurfaceFit {
    if t.screen { SurfaceFit::Fit } else { SurfaceFit::Fill }
}

/// A video in its rounded frame. Every tile owns its surface: callers show each tile once.
fn video(s: &State, t: &Tile, radius: f32) -> El {
    let speaking = s.call.speaking.contains(&t.identity) && !t.screen;
    el().key(format!("tile-{}", t.key))
        .radius(radius)
        .continuous_corners()
        .fill(rgb(0x000000))
        .border(if speaking { 2.5 } else { 1.0 }, if speaking { GREEN() } else { rgb(0xFFFFFF).alpha(0.08) })
        .clip_rounded(radius)
        .native_surface(&t.surface, fit(t))
        .matched(format!("tile-{}", t.key))
        .motion(GLIDE)
}

fn vtile(s: &State, t: &Tile) -> El {
    let key = t.key.clone();
    let focused = s.stage.as_ref() == Some(&t.key);
    let fk = t.key.clone();
    video(s, t, 16.0)
        .h_full()
        .min_h(0.0)
        .box_shadow(rune::Shadow { x: 0.0, y: 6.0, blur: 18.0, spread: -4.0, color: rgb(0).alpha(if is_dark() { 0.5 } else { 0.18 }), inset: false })
        .hit()
        .role("button")
        .label(if focused { "Back to all videos".to_owned() } else { format!("Focus {}", t.name) })
        .press_scale(0.985)
        .press_motion(SNAP, POP)
        .on_press(move |s: &mut State| {
            s.stage = if s.stage.as_ref() == Some(&key) { None } else { Some(key.clone()) };
            crate::set_watch(s, watched(s));
        })
        .children(ink_layer(s, t))
        .children(t.screen.then(|| quality_tag(s, t).pin(None, Some(8.0), Some(8.0), None)))
        .child(row().pin(Some(8.0), None, None, Some(8.0)).gap(6.0).center_y().children(t.screen.then(live_pill)).child(name_tag(s, t)))
        .child(row().pin(None, None, Some(8.0), Some(8.0)).gap(6.0)
            .children(pen_button(s, t))
            .child(tile_button(&format!("full-{}", t.key), "Full screen", &ic::EXPAND, false).on_press_tx(move |s: &mut State, tx| {
                s.full = Some(fk.clone());
                crate::set_watch(s, watched(s));
                tx.set_full_screen(true);
            })))
        .transition(Transition::scale(0.92))
}

// ---------- full screen ----------

const PIP_MARGIN: f32 = 20.0;
const PIP_TOP: f32 = 64.0;

/// What full screen shows beside `t`: its streamer's camera (for a shared screen) and every
/// other camera.
fn companions<'a>(s: &'a State, t: &Tile) -> (Option<&'a Tile>, Vec<&'a Tile>) {
    let tiles = &s.call.tiles;
    let streamer = if t.screen { tiles.iter().find(|c| !c.screen && c.identity == t.identity) } else { None };
    let cams = tiles.iter().filter(|c| !c.screen && c.key != t.key && streamer.is_none_or(|p| p.key != c.key)).collect();
    (streamer, cams)
}

/// The tiles whose video is on screen, for receiving only those; `None` while every tile is.
pub fn watched(s: &State) -> Option<HashSet<String>> {
    let t = s.full.as_ref().and_then(|k| s.call.tiles.iter().find(|t| &t.key == k))?;
    let (streamer, cams) = companions(s, t);
    let cams = cams.into_iter().filter(|_| !s.full_cams_hidden);
    Some(std::iter::once(t).chain(streamer).chain(cams).map(|t| t.key.clone()).collect())
}

/// One video filling the window (and the screen, in macOS full screen); Esc or the key leaves.
/// A shared screen brings its streamer's camera along as a picture-in-picture that can be
/// dragged to any corner, and every other camera stays one glance away in a collapsible stack.
fn full(s: &State, t: &Tile, win: (f32, f32)) -> El {
    let exit = |s: &mut State, tx: &mut Tx| {
        s.full = None;
        crate::set_watch(s, watched(s));
        tx.set_full_screen(false);
    };
    let (streamer, cams) = companions(s, t);
    el().key("full").w_full().h_full().fill(rgb(0x000000))
        .native_surface(&t.surface, SurfaceFit::Fit)
        .matched(format!("tile-{}", t.key))
        .focusable(true)
        .on_escape(exit)
        .children(ink_layer(s, t))
        .child(row().pin(Some(18.0), Some(18.0), None, None).gap(6.0).center_y().children(t.screen.then(live_pill)).child(name_tag(s, t)))
        .child(row().pin(None, Some(18.0), Some(18.0), None).gap(8.0).center_y()
            .children(t.screen.then(|| quality_tag(s, t)))
            .children(pen_button(s, t))
            .child(tile_button(&format!("unfull-{}", t.key), "Exit full screen", &ic::SHRINK, false).on_press_tx(exit)))
        .children((!cams.is_empty()).then(|| cam_stack(s, &cams)))
        .children(streamer.map(|c| pip(s, c, win)))
        .transition(Transition::opacity())
        .motion(GLIDE)
}

fn cam_stack(s: &State, cams: &[&Tile]) -> El {
    let open = !s.full_cams_hidden;
    let toggle = hud(row().key("full-cams-toggle").role("button").label(if open { "Hide cameras" } else { "Show cameras" }).focusable(true).hit().h(28.0).pl(10.0).pr(8.0).gap(6.0).center_y(), 14.0)
        .hover_brightness(1.25)
        .press_scale(0.94)
        .press_motion(SNAP, POP)
        .child(icon(&ic::USERS, 13.0).color(rgb(0xFFFFFF)))
        .child(text(cams.len().to_string()).font(tnum(12.0, 600.0)).color(rgb(0xFFFFFF)))
        .child(icon(&ic::CHEVRON_RIGHT, 13.0).color(rgb(0xFFFFFF).alpha(0.7)).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).motion(SNAP))
        .on_press(|s: &mut State| {
            s.full_cams_hidden = !s.full_cams_hidden;
            crate::set_watch(s, watched(s));
        });
    let thumbs = cams.iter().filter(|_| open).map(|c| {
        let key = c.key.clone();
        video(s, c, 12.0)
            .size(176.0, 99.0)
            .box_shadow(rune::Shadow { x: 0.0, y: 6.0, blur: 18.0, spread: 0.0, color: rgb(0).alpha(0.45), inset: false })
            .hit()
            .role("button")
            .label(format!("Show {} full screen", c.name))
            .press_scale(0.96)
            .press_motion(SNAP, POP)
            .on_press(move |s: &mut State| {
                s.full = Some(key.clone());
                crate::set_watch(s, watched(s));
            })
            .child(row().pin(Some(6.0), None, None, Some(6.0)).child(name_tag(s, c)))
            .transition(Transition::offset(24.0, 0.0))
    });
    col().key("full-cams").pin(None, Some(PIP_TOP), Some(18.0), None).gap(8.0).items_end().child(toggle).children(thumbs)
}

/// Where a picture-in-picture of size `w`×`h` rests in `corner` (bit 0: right, bit 1: bottom).
fn pip_spot(corner: u8, (ww, wh): (f32, f32), w: f32, h: f32) -> [f32; 2] {
    [if corner & 1 == 1 { ww - w - PIP_MARGIN } else { PIP_MARGIN }, if corner & 2 == 2 { wh - h - PIP_MARGIN } else { PIP_TOP }]
}

/// The corner nearest to where a picture-in-picture at `x`,`y` was let go.
fn pip_corner(x: f32, y: f32, (ww, wh): (f32, f32), w: f32, h: f32) -> u8 {
    u8::from(x + w / 2.0 > ww / 2.0) | (u8::from(y + h / 2.0 > wh / 2.0) << 1)
}

fn pip(s: &State, c: &Tile, win: (f32, f32)) -> El {
    let w = (win.0 * 0.22).clamp(200.0, 380.0);
    let h = w * 9.0 / 16.0;
    let [bx, by] = pip_spot(s.pip_corner, win, w, h);
    let [dx, dy] = s.pip_drag.unwrap_or([0.0, 0.0]);
    let clamp = move |x: f32, y: f32| [x.clamp(0.0, (win.0 - w).max(0.0)), y.clamp(0.0, (win.1 - h).max(0.0))];
    let [x, y] = clamp(bx + dx, by + dy);
    video(s, c, 14.0)
        .key("pip")
        .absolute(x, y)
        .size(w, h)
        .box_shadow(rune::Shadow { x: 0.0, y: 12.0, blur: 32.0, spread: 0.0, color: rgb(0).alpha(0.5), inset: false })
        .hit()
        .role("group")
        .label(format!("{}'s camera", c.name))
        .help("Drag to move")
        .cursor(if s.pip_drag.is_some() { rune::Cursor::Grabbing } else { rune::Cursor::Grab })
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| match d.phase {
            Phase::Up => {
                let [x, y] = clamp(bx + d.dx, by + d.dy);
                s.pip_corner = pip_corner(x, y, win, w, h);
                s.pip_drag = None;
                tx.animated();
            }
            _ => s.pip_drag = Some([d.dx, d.dy]),
        })
        .child(row().pin(Some(6.0), None, None, Some(6.0)).child(name_tag(s, c)))
        .transition(Transition::scale(0.9))
}

// ---------- modals ----------

fn modal(s: &State) -> Option<El> {
    let card = match s.modal {
        Modal::None => return None,
        Modal::Settings => settings(s),
        Modal::Screen => screen_picker(s),
        Modal::Music => music_picker(s),
    };
    let close = |s: &mut State| s.modal = Modal::None;
    Some(
        col().key("scrim").absolute(0.0, 0.0).w_full().h_full().center()
            .modal(true, close)
            .on_escape(move |s: &mut State, _| close(s))
            .child(el().key("scrim-shade").absolute(0.0, 0.0).w_full().h_full().fill(rgb(0).alpha(if is_dark() { 0.4 } else { 0.16 })).transition(Transition::opacity()))
            .child(card)
            .transition(Transition::identity().springs(rune::SpringPair::new(POP, SNAP))),
    )
}

fn sheet(key: &str, title: &str, sub: &str, w: f32) -> El {
    frosted(col().key(key).w(w).max_h(680.0).px(22.0).pt(18.0).pb(20.0).gap(16.0), 24.0)
        .child(row().w_full().gap(12.0)
            .child(col().gap(3.0).grow(1.0).shrink().child(text(title).font(font(17.0, 700.0)).color(LABEL())).child(caption(sub)))
            .child(icon_button("modal-close", "Close", &ic::X, 28.0).fill(tint(0.06)).on_press(|s: &mut State| s.modal = Modal::None)))
        .transition(Transition::scale(0.96).springs(rune::SpringPair::new(POP, SNAP)))
}

/// A grouped inset list, as in System Settings.
fn group(key: &str, rows: Vec<El>) -> El {
    let n = rows.len();
    let mut g = col().key(key).w_full().radius(12.0).continuous_corners().fill(tint(0.04)).border(1.0, tint(0.045));
    for (i, r) in rows.into_iter().enumerate() {
        g = g.child(r);
        if i + 1 < n {
            g = g.child(el().h(1.0).w_full().px(14.0).child(el().h(1.0).w_full().fill(tint(0.07))));
        }
    }
    g
}

fn form_row(label: &str, sub: Option<&str>, control: El) -> El {
    row().w_full().min_h(46.0).px(14.0).py(9.0).gap(16.0).center_y()
        .child(col().grow(1.0).shrink().gap(2.0).child(text(label.to_owned()).font(font(13.0, 500.0)).color(LABEL())).children(sub.map(caption)))
        .child(control)
}

fn choice(key: String, label: &str, sub: Option<&str>, on: bool, i: &'static rune::Icon) -> El {
    let fg = |c: rune::Color| if on { rgb(0xFFFFFF) } else { c };
    row().key(key).role("radio").checked(on).focusable(true).hit().w_full().min_h(44.0).px(8.0).py(6.0).gap(10.0).center_y().radius(9.0).continuous_corners()
        .fill(if on { ACCENT() } else { tint(0.0) })
        .hover_fill(if on { ACCENT() } else { tint(0.05) })
        .press_scale(0.99)
        .motion(SNAP)
        .child(el().size(30.0, 30.0).radius(7.0).continuous_corners().center().fill(if on { rgb(0xFFFFFF).alpha(0.2) } else { tint(0.06) }).child(icon(i, 15.0).color(fg(SECONDARY()))))
        .child(col().grow(1.0).shrink().gap(1.0)
            .child(text(label.to_owned()).font(font(13.0, 590.0)).color(fg(LABEL())).truncate())
            .children(sub.map(|t| text(t.to_owned()).font(font(11.5, 400.0)).color(if on { rgb(0xFFFFFF).alpha(0.75) } else { SECONDARY() }).truncate())))
        .children(on.then(|| icon(&ic::CHECK, 15.0).color(rgb(0xFFFFFF))))
}

/// A pop-up button in a form row; its menu opens inside the group, under the row.
fn dropdown(s: &State, key: &'static str, label: &str, i: &'static rune::Icon, items: &[(String, String)], current: Option<&String>, pick: fn(&mut State, String)) -> El {
    let open = s.menu == Some(key);
    let selected = current.and_then(|c| items.iter().find(|(id, _)| id == c)).or(items.first());
    let name = selected.map_or("None found".to_owned(), |(_, n)| n.clone());
    let head = row().key(format!("{key}-head")).role("button").label(label).focusable(true).hit().max_w(240.0).h(28.0).pl(9.0).pr(7.0).gap(6.0).center_y().radius(8.0).continuous_corners()
        .fill(if is_dark() { rgb(0xFFFFFF).alpha(0.1) } else { rgb(0xFFFFFF) })
        .box_shadow(rune::Shadow { x: 0.0, y: 0.5, blur: 2.0, spread: 0.0, color: rgb(0).alpha(if is_dark() { 0.4 } else { 0.18 }), inset: false })
        .hover_brightness(if is_dark() { 1.15 } else { 0.98 })
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(i, 13.0).color(SECONDARY()))
        .child(text(name).font(font(12.5, 500.0)).color(LABEL()).shrink().truncate())
        .child(icon(&ic::CHEVRON, 12.0).color(SECONDARY()))
        .on_press(move |s: &mut State| s.menu = if s.menu == Some(key) { None } else { Some(key) });
    let list = open.then(|| {
        let sel = selected.map(|(id, _)| id.clone());
        col().key(format!("{key}-list")).w_full().px(8.0).pb(8.0).gap(1.0)
            .children(items.iter().map(|(id, n)| {
                let on = sel.as_ref() == Some(id);
                let id2 = id.clone();
                row().key(format!("{key}-{id}")).role("radio").checked(on).focusable(true).hit().w_full().h(30.0).px(8.0).gap(8.0).center_y().radius(7.0).continuous_corners()
                    .hover_fill(ACCENT().alpha(0.14))
                    .motion(SNAP)
                    .child(el().w(14.0).children(on.then(|| icon(&ic::CHECK, 14.0).color(ACCENT()))))
                    .child(text(n.clone()).font(font(12.5, if on { 590.0 } else { 450.0 })).color(LABEL()).grow(1.0).shrink().truncate())
                    .on_press(move |s: &mut State| {
                        pick(s, id2.clone());
                        s.menu = None;
                    })
            }))
            .transition(Transition::offset(0.0, -6.0))
    });
    col().key(key).w_full().child(form_row(label, None, head)).children(list)
}

fn settings(s: &State) -> El {
    let body = if s.settings_tab == 1 { performance(s) } else { general(s) };
    sheet("settings", "Settings", "Your look, your audio devices and what the app is using.", 520.0)
        .child(segmented("settings-tab", ["General".to_owned(), "Performance".to_owned()], s.settings_tab, crate::settings_tab).w(260.0).self_center())
        .child(col().key("settings-scroll").w_full().max_h(480.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(10.0).child(body))
}

fn general(s: &State) -> El {
    let theme = segmented("theme", ["Light".to_owned(), "Dark".to_owned()], s.cfg.dark as usize, |s, i| {
        s.cfg.dark = i == 1;
        crate::ui::set_dark(s.cfg.dark);
        s.cfg.save();
        s.shimmer();
    });
    col().key("settings-body").w_full().gap(18.0).pb(2.0)
        .child(group("g-look", vec![
            form_row("Appearance", None, theme.w(170.0)),
            form_row("Your colour", Some("How others see you."), tints(s)),
        ]))
        .child(group("g-video", vec![col().w_full().px(14.0).py(12.0).gap(10.0)
            .child(col().gap(2.0).child(text("Low data mode").font(font(13.0, 500.0)).color(LABEL()))
                .child(caption("For weak connections: your camera, screen share and voice go out at a fraction of the usual bitrate. Voice applies from the next call.")))
            .child(segmented("low", ["Off".to_owned(), "On".to_owned()], s.cfg.low_data as usize, crate::set_low))]))
        .child(group("g-audio", vec![
            form_row("Noise suppression", Some("Removes fans, hum and key clicks."), segmented("denoise", ["Off".to_owned(), "On".to_owned()], s.cfg.denoise as usize, crate::set_denoise).w(120.0)),
            dropdown(s, "mic", "Microphone", &ic::MIC, &s.mics, s.cfg.mic.as_ref(), |s, id| {
                s.cfg.mic = Some(id.clone());
                s.cfg.save();
                crate::call::send(crate::call::Cmd::Mic(id));
            }),
            dropdown(s, "spk", "Speaker", &ic::VOLUME, &s.speakers, s.cfg.speaker.as_ref(), |s, id| {
                s.cfg.speaker = Some(id.clone());
                s.cfg.save();
                crate::call::send(crate::call::Cmd::Speaker(id));
            }),
        ]))
        .child(row().w_full().child(spacer()).child(button("logout", "Sign Out", Tone::Danger).on_press_tx(|s: &mut State, tx| {
            s.modal = Modal::None;
            crate::logout(s, tx);
        })))
}

/// A live figure with a sparkline of its last minute.
fn stat(key: &str, label: &str, value: String, sub: Option<String>, history: Vec<f32>) -> El {
    let max = history.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
    let n = history.len();
    let line = ACCENT();
    col().key(key).w(0.0).grow(1.0).min_w(200.0).padding(12.0).gap(2.0).radius(12.0).continuous_corners().fill(tint(0.04)).border(1.0, tint(0.045))
        .child(text(label.to_owned()).font(font(11.5, 590.0)).color(SECONDARY()))
        .child(text(value).font(tnum(22.0, 650.0)).color(LABEL()))
        .child(text(sub.unwrap_or_default()).font(font(11.0, 400.0)).color(TERTIARY()).truncate())
        .child(rune::canvas_with(move |[w, h], _| {
            if n < 2 {
                return rune::Shape::new();
            }
            let pts: Vec<[f32; 2]> = history.iter().enumerate().map(|(i, v)| [i as f32 / (crate::perf::HISTORY - 1) as f32 * w, h - v / max * (h - 2.0) - 1.0]).collect();
            rune::Shape::new().stroke(pts, 1.5, line)
        }).w_full().h(30.0).mt(6.0))
}

fn performance(s: &State) -> El {
    let p = &s.perf;
    let Some(now) = p.last() else {
        return col().key("perf").w_full().py(40.0).center().child(text("Measuring…").font(font(13.0, 500.0)).color(TERTIARY()));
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
    col().key("perf").w_full().gap(14.0)
        .child(row().w_full().gap(10.0).flex_wrap().children(cards))
        .children((!videos.is_empty()).then(|| col().gap(4.0).child(heading("Videos")).children(videos.into_iter().map(|v| text(v).font(mono(11.0, 500.0)).color(LABEL())))))
        .child(row().w_full().gap(12.0).center_y()
            .child(caption("Sampled once a second, only while this tab is open.").grow(1.0).shrink())
            .child(button("mem-report", "Save Memory Report", Tone::Secondary).on_press(crate::perf::save_report)))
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
    row().key("tints").gap(4.0).center_y().children(TINTS.iter().map(|&(hex, name)| {
        let on = mine == hex;
        el().key(format!("tint-{}", &hex[1..])).role("radio").label(name).help(name).checked(on).focusable(true).hit()
            .size(28.0, 28.0).radius(14.0).center()
            .border(2.0, if on { ACCENT() } else { ACCENT().alpha(0.0) })
            .press_scale(0.88).press_motion(SNAP, POP).motion(SNAP)
            .child(ball(hex, 20.0))
            .on_press(move |s: &mut State| crate::set_tint(s, hex))
    }))
}

/// A segmented control: a sunken capsule with a raised thumb gliding to the chosen segment.
fn segmented<const N: usize>(key: &str, labels: [String; N], at: usize, set: fn(&mut State, usize)) -> El {
    let k = key.to_owned();
    let thumb = if is_dark() { rgb(0x6B6B70).alpha(0.6) } else { rgb(0xFFFFFF) };
    row().key(key).w_full().h(28.0).padding(2.0).gap(2.0).radius(14.0).fill(tint(0.065)).children(labels.into_iter().enumerate().map(move |(i, l)| {
        let on = i == at;
        el().key(format!("{k}-{i}")).role("radio").checked(on).focusable(true).hit().grow(1.0).h_full().center().radius(12.0)
            .hover_fill(if on { tint(0.0) } else { tint(0.04) })
            .children(on.then(|| el().key(format!("{k}-thumb")).absolute(0.0, 0.0).w_full().h_full().radius(12.0).fill(thumb)
                .box_shadow(rune::Shadow { x: 0.0, y: 1.0, blur: 3.0, spread: 0.0, color: rgb(0).alpha(if is_dark() { 0.35 } else { 0.14 }), inset: false })
                .matched(format!("{k}-thumb")).matched_in_place()))
            .child(text(l).font(font(12.5, if on { 600.0 } else { 500.0 })).color(if on { LABEL() } else { SECONDARY() }))
            .on_press(move |s: &mut State| set(s, i))
    }))
}

fn screen_picker(s: &State) -> El {
    let list: El = match &s.sources {
        Err(e) => permission_help(e),
        Ok(v) if v.is_empty() => row().w_full().py(40.0).center().child(text("Looking for screens and windows…").font(font(13.0, 500.0)).color(TERTIARY())),
        Ok(v) => col().gap(2.0).w_full().padding(4.0).children(v.iter().enumerate().map(|(i, src)| {
            let sub = format!("{}{} × {}", if src.app.is_empty() { String::new() } else { format!("{} · ", src.app) }, src.size.0, src.size.1);
            choice(format!("src-{i}"), &src.title, Some(&sub), s.pick == Some(i), if src.window { &ic::WINDOW } else { &ic::SCREEN })
                .on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("screen-picker", "Share Your Screen", "Choose a screen or window. Hardware-encoded straight from the GPU.", 600.0)
        .child(group("src-group", vec![col().key("src-list").w_full().h(300.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(10.0).child(list)]))
        .child(row().w_full().gap(14.0)
            .child(col().grow(1.0).gap(6.0).child(heading("Resolution")).child(segmented("res", RESOLUTIONS.map(|r| r.0.to_owned()), s.cfg.res, |s, i| s.cfg.res = i)))
            .child(col().grow(1.0).gap(6.0).child(heading("Frame rate")).child(segmented("fps", FRAMERATES.map(|f| f.to_string()), s.cfg.fps, |s, i| s.cfg.fps = i))))
        .child(row().w_full().gap(10.0).child(spacer())
            .child(button("screen-cancel", "Cancel", Tone::Secondary).on_press(|s: &mut State| s.modal = Modal::None))
            .child(button("screen-go", "Start Sharing", Tone::Primary).disabled(s.pick.is_none()).opacity(if s.pick.is_none() { 0.45 } else { 1.0 }).on_press(|s: &mut State| crate::start_screen(s))))
}

fn permission_help(e: &str) -> El {
    col().key("perm").w_full().padding(14.0).gap(10.0)
        .child(text(e.to_owned()).font(font(13.0, 590.0)).color(RED()).wrap().w_full())
        .child(caption("If Muhabbet already looks switched on there, remove it with the − button, add it again, then reopen."))
        .child(row().gap(10.0).pt(4.0)
            .child(button("open-privacy", "Open Privacy Settings", Tone::Secondary).on_press_tx(|_: &mut State, tx| {
                let _ = tx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
            }))
            .child(button("relaunch", "Reopen Muhabbet", Tone::Secondary).on_press(|_: &mut State| crate::relaunch())))
}

fn music_picker(s: &State) -> El {
    let list: El = match &s.apps {
        Err(e) => permission_help(e),
        Ok(v) if v.is_empty() => row().w_full().py(40.0).center().child(text("Looking for apps…").font(font(13.0, 500.0)).color(TERTIARY())),
        Ok(v) => col().gap(2.0).w_full().padding(4.0).children(v.iter().enumerate().map(|(i, a)| {
            choice(format!("app-{i}"), &a.name, None, s.pick == Some(i), &ic::MUSIC).on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("music-picker", "Share Music", "Only this app's sound goes out, in stereo, as a separate “music-bot” in the call.", 460.0)
        .child(group("app-group", vec![col().key("app-list").w_full().h(300.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(10.0).child(list)]))
        .child(row().w_full().gap(10.0).child(spacer())
            .child(button("music-cancel", "Cancel", Tone::Secondary).on_press(|s: &mut State| s.modal = Modal::None))
            .child(button("music-go", "Start music-bot", Tone::Primary).disabled(s.pick.is_none()).opacity(if s.pick.is_none() { 0.45 } else { 1.0 }).on_press_tx(crate::start_music)))
}

fn toast(msg: &str, seq: u64) -> El {
    col().key("toast-layer").absolute(0.0, 0.0).w_full().h_full().items_center().pt(64.0)
        .child(frosted(row().key(format!("toast-{seq}")).h(38.0).px(18.0).center(), 19.0)
            .child(text(msg.to_owned()).font(font(13.0, 590.0)).color(LABEL()))
            .transition(Transition::offset(0.0, -24.0).springs(rune::SpringPair::new(POP, SNAP))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pip_snaps_to_the_nearest_corner_and_rests_inside() {
        let win = (1280.0, 800.0);
        let (w, h) = (280.0, 157.5);
        assert_eq!(pip_corner(10.0, 10.0, win, w, h), 0);
        assert_eq!(pip_corner(1000.0, 10.0, win, w, h), 1);
        assert_eq!(pip_corner(10.0, 600.0, win, w, h), 2);
        assert_eq!(pip_corner(1000.0, 600.0, win, w, h), 3);
        for c in 0..4 {
            let [x, y] = pip_spot(c, win, w, h);
            assert!(x >= 0.0 && y >= 0.0 && x + w <= win.0 && y + h <= win.1);
            assert_eq!(pip_corner(x, y, win, w, h), c);
        }
    }
}
