use crate::{State, attachments, composer, config::Tab, rpc::Request, settings, sidebar, timeline};
use rune::tok::motion;
use rune::{
    Align, Color, Cx, El, FileDialogOptions, Icon, Side, TextEdit, TextStyle, Transition, Tx, col,
    el, icon, row, text, text_input,
};
use rune_theme_opencode::icons as ic;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Menu {
    File,
    Edit,
    View,
    Help,
    Connection,
    User,
    Title,
    Revert(usize),
    Rename,
    Sidebar,
    Hub,
    Git,
    GlobalSearch,
    Permission,
    Context,
    Model,
    Commands,
    Palette,
    Files,
    Skills,
    Font(usize),
    Setting(usize),
    EditSetting(usize),
    Nickname,
    Tab,
}
pub const TITLEBAR_HEIGHT: f32 = 39.0;
pub const SIDEBAR_WIDTH: f32 = 268.0;
pub const LOGO: &[u8] = include_bytes!("../assets/ciel.png");

pub static SPINNER: Icon = Icon {
    name: "ciel-spinner",
    view: 20.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M10 3a7 7 0 1 1-7 7"/>"#,
};

pub fn brand(s: &State, size: f32) -> El {
    el().size(size, size)
        .pixels_fit(s.logo.as_ref().unwrap().pixels(), rune::SurfaceFit::Fit)
}

pub fn segments(
    key: &str,
    names: &[&str],
    active: usize,
    width: f32,
) -> rune_kit::SegmentedControl {
    rune_kit::SegmentedControl::new(names, (active < names.len()).then_some(active))
        .key(key)
        .width(Some(width))
        .flat()
}

pub fn segment_theme() -> rune_kit::Kit {
    let mut theme = rune_theme_opencode::kit(true).clone();
    theme.metrics.segmented = Some(rune_kit::SegmentedMetrics {
        height: 35.,
        padding_x: 6.,
        radius: 17.5,
        inset: 3.,
        gap: 2.,
    });
    theme.metrics.segmented_look = Some(rune_kit::SegmentedLook {
        track_fill: if is_solid() {
            Color::srgba(0x111111ff)
        } else {
            Color::BLACK.alpha(0.26)
        },
        indicator_fill: Color::WHITE.alpha(0.91),
        active_ink: Color::srgba(0x1a1a1aff),
        inactive_ink: Color::WHITE.alpha(0.80),
        hover_fill: Color::WHITE.alpha(0.10),
        ..rune_kit::SegmentedLook::kit(&theme)
    });
    theme
}

pub fn segmented(control: rune_kit::SegmentedControl) -> El {
    let built = control.build(&segment_theme());
    if is_solid() {
        built.border(1., Color::WHITE.alpha(0.10))
    } else {
        built.border(0.8, Color::WHITE.alpha(0.07))
    }
}

#[derive(Clone, Copy)]
struct BackdropProfile {
    solid: bool,
    glass: crate::wallpaper::Glass,
    frost: f32,
    shade: f32,
    saturation: f32,
}
impl Default for BackdropProfile {
    fn default() -> Self {
        Self {
            solid: true,
            glass: crate::wallpaper::Glass::Soft,
            frost: 20.,
            shade: 12.,
            saturation: 115.,
        }
    }
}
thread_local! {
    static BACKDROP: std::cell::Cell<BackdropProfile> = const {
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

pub fn frost(sigma: f32) -> rune::BackdropBlur {
    rune::BackdropBlur::new(sigma).saturate(0.18)
}

fn glass_surface(base: El, elevated: bool) -> El {
    use crate::wallpaper::Glass;
    let p = BACKDROP.get();
    if p.solid {
        let (fill, top_edge, bottom_edge) = if elevated {
            (Color::srgba(0x212121ff), 0.16, 0.07)
        } else {
            (Color::srgba(0x1f1f1fff), 0.14, 0.06)
        };
        return base.fill(fill).border_gradient(
            1.,
            Color::WHITE.alpha(top_edge),
            Color::WHITE.alpha(bottom_edge),
        );
    }
    let shade_bias = ((p.shade - 12.) / 100.).clamp(-0.08, 0.14);
    let sat_scale = (p.saturation / 100.).clamp(0.75, 1.5);
    let frost_ratio = (p.frost / 20.).clamp(0.55, 1.5);
    let (alpha, blur, top_edge, bottom_edge) = match p.glass {
        Glass::Soft => {
            let a = if elevated { 0.48 } else { 0.38 } + shade_bias;
            let sigma = (if elevated { 20. } else { 15. }) * frost_ratio;
            (
                a.clamp(0.32, 0.68),
                Some(
                    rune::BackdropBlur::new(sigma)
                        .saturate((1.36 * sat_scale).clamp(1.05, 1.75))
                        .contrast(1.03),
                ),
                0.24,
                0.06,
            )
        }
        Glass::Liquid => {
            let a = if elevated { 0.36 } else { 0.28 } + shade_bias * 0.7;
            let sigma = (if elevated { 10. } else { 7.5 }) * frost_ratio;
            (
                a.clamp(0.22, 0.52),
                Some(
                    rune::BackdropBlur::new(sigma)
                        .saturate((1.52 * sat_scale).clamp(1.2, 1.9))
                        .contrast(1.08),
                ),
                0.32,
                0.09,
            )
        }
        Glass::Frosted => {
            let a = if elevated { 0.58 } else { 0.48 } + shade_bias;
            let sigma = (if elevated { 26. } else { 20. }) * frost_ratio;
            (
                a.clamp(0.44, 0.74),
                Some(
                    rune::BackdropBlur::new(sigma)
                        .saturate((1.16 * sat_scale).clamp(0.95, 1.45))
                        .contrast(0.98),
                ),
                0.20,
                0.06,
            )
        }
        Glass::Plain => {
            let a = if elevated { 0.72 } else { 0.56 } + shade_bias;
            (a.clamp(0.48, 0.84), None, 0.18, 0.05)
        }
    };
    let panel = base
        .fill(Color::srgba(0x101010ff).alpha(alpha))
        .border_gradient(
            1.,
            Color::WHITE.alpha(top_edge),
            Color::WHITE.alpha(bottom_edge),
        );
    if let Some(blur) = blur {
        panel.backdrop_blur(blur)
    } else {
        panel
    }
}

pub fn floating_panel() -> El {
    let shadow = if is_solid() { 0.65 } else { 0.50 };
    glass_surface(col().radius(16.).continuous_corners(), true).shadow(
        14.,
        36.,
        Color::BLACK.alpha(shadow),
    )
}
pub fn inline_panel() -> El {
    let panel = glass_surface(col().w_full().radius(16.).continuous_corners(), false);
    if is_solid() {
        panel.shadow(6., 18., Color::BLACK.alpha(0.38))
    } else {
        panel
    }
}
pub fn inset(panel: El) -> El {
    if is_solid() {
        panel
            .fill(Color::srgba(0x121212ff))
            .border(1., Color::WHITE.alpha(0.095))
            .radius(10.)
    } else {
        panel
            .fill(Color::BLACK.alpha(0.22))
            .border(0.8, Color::WHITE.alpha(0.09))
            .radius(10.)
    }
}
pub fn composer_surface() -> El {
    let card = col().w_full().radius(20.).continuous_corners();
    if is_solid() {
        card.fill(Color::srgba(0x212121ff))
            .border_gradient(1., Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.07))
            .shadow(8., 22., Color::BLACK.alpha(0.36))
    } else {
        card.fill(Color::BLACK.alpha(0.52)).border_gradient(
            1.,
            Color::WHITE.alpha(0.14),
            Color::WHITE.alpha(0.05),
        )
    }
}
pub fn bubble_surface() -> El {
    let card = col().radius(18.).continuous_corners();
    if is_solid() {
        card.fill(Color::srgba(0x262626ff))
            .border(1., Color::WHITE.alpha(0.095))
    } else {
        card.fill(Color::BLACK.alpha(0.41))
            .border(0.8, Color::WHITE.alpha(0.08))
    }
}
pub fn code_surface() -> El {
    let card = col().w_full().radius(12.).continuous_corners();
    if is_solid() {
        card.fill(Color::srgba(0x111111ff))
            .border(1., Color::WHITE.alpha(0.095))
    } else {
        card.fill(Color::BLACK.alpha(0.30))
            .border(0.8, Color::WHITE.alpha(0.08))
    }
}
pub fn media_surface(base: El) -> El {
    if is_solid() {
        base.fill(Color::srgba(0x202020ff))
            .border(1., Color::WHITE.alpha(0.095))
    } else {
        base.fill(Color::BLACK.alpha(0.36))
            .border(0.8, Color::WHITE.alpha(0.08))
    }
}
pub fn settings_card() -> El {
    let card = col()
        .w_full()
        .padding(20.)
        .gap(13.)
        .radius(18.)
        .continuous_corners();
    if is_solid() {
        card.fill(Color::srgba(0x1e1e1eff)).border_gradient(
            1.,
            Color::WHITE.alpha(0.11),
            Color::WHITE.alpha(0.05),
        )
    } else {
        card.fill(Color::srgba(0x10101044)).border_gradient(
            1.,
            Color::WHITE.alpha(0.14),
            Color::WHITE.alpha(0.04),
        )
    }
}
pub fn sidebar_surface(s: &State, pane: El) -> El {
    if !s.wallpaper.has_wallpaper() {
        pane.fill(Color::srgba(0x131313ff))
            .border(1., Color::WHITE.alpha(0.075))
    } else {
        s.wallpaper.appearance.sidebar.paint(pane)
    }
}
pub fn modal_scrim(light: bool) -> Color {
    if is_solid() {
        Color::BLACK.alpha(if light { 0.48 } else { 0.58 })
    } else {
        Color::BLACK.alpha(if light { 0.12 } else { 0.36 })
    }
}
pub fn option_card(selected: bool) -> El {
    let card = row()
        .w_full()
        .center_y()
        .px(12.)
        .py(9.)
        .gap(10.)
        .radius(11.)
        .continuous_corners();
    if selected {
        card.fill(Color::WHITE.alpha(0.10)).border_gradient(
            1.,
            accent().alpha(0.45),
            accent().alpha(0.16),
        )
    } else {
        card.fill(Color::WHITE.alpha(0.035))
            .border(1., Color::WHITE.alpha(0.065))
            .hover_fill(Color::WHITE.alpha(0.08))
    }
}
pub fn keycap(key: &str) -> El {
    row()
        .center()
        .h(18.)
        .px(5.)
        .radius(5.)
        .fill(Color::WHITE.alpha(0.08))
        .border(0.5, Color::WHITE.alpha(0.14))
        .child(
            text(key.to_owned())
                .font(TextStyle::new(10.5, 510.).mono())
                .color(Color::WHITE.alpha(0.78)),
        )
}
pub fn divider() -> El {
    el().w_full()
        .h(1.)
        .border_sides([0.5, 0., 0., 0.], Color::WHITE.alpha(0.08))
}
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

pub fn section_card() -> El {
    col()
        .w_full()
        .gap(10.)
        .radius(13.)
        .continuous_corners()
        .fill(Color::WHITE.alpha(0.04))
        .border_gradient(1., Color::WHITE.alpha(0.11), Color::WHITE.alpha(0.04))
        .padding(13.)
}

pub fn kv_row(key: impl Into<String>, value: El) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .py(3.)
        .child(
            label(key, 12.5, 480.)
                .color(Color::WHITE.alpha(0.62))
                .shrink(),
        )
        .child(el().grow(1.))
        .child(value)
}

pub fn kv_text(key: impl Into<String>, value: impl Into<String>) -> El {
    kv_row(
        key,
        label(value, 12.5, 530.)
            .color(Color::WHITE.alpha(0.92))
            .shrink()
            .wrap_anywhere()
            .selectable(true),
    )
}

pub fn stat_card(title: impl Into<String>, value: impl Into<String>, sub: Option<String>) -> El {
    let mut card = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(4.)
        .radius(11.)
        .continuous_corners()
        .fill(Color::WHITE.alpha(0.045))
        .border(1., Color::WHITE.alpha(0.08))
        .px(12.)
        .py(10.)
        .child(
            label(title, 11.5, 500.)
                .color(Color::WHITE.alpha(0.62))
                .truncate(),
        )
        .child(
            label(value, 18., 640.)
                .color(Color::WHITE)
                .truncate()
                .selectable(true),
        );
    if let Some(sub) = sub {
        card = card.child(
            label(sub, 11.5, 460.)
                .color(Color::WHITE.alpha(0.55))
                .truncate(),
        );
    }
    card
}

pub fn toggle(checked: bool, disabled: bool) -> El {
    let (track, stroke, thumb_pad) = if checked {
        (
            Color::srgba(0x52c8a3cc),
            Color::srgba(0x7be8c577),
            (18., 2.),
        )
    } else {
        (
            Color::WHITE.alpha(0.14),
            Color::WHITE.alpha(0.20),
            (2., 18.),
        )
    };
    row()
        .size(38., 22.)
        .radius(11.)
        .center_y()
        .pl(thumb_pad.0)
        .pr(thumb_pad.1)
        .fill(track)
        .border(1., stroke)
        .role("switch")
        .focusable(!disabled)
        .disabled(disabled)
        .press_scale(0.95)
        .motion(motion::SNAPPY)
        .child(
            el().size(16., 16.)
                .radius(8.)
                .fill(Color::WHITE.alpha(if disabled { 0.55 } else { 0.96 }))
                .shadow(1., 3., Color::BLACK.alpha(0.32)),
        )
}

pub fn muted() -> Color {
    Color::srgba(0xdadadaff)
}
thread_local! {static ACCENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0xffffffff) };}
pub fn accent() -> Color {
    Color::srgba(ACCENT.get())
}
pub fn label(value: impl Into<String>, size: f32, weight: f32) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight))
        .color(Color::WHITE)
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

pub fn open_folder(s: &mut State, tx: &mut Tx) {
    s.menu = None;
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, tx| match answer {
            Ok(Some(dir)) => sidebar::open(s, dir, tx),
            Err(error) => s.error = Some(error.to_string()),
            Ok(None) => (),
        },
    );
}

pub fn appear(e: El) -> El {
    e.transition(Transition::offset(0., 6.).combined(Transition::opacity()))
        .motion(motion::SNAPPY)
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
pub fn reveal(panel: El, side: Side) -> El {
    use rune::{Edge, Vec2};
    let transition = match side {
        Side::Bottom => Transition::reveal(Edge::Top),
        Side::Top => Transition::reveal(Edge::Bottom),
        Side::Right => Transition::scale_anchor(0.86, Vec2::new(0.0, 0.0))
            .allow_small_scale()
            .combined(Transition::offset(-6., -4.)),
        Side::Left => Transition::scale_anchor(0.86, Vec2::new(1.0, 0.0))
            .allow_small_scale()
            .combined(Transition::offset(6., -4.)),
    };
    panel
        .transition(transition.springs(motion::pair::INSTANT))
        .motion(motion::SNAPPY)
}
pub fn popup(key: &str, side: Side, align: Align, width: f32) -> El {
    reveal(floating_panel(), side)
        .anchored_fit(key, side, align, 6.)
        .scroll(rune::ScrollSpec::default())
        .w(width)
        .padding(6.)
        .gap(2.)
        .hit()
}
// Rune suppresses window shortcuts and Enter/Esc during preedit, but
// Tab can still move focus and printable keys can replace the preedit.
pub fn editor(edit: &TextEdit, style: TextStyle) -> El {
    let composing = edit.is_composing();
    text_input(edit, style).on_key_preview(move |_: &mut State, _, _| composing)
}
pub fn search(input: &TextEdit, key: &str, placeholder: &str) -> El {
    let field = editor(input, TextStyle::new(14., 480.).lh(20.))
        .key(key.to_owned())
        .label(placeholder.to_owned())
        .placeholder(placeholder.to_owned(), muted())
        .single_line()
        .color(Color::WHITE)
        .w_full()
        .h(36.)
        .py(8.)
        .px(10.)
        .radius(10.);
    if is_solid() {
        field
            .fill(Color::srgba(0x121212ff))
            .border(1., Color::WHITE.alpha(0.11))
    } else {
        field
            .fill(Color::BLACK.alpha(0.20))
            .border(0.8, Color::WHITE.alpha(0.10))
    }
}
fn titlebar(s: &State, cx: &mut Cx<State>) -> El {
    let insets = cx.chrome_insets();
    cx.caption_color(Color::WHITE);
    let mut bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_HEIGHT)
        .pl(insets.leading + 6.)
        .pr(insets.trailing)
        .center_y()
        .window_drag()
        .child(
            icon_button(
                &ic::SIDEBAR,
                if s.sidebar {
                    "收起侧栏"
                } else {
                    "展开侧栏"
                },
            )
            .key("toggle-sidebar")
            .no_window_drag()
            .on_press(|s: &mut State| s.sidebar = !s.sidebar),
        );
    for (name, menu) in [
        ("文件", Menu::File),
        ("编辑", Menu::Edit),
        ("视图", Menu::View),
        ("帮助", Menu::Help),
    ] {
        bar = bar.child(
            button(name)
                .key(format!("top-{menu:?}"))
                .no_window_drag()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if menu == Menu::Edit {
                        s.edit_target = tx.focused().map(str::to_owned);
                    }
                    s.menu = Some(menu);
                }),
        );
    }
    let (conn_text, conn_tone) = if s.rpc.ready {
        ("已连接", Tone::Success)
    } else if s.rpc.server.is_some() {
        ("连接中", Tone::Warning)
    } else {
        ("已断开", Tone::Danger)
    };
    let (conn_bg, conn_stroke, conn_ink) = conn_tone.colors();
    bar = bar.child(
        row()
            .key("top-Connection")
            .h(26.)
            .px(10.)
            .ml(4.)
            .gap(6.)
            .center_y()
            .radius(13.)
            .fill(conn_bg)
            .border(0.8, conn_stroke)
            .hover_fill(Color::WHITE.alpha(0.12))
            .role("button")
            .focusable(true)
            .label(format!("Codex {conn_text}"))
            .press_scale(0.97)
            .motion(motion::SNAPPY)
            .no_window_drag()
            .on_press(|s: &mut State| s.menu = Some(Menu::Connection))
            .child(label("Codex", 12.5, 560.))
            .child(label(conn_text, 12., 520.).color(conn_ink)),
    );
    if let Some(update) = crate::update::title(s) {
        bar = bar.child(el().grow(1.)).child(update).child(el().w(8.));
    }
    bar
}
fn top_menu(s: &State, m: Menu) -> El {
    let mut panel = popup(&format!("top-{m:?}"), Side::Bottom, Align::Start, 205.);
    match m {
        Menu::Connection => {
            panel = panel
                .child(action(&ic::RESET, "重启 Codex 服务", false).on_press(State::reconnect))
                .child(
                    action(&ic::REFRESH, "刷新会话列表", false)
                        .disabled(!s.rpc.ready || s.rpc.loading)
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            s.rpc.cursor = None;
                            s.threads();
                        }),
                );
        }
        Menu::File => {
            panel = panel
                .child(
                    action(&ic::NEW_SESSION, "新聊天     Ctrl+N", false).on_press(State::new_here),
                )
                .child(action(&ic::FOLDER, "打开项目…     Ctrl+O", false).on_press(open_folder))
                .child(action(&ic::RESET, "重启 Codex 服务", false).on_press(State::reconnect))
                .child(
                    action(&ic::SETTINGS_GEAR, "设置     Ctrl+,", false).on_press(
                        |s: &mut State| {
                            s.menu = None;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        },
                    ),
                )
                .child(action(&ic::CLOSE, "关闭窗口", false).on_press(crate::desktop::tray::close));
        }
        Menu::Edit => {
            for (i, name) in [
                "撤销     Ctrl+Z",
                "重做     Ctrl+Y",
                "复制     Ctrl+C",
                "粘贴     Ctrl+V",
                "全选     Ctrl+A",
            ]
            .into_iter()
            .enumerate()
            {
                panel =
                    panel.child(button(name).on_press(move |s: &mut State, tx: &mut Tx| {
                        crate::shortcuts::edit(s, i, tx)
                    }));
            }
        }
        Menu::View => {
            panel = panel
                .child(action(&ic::SIDEBAR, "切换侧栏     Ctrl+B", false).on_press(
                    |s: &mut State| {
                        s.sidebar = !s.sidebar;
                        s.menu = None;
                    },
                ))
                .child(
                    action(&ic::PHOTO, "壁纸与外观", false)
                        .key("appearance")
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            s.panel.tab = Tab::Appearance;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        }),
                )
                .child(
                    action(&ic::FLASK, "渲染测试", s.stress)
                        .key("stress")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            if s.settings {
                                s.toggle_settings();
                            }
                            s.menu = None;
                            s.stress = !s.stress;
                            tx.scroll_to_bottom_instant("timeline");
                        }),
                )
        }
        _ => {
            panel = panel
                .child(label(concat!("Ciel   ", env!("CARGO_PKG_VERSION")), 14., 580.).padding(10.))
                .child(action(&ic::REFRESH, "检查更新", false).on_press(crate::update::open))
                .child(action(&ic::HELP, "Codex 文档", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        if let Err(e) = tx.open_url("https://developers.openai.com/codex/") {
                            s.error = Some(e.to_string());
                        }
                    },
                ))
        }
    }
    panel
}
fn title_menu(s: &State) -> El {
    let c = s.current();
    let mut menu = popup("chat-title", Side::Bottom, Align::Start, 248.);
    if c.thread.is_some() {
        let pinned = sidebar::pinned(s, s.active);
        menu = menu
            .child(
                action(
                    &ic::STATUS,
                    if pinned {
                        "取消置顶"
                    } else {
                        "置顶对话"
                    },
                    false,
                )
                .on_press(|s: &mut State| {
                    sidebar::toggle_pin(s, s.active);
                    s.menu = None;
                }),
            )
            .child(action(&ic::PENCIL_LINE, "重命名", false).on_press(
                |s: &mut State, tx: &mut Tx| {
                    s.rename = TextEdit::new(s.current().title());
                    s.menu = Some(Menu::Rename);
                    tx.focus("rename", false);
                },
            ))
            .child(
                action(&ic::FOLDER, "项目与会话操作", false)
                    .on_press(|s: &mut State| sidebar::context(s, s.active)),
            )
            .child(action(&ic::COLLAPSE, "压缩上下文", false).on_press(State::compact));
        if let Some(&last) = c.history.prompts.last() {
            menu = menu
                .child(
                    action(&ic::BRANCH, "创建会话分支", false)
                        .key("fork-thread")
                        .on_press(move |s: &mut State| s.change_history(last, true)),
                )
                .child(
                    action(&ic::RESET, "撤销上一轮…", false)
                        .key("undo-turn")
                        .on_press(move |s: &mut State| s.confirm_revert(last)),
                );
        }
    }
    if c.thread.is_none() {
        menu = menu.child(
            action(&ic::FOLDER, "切换项目目录…", false)
                .key("switch-project")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    sidebar::pick_workspace(s, "chat-title", tx)
                }),
        );
    }
    menu.child(action(&ic::FOLDER_ADD_LEFT, "选择项目并新建对话", false).on_press(open_folder))
        .child(action(&ic::NEW_SESSION, "新建无项目对话", false).on_press(
            |s: &mut State, tx: &mut Tx| {
                s.new_in(
                    std::env::home_dir().unwrap_or_else(|| s.current().project.clone()),
                    true,
                    tx,
                )
            },
        ))
}
fn rename(s: &mut State) {
    if !s.rename.is_composing() && !s.rename.text.trim().is_empty() {
        s.menu = None;
        s.request(
            Request::Name,
            serde_json::json!({"threadId":s.current().thread,"name":s.rename.text.trim()}),
        );
    }
}
fn overlay(s: &State, m: Menu, reduce: bool, window_width: f32) -> El {
    match m {
        Menu::File | Menu::Edit | Menu::View | Menu::Help | Menu::Connection => top_menu(s, m),
        Menu::Title => title_menu(s),
        Menu::Revert(i) => crate::history_actions::confirm(s, i),
        Menu::Rename => popup("chat-title", Side::Bottom, Align::Start, 290.)
            .child(
                search(&s.rename, "rename", "对话标题")
                    .on_edit(|s: &mut State| &mut s.rename)
                    .on_submit(|s: &mut State, _: &mut Tx| rename(s)),
            )
            .child(button("保存").on_press(rename)),
        Menu::User | Menu::Sidebar => sidebar::menu(s, m),
        Menu::Git => crate::git::view(s, window_width),
        Menu::Hub => crate::hub::view(s),
        Menu::GlobalSearch => crate::search::global(s),
        Menu::Context => crate::tooltip::context(s).panel().hit(),
        Menu::Model => crate::picker::view(s, reduce),
        Menu::Palette => crate::palette::view(s),
        Menu::Permission | Menu::Commands | Menu::Files | Menu::Skills => composer::menu(s, m),
        _ => settings::menu(s, m),
    }
}
pub fn surface(s: &State) -> El {
    let base = col()
        .h_full()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .radius(18.)
        .continuous_corners();
    if !s.wallpaper.has_wallpaper() {
        base.fill(Color::srgba(0x181818ff))
            .border(1., Color::WHITE.alpha(0.08))
    } else {
        s.wallpaper.appearance.content.paint(base)
    }
}
fn conversation(s: &State, width: f32, height: f32, scale: f32) -> El {
    let c = s.current();
    let title = if s.stress {
        "渲染测试 · 10,000 条消息".into()
    } else {
        c.title()
    };
    let mut header = row().w_full().h(45.).center_y().px(8.).gap(4.);
    if s.stress {
        header = header
            .child(
                icon_button(&ic::ARROW_LEFT, "返回对话").on_press(|s: &mut State| s.stress = false),
            )
            .child(label(title, 14., 580.));
    } else {
        header = header.child(
            button(title)
                .key("chat-title")
                .gap(6.)
                .shrink()
                .child(icon(&ic::CHEVRON_DOWN, 13.).color(muted()))
                .on_press(|s: &mut State| s.menu = Some(Menu::Title)),
        );
    }
    if c.cursor.is_some() && !s.stress {
        header = header.child(button("更早的消息").key("earlier").on_press(State::earlier));
    }
    if let Some(parent) = &c.parent {
        let parent = parent.clone();
        header = header.child(
            icon_button(&ic::ARROW_LEFT, "返回父会话")
                .key("parent-thread")
                .on_press(move |s: &mut State| s.open_thread(&parent)),
        );
    }
    let project = sidebar::project_name(s, s.active);
    if c.thread.is_none() && !s.stress {
        let name = if !project.is_empty() {
            project
        } else if c.loose {
            "选择项目".into()
        } else {
            c.project
                .file_name()
                .unwrap_or(c.project.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        header = header.child(
            row()
                .key("chat-project")
                .h(28.)
                .px(8.)
                .gap(5.)
                .max_w(185.)
                .center_y()
                .radius(8.)
                .role("button")
                .focusable(true)
                .label("切换项目目录")
                .help(c.project.to_string_lossy().into_owned())
                .hover_fill(Color::WHITE.alpha(0.11))
                .press_scale(0.97)
                .motion(motion::SNAPPY)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    sidebar::pick_workspace(s, "chat-project", tx);
                })
                .child(icon(&ic::FOLDER, 13.).color(if c.loose { muted() } else { accent() }))
                .child(
                    label(name, 12.5, 520.)
                        .color(if c.loose { muted() } else { Color::WHITE })
                        .shrink()
                        .truncate(),
                )
                .child(icon(&ic::CHEVRON_DOWN, 11.).color(muted())),
        );
    } else if !project.is_empty() {
        header = header.child(
            label(project, 12., 500.)
                .key("chat-project")
                .color(muted())
                .max_w(165.)
                .shrink()
                .truncate()
                .help(c.project.to_string_lossy().into_owned()),
        );
    }
    if !c.branch.is_empty() {
        header = header.child(
            row()
                .key("chat-branch")
                .gap(4.)
                .center_y()
                .child(icon(&ic::BRANCH, 14.).color(muted()))
                .child(label(&c.branch, 12., 500.).max_w(125.).truncate()),
        );
    }
    header = header
        .child(el().grow(1.))
        .child(crate::git::header(s))
        .child(
            icon_button(&ic::MAGNIFYING_GLASS, "查找对话")
                .key("find-message")
                .on_press(crate::search::open),
        );
    if c.thread.is_some() {
        header = header.child(
            icon_button(&ic::FILE_DOCUMENT, "导出 Markdown")
                .key("export-thread")
                .on_press(|s: &mut State, tx: &mut Tx| sidebar::export(s, s.active, tx)),
        );
    }
    let body = col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .items_center()
        .child(timeline::view(s, width, scale))
        .child(
            col()
                .w_full()
                .max_w(width + 60.)
                .px(30.)
                .pt(8.)
                .pb(11.)
                .child(composer::view(s, height, scale)),
        );
    let mut main = surface(s).items_center().child(header).child(body);
    if s.search.finding {
        main = main.child(crate::search::bar(s));
    }
    if !s.stress && !c.history.prompts.is_empty() {
        main = main.child(crate::rail::view(s));
    }
    main
}
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    cx.zoom(s.prefs.ui_size.clamp(70., 160.) / 100.);
    ACCENT.set(s.prefs.accent);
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
    let radius = if cx.is_maximized() { 0. } else { 11. };
    let mut workspace = row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .shrink()
        .px(6.)
        .pb(6.)
        .gap(6.);
    if s.settings {
        workspace = workspace.child(settings::tabs(s)).child(settings::view(s));
    } else {
        workspace = workspace.child(sidebar::view(s)).child(conversation(
            s,
            (cx.window_size().0 - 78. - if s.sidebar { sidebar::width(s) } else { 0. }).min(
                match s.prefs.reading_width {
                    0 => 788.,
                    1 => 1080.,
                    _ => f32::MAX,
                },
            ),
            cx.window_size().1,
            cx.env().scale,
        ));
    }
    let mut root = col()
        .w_full()
        .h_full()
        .radius(radius)
        .clip_rounded(radius)
        .fill(if solid {
            Color::srgba(0x0c0c0cff)
        } else {
            Color::BLACK
        })
        .child(s.wallpaper.view(s.sidebar || s.settings))
        .child(titlebar(s, cx))
        .child(workspace);
    let offline = !s.rpc.ready && s.rpc.server.is_none() && !rune::is_headless();
    if s.error.is_some() || s.toast.is_some() || offline || !s.removed.is_empty() {
        let message = s
            .error
            .as_deref()
            .or_else(|| s.toast.as_ref().map(|v| v.0.as_str()))
            .unwrap_or(if offline {
                "Codex 已断开连接"
            } else {
                "已移出队列"
            });
        let top = TITLEBAR_HEIGHT
            + 9.
            + if s.settings {
                settings::HEADER_HEIGHT
            } else {
                0.
            };
        let is_error = s.error.is_some();
        let (err_source, err_summary) = if is_error {
            message
                .split_once(" • ")
                .or_else(|| message.split_once(" · "))
                .map_or((None, message), |(src, body)| (Some(src), body))
        } else {
            (None, message)
        };
        let mut panel = floating_panel()
            .key("notifications")
            .pin(None, Some(top), Some(16.), None)
            .w(376.)
            .max_w((cx.window_size().0 - 32.).max(1.))
            .max_h((cx.window_size().1 - top - 11.).max(1.))
            .padding(11.)
            .gap(8.)
            .hit();
        if is_error {
            panel = panel.border(1., Tone::Danger.colors().1);
        }
        let mut headline = col().grow(1.).shrink().min_w(0.).gap(4.);
        if let Some(source) = err_source {
            headline = headline.child(
                row()
                    .center_y()
                    .gap(6.)
                    .child(icon(&ic::WARNING, 14.).color(Tone::Danger.ink()))
                    .child(badge(source, Tone::Danger).h(19.).px(7.)),
            );
        }
        headline = headline.child(
            row()
                .center_y()
                .gap(6.)
                .children(
                    (is_error && err_source.is_none())
                        .then(|| icon(&ic::WARNING, 14.).color(Tone::Danger.ink())),
                )
                .children(
                    (!is_error && offline)
                        .then(|| icon(&ic::WARNING, 14.).color(Tone::Warning.ink())),
                )
                .child(
                    label(err_summary, 13., 520.)
                        .color(if is_error {
                            Tone::Danger.ink()
                        } else {
                            Color::WHITE
                        })
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere()
                        .max_lines(2),
                ),
        );
        let mut bar = row()
            .key("notification-actions")
            .w_full()
            .center_y()
            .gap(6.)
            .child(headline);
        if !s.removed.is_empty() {
            let undo = secondary("撤销")
                .h(28.)
                .px(10.)
                .key("undo-queued")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    crate::queue::undo(s);
                    crate::composer::focus_prompt(s, tx)
                });
            if offline || s.toast.is_some() || is_error {
                panel = panel.child(
                    row()
                        .key("removed-queued-row")
                        .center_y()
                        .gap(8.)
                        .child(label("已移出队列", 12.5, 510.).color(muted()).grow(1.))
                        .child(undo),
                );
            } else {
                bar = bar.child(undo);
            }
        }
        if offline {
            bar = bar.child(
                primary("重启 Codex 服务")
                    .h(28.)
                    .px(10.)
                    .key("restart-codex")
                    .on_press(State::reconnect),
            );
        }
        if is_error {
            bar = bar.child(
                ghost(if s.details { "收起" } else { "详情" })
                    .h(28.)
                    .px(8.)
                    .key("error-details")
                    .on_press(|s: &mut State| s.details = !s.details),
            );
        }
        panel = panel.child(
            bar.child(
                icon_button(&ic::CLOSE, "关闭提示")
                    .key("close-notification")
                    .on_press(|s: &mut State| {
                        s.error = None;
                        s.details = false;
                        s.toast = None;
                        s.removed.clear();
                    }),
            ),
        );
        if s.details && is_error {
            let raw_logs = s.rpc.logs();
            let detail = if raw_logs.is_empty() {
                message.to_owned()
            } else {
                format!("{message}\n{raw_logs}")
            };
            panel = panel
                .child(divider().key("error-divider"))
                .child(
                    inset(col())
                        .key("error-detail-box")
                        .w_full()
                        .padding(6.)
                        .child(
                            col()
                                .w_full()
                                .max_h(220.)
                                .scroll(rune::ScrollSpec::default())
                                .child(
                                    label(&detail, 12., 450.)
                                        .font(TextStyle::new(12., 450.).mono().lh(17.))
                                        .color(muted())
                                        .px(4.)
                                        .py(3.)
                                        .wrap_anywhere()
                                        .selectable(true),
                                ),
                        ),
                )
                .child(
                    row()
                        .key("error-detail-actions")
                        .w_full()
                        .child(el().grow(1.))
                        .child(secondary("复制详情").h(28.).px(10.).on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                tx.copy(detail.clone());
                                s.toast("错误详情已复制");
                            },
                        )),
                );
        }
        root = root.child(appear(panel));
    }
    if let Some(menu) = s.menu {
        let mut panel = overlay(s, menu, cx.is_reduced_motion(), cx.window_size().0)
            .key(format!("menu-{menu:?}"));
        if matches!(menu, Menu::Palette | Menu::Revert(_) | Menu::Hub) {
            root = root.child(
                el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .hit()
                    .fill(if menu == Menu::Palette {
                        modal_scrim(true)
                    } else {
                        Color::TRANSPARENT
                    })
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        if s.menu == Some(Menu::Palette) {
                            s.close_palette(tx);
                        } else {
                            s.menu = None;
                            crate::composer::focus_prompt(s, tx);
                        }
                    }),
            );
        } else if !matches!(menu, Menu::Commands | Menu::Files | Menu::Skills) {
            panel = panel
                .modal(true, |s: &mut State| s.menu = None)
                .modal_escape_dismiss(false)
                .modal_primary_repost(true)
                .modal_secondary_repost(true)
                .modal_wheel_through(true);
            if matches!(menu, Menu::Permission | Menu::Model) {
                panel = panel.modal_accessory("prompt");
            }
        }
        root = root.child(panel);
    }
    if let Some(v) = &s.viewer {
        root = root.child(attachments::viewer(
            v,
            s.cache.as_ref().unwrap(),
            cx.window_size(),
            cx.env().scale,
        ));
    }
    if let Some(menu) = &s.link_menu {
        root = root.child(
            reveal(menu.view(s), Side::Bottom)
                .key("link-menu")
                .modal(true, |s: &mut State| s.link_menu = None)
                .modal_escape_dismiss(false)
                .modal_primary_repost(true)
                .modal_secondary_repost(true)
                .modal_wheel_through(true),
        );
    }
    if !crate::link_preview::blocked(s)
        && let Some(card) = s
            .tip
            .as_ref()
            .and_then(|tip| tip.card(s))
            .or_else(|| crate::link_preview::view(s))
    {
        root = root.child(card);
    }
    if let Some(dialog) = crate::desktop::tray::dialog(s) {
        return root.child(dialog);
    }
    if s.updater.open {
        return root.child(crate::update::dialog(s, cx.window_size()));
    }
    if s.settings || s.viewer.is_some() {
        root
    } else {
        composer::drop_target(
            s,
            root,
            if s.sidebar { sidebar::width(s) } else { 0. },
            sidebar::open,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_menu_reposts_clicks_to_other_controls_and_toggles_own_trigger() {
        let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
        rt.frame(0.05);

        rt.click("top-File");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::File));

        // Clicking another top menu button switches directly in a single click.
        rt.click("top-Edit");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::Edit));

        // Clicking the currently open menu's own trigger dismisses it without reopening.
        rt.click("top-Edit");
        rt.frame(0.05);
        assert_eq!(rt.state.menu, None);
    }
}
