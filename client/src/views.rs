use rune::text::{Link, Span};
use rune::{Cx, El, FileDialogOptions, ScrollSpec, SurfaceFit, Transition, Tx, col, el, icon, row, text, text_input};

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
    row().key("shell").w_full().h_full().padding(12.0).gap(12.0).child(sidebar(s)).child(center(s)).child(voice_panel(s)).transition(Transition::opacity())
}

fn sidebar(s: &State) -> El {
    let me = s.me.clone();
    let channels = s.channels.iter().filter(|c| c.kind == "text").map(|c| {
        let on = c.id == s.current && s.stage.is_none();
        let id = c.id;
        row().key(format!("ch-{id}"))
            .role("button")
            .label(c.name.clone())
            .focusable(true)
            .hit()
            .h(36.0)
            .px(10.0)
            .gap(8.0)
            .center_y()
            .radius(9.0)
            .fill(if on { INK() } else { INK().alpha(0.0) })
            .hover_fill(if on { INK() } else { INK().alpha(0.06) })
            .press_scale(0.98)
            .motion(SNAP)
            .child(icon(&ic::HASH, 16.0).color(if on { IVORY().alpha(0.65) } else { MUTED() }))
            .child(text(c.name.clone()).font(font(14.5, if on { 650.0 } else { 520.0 })).color(if on { IVORY() } else { INK() }))
            .on_press_tx(move |s: &mut State, tx| crate::open_channel(s, id, tx))
    });
    let me_card = me.map(|u| {
        row().key("me")
            .w_full()
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .radius(14.0)
            .fill(IVORY().alpha(0.75))
            .border(2.0, INK())
            .box_shadow(hard(3.0))
            .child(avatar(&u.name, hexc(&u.color), 34.0, false))
            .child(
                col().grow(1.0).shrink().gap(1.0)
                    .child(text(u.name.clone()).font(font(14.0, 700.0)).color(INK()).truncate())
                    .child(row().gap(5.0).center_y().child(el().size(7.0, 7.0).radius(3.5).fill(OLIVE())).child(text("online").font(mono(10.0, 600.0)).color(MUTED()))),
            )
            .child(icon_button("open-settings", "Settings", &ic::GEAR).on_press(|s: &mut State| s.modal = Modal::Settings))
            .child(icon_button("logout", "Sign out", &ic::LOGOUT).on_press_tx(crate::logout))
    });
    glass(col().key("sidebar").w(236.0).h_full().padding(14.0).pt(54.0).gap(16.0), 22.0)
        .child(el().absolute(0.0, 0.0).w_full().h(50.0).window_drag())
        .child(row().gap(10.0).center_y().px(4.0).child(logo(30.0)).child(text("muhabbet.").font(serif(24.0, 650.0)).color(INK())))
        .child(col().gap(4.0).child(label_caps("Text").px(10.0).pb(4.0)).children(channels))
        .child(spacer())
        .child(online_list(s))
        .children(me_card)
}

fn icon_button(key: &str, label: &str, i: &'static rune::Icon) -> El {
    el().key(key).role("button").label(label).help(label).focusable(true).hit().size(30.0, 30.0).radius(8.0).center()
        .hover_fill(INK().alpha(0.08)).press_scale(0.9).press_motion(SNAP, POP).child(icon(i, 16.0).color(INK()))
}

fn online_list(s: &State) -> El {
    let people = s.online.iter().take(8).map(|u| {
        row().key(format!("on-{}", u.id)).gap(8.0).center_y().px(10.0).h(26.0)
            .child(el().size(8.0, 8.0).radius(4.0).fill(hexc(&u.color)).border(1.5, INK()))
            .child(text(u.name.clone()).font(font(13.0, 500.0)).color(INK()).truncate())
            .transition(Transition::offset(-8.0, 0.0))
    });
    col().gap(2.0).child(label_caps(&format!("Online — {}", s.online.len())).px(10.0).pb(4.0)).children(people)
}

// ---------- center: chat or stage ----------

fn center(s: &State) -> El {
    let ch = s.channels.iter().find(|c| c.id == s.current);
    let name = ch.map(|c| c.name.clone()).unwrap_or_default();
    let panel = slab(col().key("center").grow(1.0).shrink().h_full().min_h(0.0).clip_rounded(20.0), 20.0, 4.0);
    if let Some(k) = &s.stage {
        if let Some(t) = s.call.tiles.iter().find(|t| &t.key == k) {
            return panel.child(stage(s, t));
        }
    }
    let header = row().key("chat-head").w_full().h(64.0).px(22.0).gap(10.0).center_y().border_sides([0.0, 0.0, 2.0, 0.0], INK()).window_drag()
        .child(icon(&ic::HASH, 20.0).color(MUTED()))
        .child(text(name).font(serif(23.0, 650.0)).color(INK()))
        .child(spacer())
        .children((!s.call.tiles.is_empty()).then(|| {
            button("to-stage", "Watch call", Tone::Paper).h(34.0).on_press(|s: &mut State| s.stage = s.call.tiles.first().map(|t| t.key.clone()))
        }));
    let list = s.messages.get(&s.current);
    let mut feed = col().key("feed").w_full().px(22.0).py(18.0).gap(2.0);
    match list {
        None => feed = feed.child(text("Loading…").font(font(14.0, 500.0)).color(FAINT())),
        Some(v) if v.is_empty() => {
            feed = feed.child(col().w_full().py(60.0).center().gap(8.0)
                .child(text("Quiet in here.").font(serif(26.0, 600.0)).color(INK()))
                .child(text("Say something, drop a file or paste a link.").font(font(14.0, 450.0)).color(MUTED())))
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
    let messages = col().key("messages").w_full().grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: true }).scroll_edge_fade(18.0).child(feed);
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
        .child(composer(s))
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
    let gutter = if head { avatar(&m.author.name, hexc(&m.author.color), 36.0, false) } else { el().w(36.0) };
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

fn composer(s: &State) -> El {
    let chips = s.uploads.iter().map(|u| {
        let (label, color) = match &u.state {
            UploadState::Sending => ("uploading", SKY()),
            UploadState::Done(_) => ("ready", OLIVE()),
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
    let name = s.channels.iter().find(|c| c.id == s.current).map(|c| c.name.clone()).unwrap_or_default();
    let input = text_input(&s.draft, font(15.0, 450.0))
        .key("composer")
        .label("Message")
        .placeholder(format!("Message #{name}"), FAINT())
        .color(INK())
        .grow(1.0)
        .shrink()
        .h(46.0)
        .on_edit(|s: &mut State| &mut s.draft)
        .on_submit(crate::send_message);
    let attach = icon_button("attach", "Attach files", &ic::CLIP).size(36.0, 36.0).on_press_tx(|_: &mut State, tx| {
        tx.open_files(FileDialogOptions { title: "Attach files".into(), ..Default::default() }, |s: &mut State, r, _| {
            if let Ok(Some(paths)) = r {
                crate::upload(s, paths);
            }
        });
    });
    let ready = !s.draft.text.trim().is_empty() || s.uploads.iter().any(|u| matches!(u.state, UploadState::Done(_)));
    let send = el().key("send").role("button").label("Send").focusable(true).hit().size(36.0, 36.0).radius(10.0).center()
        .fill(if ready { CLAY() } else { PAPER() }).border(2.0, INK()).box_shadow(hard(if ready { 2.0 } else { 0.0 })).press_offset(2.0, 2.0)
        .press_motion(SNAP, POP).motion(SNAP).child(icon(&ic::SEND, 16.0).color(INK())).on_press_tx(crate::send_message);
    col().key("composer-wrap").w_full().px(18.0).pb(18.0).pt(6.0).gap(8.0)
        .children((!s.uploads.is_empty()).then(|| row().key("chips").gap(8.0).flex_wrap().children(chips)))
        .child(row().key("composer-box").w_full().pl(6.0).pr(6.0).gap(6.0).center_y().radius(14.0).fill(WHITE()).border(2.0, INK()).box_shadow(hard(3.0)).child(attach).child(input).child(send))
}

// ---------- stage ----------

fn stage(s: &State, t: &crate::call::Tile) -> El {
    let others = s.call.tiles.iter().filter(|o| o.key != t.key).map(|o| tile(s, o, 168.0, 96.0));
    let head = row().key("stage-head").w_full().h(64.0).px(22.0).gap(10.0).center_y().window_drag()
        .child(pill(if t.screen { "SCREEN" } else { "CAMERA" }, if t.screen { CLAY() } else { SKY() }, INK()))
        .child(text(t.name.clone()).font(serif(23.0, 650.0)).color(rgb(0xF2F2F2)))
        .child(spacer())
        .child(button("stage-close", "Back to chat", Tone::Paper).h(34.0).on_press(|s: &mut State| s.stage = None));
    col().key("stage").w_full().h_full().fill(rgb(0x0B0B0B))
        .child(head)
        .child(el().key("stage-video").grow(1.0).shrink().min_h(0.0).mx(16.0).radius(12.0).clip_rounded(12.0).fill(rgb(0x000000))
            .native_surface(&t.surface, SurfaceFit::Fit).matched(format!("tile-{}", t.key)))
        .child(row().key("filmstrip").w_full().h(124.0).px(16.0).gap(12.0).center_y().children(others))
        .transition(Transition::opacity())
}

fn tile(s: &State, t: &crate::call::Tile, w: f32, h: f32) -> El {
    let speaking = s.call.speaking.contains(&t.identity);
    let key = t.key.clone();
    el().key(format!("tile-{}", t.key))
        .size(w, h)
        .radius(12.0)
        .fill(rgb(0x0B0B0B))
        .border(2.0, if speaking { OLIVE() } else { INK() })
        .box_shadow(hard(3.0))
        .clip_rounded(12.0)
        .native_surface(&t.surface, if t.screen { SurfaceFit::Fit } else { SurfaceFit::Fill })
        .matched(format!("tile-{}", t.key))
        .hit()
        .role("button")
        .label(format!("Watch {}", t.name))
        .press_scale(0.97)
        .press_motion(SNAP, POP)
        .on_press(move |s: &mut State| s.stage = Some(key.clone()))
        .child(row().absolute(6.0, h - 28.0).h(22.0).px(8.0).gap(5.0).center_y().radius(6.0).fill(rgb(0x0B0B0B).alpha(0.72))
            .children(t.screen.then(|| icon(&ic::SCREEN, 11.0).color(rgb(0xF2F2F2))))
            .child(text(if t.local { format!("{} (you)", t.name) } else { t.name.clone() }).font(font(11.0, 650.0)).color(rgb(0xF2F2F2))))
        .transition(Transition::scale(0.92))
}

// ---------- voice ----------

fn member(s: &State, m: &VoiceMember) -> El {
    let speaking = !m.bot && s.call.speaking.contains(&format!("u{}", m.user_id));
    let mut flags = row().gap(4.0).center_y();
    let flag = |i: &'static rune::Icon, c| icon(i, 13.0).color(c);
    if m.bot {
        flags = flags.child(pill("BOT", CLAY(), INK()));
    }
    if m.screen {
        flags = flags.child(flag(&ic::SCREEN, CLAY_DEEP()));
    }
    if m.video {
        flags = flags.child(flag(&ic::VIDEO, SKY()));
    }
    if m.deafened {
        flags = flags.child(flag(&ic::DEAF, RED()));
    } else if m.muted {
        flags = flags.child(flag(&ic::MIC_OFF, RED()));
    }
    let who = if m.bot { icon(&ic::MUSIC, 14.0).color(INK()) } else { text(m.name.clone()).font(font(13.5, if speaking { 700.0 } else { 520.0 })).color(INK()).truncate() };
    let face = if m.bot {
        el().size(24.0, 24.0).radius(12.0).center().fill(CLAY()).border(1.5, INK()).child(icon(&ic::MUSIC, 12.0).color(INK()))
    } else {
        avatar(&m.name, hexc(&m.color), 24.0, speaking)
    };
    row().key(format!("vm-{}", m.user_id)).h(32.0).pl(30.0).pr(8.0).gap(8.0).center_y()
        .child(face)
        .child(if m.bot { text("music-bot").font(mono(12.0, 650.0)).color(INK()) } else { who })
        .child(spacer())
        .child(flags)
        .transition(Transition::offset(-10.0, 0.0))
}

fn room(s: &State, c: &api::Channel) -> El {
    let members = s.voice.get(&c.id).cloned().unwrap_or_default();
    let here = s.call.channel == Some(c.id);
    let joining = s.call.joining == Some(c.id);
    let id = c.id;
    let count = members.iter().filter(|m| !m.bot).count();
    let head = row().key(format!("room-{id}"))
        .role("button")
        .label(format!("Join {}", c.name))
        .focusable(true)
        .hit()
        .w_full()
        .h(46.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .fill(if here { CLAY() } else { IVORY().alpha(0.7) })
        .border(2.0, INK())
        .box_shadow(hard(if here { 0.0 } else { 3.0 }))
        .offset(if here { 3.0 } else { 0.0 }, if here { 3.0 } else { 0.0 })
        .hover_brightness(1.03)
        .press_offset(3.0, 3.0)
        .press_motion(SNAP, POP)
        .motion(POP)
        .child(icon(&ic::VOLUME, 17.0).color(INK()))
        .child(text(c.name.clone()).font(font(14.5, 700.0)).color(INK()))
        .child(spacer())
        .child(if joining {
            pill("JOINING", IVORY(), INK())
        } else if here {
            pill("LIVE", INK(), IVORY())
        } else if count > 0 {
            pill(&format!("{count}"), IVORY(), INK())
        } else {
            text("join").font(mono(10.5, 650.0)).color(MUTED())
        })
        .on_press_tx(move |s: &mut State, tx| crate::join(s, id, tx));
    col().key(format!("room-wrap-{id}")).w_full().gap(2.0).child(head).child(col().w_full().pt(4.0).children(members.iter().map(|m| member(s, m))))
}

fn voice_panel(s: &State) -> El {
    let rooms = s.channels.iter().filter(|c| c.kind == "voice").map(|c| room(s, c));
    let tiles = s.call.tiles.iter().map(|t| tile(s, t, 128.0, 76.0));
    let grid = (!s.call.tiles.is_empty()).then(|| {
        col().key("tiles").w_full().gap(8.0)
            .child(row().center_y().child(label_caps("On camera & screen")).child(spacer()).child(icon_button("stage-open", "Expand", &ic::EXPAND).on_press(|s: &mut State| s.stage = s.call.tiles.first().map(|t| t.key.clone()))))
            .child(row().key("tile-grid").w_full().gap(8.0).flex_wrap().children(tiles))
            .transition(Transition::offset(0.0, 12.0))
    });
    glass(col().key("voice").w(300.0).h_full().padding(14.0).pt(18.0).gap(14.0), 22.0)
        .child(el().absolute(0.0, 0.0).w_full().h(14.0).window_drag())
        .child(row().center_y().px(4.0).child(label_caps("Voice")).child(spacer()).children(s.call.channel.map(|_| pill(&format!("{} IN CALL", s.voice.get(&s.call.channel.unwrap_or(0)).map_or(0, |v| v.iter().filter(|m| !m.bot).count())), INK(), IVORY()))))
        .child(col().key("rooms").w_full().gap(12.0).grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).children(rooms))
        .children(grid)
        .children(s.call.channel.map(|ch| dock(s, ch)))
}

fn dock(s: &State, ch: i64) -> El {
    let c = &s.call;
    let name = s.channels.iter().find(|x| x.id == ch).map(|x| x.name.clone()).unwrap_or_default();
    let status = |label: String, color| row().h(24.0).px(9.0).gap(6.0).center_y().radius(7.0).fill(IVORY()).border(1.5, INK()).child(el().size(7.0, 7.0).radius(3.5).fill(color)).child(text(label).font(mono(10.0, 650.0)).color(INK()).max_w(220.0).truncate());
    let screen_on = c.screen.is_some();
    let music_on = c.music.is_some();
    ui::chrome(col().key("dock").w_full().padding(12.0).gap(10.0), 18.0)
        .child(chrome_fill(18.0))
        .child(row().w_full().center_y().gap(8.0)
            .child(el().size(9.0, 9.0).radius(4.5).fill(OLIVE()).border(1.5, INK()))
            .child(text("Connected").font(font(13.0, 750.0)).color(rgb(0x111111)))
            .child(text(format!("· {name}")).font(font(13.0, 500.0)).color(rgb(0x111111).alpha(0.7)).truncate()))
        .children(c.screen.clone().map(|l| status(format!("SCREEN {l}"), CLAY())))
        .children(c.music.clone().map(|l| status(format!("MUSIC-BOT · {l}"), CLAY())))
        .child(row().w_full().gap(6.0).center_y()
            .child(round("dock-mic", if c.muted { "Unmute" } else { "Mute" }, if c.muted || c.deafened { &ic::MIC_OFF } else { &ic::MIC }, c.muted || c.deafened, false).on_press(|s: &mut State| crate::toggle_mute(s)))
            .child(round("dock-deaf", if c.deafened { "Undeafen" } else { "Deafen" }, if c.deafened { &ic::DEAF } else { &ic::HEADPHONES }, c.deafened, false).on_press(|s: &mut State| crate::toggle_deafen(s)))
            .child(round("dock-cam", if c.camera { "Stop camera" } else { "Camera" }, &ic::VIDEO, c.camera, false).on_press(|s: &mut State| crate::call::send(crate::call::Cmd::Camera(!s.call.camera))))
            .child(round("dock-screen", if screen_on { "Stop sharing" } else { "Share screen" }, &ic::SCREEN, screen_on, false).on_press(|s: &mut State| crate::open_screen_picker(s)))
            .child(round("dock-music", if music_on { "Stop music" } else { "Share music" }, &ic::MUSIC, music_on, false).on_press(|s: &mut State| crate::open_music_picker(s)))
            .child(spacer())
            .child(round("dock-leave", "Leave call", &ic::LEAVE, false, true).on_press(|s: &mut State| crate::leave_call(s))))
        .transition(Transition::offset(0.0, 24.0))
        .motion(POP)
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

fn settings(s: &State) -> El {
    let mics = s.mics.iter().map(|(id, name)| {
        let id2 = id.clone();
        let on = s.cfg.mic.as_deref() == Some(id) || (s.cfg.mic.is_none() && Some(id) == s.mics.first().map(|m| &m.0));
        choice(format!("mic-{id}"), name, None, on, Some(&ic::MIC)).on_press(move |s: &mut State| {
            s.cfg.mic = Some(id2.clone());
            s.cfg.save();
            crate::call::send(crate::call::Cmd::Mic(id2.clone()));
        })
    });
    let speakers = s.speakers.iter().map(|(id, name)| {
        let id2 = id.clone();
        let on = s.cfg.speaker.as_deref() == Some(id) || (s.cfg.speaker.is_none() && Some(id) == s.speakers.first().map(|m| &m.0));
        choice(format!("spk-{id}"), name, None, on, Some(&ic::VOLUME)).on_press(move |s: &mut State| {
            s.cfg.speaker = Some(id2.clone());
            s.cfg.save();
            crate::call::send(crate::call::Cmd::Speaker(id2.clone()));
        })
    });
    let empty = |what: &str| text(format!("No {what} found yet.")).font(font(13.0, 450.0)).color(FAINT());
    sheet("settings", "Settings", "Appearance, and what you talk into and listen through.", 480.0)
        .child(col().key("settings-body").w_full().gap(18.0).grow(1.0).shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false })
            .child(col().gap(8.0).child(label_caps("Appearance")).child(segmented("theme", ["Light".to_owned(), "Dark".to_owned()], s.cfg.dark as usize, |s, i| {
                s.cfg.dark = i == 1;
                crate::ui::set_dark(s.cfg.dark);
                s.cfg.save();
                s.shimmer();
            })))
            .child(col().gap(8.0).child(label_caps("Microphone")).children(mics).children(s.mics.is_empty().then(|| empty("microphones"))))
            .child(col().gap(8.0).child(label_caps("Speaker")).children(speakers).children(s.speakers.is_empty().then(|| empty("speakers")))))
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
        Err(e) => col().gap(12.0).child(text(e.clone()).font(font(13.5, 550.0)).color(RED()).wrap().w_full())
            .child(button("open-privacy", "Open Privacy settings", Tone::Paper).on_press_tx(|_: &mut State, tx| {
                let _ = tx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture");
            })),
        Ok(v) if v.is_empty() => text("Looking for screens and windows…").font(font(13.5, 500.0)).color(FAINT()),
        Ok(v) => col().gap(6.0).w_full().children(v.iter().enumerate().map(|(i, src)| {
            let sub = format!("{}{} × {}", if src.app.is_empty() { String::new() } else { format!("{} · ", src.app) }, src.size.0, src.size.1);
            choice(format!("src-{i}"), &src.title, Some(&sub), s.pick == Some(i), Some(if src.window { &ic::CHAT } else { &ic::SCREEN }))
                .on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("screen-picker", "Share your screen", "Choose a screen or window. Hardware-encoded H.264, straight from the GPU.", 600.0)
        .child(col().key("src-list").w_full().grow(1.0).shrink().min_h(0.0).max_h(300.0).scroll(ScrollSpec { stick_bottom: false }).child(list))
        .child(row().w_full().gap(14.0)
            .child(col().grow(1.0).gap(8.0).child(label_caps("Resolution")).child(segmented("res", RESOLUTIONS.map(|r| r.0.to_owned()), s.cfg.res, |s, i| s.cfg.res = i)))
            .child(col().grow(1.0).gap(8.0).child(label_caps("Frame rate")).child(segmented("fps", FRAMERATES.map(|f| f.to_string()), s.cfg.fps, |s, i| s.cfg.fps = i))))
        .child(row().w_full().gap(10.0).child(spacer())
            .child(button("screen-cancel", "Cancel", Tone::Ghost).on_press(|s: &mut State| s.modal = Modal::None))
            .child(button("screen-go", "Start sharing", Tone::Clay).disabled(s.pick.is_none()).on_press(|s: &mut State| crate::start_screen(s))))
}

fn music_picker(s: &State) -> El {
    let list: El = match &s.apps {
        Err(e) => text(e.clone()).font(font(13.5, 550.0)).color(RED()).wrap().w_full(),
        Ok(v) if v.is_empty() => text("Looking for apps…").font(font(13.5, 500.0)).color(FAINT()),
        Ok(v) => col().gap(6.0).w_full().children(v.iter().enumerate().map(|(i, a)| {
            choice(format!("app-{i}"), &a.name, None, s.pick == Some(i), Some(&ic::MUSIC)).on_press(move |s: &mut State| s.pick = Some(i))
        })),
    };
    sheet("music-picker", "Share music", "Only this app's sound goes out, in stereo, as a separate “music-bot” in the call.", 460.0)
        .child(col().key("app-list").w_full().grow(1.0).shrink().min_h(0.0).max_h(340.0).scroll(ScrollSpec { stick_bottom: false }).child(list))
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
