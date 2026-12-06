//! Low data mode, after Alt-Cam: the sender ships only a tiny, auto-levelled grayscale picture
//! (it compresses to a few dozen kbit/s), and every viewer turns it into hard retro pixels.

use rune::native_surface::{ByteFrame, ColorInfo, Format};

/// The picture that goes over the wire: 160 × 90, the width Alt-Cam uses for its detail.
pub const W: u32 = 160;
pub const H: u32 = 90;
/// Each retro pixel becomes a 4 × 4 block on screen (640 × 360), so dots stay crisp.
const UP: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Retro {
    Dither,
    Diffuse,
    Handheld,
}

impl Retro {
    pub const ALL: [Retro; 3] = [Retro::Dither, Retro::Diffuse, Retro::Handheld];

    pub fn key(self) -> &'static str {
        match self {
            Retro::Dither => "dither",
            Retro::Diffuse => "diffuse",
            Retro::Handheld => "handheld",
        }
    }

    pub fn from_key(k: &str) -> Option<Retro> {
        Retro::ALL.into_iter().find(|r| r.key() == k)
    }

    fn palette(self) -> &'static [[u8; 3]] {
        match self {
            Retro::Dither | Retro::Diffuse => &[[20, 19, 18], [244, 241, 232]],
            Retro::Handheld => &[[15, 56, 15], [48, 98, 48], [139, 172, 15], [155, 188, 15]],
        }
    }
}

const BAYER: [f32; 16] = [0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.];

/// Running black and white points, eased like Alt-Cam so exposure doesn't pump.
#[derive(Default)]
pub struct Levels(Option<(f32, f32)>);

impl Levels {
    pub fn apply(&mut self, l: &mut [u8]) {
        let (lo, hi) = l.iter().fold((255u8, 0u8), |(a, b), &v| (a.min(v), b.max(v)));
        let (lo, hi) = match self.0 {
            Some((a, b)) => (a * 0.9 + lo as f32 * 0.1, b * 0.9 + hi as f32 * 0.1),
            None => (lo as f32, hi as f32),
        };
        self.0 = Some((lo, hi));
        let span = (hi - lo).max(40.0);
        for v in l {
            *v = (((*v as f32 - lo) / span) * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
}

/// Box-averages a `w × h` luma plane (rows `stride` bytes apart) down to `W × H`.
pub fn shrink(y: &[u8], stride: usize, w: usize, h: usize) -> Vec<u8> {
    let (bw, bh) = (w / W as usize, h / H as usize);
    let (bw, bh) = (bw.max(1), bh.max(1));
    let mut out = Vec::with_capacity((W * H) as usize);
    for oy in 0..H as usize {
        for ox in 0..W as usize {
            let (x0, y0) = (ox * w / W as usize, oy * h / H as usize);
            let mut sum = 0u32;
            for yy in y0..(y0 + bh).min(h) {
                let row = &y[yy * stride..];
                for xx in x0..(x0 + bw).min(w) {
                    sum += row[xx] as u32;
                }
            }
            out.push((sum / (bw * bh) as u32) as u8);
        }
    }
    out
}

/// Palette index per pixel for levelled luma `l` (`w × h`).
fn indices(l: &[u8], w: usize, style: Retro) -> Vec<u8> {
    let n = style.palette().len() as f32 - 1.0;
    match style {
        Retro::Dither => l.iter().enumerate().map(|(i, &v)| (v as f32 > (BAYER[((i / w) & 3) * 4 + (i % w & 3)] + 0.5) * 16.0) as u8).collect(),
        Retro::Handheld => l
            .iter()
            .enumerate()
            .map(|(i, &v)| ((v as f32 / 255.0) * n + (BAYER[((i / w) & 3) * 4 + (i % w & 3)] / 16.0 - 0.5) * 0.9).round().clamp(0.0, n) as u8)
            .collect(),
        Retro::Diffuse => {
            let h = l.len() / w;
            let mut e: Vec<f32> = l.iter().map(|&v| v as f32).collect();
            let mut out = vec![0u8; l.len()];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let on = e[i] > 127.5;
                    out[i] = on as u8;
                    let err = e[i] - if on { 255.0 } else { 0.0 };
                    if x + 1 < w {
                        e[i + 1] += err * 7.0 / 16.0;
                    }
                    if y + 1 < h {
                        if x > 0 {
                            e[i + w - 1] += err * 3.0 / 16.0;
                        }
                        e[i + w] += err * 5.0 / 16.0;
                        if x + 1 < w {
                            e[i + w + 1] += err / 16.0;
                        }
                    }
                }
            }
            out
        }
    }
}

/// BT.601 video-range YUV of an sRGB colour.
fn yuv([r, g, b]: [u8; 3]) -> [u8; 3] {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let y = 16.0 + (65.481 * r + 128.553 * g + 24.966 * b) / 255.0;
    let u = 128.0 + (-37.797 * r - 74.203 * g + 112.0 * b) / 255.0;
    let v = 128.0 + (112.0 * r - 93.786 * g - 18.214 * b) / 255.0;
    [y.round() as u8, u.round() as u8, v.round() as u8]
}

/// Styles levelled luma `l` (`w × h`) and blows it up into hard blocks as an NV12 frame.
pub fn render(l: &[u8], w: u32, h: u32, style: Retro) -> ByteFrame {
    let pal: Vec<[u8; 3]> = style.palette().iter().map(|&c| yuv(c)).collect();
    let idx = indices(l, w as usize, style);
    let (ow, oh) = (w * UP, h * UP);
    let mut py = vec![0u8; (ow * oh) as usize];
    let mut puv = vec![0u8; (ow * oh / 2) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let [cy, cu, cv] = pal[idx[y * w as usize + x] as usize];
            for dy in 0..UP as usize {
                let row = (y * UP as usize + dy) * ow as usize + x * UP as usize;
                py[row..row + UP as usize].fill(cy);
            }
            for dy in 0..(UP / 2) as usize {
                let row = (y * (UP / 2) as usize + dy) * ow as usize + x * UP as usize;
                for k in 0..(UP / 2) as usize {
                    puv[row + 2 * k] = cu;
                    puv[row + 2 * k + 1] = cv;
                }
            }
        }
    }
    ByteFrame { width: ow, height: oh, format: Format::Nv12Video, color: ColorInfo::default(), planes: [py, puv] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_only_palette_colours_in_crisp_blocks() {
        let ramp: Vec<u8> = (0..W * H).map(|i| ((i % W) * 255 / (W - 1)) as u8).collect();
        for style in Retro::ALL {
            let f = render(&ramp, W, H, style);
            assert_eq!((f.width, f.height), (W * UP, H * UP));
            let ys: Vec<u8> = style.palette().iter().map(|&c| yuv(c)[0]).collect();
            assert!(f.planes[0].iter().all(|v| ys.contains(v)), "{style:?} left the palette");
            let used = ys.iter().filter(|y| f.planes[0].contains(y)).count();
            assert_eq!(used, ys.len(), "{style:?} should use every tone on a full ramp");
            assert_eq!(f.planes[0][0], f.planes[0][(UP - 1) as usize], "blocks are flat");
            assert_eq!(Retro::from_key(style.key()), Some(style));
        }
    }

    #[test]
    fn shrinks_and_levels() {
        let (w, h) = (1280usize, 720usize);
        let y: Vec<u8> = (0..w * h).map(|i| if i % w < w / 2 { 100 } else { 140 }).collect();
        let mut l = shrink(&y, w, w, h);
        assert_eq!(l.len(), (W * H) as usize);
        assert_eq!((l[0], l[W as usize - 1]), (100, 140));
        Levels::default().apply(&mut l);
        assert_eq!((l[0], l[W as usize - 1]), (0, 255));
    }
}
