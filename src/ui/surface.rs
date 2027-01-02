use super::theme::BACKDROP;
use super::*;

pub fn frost(sigma: f32) -> rune::BackdropBlur {
    rune::BackdropBlur::new(sigma).saturate(0.18)
}

fn glass_surface(base: El, floating: bool) -> El {
    use crate::wallpaper::Glass;
    let p = BACKDROP.get();
    if p.solid {
        let (fill, top_edge, bottom_edge) = if floating {
            (elevated(), 0.16, 0.07)
        } else {
            (pair(0x1f1f1fff, 0xffffffff), 0.14, 0.06)
        };
        return base
            .fill(fill)
            .border_gradient(1., tint(top_edge), tint(bottom_edge));
    }
    let shade_bias = ((p.shade - 12.) / 100.).clamp(-0.08, 0.14);
    let sat_scale = (p.saturation / 100.).clamp(0.75, 1.5);
    let frost_ratio = (p.frost / 20.).clamp(0.55, 1.5);
    let (alpha, blur, top_edge, bottom_edge) = match p.glass {
        Glass::Soft => {
            let a = if floating { 0.48 } else { 0.38 } + shade_bias;
            let sigma = (if floating { 20. } else { 15. }) * frost_ratio;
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
            let a = if floating { 0.36 } else { 0.28 } + shade_bias * 0.7;
            let sigma = (if floating { 10. } else { 7.5 }) * frost_ratio;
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
            let a = if floating { 0.58 } else { 0.48 } + shade_bias;
            let sigma = (if floating { 26. } else { 20. }) * frost_ratio;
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
            let a = if floating { 0.72 } else { 0.56 } + shade_bias;
            (a.clamp(0.48, 0.84), None, 0.18, 0.05)
        }
    };
    let panel = if p.dark {
        base.fill(Color::srgba(0x101010ff).alpha(alpha))
            .border_gradient(1., tint(top_edge), tint(bottom_edge))
    } else {
        // Even a liquid menu needs enough white to mask the text under it.
        base.fill(Color::WHITE.alpha(0.68 + alpha * 0.32))
            .border_gradient(1., Color::WHITE.alpha(0.85), tint(0.12))
    };
    if let Some(blur) = blur {
        panel.backdrop_blur(blur)
    } else {
        panel
    }
}

pub fn floating_panel() -> El {
    let opacity = if is_solid() { 0.65 } else { 0.50 };
    glass_surface(col().radius(16.).continuous_corners(), true).shadow(14., 36., shadow(opacity))
}
pub fn inline_panel() -> El {
    let panel = glass_surface(col().w_full().radius(16.).continuous_corners(), false);
    if is_solid() {
        panel.shadow(6., 18., shadow(0.38))
    } else {
        panel
    }
}
fn plan_surface(edges: [f32; 4]) -> El {
    let fill = if is_solid() {
        pair(0x1f1f1fff, 0xffffffff)
    } else {
        pair(0x141414cc, 0xffffffdf)
    };
    col()
        .w_full()
        .px(14.)
        .continuous_corners()
        .fill(fill)
        .border_sides(edges, tint(0.12))
}
pub fn plan_header() -> El {
    let head = plan_surface([1.; 4]).corners([16., 16., 0., 0.]);
    if is_solid() {
        head
    } else {
        head.fill(pair(0x141414e6, 0xfffffff2))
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
        panel.fill(recessed()).border(1., tint(0.095)).radius(10.)
    } else {
        panel
            .fill(glass_fill(0.22))
            .border(0.8, tint(0.09))
            .radius(10.)
    }
}
pub fn composer_surface() -> El {
    let card = col().w_full().radius(20.).continuous_corners();
    if is_solid() {
        card.fill(elevated())
            .border_gradient(1., tint(0.16), tint(0.07))
            .shadow(8., 22., shadow(0.36))
    } else {
        card.fill(glass_fill(if is_dark() { 0.52 } else { 0.78 }))
            .border_gradient(1., tint(0.14), tint(0.05))
    }
}
pub fn bubble_surface() -> El {
    let card = col().radius(18.).continuous_corners();
    if is_solid() {
        card.fill(pair(0x262626ff, 0xf0f0f0ff))
            .border(1., tint(0.095))
    } else {
        card.fill(pair(0x00000069, 0xf5f5f5ad))
            .border(0.8, tint(0.08))
    }
}
pub fn code_surface() -> El {
    let card = col().w_full().radius(12.).continuous_corners();
    if is_solid() {
        card.fill(recessed()).border(1., tint(0.095))
    } else {
        card.fill(glass_fill(if is_dark() { 0.30 } else { 0.56 }))
            .border(0.8, tint(0.08))
    }
}
pub fn media_surface(base: El) -> El {
    if is_solid() {
        base.fill(pair(0x202020ff, 0xf4f4f4ff))
            .border(1., tint(0.095))
    } else {
        base.fill(glass_fill(0.36)).border(0.8, tint(0.08))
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
        card.fill(pair(0x1e1e1eff, 0xffffffff))
            .border_gradient(1., tint(0.11), tint(0.05))
    } else {
        card.fill(pair(0x10101044, 0xffffff88))
            .border_gradient(1., tint(0.14), tint(0.04))
    }
}
pub fn sidebar_surface(s: &State, pane: El) -> El {
    if is_solid() {
        pane.fill(pair(0x131313ff, 0xf6f6f6ff))
            .border(1., tint(0.075))
    } else {
        s.wallpaper.appearance.sidebar.paint(pane)
    }
}
pub fn modal_scrim(subtle: bool) -> Color {
    if !is_dark() {
        Color::BLACK.alpha(if subtle { 0.16 } else { 0.28 })
    } else if is_solid() {
        Color::BLACK.alpha(if subtle { 0.48 } else { 0.58 })
    } else {
        Color::BLACK.alpha(if subtle { 0.12 } else { 0.36 })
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
    if is_solid() {
        base.fill(pair(0x181818ff, 0xfdfdfdff))
            .border(1., tint(0.08))
    } else {
        s.wallpaper.appearance.content.paint(base)
    }
}
