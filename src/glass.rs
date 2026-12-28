//! The composer is a Rune FX lens. Everything else uses ordinary Rune paint.
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::gpu::TextureFormat;
use rune::render::{EffectPhase, KIND_EFFECT};
use rune::{El, effect};
use rune_fx::{Fx, FxFrame, FxOptions, FxRenderer, FxSlot, LensParams, Shape, rgb};

use crate::State;

const LENS: u32 = 1;

pub fn lens(radius: f32) -> El {
    effect(LENS)
        .effect_backdrop(true)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(radius)
}

struct Pipeline {
    device: DeviceKey,
    format: TextureFormat,
    renderer: FxRenderer,
}

#[derive(Default)]
pub struct Glass {
    pipeline: Option<Pipeline>,
}

impl Compositor<State> for Glass {
    fn animating(&self) -> bool {
        false
    }

    fn release_gpu(&mut self) {
        self.pipeline = None;
    }

    fn render(&mut self, frame: &mut Frame<'_, State>) {
        let clear = frame.rt.clear_color();
        let paint = frame.rt.paint_buffers_mut();
        let lens =
            paint.instances.iter().enumerate().find(|(n, item)| {
                item.params[1] == KIND_EFFECT && paint.marks.get(*n) == Some(&LENS)
            });
        let Some((index, item)) = lens else {
            frame.prepare_ui();
            frame
                .ui
                .draw_with_backdrop(frame.encoder, frame.target, clear, &mut |_, _| {});
            return;
        };
        let scale = item.params[3];
        let [x, y, w, h] = item.rect.map(|v| v / scale);
        let shape = Shape::rounded(x, y, w, h, item.radii[0].abs() / scale);
        let slot = FxSlot::default().scale(scale).clip(item.clip, item.fade);
        let layer = Fx::lens(LensParams {
            bevel: 8.0,
            depth: 9.0,
            dispersion: 0.10,
            magnification: 1.01,
            frost: 0.6,
            rim: 0.85,
            shadow: 0.22,
            tint: rgb(0x071223),
            veil: 0.70,
            ..Default::default()
        })
        .on(shape);
        let key = frame.device_key();
        let device = frame.device;
        let queue = frame.queue;
        if self
            .pipeline
            .as_ref()
            .is_some_and(|p| p.device != key || p.format != frame.format)
        {
            self.release_gpu();
        }
        let pipeline = self.pipeline.get_or_insert_with(|| Pipeline {
            device: key,
            format: frame.format,
            renderer: FxRenderer::with_pipeline_cache(
                device,
                frame.format,
                FxOptions { dither: true },
                frame.pipeline_cache().as_ref(),
            ),
        });
        let fx = &mut pipeline.renderer;
        let compiled = fx.compiled_pipeline_count();
        fx.add_format(device, frame.ui.layer_format());
        fx.set_srgb_blend(frame.srgb_blend());
        fx.prepare_with_encoder(
            device,
            queue,
            frame.encoder,
            &FxFrame {
                viewport: [frame.size.0, frame.size.1],
                scale: 1.0,
                layers: &[layer],
                backdrop: None,
                sources: &[],
            },
            &[slot],
        );
        frame.prepare_ui();
        frame
            .ui
            .draw_with_backdrop(frame.encoder, frame.target, clear, &mut |phase, site| {
                if site.index != index as u32 {
                    return;
                }
                match phase {
                    EffectPhase::Backdrop(encoder) => {
                        if let Some(backdrop) = site.backdrop {
                            fx.blur_backdrop(device, queue, encoder, backdrop, 0);
                        }
                    }
                    EffectPhase::Draw(pass) => fx.draw_layer_in(pass, site.format, site.origin, 0),
                }
            });
        if compiled != fx.compiled_pipeline_count() {
            frame.note_pipeline_compiled();
        }
    }
}
