use super::{Copies, Part};
use crate::{
    State,
    attachments::{Mermaid, Viewer},
    ui,
};
use rune::{Color, El, TextStyle, Tx, row, text};
use rune_kit::{FenceContext, MarkdownStyle, ZoomPan, mermaid};
use rune_theme_opencode::icons as ic;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) fn raw_source(src: &str) -> El {
    text(src.to_owned())
        .font(TextStyle::new(14., 400.).mono().lh(22.))
        .color(ui::muted())
        .w_full()
        .wrap_anywhere()
        .selectable(true)
        .padding(12.)
}

// Rune's automatic Mermaid fallback bypasses both the diagram and code frames.
// Keep the fallback inside the diagram frame so it receives the same copy action.
// For closed drawable fences, skip building a throwaway diagram here because
// `diagram_frame` renders the interactive canvas via `mermaid::drawing`.
pub(super) fn fallback(src: &str, ctx: &FenceContext<'_>) -> Option<El> {
    if !ctx.open && mermaid::may_draw(src) {
        return Some(rune::el());
    }
    let state = mermaid::FenceState::new(ctx.streaming, ctx.open);
    if let Some(card) = mermaid::diagram(src, ctx.style, state, None) {
        return Some(card);
    }
    if ctx.streaming && ctx.open && mermaid::may_draw(src) {
        return Some(rune::el());
    }
    Some(raw_source(src))
}

// Each Markdown message tracks only its own interactive diagrams.
#[derive(Clone, Default)]
pub(super) struct Charts {
    pub(super) version: u64,
    views: HashMap<usize, Rc<RefCell<ZoomPan>>>,
}

impl Charts {
    pub(super) fn canvas(
        &self,
        drawing: mermaid::Drawing,
        copies: &Copies,
        index: usize,
        source: &str,
        style: &Rc<MarkdownStyle>,
        width: f32,
    ) -> El {
        let id = copies.id.clone();
        let key = format!("chart-{id}-{index}");
        let diagram = Mermaid::new(source.into(), style.clone(), width);
        let size = [width, drawing.size[1].clamp(200., 500.)];
        let chart = self
            .views
            .get(&index)
            .cloned()
            .unwrap_or_else(|| Rc::new(RefCell::new(ZoomPan::new())));
        let zoom = chart.borrow();
        let (scale, [x, y]) = zoom.measure(rune_kit::zoom_pan::ZoomPanGeom {
            content: drawing.size,
            viewport: size,
            padding: 10.,
            min_scale: 0.03,
            max_scale: 8.,
            grows: false,
            ..Default::default()
        });
        let content = drawing
            .el
            .key(key.clone())
            .absolute(x, y)
            .size(drawing.size[0], drawing.size[1])
            .origin(0., 0.)
            .scale(scale)
            .live_offset(zoom.pan_live_binding());
        let lens = {
            let chart = chart.clone();
            move |s: &mut State| {
                let charts = s.copies.charts.entry(id.clone()).or_default();
                charts.version += 1;
                charts
                    .views
                    .entry(index)
                    .or_insert_with(|| chart.clone())
                    .clone()
            }
        };
        let drag = lens.clone();
        let wheel = lens.clone();
        let pinch = lens.clone();
        let pane = rune::el()
            .w_full()
            .h(size[1])
            .clip_rounded(10.)
            .fill(drawing.surface)
            .cursor(rune::Cursor::Grab)
            .on_drag(move |s: &mut State, d, tx| drag(s).borrow_mut().handle_drag(d, tx))
            .on_wheel(move |s: &mut State, e, tx| {
                (e.mods.ctrl || e.mods.cmd) && wheel(s).borrow_mut().handle_wheel(e, tx)
            })
            .on_magnify(move |s: &mut State, e, tx| pinch(s).borrow_mut().handle_magnify(e, tx))
            .child(content);
        let src = diagram.source.clone();
        let controls = controls(scale, lens, diagram, key);
        pane.child(controls).child(
            copies
                .button(Part::Fence(index), "复制代码", move |_| src.to_string())
                .pin(None, Some(6.), Some(6.), None),
        )
    }
}

fn controls(
    scale: f32,
    lens: impl Fn(&mut State) -> Rc<RefCell<ZoomPan>> + Clone + 'static,
    diagram: Mermaid,
    key: String,
) -> El {
    let reset = lens.clone();
    let minus = lens.clone();
    let svg_diagram = diagram.clone();
    let controls_bar = row()
        .pin(Some(8.), None, None, Some(8.))
        .center_y()
        .px(3.)
        .py(2.)
        .gap(2.)
        .radius(10.);
    if ui::is_solid() {
        controls_bar
            .fill(Color::srgba(0x212121ff))
            .border(1., Color::WHITE.alpha(0.14))
    } else {
        controls_bar
            .fill(Color::srgba(0x101010a6))
            .border(0.8, Color::WHITE.alpha(0.14))
            .backdrop_blur(ui::frost(12.))
    }
    .child(
        ui::icon_button(&ic::MINUS, "缩小")
            .size(26., 26.)
            .on_press(move |s: &mut State, tx: &mut Tx| minus(s).borrow_mut().zoom_by(0.8, tx)),
    )
    .child(
        ui::ghost(&format!("{:.0}%", scale * 100.))
            .h(26.)
            .px(7.)
            .help("适应画布")
            .on_press(move |s: &mut State, tx: &mut Tx| reset(s).borrow_mut().fit(tx)),
    )
    .child(
        ui::icon_button(&ic::PLUS, "放大")
            .size(26., 26.)
            .on_press(move |s: &mut State, tx: &mut Tx| lens(s).borrow_mut().zoom_by(1.25, tx)),
    )
    .child(
        ui::icon_button(&ic::OUTLINE_MAXIMIZE, "全屏查看")
            .size(26., 26.)
            .on_press(move |s: &mut State| {
                s.viewer = Some(Viewer::mermaid(diagram.clone()));
            }),
    )
    .child(ui::ghost("SVG").h(26.).px(7.).help("导出 SVG").on_press(
        move |_: &mut State, tx: &mut Tx| {
            let svg = svg_diagram.svg();
            crate::media::save("Mermaid", "svg", svg.as_bytes().to_vec(), tx)
        },
    ))
    .child(ui::ghost("PNG").h(26.).px(7.).help("导出 PNG").on_press(
        move |_: &mut State, tx: &mut Tx| {
            tx.capture_subtree(key.clone(), |s: &mut State, result, tx| match result {
                Ok(pixels) => crate::media::save_png(s, "Mermaid", &pixels, tx),
                Err(e) => s.notices.report(e),
            })
        },
    ))
}
