//! Design language: Apple's Liquid Glass. Few large translucent sheets with a lit rim and a soft
//! drop over a calm window, San Francisco type, system colours, and one accent.
//!
//! Glass only blurs where there is detail behind it (sheets over the app, the composer over the
//! feed). Over the smooth backdrop a blur would change nothing, so those panes skip it and cost
//! no more than a plain fill.

use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Color, El, Family, Icon, Shadow, Spring, TextStyle, el, icon, row, text};

/// `0xRRGGBB` in sRGB, as designers and CoreGraphics mean it (rune's `Color` is linear).
pub fn rgb(v: u32) -> Color {
    let c = |s: u32| rune::color::srgb_decode(((v >> s) & 255) as f32 / 255.0);
    Color { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

static DARK: AtomicBool = AtomicBool::new(false);
static VIDEO: AtomicBool = AtomicBool::new(false);

/// While video plays the whole window redraws every frame, so glass stops blurring then.
pub fn set_video(on: bool) {
    VIDEO.store(on, Ordering::Relaxed);
}

pub fn video() -> bool {
    VIDEO.load(Ordering::Relaxed)
}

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
    LABEL = 0x1D1D1F / 0xF5F5F7;
    SECONDARY = 0x6E6E73 / 0x98989F;
    TERTIARY = 0xA1A1A6 / 0x636368;
    WINDOW = 0xEEEEF1 / 0x151517;
    ACCENT = 0x0A7AFF / 0x0A84FF;
    RED = 0xFF3B30 / 0xFF453A;
    GREEN = 0x28C840 / 0x30D158;
}

/// The neutral that sits on any background: separators, control fills, hover.
pub fn tint(a: f32) -> Color {
    if is_dark() { rgb(0xFFFFFF).alpha(a * 1.4) } else { rgb(0x000000).alpha(a) }
}

/// The macOS system font (San Francisco, with its optical sizes and tracking).
pub const SANS: Family = Family::Named("System Font, Helvetica Neue, sans-serif");

pub fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: SANS, ..TextStyle::new(size, weight) }
}
pub fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle { family: Family::SystemMono, ..TextStyle::new(size, weight) }
}

pub const SNAP: Spring = Spring::new(0.22, 0.0);
pub const POP: Spring = Spring::new(0.32, 0.22);
pub const GLIDE: Spring = Spring::new(0.42, 0.0);

fn drop(y: f32, blur: f32, a: f32) -> Shadow {
    Shadow { x: 0.0, y, blur, spread: 0.0, color: rgb(0).alpha(a), inset: false }
}

/// A pane of glass: translucent body, a sheen falling from the top, a rim lit from above and a
/// soft two-layer drop.
pub fn glass(e: El, radius: f32) -> El {
    let d = is_dark();
    e.radius(radius)
        .continuous_corners()
        .fill(if d { rgb(0x26262A).alpha(0.62) } else { rgb(0xFFFFFF).alpha(0.58) })
        .gradient(rgb(0xFFFFFF).alpha(if d { 0.05 } else { 0.32 }), rgb(0xFFFFFF).alpha(0.0))
        .border_gradient(1.0, rgb(0xFFFFFF).alpha(if d { 0.2 } else { 0.95 }), rgb(0xFFFFFF).alpha(if d { 0.05 } else { 0.4 }))
        .box_shadow(drop(12.0, 36.0, if d { 0.45 } else { 0.1 }))
        .box_shadow(drop(1.0, 3.0, if d { 0.4 } else { 0.06 }))
}

/// Glass over detailed content (sheets, the toast, the composer): it blurs and brightens what's
/// behind, or turns nearly opaque instead while video makes every frame pay for the blur.
pub fn frosted(e: El, radius: f32) -> El {
    let (d, v) = (is_dark(), video());
    let e = glass(e, radius).fill(if d { rgb(0x232327).alpha(if v { 0.94 } else { 0.8 }) } else { rgb(0xF8F8FA).alpha(if v { 0.94 } else { 0.78 }) });
    if v { e } else { e.backdrop_blur(32.0) }
}

/// A dark glass pill for controls floating over video.
pub fn hud(e: El, radius: f32) -> El {
    e.radius(radius)
        .continuous_corners()
        .fill(rgb(0x1C1C1E).alpha(0.55))
        .border_gradient(1.0, rgb(0xFFFFFF).alpha(0.22), rgb(0xFFFFFF).alpha(0.06))
        .box_shadow(drop(4.0, 14.0, 0.3))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Secondary,
    Danger,
}

/// A capsule push button, as in macOS 26.
pub fn button(key: &str, label: &str, t: Tone) -> El {
    let (bg, fg) = match t {
        Tone::Primary => (ACCENT(), rgb(0xFFFFFF)),
        Tone::Secondary => (tint(0.07), LABEL()),
        Tone::Danger => (tint(0.07), RED()),
    };
    let b = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .h(32.0)
        .px(16.0)
        .center()
        .gap(6.0)
        .radius(16.0)
        .fill(bg)
        .press_scale(0.97)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(text(label).font(font(13.5, 590.0)).color(fg));
    match t {
        Tone::Primary => b
            .gradient(rgb(0xFFFFFF).alpha(0.16), rgb(0xFFFFFF).alpha(0.0))
            .border_gradient(1.0, rgb(0xFFFFFF).alpha(0.3), rgb(0xFFFFFF).alpha(0.0))
            .box_shadow(Shadow { x: 0.0, y: 2.0, blur: 8.0, spread: 0.0, color: ACCENT().alpha(0.35), inset: false })
            .hover_brightness(1.06),
        _ => b.hover_fill(tint(0.11)).press_fill(tint(0.15)),
    }
}

/// A round borderless toolbar button.
pub fn icon_button(key: &str, label: &str, i: &'static Icon, size: f32) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .hit()
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .hover_fill(tint(0.07))
        .press_fill(tint(0.12))
        .press_scale(0.94)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(i, (size * 0.5).round()).color(SECONDARY()))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Off,
    On,
    Alert,
    Leave,
}

/// A call control inside the toolbar's glass capsule.
pub fn key_button(key: &str, label: &str, i: &'static Icon, state: Key) -> El {
    let (bg, fg) = match state {
        Key::Off => (tint(0.0), LABEL()),
        Key::On => (ACCENT(), rgb(0xFFFFFF)),
        Key::Alert => (RED().alpha(0.14), RED()),
        Key::Leave => (RED(), rgb(0xFFFFFF)),
    };
    let w = if state == Key::Leave { 48.0 } else { 34.0 };
    let b = el()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .hit()
        .size(w, 34.0)
        .radius(17.0)
        .center()
        .fill(bg)
        .press_scale(0.94)
        .press_motion(SNAP, POP)
        .motion(SNAP)
        .child(icon(i, 17.0).color(fg));
    match state {
        Key::Off | Key::Alert => b.hover_fill(if state == Key::Off { tint(0.08) } else { RED().alpha(0.2) }),
        _ => b.gradient(rgb(0xFFFFFF).alpha(0.18), rgb(0xFFFFFF).alpha(0.0)).hover_brightness(1.08),
    }
}

/// `#rrggbb` as `0xRRGGBB`, falling back to silver.
pub fn hex_u32(c: &str) -> u32 {
    c.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0xE9ECF0)
}

/// A user as a glossy orb in their chosen tint.
pub fn ball(color: &str, size: f32) -> El {
    let c = rgb(hex_u32(color));
    el().size(size, size)
        .radius(size / 2.0)
        .fill(c)
        .gradient(rgb(0xFFFFFF).alpha(0.0), rgb(0).alpha(0.22))
        .radial_gradient([0.34, 0.24], size * 0.62, [(0.0, rgb(0xFFFFFF).alpha(0.85)), (0.3, rgb(0xFFFFFF).alpha(0.28)), (1.0, rgb(0xFFFFFF).alpha(0.0))])
        .border_gradient(0.75, rgb(0xFFFFFF).alpha(0.55), rgb(0).alpha(0.12))
        .box_shadow(Shadow { x: 0.0, y: size * 0.06, blur: size * 0.2, spread: 0.0, color: c.alpha(0.4), inset: false })
}

/// The app's mark: a rounded square of blue glass with a speech bubble.
pub fn logo(size: f32) -> El {
    el().key(format!("logo-{size}"))
        .size(size, size)
        .radius(size * 0.2237)
        .continuous_corners()
        .center()
        .fill(rgb(0x2F7BFF))
        .linear_gradient(2.6, [(0.0, rgb(0x5AC8FA)), (0.55, rgb(0x2F7BFF)), (1.0, rgb(0x6E4BFF))])
        .border_gradient(1.0, rgb(0xFFFFFF).alpha(0.55), rgb(0xFFFFFF).alpha(0.1))
        .box_shadow(drop(size * 0.08, size * 0.3, 0.25))
        .child(icon(&ic::CHAT, size * 0.5).color(rgb(0xFFFFFF)))
}

/// A form or sidebar section heading.
pub fn heading(s: &str) -> El {
    text(s.to_owned()).font(font(11.5, 650.0)).color(TERTIARY())
}

/// The window behind every pane: a calm base with soft colour pooled where the sidebar's glass
/// sits, so the glass has something to carry.
pub fn backdrop() -> El {
    let d = is_dark();
    let k = if d { 0.5 } else { 0.75 };
    let blob = |x: f32, y: f32, r: f32, c: u32| {
        let c = rgb(c);
        el().absolute(x, y).size(r * 2.0, r * 2.0).radial_gradient([0.5, 0.5], r, [(0.0, c.alpha(k)), (0.5, c.alpha(0.35 * k)), (1.0, c.alpha(0.0))])
    };
    let (a, b, c, e) = if d { (0x2B4C9B, 0x5B2B8C, 0x8C2B5E, 0x1E6B6B) } else { (0x9CC6FF, 0xC9B4FF, 0xFFB8D2, 0xA8E6D4) };
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .clip_soft(0.0)
        .fill(WINDOW())
        .child(blob(-260.0, -220.0, 420.0, a))
        .child(blob(-200.0, 260.0, 380.0, b))
        .child(blob(40.0, 520.0, 340.0, c))
        .child(blob(820.0, -360.0, 520.0, e))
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
    lucide!(SEND, "arrow-up", r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#);
    lucide!(VOLUME, "volume-2", r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.364 18.364a9 9 0 0 0 0-12.728"/>"#);
    lucide!(VOLUME_X, "volume-x", r#"<path d="M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z"/><line x1="22" x2="16" y1="9" y2="15"/><line x1="16" x2="22" y1="9" y2="15"/>"#);
    lucide!(X, "x", r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#);
    lucide!(FILE, "file", r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"#);
    lucide!(CHAT, "message-circle", r#"<path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z"/>"#);
    lucide!(WINDOW, "app-window", r#"<rect x="2" y="4" width="20" height="16" rx="2"/><path d="M10 4v4"/><path d="M2 8h20"/><path d="M6 4v4"/>"#);
    lucide!(HASH, "hash", r#"<line x1="4" x2="20" y1="9" y2="9"/><line x1="4" x2="20" y1="15" y2="15"/><line x1="10" x2="8" y1="3" y2="21"/><line x1="16" x2="14" y1="3" y2="21"/>"#);
    lucide!(CHEVRON, "chevrons-up-down", r#"<path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/>"#);
    lucide!(CHEVRON_RIGHT, "chevron-right", r#"<path d="m9 18 6-6-6-6"/>"#);
    lucide!(CHECK, "check", r#"<path d="M20 6 9 17l-5-5"/>"#);
    lucide!(EXPAND, "maximize-2", r#"<path d="M15 3h6v6"/><path d="m21 3-7 7"/><path d="m3 21 7-7"/><path d="M9 21H3v-6"/>"#);
    lucide!(SHRINK, "minimize-2", r#"<path d="m14 10 7-7"/><path d="M20 10h-6V4"/><path d="m3 21 7-7"/><path d="M4 14h6v6"/>"#);
    lucide!(PEN, "pen-line", r#"<path d="M12 20h9"/><path d="M16.376 3.622a1 1 0 0 1 3.002 3.002L7.368 18.635a2 2 0 0 1-.855.506l-2.872.838a.5.5 0 0 1-.62-.62l.838-2.872a2 2 0 0 1 .506-.854z"/>"#);
    lucide!(TRASH, "trash-2", r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>"#);
    lucide!(SPARKLES, "sparkles", r#"<path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/><path d="M20 3v4"/><path d="M22 5h-4"/><path d="M4 17v2"/><path d="M5 18H3"/>"#);
    lucide!(USERS, "users", r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#);
}
