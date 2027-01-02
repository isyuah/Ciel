use super::{effort, effort_name, model_name};
use crate::{
    State,
    ui::{appear, label, muted},
};
use rune::{Color, El, ElementShader, Tx, WheelEvent, col, el, row, tok::motion};
use rune_kit::headless::Slider;
use std::rc::Rc;

const WIDTH: f32 = 350.;
const HEIGHT: f32 = 52.;

#[derive(Default)]
pub struct Motion {
    dragging: Option<f32>,
    // Origin and start time of the spring towards the selected segment's right edge.
    release: Option<(f32, f64)>,
    change: Option<f64>,
    clock: f64,
    wheel_until: f64,
}
impl Motion {
    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        self.clock = tx.clock();
        let moving = self.release.is_some() || self.change.is_some();
        if self
            .release
            .is_some_and(|(_, start)| self.clock - start >= 0.55)
        {
            self.release = None;
        }
        if self.change.is_some_and(|start| self.clock - start >= 0.46) {
            self.change = None;
        }
        if self.release.is_some() || self.change.is_some() {
            tx.request_poll();
        }
        moving
    }
    fn position(&self, target: f32) -> f32 {
        if let Some(x) = self.dragging {
            return x;
        }
        let Some((from, start)) = self.release else {
            return target;
        };
        // Closed-form spring with stiffness 380 and damping 34, independent of frame rate.
        let t = (self.clock - start) as f32;
        let omega = 91f32.sqrt();
        let decay = (-17. * t).exp() * ((omega * t).cos() + 17. / omega * (omega * t).sin());
        (target + (from - target) * decay).clamp(0.08, 1.)
    }
}
fn select(s: &mut State, levels: &[String], value: f32, done: bool, reduce: bool, tx: &mut Tx) {
    let n = levels.len();
    let to = (value.floor() as usize).min(n - 1);
    let old = effort(s);
    let index = levels.iter().position(|v| v == old).unwrap_or(0);
    let motion = &mut s.picker.motion;
    motion.clock = tx.clock();
    if to != index && !reduce {
        motion.change = Some(tx.clock());
    }
    let origin = motion.position((index + 1) as f32 / n as f32);
    if done {
        motion.dragging = None;
        motion.release = (!reduce).then_some((origin, tx.clock()));
    } else {
        motion.dragging = Some((value / n as f32).clamp(0.08, 1.));
        motion.release = None;
    }
    if !reduce {
        tx.request_poll();
    }
    s.model_options().effort = Some(levels[to].clone());
    if !s.settings && to != index {
        s.sessions.current_mut().runtime.route = None;
    }
    if done {
        crate::composer::focus_prompt(s, tx);
    }
}
pub(super) fn palette(level: &str) -> (f32, Color) {
    match level {
        "none" | "minimal" | "low" => (0., Color::srgba(0xcbd5e1ff)),
        "medium" => (1., Color::srgba(0x7dd3fcff)),
        "high" => (2., Color::srgba(0xa5b4fcff)),
        "max" => (4., Color::srgba(0xf0b9ffff)),
        "ultra" => (5., Color::srgba(0xffb387ff)),
        "persistent" | "persistence" => (6., Color::srgba(0xceb7ffff)),
        _ => (3., Color::srgba(0xfde68aff)),
    }
}
fn track(s: &State, at: usize, count: usize, reduce: bool) -> El {
    let m = &s.picker.motion;
    let target = (at + 1) as f32 / count as f32;
    let ratio = if reduce {
        m.dragging.unwrap_or(target)
    } else {
        m.position(target)
    };
    let end = WIDTH * ratio;
    let (style, tint) = palette(effort(s));
    let elapsed = m.change.map_or(1., |t| (m.clock - t) as f32);
    let shader = ElementShader::new(include_str!("effort.wgsl"))
        .uniform_vec4([
            ratio,
            style,
            if reduce { 1. } else { elapsed },
            if reduce { 0. } else { 1. },
        ])
        .clock(style > 0. && !reduce);
    let surface = el()
        .size(WIDTH, HEIGHT)
        .fill(Color::srgba(0x151515ff))
        .child(el().size(end, HEIGHT).fill(tint.alpha(0.55)))
        .shader(shader);
    let mut rail = el()
        .size(WIDTH, HEIGHT)
        .clip_rounded(12.)
        .radius(12.)
        .focus_ring(2., 2., Color::srgba(0x38bdf892))
        .child(surface);
    for i in 1..count {
        rail = rail.child(
            el().absolute(WIDTH * i as f32 / count as f32 - 0.5, 10.)
                .size(1., 32.)
                .fill(Color::WHITE.alpha(0.12)),
        );
    }
    let height = if m.dragging.is_some() { 30. } else { 24. };
    rail.child(
        el().absolute(end - 13., 0.)
            .size(6., HEIGHT)
            .center()
            .child(
                el().key("effort-handle")
                    .size(6., height + 2.)
                    .radius(3.)
                    .fill(Color::srgba(0x0d0d0d73))
                    .center()
                    .motion(motion::SNAPPY)
                    .child(el().size(4., height).radius(2.).fill(Color::WHITE)),
            ),
    )
    .border(
        1.,
        Color::WHITE.alpha(if m.dragging.is_some() { 0.24 } else { 0.08 }),
    )
    .hover_border(Color::WHITE.alpha(0.18))
}
pub fn view(s: &State, levels: Vec<String>, reduce: bool) -> El {
    let current = effort(s);
    let current_label = effort_name(current);
    let at = levels.iter().position(|name| name == current).unwrap_or(0);
    let (_, tint) = palette(current);
    let badge = el()
        .key("effort-current")
        .h(22.)
        .px(9.)
        .radius(11.)
        .center()
        .fill(tint.alpha(0.14))
        .border(1., tint.alpha(0.31))
        .motion(motion::SNAPPY)
        .child(
            label(
                if matches!(current, "persistent" | "persistence") {
                    format!("∞  {current_label}")
                } else {
                    current_label.to_owned()
                },
                12.,
                560.,
            )
            .color(tint),
        );
    let mut block = col()
        .key(format!("effort-{}", model_name(s)))
        .w_full()
        .gap(8.)
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("推理强度", 13., 540.).grow(1.))
                .child(badge),
        );
    let n = levels.len();
    if n == 1 {
        return block;
    }
    let levels = Rc::new(levels);
    let mut scale = row().w_full();
    let descriptors = &s.config.model(model_name(s))["supportedReasoningEfforts"];
    for (i, name) in levels.iter().enumerate() {
        let choices = levels.clone();
        let caption = effort_name(name);
        let detail = descriptors[i]["description"].as_str().unwrap_or(caption);
        scale = scale.child(
            el().size(WIDTH / n as f32, 24.)
                .center()
                .radius(6.)
                .key(format!("effort-{name}"))
                .role("button")
                .label(caption.to_owned())
                .focusable(true)
                .help(detail.to_owned())
                .hover_fill(Color::WHITE.alpha(0.06))
                .child(
                    label(caption, 12., if i == at { 640. } else { 500. })
                        .color(if i == at {
                            Color::WHITE
                        } else {
                            muted().alpha(0.65)
                        })
                        .motion(motion::SNAPPY),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    select(s, &choices, i as f32, true, reduce, tx)
                }),
        );
    }
    let choices = levels.clone();
    let slider = Slider::new("reasoning-effort", at as f32 + 0.5)
        .range(0.0..=n as f32)
        .knobless(true)
        .keyboard_step(1.)
        .label("推理强度")
        .value_text(current_label)
        .content(track(s, at, n, reduce))
        .on_change_tx(move |s: &mut State, value, done, tx| {
            select(s, &choices, value, done, reduce, tx)
        })
        .build()
        .on_wheel(move |s: &mut State, event: WheelEvent, tx| {
            let delta = if event.dx.abs() > event.dy.abs() {
                event.dx
            } else {
                event.dy
            };
            if delta != 0. && !event.momentum && tx.clock() >= s.picker.motion.wheel_until {
                s.picker.motion.wheel_until = tx.clock() + 0.11;
                select(s, &levels, at as f32 - delta.signum(), true, reduce, tx);
            }
            true
        });
    block = block.child(slider).child(scale);
    appear(block)
}
