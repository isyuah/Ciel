use super::*;

// Starts are sorted and include the first result. Jump relative to the current
// group even when the selection is partway through it.
pub fn adjacent_group(starts: &[usize], selected: usize, backwards: bool) -> usize {
    let current = starts.partition_point(|&start| start <= selected) - 1;
    let step = if backwards { starts.len() - 1 } else { 1 };
    starts[(current + step) % starts.len()]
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
        // Rune also uses the theme's active_ink on hover. Only the selected pill needs dark ink.
        .segment_active_ink(active, Color::srgba(0x1a1a1aff))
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
        active_ink: Color::WHITE,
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
