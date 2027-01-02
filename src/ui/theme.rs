use super::*;

#[derive(Clone, Copy)]
pub(super) struct BackdropProfile {
    pub(super) dark: bool,
    pub(super) solid: bool,
    pub(super) glass: crate::wallpaper::Glass,
    pub(super) frost: f32,
    pub(super) shade: f32,
    pub(super) saturation: f32,
}
thread_local! {
    pub(super) static BACKDROP: std::cell::Cell<BackdropProfile> = const {
        std::cell::Cell::new(BackdropProfile {
            dark: true,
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

pub fn is_dark() -> bool {
    BACKDROP.get().dark
}

// Memoized rows must respond to the resolved system theme as well as explicit changes.
pub fn theme_key(s: &State) -> (bool, bool, u32) {
    (is_dark(), is_solid(), s.prefs.accent)
}

pub fn kit() -> &'static rune_kit::Kit {
    rune_theme_opencode::kit(is_dark())
}

thread_local! {
    static ACCENT: std::cell::Cell<Color> = const { std::cell::Cell::new(Color::WHITE) };
    static TODAY: std::cell::Cell<Option<chrono::NaiveDate>> = const { std::cell::Cell::new(None) };
}
pub fn accent() -> Color {
    ACCENT.get()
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
        .color(ink())
}

pub(crate) fn begin_frame(s: &State, cx: &mut Cx<State>) {
    cx.zoom(s.prefs.ui_size.clamp(70., 160.) / 100.);
    crate::app::shortcuts::bindings::begin_frame(s);
    let dark = s.prefs.theme.native().is_dark(cx.system_dark());
    let solid = !s.wallpaper.has_wallpaper();
    ACCENT.set(palette::accent_ink(s.prefs.accent, dark, solid));
    TODAY.set(Some(chrono::Local::now().date_naive()));
    let surface_pref = &s.wallpaper.appearance.sidebar;
    BACKDROP.set(BackdropProfile {
        dark,
        solid,
        glass: surface_pref.glass,
        frost: surface_pref.frost,
        shade: surface_pref.shade,
        saturation: surface_pref.saturation,
    });
    cx.focus_ring(2., 1., accent());
    cx.help_look(
        rune::HelpLook::system(dark)
            .fill(if solid {
                pair(0x2a2a2aff, 0xffffffff)
            } else {
                pair(0x141414e4, 0xfffffff5)
            })
            .ink(ink())
            .ring(
                if solid { 1. } else { 0.8 },
                tint(if solid { 0.18 } else { 0.16 }),
            )
            .radius(9.)
            .padding(10., 6.)
            .fade(0.12, 0.08, 0.98),
    );
}
