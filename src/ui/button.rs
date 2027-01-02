use super::*;

fn control(title: &str, weight: f32, ink: Color) -> El {
    row()
        .h(32.)
        .px(14.)
        .center()
        .gap(6.)
        .radius(9.)
        .continuous_corners()
        .role("button")
        .focusable(true)
        .label(title.to_owned())
        .press_scale(0.97)
        .motion(motion::SNAPPY)
        .child(label(title, 13., weight).color(ink).shrink().truncate())
}
pub fn primary(title: &str) -> El {
    control(title, 590., Color::srgba(0x141414ff))
        .fill(Color::WHITE.alpha(0.94))
        .hover_fill(Color::WHITE)
}
pub fn secondary(title: &str) -> El {
    control(title, 530., Color::WHITE)
        .fill(Color::WHITE.alpha(0.08))
        .border_gradient(1., Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.05))
        .hover_fill(Color::WHITE.alpha(0.14))
}
pub fn ghost(title: &str) -> El {
    control(title, 510., Color::WHITE.alpha(0.72))
        .px(9.)
        .hover_fill(Color::WHITE.alpha(0.08))
        .hover_brightness(1.4)
}
pub fn danger(title: &str) -> El {
    control(title, 540., Color::srgba(0xffa3a8ff))
        .fill(Color::srgba(0xe5484d22))
        .border(1., Color::srgba(0xff7b8242))
        .hover_fill(Color::srgba(0xe5484d34))
}

pub fn chip_button(active: bool) -> El {
    row()
        .center()
        .h(29.)
        .radius(15.)
        .px(10.)
        .gap(5.)
        .role("button")
        .focusable(true)
        .fill(Color::WHITE.alpha(if active { 0.17 } else { 0.05 }))
        .border(1., Color::WHITE.alpha(if active { 0.28 } else { 0.10 }))
        .hover_fill(Color::WHITE.alpha(0.14))
}

pub fn icon_button(symbol: &'static Icon, title: &'static str) -> El {
    el().size(32.0, 32.0)
        .center()
        .radius(10.0)
        .role("button")
        .label(title)
        .help(title)
        .help_delay(0.45)
        .focusable(true)
        .hover_fill(Color::WHITE.alpha(0.13))
        .press_scale(0.9)
        .motion(motion::SNAPPY)
        .child(icon(symbol, 17.0).color(Color::WHITE))
}

pub fn action(symbol: &'static Icon, title: &str, selected: bool) -> El {
    let base = row()
        .h(34.0)
        .px(11.0)
        .gap(11.0)
        .center_y()
        .radius(11.0)
        .role("button")
        .label(title)
        .focusable(true)
        .press_scale(0.98)
        .hover_fill(Color::WHITE.alpha(0.13))
        .motion(motion::SNAPPY)
        .child(icon(symbol, 17.0).color(if selected { accent() } else { muted() }))
        .child(label(title, 13.5, 510.0).shrink().truncate());
    if selected {
        base.fill(Color::WHITE.alpha(0.15))
    } else {
        base
    }
}

pub fn button(title: impl Into<String>) -> El {
    let value = title.into();
    row()
        .h(31.)
        .px(9.)
        .radius(8.)
        .center_y()
        .role("button")
        .focusable(true)
        .label(value.clone())
        .hover_fill(Color::WHITE.alpha(0.12))
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .child(label(value, 13., 540.).shrink().truncate())
}
