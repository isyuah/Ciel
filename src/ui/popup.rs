use super::*;

pub fn appear(e: El) -> El {
    e.transition(Transition::offset(0., 6.).combined(Transition::opacity()))
        .motion(motion::SNAPPY)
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
