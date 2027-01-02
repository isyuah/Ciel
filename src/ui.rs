mod badge;
mod button;
mod card;
mod diff;
mod input;
mod palette;
mod popup;
mod surface;
mod theme;
use crate::State;
use rune::tok::motion;
use rune::{
    Align, Color, Cx, El, Icon, Side, TextEdit, TextStyle, Transition, col, el, icon, row, text,
    text_input,
};
pub const TITLEBAR_HEIGHT: f32 = 39.0;
pub const SIDEBAR_WIDTH: f32 = 268.0;
pub const LOGO: &[u8] = include_bytes!("../assets/ciel.png");

pub static PIN: Icon = Icon {
    name: "ciel-pin",
    view: 16.,
    body: r#"<path d="M9 1.5 14.5 7l-2 .5-3 3-.5 3-6.5-6.5 3-.5 3-3Z" fill="currentColor"/><path d="m6 10-4.5 4.5" stroke="currentColor" stroke-linecap="round" stroke-width="1.4"/>"#,
};

pub static SPINNER: Icon = Icon {
    name: "ciel-spinner",
    view: 20.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M10 3a7 7 0 1 1-7 7"/>"#,
};

pub fn error_notice(error: &str) -> El {
    let tone = Tone::Danger;
    row()
        .w_full()
        .px(10.)
        .py(7.)
        .radius(9.)
        .fill(tone.colors().0)
        .border(0.8, tone.colors().1)
        .child(label(error, 12.5, 500.).color(tone.ink()).wrap_anywhere())
}

pub fn pending_label(title: &'static str) -> El {
    row()
        .role("status")
        .label(title)
        .center_y()
        .gap(5.)
        .child(
            icon(&SPINNER, 14.)
                .color(muted())
                .looping(rune::LoopSpec::rotation(0.9)),
        )
        .child(label(title, 12.5, 520.).color(muted()))
}

pub fn brand(s: &State, size: f32) -> El {
    el().size(size, size)
        .pixels_fit(s.logo.as_ref().unwrap().pixels(), rune::SurfaceFit::Fit)
}

pub use badge::*;
pub use button::*;
pub use card::*;
pub use diff::DiffTheme;
pub use input::*;
pub use palette::*;
pub use popup::*;
pub use surface::*;
pub use theme::*;
pub fn number(n: u64) -> String {
    let text = n.to_string();
    let mut output = String::with_capacity(text.len() + text.len() / 3);
    for (i, ch) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            output.push(',');
        }
        output.push(ch);
    }
    output
}
