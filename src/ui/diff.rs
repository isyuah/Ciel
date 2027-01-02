use rune::{Color, TextStyle};
use rune_kit::diff::DiffLook;

#[derive(Clone, Copy)]
pub struct DiffTheme {
    pub light: bool,
}
impl DiffTheme {
    pub fn added(self) -> Color {
        Color::srgba(if self.light { 0xe6f4eaff } else { 0x174132ff })
    }
    pub fn removed(self) -> Color {
        Color::srgba(if self.light { 0xfdececff } else { 0x512b34ff })
    }
    pub fn paper(self) -> Color {
        Color::srgba(if self.light { 0xfbfbfbff } else { 0x151515ff })
    }
    pub fn look(self, font: TextStyle) -> DiffLook {
        DiffLook::from_kit(rune_theme_opencode::kit(!self.light))
            .bg(self.paper())
            .added(
                self.added(),
                self.added(),
                Color::srgba(if self.light { 0xbfe8c8ff } else { 0x246948ff }),
            )
            .removed(
                self.removed(),
                self.removed(),
                Color::srgba(if self.light { 0xffc9c2ff } else { 0x803545ff }),
            )
            .code_font(font)
    }
}
