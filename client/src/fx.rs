//! Draws `rune::effect(1)` slots as liquid chrome. The metal is still unless `State::shimmer_until`
//! is in the future, so a resting window costs nothing.

use rune::compose::{Compositor, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{Fx, FxFrame, FxOptions, FxRenderer, FxSlot, LiquidMetalParams, Shape};

use crate::State;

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
                Fx::fill(LiquidMetalParams { flow: 0.35, ..LiquidMetalParams::chrome() }).on(Shape::rounded(x, y, w, h, r)).at(1.7 + t).opacity(i.fill[3])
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
