use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}
impl Tone {
    pub fn colors(self) -> (Color, Color, Color) {
        match self {
            Self::Neutral => (
                Color::WHITE.alpha(0.075),
                Color::WHITE.alpha(0.14),
                Color::WHITE.alpha(0.84),
            ),
            Self::Accent => (
                Color::srgba(0x7aa8ff22),
                Color::srgba(0x8bb6ff48),
                Color::srgba(0xb9d4ffff),
            ),
            Self::Success => (
                Color::srgba(0x4fd1a520),
                Color::srgba(0x6be0b844),
                Color::srgba(0x95ebd0ff),
            ),
            Self::Warning => (
                Color::srgba(0xf7b95522),
                Color::srgba(0xffc97048),
                Color::srgba(0xffd896ff),
            ),
            Self::Danger => (
                Color::srgba(0xf05d6822),
                Color::srgba(0xff7d8748),
                Color::srgba(0xffadb3ff),
            ),
        }
    }
    pub fn ink(self) -> Color {
        self.colors().2
    }
}

pub fn badge(title: impl Into<String>, tone: Tone) -> El {
    let (bg, stroke, ink) = tone.colors();
    row()
        .center()
        .h(21.)
        .px(7.)
        .gap(4.)
        .radius(10.5)
        .fill(bg)
        .border(0.8, stroke)
        .child(label(title, 11.5, 560.).color(ink).truncate())
}
