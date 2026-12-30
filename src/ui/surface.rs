use super::theme::BACKDROP;
use super::*;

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
fn plan_surface(edges: [f32; 4]) -> El {
    let fill = if is_solid() {
        Color::srgba(0x1f1f1fff)
    } else {
        Color::srgba(0x141414cc)
    };
    col()
        .w_full()
        .px(14.)
        .continuous_corners()
        .fill(fill)
        .border_sides(edges, Color::WHITE.alpha(0.12))
}
pub fn plan_header() -> El {
    let head = plan_surface([1.; 4]).corners([16., 16., 0., 0.]);
    if is_solid() {
        head
    } else {
        head.fill(Color::srgba(0x141414e6))
            .backdrop_blur(frost(16.))
    }
}
pub fn plan_body() -> El {
    plan_surface([0., 1., 0., 1.])
}
pub fn plan_footer() -> El {
    plan_surface([0., 1., 1., 1.]).corners([0., 0., 16., 16.])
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
