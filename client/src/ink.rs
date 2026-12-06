//! Drawing over someone's shared screen. Viewers draw on the stream's tile; strokes go to the
//! room as small data packets in the video's own 0–1 coordinates. Everyone watching sees them on
//! the tile, and the streamer sees them on their real screen (`overlay.rs`). Each stroke fades shortly after the pen lifts.

use std::time::Duration;

use rune::{Color, Drag, Phase, SurfaceFit, SurfacePlace};
use serde::{Deserialize, Serialize};

use crate::api::RT;
use crate::{State, call, overlay, ui};

/// How long a finished stroke stays before it fades.
const LINGER: Duration = Duration::from_millis(1400);

pub struct Stroke {
    pub key: String,
    pub target: String,
    pub color: Color,
    pub pts: Vec<[f32; 2]>,
}

/// One packet: new points of stroke `s` by the sender, on `t`'s screen.
#[derive(Serialize, Deserialize)]
pub struct Msg {
    t: String,
    s: u32,
    c: u32,
    p: Vec<[f32; 2]>,
    e: bool,
}

/// The video's rectangle inside a `w × h` element, letterboxed and centred as rune draws
/// `SurfaceFit::Fit` for a `size` picture.
pub fn fit(w: f32, h: f32, size: Option<(u32, u32)>) -> [f32; 4] {
    let a = size.map_or(w / h.max(1.0), |(iw, ih)| iw as f32 / ih as f32);
    if w / h.max(1.0) > a {
        let cw = h * a;
        [(w - cw) / 2.0, 0.0, cw, h]
    } else {
        let ch = w / a;
        [0.0, (h - ch) / 2.0, w, ch]
    }
}

/// Where the pen is in the picture (0–1), by rune's own inverse of how it placed the video.
fn picture_point(d: &Drag, size: (u32, u32)) -> Option<[f32; 2]> {
    let [x, y] = SurfaceFit::Fit.source_point_clamped(SurfacePlace::CENTRED, [d.w, d.h], size, [d.x, d.y])?;
    Some([x / size.0 as f32, y / size.1 as f32])
}

pub fn drag(s: &mut State, target: &str, size: Option<(u32, u32)>, d: &Drag) {
    let Some(p) = size.and_then(|z| picture_point(d, z)) else { return };
    if matches!(d.phase, Phase::Down) {
        s.ink_seq += 1;
    }
    let m = Msg { t: target.to_owned(), s: s.ink_seq, c: ui::hex_u32(&s.me.as_ref().map(|u| u.color.clone()).unwrap_or_default()), p: vec![p], e: matches!(d.phase, Phase::Up) };
    if let Ok(bytes) = serde_json::to_vec(&m) {
        call::send(call::Cmd::Ink(bytes));
    }
    let me = format!("u{}", s.me_id());
    apply(s, &me, m);
}

/// A packet from `from` (or our own pen).
pub fn received(s: &mut State, from: &str, bytes: &[u8]) {
    if let Ok(m) = serde_json::from_slice::<Msg>(bytes) {
        apply(s, from, m);
    }
}

fn apply(s: &mut State, from: &str, m: Msg) {
    let key = format!("{from}:{}", m.s);
    let mine = m.t == format!("u{}", s.me_id());
    let at = match s.ink.iter().position(|k| k.key == key) {
        Some(i) => i,
        None => {
            // A stroke that never got its pen-up still fades.
            if s.ink.len() > 64 {
                let old = s.ink.remove(0);
                overlay::fade(&old.key);
            }
            s.ink.push(Stroke { key: key.clone(), target: m.t.clone(), color: ui::rgb(m.c), pts: vec![] });
            s.ink.len() - 1
        }
    };
    let k = &mut s.ink[at];
    k.pts.extend(m.p.iter().map(|&[x, y]| [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)]));
    if mine {
        overlay::draw(&key, m.c, &k.pts);
    }
    if m.e {
        let h = s.handle.clone();
        RT.spawn(async move {
            tokio::time::sleep(LINGER).await;
            h.update(move |s, _| {
                s.ink.retain(|k| k.key != key);
                overlay::fade(&key);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stroke point drawn back over the tile lands on the picture point the pen took it from.
    #[test]
    fn pen_and_drawing_agree_with_runes_placement() {
        for (el, img) in [([640.0, 360.0], (1920, 1080)), ([500.0, 400.0], (3024, 1964)), ([300.0, 600.0], (1280, 720)), ([1512.0, 982.0], (1512, 982))] {
            let [x0, y0, cw, ch] = fit(el[0], el[1], Some(img));
            for u in [0.0f32, 0.1, 0.5, 0.83, 1.0] {
                let p = [x0 + u * cw, y0 + (1.0 - u) * ch];
                let [sx, sy] = SurfaceFit::Fit.source_point_clamped(SurfacePlace::CENTRED, el, img, p).unwrap();
                let (ex, ey) = (u * img.0 as f32, (1.0 - u) * img.1 as f32);
                let tol = img.0 as f32 / cw * 1.01;
                assert!((sx - ex).abs() <= tol && (sy - ey).abs() <= tol, "{el:?} {img:?} u={u}: ({sx}, {sy}) vs ({ex}, {ey})");
            }
        }
    }
}
