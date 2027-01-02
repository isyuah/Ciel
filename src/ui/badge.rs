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
            Self::Neutral => (tint(0.075), tint(0.14), ink().alpha(0.84)),
            Self::Accent => (
                pair(0x7aa8ff22, 0x2163c016),
                pair(0x8bb6ff48, 0x2163c038),
                pair(0xb9d4ffff, 0x164986ff),
            ),
            Self::Success => (
                pair(0x4fd1a520, 0x027a4816),
                pair(0x6be0b844, 0x027a4838),
                pair(0x95ebd0ff, 0x075b3fff),
            ),
            Self::Warning => (
                pair(0xf7b95522, 0xae620013),
                pair(0xffc97048, 0x9a550034),
                pair(0xffd896ff, 0x784100ff),
            ),
            Self::Danger => (
                pair(0xf05d6822, 0xd32f3e13),
                pair(0xff7d8748, 0xb4232c34),
                pair(0xffadb3ff, 0x9a1e29ff),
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
