use super::*;

#[derive(Clone, Copy)]
pub(super) struct BackdropProfile {
    pub(super) solid: bool,
    pub(super) glass: crate::wallpaper::Glass,
    pub(super) frost: f32,
    pub(super) shade: f32,
    pub(super) saturation: f32,
}
thread_local! {
    pub(super) static BACKDROP: std::cell::Cell<BackdropProfile> = const {
        std::cell::Cell::new(BackdropProfile {
            solid: true,
            glass: crate::wallpaper::Glass::Soft,
            frost: 20.,
            shade: 12.,
            saturation: 115.,
        })
    };
}

pub fn is_solid() -> bool {
    BACKDROP.get().solid
}

pub fn muted() -> Color {
    Color::srgba(0xdadadaff)
}
thread_local! {
    static ACCENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0xffffffff) };
    static TODAY: std::cell::Cell<Option<chrono::NaiveDate>> = const { std::cell::Cell::new(None) };
}
pub fn accent() -> Color {
    Color::srgba(ACCENT.get())
}
pub fn today() -> chrono::NaiveDate {
    TODAY.get().unwrap_or_else(|| {
        let d = chrono::Local::now().date_naive();
        TODAY.set(Some(d));
        d
    })
}
pub fn label(value: impl Into<String>, size: f32, weight: f32) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight))
        .color(Color::WHITE)
}

pub(crate) fn begin_frame(s: &State, cx: &mut Cx<State>) {
    cx.zoom(s.prefs.ui_size.clamp(70., 160.) / 100.);
    crate::app::shortcuts::bindings::begin_frame(s);
    ACCENT.set(s.prefs.accent);
    TODAY.set(Some(chrono::Local::now().date_naive()));
    let surface_pref = &s.wallpaper.appearance.sidebar;
    let solid = !s.wallpaper.has_wallpaper();
    BACKDROP.set(BackdropProfile {
        solid,
        glass: surface_pref.glass,
        frost: surface_pref.frost,
        shade: surface_pref.shade,
        saturation: surface_pref.saturation,
    });
    cx.help_look(
        rune::HelpLook::system(true)
            .fill(if solid {
                Color::srgba(0x2a2a2aff)
            } else {
                Color::srgba(0x141414e4)
            })
            .ink(Color::WHITE)
            .ring(
                if solid { 1. } else { 0.8 },
                Color::WHITE.alpha(if solid { 0.18 } else { 0.16 }),
            )
            .radius(9.)
            .padding(10., 6.)
            .fade(0.12, 0.08, 0.98),
    );
}
