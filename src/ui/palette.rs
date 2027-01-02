use super::*;

pub fn ink() -> Color {
    if is_dark() {
        Color::WHITE
    } else {
        Color::srgba(0x202020ff)
    }
}

pub fn muted() -> Color {
    if is_solid() {
        pair(0xdadadaff, 0x606060ff)
    } else {
        pair(0xdadadaff, 0x424242ff)
    }
}

pub fn inverse() -> Color {
    pair(0x141414ff, 0xffffffff)
}

pub fn faint() -> Color {
    if is_solid() {
        pair(0xa0a0a0ff, 0x686868ff)
    } else {
        muted()
    }
}

pub fn hover() -> Color {
    tint(if is_dark() { 0.10 } else { 0.065 })
}

pub fn selected_fill() -> Color {
    tint(if is_dark() { 0.15 } else { 0.095 })
}

pub fn border() -> Color {
    tint(0.10)
}

pub fn shadow(opacity: f32) -> Color {
    Color::BLACK.alpha(if is_dark() { opacity } else { opacity * 0.28 })
}

pub fn elevated() -> Color {
    pair(0x212121ff, 0xffffffff)
}

pub fn recessed() -> Color {
    pair(0x111111ff, 0xf5f5f5ff)
}

pub fn glass_fill(opacity: f32) -> Color {
    if is_dark() {
        Color::BLACK
    } else {
        Color::WHITE
    }
    .alpha(opacity)
}

pub fn pair(dark: u32, light: u32) -> Color {
    Color::srgba(if is_dark() { dark } else { light })
}

pub fn tint(opacity: f32) -> Color {
    let color = if is_dark() {
        Color::WHITE
    } else {
        Color::BLACK
    };
    color.alpha(opacity)
}

// Rune mixes in linear light, so the WCAG target can be solved directly in luminance.
pub(super) fn accent_ink(raw: u32, dark: bool, solid: bool) -> Color {
    if raw == crate::preferences::DEFAULT_ACCENT {
        return if dark {
            Color::WHITE
        } else {
            Color::srgba(0x202020ff)
        };
    }
    let background = Color::srgba(match (dark, solid) {
        (true, _) => 0x262626ff,
        (false, true) => 0xeeeeeeff,
        // Liquid glass at minimum shade over a black wallpaper.
        (false, false) => 0xb6b6b6ff,
    });
    let color = Color::srgba(raw);
    let visible = background.mix(color, color.a).alpha(1.);
    if visible.contrast(background) >= 4.5 {
        return visible;
    }
    let base = background.luminance() + 0.05;
    let (target, end) = if dark {
        (base * 4.5 - 0.05, Color::WHITE)
    } else {
        (base / 4.5 - 0.05, Color::BLACK)
    };
    let start = visible.luminance();
    visible.mix(end, (target - start) / (end.luminance() - start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_ink_remains_readable_on_both_surfaces() {
        for (dark, solid, bg) in [
            (true, true, 0x262626ff),
            (false, true, 0xeeeeeeff),
            (false, false, 0xb6b6b6ff),
        ] {
            for raw in [0xffffffff, 0x000000ff, 0xfbbf24ff, 0x4da3ff80, 0x8b7dffff] {
                assert!(accent_ink(raw, dark, solid).contrast(Color::srgba(bg)) >= 4.4999);
            }
        }
    }
}
