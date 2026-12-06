//! Draws `rune::effect` slots as liquid chrome. The metal is still unless `State::shimmer_until`
//! is in the future, so a resting window costs nothing.
//!
//! [`BAR`] is the dock's slab. [`KEY`] caps share its window-anchored surface, so they read as
//! domes pushed out of the same sheet and slide through its reflections as the window resizes.
//! [`BALL`] is a self-contained tinted sphere (avatars).

use rune::compose::{Compositor, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{FillAnchor, Fx, FxFrame, FxOptions, FxRenderer, FxSlot, LiquidMetalParams, Shape};

use crate::State;

pub const BAR: u32 = 1;
pub const KEY: u32 = 2;
pub const BALL: u32 = 3;

/// The `effect_data` payload that tints a slot's metal (`0xRRGGBB`).
pub fn tint(hex: u32) -> [f32; 4] {
    [f32::from_bits(hex), 1.0, 0.0, 0.0]
}

fn metal(mark: u32, data: [f32; 4], radius: f32) -> LiquidMetalParams {
    let base = LiquidMetalParams { flow: 0.35, ..LiquidMetalParams::chrome() };
    let mut p = match mark {
        KEY => LiquidMetalParams { bevel: radius * 0.85, dome: 0.6, contrast: 0.95, ..base },
        BALL => LiquidMetalParams { bevel: radius, dome: 1.0, flow: 0.2, scale: 60.0, contrast: 1.1, anchor: FillAnchor::Element, ..base },
        _ => base,
    };
    if data[1] == 1.0 {
        p.tint = rune_fx::rgb(data[0].to_bits());
    }
    p
}

#[derive(Default)]
pub struct Chrome {
    fx: Option<(FxRenderer, rune::compose::DeviceKey)>,
    t: f32,
    live: bool,
}

impl Compositor<State> for Chrome {
    fn render(&mut self, f: &mut Frame<'_, State>) {
        let (device, queue, size) = (f.device, f.queue, f.size);
        self.live = f.rt.state.shimmer_until.is_some_and(|t| t > std::time::Instant::now());
        if self.live {
            self.t += f.dt.min(0.05) as f32;
        }
        let slots: Vec<(u32, rune::render::Instance)> =
            f.rt.instances.iter().enumerate().filter(|(_, i)| i.params[1] == KIND_EFFECT).map(|(n, i)| (n as u32, *i)).collect();
        if slots.is_empty() {
            let clear = f.rt.clear_color();
            f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
            f.ui.draw(f.encoder, f.target, clear);
            return;
        }
        let key = f.device_key();
        if self.fx.as_ref().is_none_or(|(_, k)| *k != key) {
            let mut r = FxRenderer::new(device, f.format, FxOptions::default());
            r.add_format(device, wgpu::TextureFormat::Rgba16Float);
            self.fx = Some((r, key));
        }
        let fx = &mut self.fx.as_mut().unwrap().0;
        fx.set_srgb_blend(f.srgb_blend());
        let t = self.t;
        let layers: Vec<_> = slots
            .iter()
            .map(|(_, i)| {
                let k = i.params[3];
                let [x, y, w, h] = i.rect.map(|v| v / k);
                let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                Fx::fill(metal(i.effect_mark().unwrap_or(BAR), i.uv, r)).on(Shape::rounded(x, y, w, h, r)).at(1.7 + t).opacity(i.fill[3])
            })
            .collect();
        let places: Vec<_> = slots.iter().map(|(_, i)| FxSlot::default().scale(i.params[3]).clip(i.clip, i.fade)).collect();
        fx.prepare_with_slots(device, queue, &FxFrame { viewport: [size.0, size.1], scale: 1.0, layers: &layers, backdrop: None, sources: &[] }, &places);
        let clear = f.rt.clear_color();
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |phase, s: &EffectSite<'_>| {
            if let EffectPhase::Draw(pass) = phase
                && let Some(k) = slots.iter().position(|(at, _)| *at == s.index)
            {
                fx.draw_layer_in(pass, s.format, s.origin, k);
            }
        });
    }

    fn release_gpu(&mut self) {
        self.fx = None;
    }

    fn animating(&self) -> bool {
        self.live
    }
}
