//! Design language: Anthropic-warm paper and ink, neo-brutalist ink borders and hard shadows,
//! frosted glass over soft colour fields, and liquid chrome on the few things that matter.

use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Color, El, Family, Icon, Shadow, Spring, TextStyle, el, icon, row, text};

pub const fn rgb(v: u32) -> Color {
    Color { r: ((v >> 16) & 255) as f32 / 255.0, g: ((v >> 8) & 255) as f32 / 255.0, b: (v & 255) as f32 / 255.0, a: 1.0 }
}

static DARK: AtomicBool = AtomicBool::new(false);

pub fn set_dark(on: bool) {
    DARK.store(on, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

macro_rules! tone_color {
    ($($name:ident = $light:literal / $dark:literal;)*) => {$(
        #[allow(non_snake_case)]
        pub fn $name() -> Color {
            rgb(if is_dark() { $dark } else { $light })
        }
    )*};
}

tone_color! {
    INK = 0x111111 / 0xF2F2F2;
    IVORY = 0xF4F4F3 / 0x000000;
    PAPER = 0xE9E9E8 / 0x0A0A0A;
    MUTED = 0x5E5E5C / 0x9A9A9A;
    FAINT = 0x8F8F8D / 0x5E5E5E;
    CLAY = 0xCFCFCD / 0x262626;
    CLAY_DEEP = 0x2A2A2A / 0xE6E6E6;
    OLIVE = 0x111111 / 0xFFFFFF;
    SKY = 0xBDBDBB / 0x161616;
    HEATHER = 0xFFFFFF / 0x1F1F1F;
    SAND = 0xA9A9A7 / 0x0E0E0E;
    RED = 0xB8473C / 0xD0594C;
    WHITE = 0xFFFFFF / 0x0A0A0A;
}

/// Display face: high-contrast Didone for titles, always at its regular cut.
pub const SERIF: Family = Family::Named("Didot, Bodoni 72, Iowan Old Style, serif");
/// Text face: Avenir Next's geometric warmth for everything people read and type.
pub const SANS: Family = Family::Named("Avenir Next, Helvetica Neue, sans-serif");

pub fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: SANS, ..TextStyle::new(size, weight) }
}
pub fn serif(size: f32, _weight: f32) -> TextStyle {
    TextStyle { family: SERIF, tracking: 0.2, ..TextStyle::new(size, 400.0) }
}
pub fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: Family::SystemMono, tracking: 0.6, ..TextStyle::new(size, weight) }
}

pub const SNAP: Spring = Spring::new(0.22, 0.0);
pub const POP: Spring = Spring::new(0.32, 0.22);
pub const GLIDE: Spring = Spring::new(0.42, 0.0);

/// A neo-brutalist hard shadow: solid ink, offset, no blur.
pub fn hard(x: f32) -> Shadow {
    Shadow { x, y: x, blur: 0.0, spread: 0.0, color: INK(), inset: false }
}

/// Frosted glass card: blurs what's behind it, a bright rim and a soft drop.
pub fn glass(e: El, radius: f32) -> El {
    e.radius(radius)
        .backdrop_blur(28.0)
        .fill(WHITE().alpha(if is_dark() { 0.62 } else { 0.52 }))
        .border(1.0, if is_dark() { rgb(0xFFFFFF).alpha(0.1) } else { rgb(0xFFFFFF).alpha(0.85) })
        .box_shadow(Shadow { x: 0.0, y: 18.0, blur: 48.0, spread: -12.0, color: rgb(0).alpha(if is_dark() { 0.55 } else { 0.18 }), inset: false })
}

/// Paper card with an ink border and hard shadow.
pub fn slab(e: El, radius: f32, shadow: f32) -> El {
    e.radius(radius).fill(IVORY()).border(2.0, INK()).box_shadow(hard(shadow))
}

pub enum Tone {
    Clay,
    Paper,
    Ghost,
    Olive,
}

fn tone(t: &Tone) -> (Color, Color, Color) {
    match t {
        Tone::Clay => (CLAY(), INK(), INK()),
        Tone::Paper => (IVORY(), INK(), INK()),
        Tone::Ghost => (WHITE().alpha(0.0), INK(), INK().alpha(0.0)),
        Tone::Olive => (OLIVE(), IVORY(), INK()),
    }
}

/// A chunky, tactile button: it sinks into its shadow when pressed.
pub fn button(key: &str, label: &str, t: Tone) -> El {
    let (bg, fg, border) = tone(&t);
    let ghost = matches!(t, Tone::Ghost);
    let mut b = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .h(40.0)
        .px(18.0)
        .center()
        .gap(8.0)
        .radius(10.0)
        .fill(bg)
        .press_motion(SNAP, POP)
        .child(text(label).font(font(14.0, 650.0)).color(fg));
    if ghost {
        b = b.hover_fill(INK().alpha(0.06)).press_fill(INK().alpha(0.1));
    } else {
        b = b.border(2.0, border).box_shadow(hard(3.0)).press_offset(3.0, 3.0).hover_brightness(1.04);
    }
    b
}

/// A round key on the chrome bar, all metal: a dome pushed out of the bar's own window-anchored
/// chrome (so its reflections slide with the bar as the window resizes), the icon engraved into
/// it. Active keys go gunmetal, leave runs red.
pub fn key_button(key: &str, label: &str, i: &'static Icon, on: bool, danger: bool) -> El {
    let ink = rgb(0x111111);
    let tint = match (on, danger) {
        (_, true) => Some(0xC4483C),
        (true, _) => Some(0x3A3D42),
        _ => None,
    };
    let metal = rune::effect(crate::fx::KEY).absolute(0.0, 0.0).w_full().h_full().radius(22.0);
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .hit()
        .size(44.0, 44.0)
        .radius(22.0)
        .center()
        .border(1.0, ink.alpha(0.6))
        .box_shadow(Shadow { x: 0.0, y: 1.0, blur: 0.0, spread: 0.5, color: rgb(0xFFFFFF).alpha(0.55), inset: false })
        .hover_brightness(1.08)
        .press_scale(0.9)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(match tint {
            Some(t) => metal.effect_data(crate::fx::tint(t)),
            None => metal,
        })
        .child(engraved(i, 19.0, tint.is_some()))
}

/// An icon cut into metal: a dark glyph with a bright lip under it on plain chrome, a white
/// glyph with a dark lip above it on tinted metal.
pub fn engraved(i: &'static Icon, size: f32, dark_metal: bool) -> El {
    let (fg, lip, dy) = if dark_metal { (rgb(0xFFFFFF), rgb(0).alpha(0.6), -1.0) } else { (rgb(0x070809), rgb(0xFFFFFF).alpha(0.95), 1.0) };
    let polish = if dark_metal { rgb(0).alpha(0.0) } else { rgb(0xFFFFFF).alpha(0.5) };
    let glow = size * 1.6;
    el().size(size, size)
        .child(el().absolute(-(glow - size) / 2.0, -(glow - size) / 2.0).size(glow, glow).radial_gradient([0.5, 0.5], glow / 2.0, [(0.0, polish), (0.55, polish.alpha(polish.a * 0.5)), (1.0, polish.alpha(0.0))]))
        .child(icon(i, size).color(lip).absolute(0.0, dy))
        .child(icon(i, size).color(fg).absolute(0.0, 0.0))
}

/// Text cut into metal the same way as [`engraved`].
pub fn engraved_text(t: &str, style: TextStyle, dark_metal: bool) -> El {
    let (fg, lip, dy) = if dark_metal { (rgb(0xFFFFFF), rgb(0).alpha(0.6), -1.0) } else { (rgb(0x070809), rgb(0xFFFFFF).alpha(0.95), 1.0) };
    el().child(text(t.to_owned()).font(style).color(lip).absolute(0.0, dy)).child(text(t.to_owned()).font(style).color(fg))
}

/// `#rrggbb` as `0xRRGGBB`, falling back to plain chrome.
pub fn hex_u32(c: &str) -> u32 {
    c.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0xE9ECF0)
}

/// A user as a sphere of chrome in their chosen tint.
pub fn ball(color: &str, size: f32) -> El {
    el().size(size, size)
        .radius(size / 2.0)
        .box_shadow(Shadow { x: 0.0, y: size * 0.08, blur: size * 0.16, spread: 0.0, color: rgb(0).alpha(0.28), inset: false })
        .child(rune::effect(crate::fx::BALL).effect_data(crate::fx::tint(hex_u32(color))).absolute(0.0, 0.0).w_full().h_full().radius(size / 2.0))
}

pub fn label_caps(s: &str) -> El {
    text(s.to_uppercase()).font(mono(10.5, 600.0)).color(FAINT())
}


/// A liquid-chrome capsule drawn by the compositor (see `fx.rs`), with content on top.
pub fn chrome(e: El, radius: f32) -> El {
    e.radius(radius).border(2.0, rgb(0x111111)).box_shadow(Shadow { x: 2.0, y: 2.0, blur: 0.0, spread: 0.0, color: rgb(0x111111), inset: false }).clip_rounded(radius)
}

pub fn chrome_fill(radius: f32) -> El {
    rune::effect(crate::fx::BAR).absolute(0.0, 0.0).w_full().h_full().radius(radius)
}

/// The soft colour field behind every glass surface.
pub fn backdrop() -> El {
    let k = if is_dark() { 0.3 } else { 1.0 };
    let blob = |x: f32, y: f32, d: f32, c: Color| {
        el().absolute(x, y).size(d, d).radial_gradient([0.5, 0.5], d / 2.0, [(0.0, c.alpha(0.55 * k)), (0.55, c.alpha(0.18 * k)), (1.0, c.alpha(0.0))])
    };
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .clip_soft(0.0)
        .fill(IVORY())
        .child(blob(-220.0, -260.0, 820.0, CLAY()))
        .child(blob(620.0, 380.0, 900.0, SKY()))
        .child(blob(160.0, 520.0, 640.0, HEATHER()))
        .child(blob(980.0, -200.0, 700.0, SAND()))
}

pub fn spacer() -> El {
    el().grow(1.0)
}




macro_rules! lucide {
    ($name:ident, $id:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>"),
        };
    };
}

pub mod ic {
    use super::Icon;
    lucide!(MIC, "mic", r#"<path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><line x1="12" x2="12" y1="19" y2="22"/>"#);
    lucide!(MIC_OFF, "mic-off", r#"<line x1="2" x2="22" y1="2" y2="22"/><path d="M18.89 13.23A7.12 7.12 0 0 0 19 12v-2"/><path d="M5 10v2a7 7 0 0 0 12 5"/><path d="M15 9.34V5a3 3 0 0 0-5.68-1.33"/><path d="M9 9v3a3 3 0 0 0 5.12 2.12"/><line x1="12" x2="12" y1="19" y2="22"/>"#);
    lucide!(HEADPHONES, "headphones", r#"<path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3"/>"#);
    lucide!(DEAF, "headphone-off", r#"<path d="M21 14h-1.343"/><path d="M9.128 3.47A9 9 0 0 1 21 12v3.343"/><path d="m2 2 20 20"/><path d="M20.414 20.414A2 2 0 0 1 19 21h-1a2 2 0 0 1-2-2v-3"/><path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 2.636-6.364"/>"#);
    lucide!(VIDEO, "video", r#"<path d="m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5"/><rect x="2" y="6" width="14" height="12" rx="2"/>"#);
    lucide!(SCREEN, "monitor-up", r#"<path d="m9 10 3-3 3 3"/><path d="M12 13V7"/><rect width="20" height="14" x="2" y="3" rx="2"/><path d="M12 17v4"/><path d="M8 21h8"/>"#);
    lucide!(MUSIC, "music", r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#);
    lucide!(LEAVE, "phone-off", r#"<path d="M10.1 13.9a14 14 0 0 0 3.732 2.668 1 1 0 0 0 1.213-.303l.355-.465A2 2 0 0 1 17 15h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2 18 18 0 0 1-12.728-5.272"/><path d="M22 2 2 22"/><path d="M4.76 13.582A18 18 0 0 1 2 4a2 2 0 0 1 2-2h3a2 2 0 0 1 2 2v3a2 2 0 0 1-.8 1.6l-.468.351a1 1 0 0 0-.292 1.233 14 14 0 0 0 .244.473"/>"#);
    lucide!(GEAR, "settings", r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#);
    lucide!(CLIP, "paperclip", r#"<path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551"/>"#);
    lucide!(SEND, "send", r#"<path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/><path d="m21.854 2.147-10.94 10.939"/>"#);
    lucide!(VOLUME, "volume-2", r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#);
    lucide!(VOLUME_X, "volume-x", r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><line x1="22" x2="16" y1="9" y2="15"/><line x1="16" x2="22" y1="9" y2="15"/>"#);
    lucide!(X, "x", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#);
    lucide!(FILE, "file", r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"#);
    lucide!(CHAT, "message-square", r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#);
    lucide!(CHEVRON, "chevron-down", r#"<path d="m6 9 6 6 6-6"/>"#);
    lucide!(CHECK, "check", r#"<path d="M20 6 9 17l-5-5"/>"#);
    lucide!(EXPAND, "maximize-2", r#"<path d="M15 3h6v6"/><path d="m21 3-7 7"/><path d="m3 21 7-7"/><path d="M9 21H3v-6"/>"#);
    lucide!(SHRINK, "minimize-2", r#"<path d="m14 10 7-7"/><path d="M20 10h-6V4"/><path d="m3 21 7-7"/><path d="M4 14h6v6"/>"#);
    lucide!(PEN, "pen-line", r#"<path d="M12 20h9"/><path d="M16.376 3.622a1 1 0 0 1 3.002 3.002L7.368 18.635a2 2 0 0 1-.855.506l-2.872.838a.5.5 0 0 1-.62-.62l.838-2.872a2 2 0 0 1 .506-.854z"/>"#);
}
