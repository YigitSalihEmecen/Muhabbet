//! Draws `rune::effect(GLASS)` slots as Liquid Glass: a frosted lens that bends what is behind
//! it at the rim. Nothing here moves on its own, so a resting window draws zero frames; the lens
//! only runs when something else redraws the window.

use rune::compose::{Compositor, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{Fx, FxFrame, FxOptions, FxRenderer, FxSlot, LensParams, Shape};

use crate::State;

pub const GLASS: u32 = 1;

fn lens() -> LensParams {
    let dark = crate::ui::is_dark();
    LensParams {
        bevel: 18.0,
        depth: 14.0,
        dispersion: 0.06,
        magnification: 1.0,
        frost: 0.85,
        shadow: 0.2,
        rim: 0.9,
        tint: rune_fx::rgb(if dark { 0x26262A } else { 0xFFFFFF }),
        veil: if dark { 0.55 } else { 0.5 },
        ..LensParams::default()
    }
}

#[derive(Default)]
pub struct Chrome {
    fx: Option<(FxRenderer, rune::compose::DeviceKey)>,
}

impl Compositor<State> for Chrome {
    fn render(&mut self, f: &mut Frame<'_, State>) {
        let (device, queue, size) = (f.device, f.queue, f.size);
        let slots: Vec<(u32, rune::render::Instance)> =
            f.rt.instances.iter().enumerate().filter(|(_, i)| i.params[1] == KIND_EFFECT).map(|(n, i)| (n as u32, *i)).collect();
        let clear = f.rt.clear_color();
        if slots.is_empty() {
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
        let layers: Vec<_> = slots
            .iter()
            .map(|(_, i)| {
                let k = i.params[3];
                let [x, y, w, h] = i.rect.map(|v| v / k);
                let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                Fx::lens(lens()).on(Shape::rounded(x, y, w, h, r)).opacity(i.fill[3])
            })
            .collect();
        let places: Vec<_> = slots.iter().map(|(_, i)| FxSlot::default().scale(i.params[3]).clip(i.clip, i.fade)).collect();
        fx.prepare_with_encoder(device, queue, f.encoder, &FxFrame { viewport: [size.0, size.1], scale: 1.0, layers: &layers, backdrop: None, sources: &[] }, &places);
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |phase, s: &EffectSite<'_>| {
            let Some(k) = slots.iter().position(|(at, _)| *at == s.index) else { return };
            match phase {
                EffectPhase::Backdrop(enc) => {
                    if let Some(bd) = s.backdrop {
                        fx.blur_backdrop(device, queue, enc, bd, k);
                    }
                }
                EffectPhase::Draw(pass) => fx.draw_layer_in(pass, s.format, s.origin, k),
            }
        });
    }

    fn release_gpu(&mut self) {
        self.fx = None;
    }
}
