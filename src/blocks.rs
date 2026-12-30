use crate::{State, ui};
use rune::{Color, El, TextStyle, Tx, col, row, text};
use rune_kit::ZoomPan;
use rune_kit::{FenceContext, Markdown, MarkdownRenderers, mermaid};
use rune_theme_opencode::icons as ic;
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub enum Part {
    Answer,
    Patch(usize),
    Output,
    Fence(usize),
    Diff(usize),
}

#[derive(Default)]
pub struct Feedback {
    wrapped: HashMap<String, BTreeSet<usize>>,
    folded: HashMap<String, BTreeSet<usize>>,
    charts: HashMap<(String, usize), Rc<RefCell<ZoomPan>>>,
    versions: HashMap<String, u64>,
    active: Vec<(String, Part, f64)>,
}

impl Feedback {
    pub fn message(&self, id: String) -> Copies {
        let checked = self
            .active
            .iter()
            .filter(|(key, ..)| *key == id)
            .map(|(_, part, _)| *part)
            .collect();
        Copies {
            wrapped: self.wrapped.get(&id).cloned().unwrap_or_default(),
            folded: self.folded.get(&id).cloned().unwrap_or_default(),
            version: self.versions.get(&id).copied().unwrap_or_default(),
            id,
            checked,
        }
    }
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let before = self.active.len();
        self.active.retain(|&(_, _, due)| due > now);
        if let Some(due) = self.active.iter().map(|item| item.2).reduce(f64::min) {
            tx.wake_at(due);
        }
        before != self.active.len()
    }
}

#[derive(Clone, Hash)]
pub struct Copies {
    id: String,
    checked: Vec<Part>,
    wrapped: BTreeSet<usize>,
    folded: BTreeSet<usize>,
    version: u64,
}
impl Copies {
    pub fn button(
        &self,
        part: Part,
        title: &'static str,
        content: impl Fn(&State) -> String + 'static,
    ) -> El {
        let id = self.id.clone();
        let (symbol, title) = if self.checked.contains(&part) {
            (&ic::CHECK, "已复制")
        } else {
            (&ic::COPY, title)
        };
        ui::icon_button(symbol, title).on_press(move |s: &mut State, tx: &mut Tx| {
            let id = id.clone();
            tx.copy_then(content(s), move |s: &mut State, result, tx| {
                if let Err(err) = result {
                    s.error = Some(err.to_string());
                    return;
                }
                let due = tx.clock() + 1.6;
                s.copies
                    .active
                    .retain(|(key, p, _)| *key != id || *p != part);
                s.copies.active.push((id, part, due));
                tx.wake_at(due);
            });
        })
    }
}

// Reuse the renderer identity so a delta doesn't invalidate settled Markdown blocks.
thread_local! {
    static RENDERERS: MarkdownRenderers = MarkdownRenderers::new().with_diagram(diagram);
}

pub fn wire(
    markdown: Markdown,
    native_ui: bool,
    width: f32,
    copies: &Copies,
    s: &State,
    style: &rune_kit::MarkdownStyle,
) -> Markdown {
    let style = style.clone();
    let wrapped = copies.wrapped.clone();
    let charts = s
        .copies
        .charts
        .iter()
        .filter(|((id, _), _)| *id == copies.id)
        .map(|((_, i), v)| (*i, v.clone()))
        .collect::<HashMap<_, _>>();
    let code = copies.clone();
    let diff = copies.clone();
    let diagram = copies.clone();
    markdown
        .renderers(RENDERERS.with(Clone::clone))
        .code_wrap(move |i, _| wrapped.contains(&i))
        .code_wrap_key(&copies.wrapped)
        .code_frame(move |card, frame| {
            let card = if native_ui && frame.language == Some("ui") && !frame.open {
                crate::parts::render(frame.source, width, card)
            } else {
                card
            };
            with_copy(
                card,
                frame.language.unwrap_or_default(),
                frame.source,
                &code,
                Part::Fence(frame.index),
            )
        })
        .code_frame_key((native_ui, width.to_bits(), copies))
        .diff_frame(move |_, frame| {
            with_copy(
                crate::output::fragment(frame.source),
                "diff",
                frame.source,
                &diff,
                Part::Diff(frame.index),
            )
        })
        .diagram_frame(move |card, frame| {
            if !frame.open
                && let Some(drawing) = mermaid::drawing(frame.source, &style, width)
            {
                let index = frame.index;
                let id = diagram.id.clone();
                let key = format!("chart-{id}-{index}");
                let svg = Rc::new(drawing.to_svg());
                let size = [width, drawing.size[1].clamp(200., 500.)];
                let chart = charts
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
                        *s.copies.versions.entry(id.clone()).or_default() += 1;
                        s.copies
                            .charts
                            .entry((id.clone(), index))
                            .or_insert_with(|| chart.clone())
                            .clone()
                    }
                };
                let drag = lens.clone();
                let wheel = lens.clone();
                let pinch = lens.clone();
                let reset = lens.clone();
                let minus = lens.clone();
                let mut pane = rune::el()
                    .w_full()
                    .h(size[1])
                    .clip_rounded(10.)
                    .fill(drawing.surface)
                    .cursor(rune::Cursor::Grab)
                    .on_drag(move |s: &mut State, d, tx| drag(s).borrow_mut().handle_drag(d, tx))
                    .on_wheel(move |s: &mut State, e, tx| {
                        (e.mods.ctrl || e.mods.cmd) && wheel(s).borrow_mut().handle_wheel(e, tx)
                    })
                    .on_magnify(move |s: &mut State, e, tx| {
                        pinch(s).borrow_mut().handle_magnify(e, tx)
                    })
                    .child(content);
                let preview = svg.clone();
                let controls_bar = row()
                    .pin(Some(8.), None, None, Some(8.))
                    .center_y()
                    .gap(2.)
                    .radius(10.);
                let controls = if ui::is_solid() {
                    controls_bar
                        .fill(Color::srgba(0x222222ff))
                        .border(1., Color::WHITE.alpha(0.14))
                } else {
                    controls_bar
                        .fill(Color::BLACK.alpha(0.62))
                        .border(0.8, Color::WHITE.alpha(0.12))
                        .backdrop_blur(ui::frost(12.))
                }
                    .child(ui::button("−").on_press(move |s: &mut State, tx: &mut Tx| {
                        minus(s).borrow_mut().zoom_by(0.8, tx)
                    }))
                    .child(
                        ui::button(format!("{:.0}%", scale * 100.))
                            .help("适应画布")
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                reset(s).borrow_mut().fit(tx)
                            }),
                    )
                    .child(ui::button("+").on_press(move |s: &mut State, tx: &mut Tx| {
                        lens(s).borrow_mut().zoom_by(1.25, tx)
                    }))
                    .child(ui::button("全屏").on_press(move |s: &mut State| {
                        // Fullscreen diagrams are also the source for Copy and Save As.
                        let image = rune::ImageCache::new(s.waker.clone().unwrap()).svg(
                            preview.as_bytes(),
                            2400.,
                            1.,
                        );
                        s.viewer = Some(crate::attachments::Viewer::image("Mermaid".into(), image));
                    }))
                    .child(
                        ui::button("SVG").on_press(move |_: &mut State, tx: &mut Tx| {
                            crate::media::save("Mermaid", "svg", svg.as_bytes().to_vec(), tx)
                        }),
                    )
                    .child(
                        ui::button("PNG").on_press(move |_: &mut State, tx: &mut Tx| {
                            tx.capture_subtree(
                                key.clone(),
                                |s: &mut State, result, tx| match result {
                                    Ok(pixels) => crate::media::save_png(s, "Mermaid", &pixels, tx),
                                    Err(e) => s.error = Some(e),
                                },
                            )
                        }),
                    );
                pane = pane.child(controls).child(
                    diagram
                        .button(Part::Fence(index), "复制代码", {
                            let src = frame.source.to_owned();
                            move |_| src.clone()
                        })
                        .pin(None, Some(6.), Some(6.), None),
                );
                return pane;
            }
            with_copy(
                card,
                "Mermaid",
                frame.source,
                &diagram,
                Part::Fence(frame.index),
            )
        })
        .diagram_frame_key(copies)
}

// Rune's automatic Mermaid fallback bypasses both the diagram and code frames.
// Keep the fallback inside the diagram frame so it receives the same copy action.
fn diagram(src: &str, ctx: &FenceContext<'_>) -> Option<El> {
    let state = mermaid::FenceState::new(ctx.streaming, ctx.open);
    if let Some(card) = mermaid::diagram(src, ctx.style, state, None) {
        return Some(card);
    }
    if ctx.streaming && ctx.open && mermaid::may_draw(src) {
        return Some(rune::el());
    }
    Some(
        text(src.to_owned())
            .font(TextStyle::new(14., 400.).mono().lh(22.))
            .color(ui::muted())
            .w_full()
            .wrap_anywhere()
            .selectable(true)
            .padding(12.),
    )
}

fn with_copy(card: El, language: &str, source: &str, copies: &Copies, part: Part) -> El {
    let code = source.to_owned();
    let copy = copies
        .button(part, "复制代码", move |_| code.clone())
        .size(28., 28.);
    let mut header = row()
        .w_full()
        .center_y()
        .pl(12.)
        .pr(5.)
        .h(if language.is_empty() { 26. } else { 34. })
        .child(
            ui::label(language, 12., 500.)
                .color(ui::muted())
                .grow(1.)
                .shrink()
                .truncate(),
        );
    let mut content = card;
    if let Part::Fence(index) = part
        && language != "Mermaid"
    {
        let id = copies.id.clone();
        header = header.child(
            ui::button(if copies.wrapped.contains(&index) {
                "横向滚动"
            } else {
                "换行"
            })
            .on_press(move |s: &mut State| {
                let set = s.copies.wrapped.entry(id.clone()).or_default();
                if !set.remove(&index) {
                    set.insert(index);
                }
            }),
        );
        if source.lines().take(41).count() > 40 {
            let id = copies.id.clone();
            let folded = copies.folded.contains(&index);
            header = header.child(ui::button(if folded { "展开" } else { "收起" }).on_press(
                move |s: &mut State| {
                    let set = s.copies.folded.entry(id.clone()).or_default();
                    if !set.remove(&index) {
                        set.insert(index);
                    }
                },
            ));
            if folded {
                content = col().h(190.).clip_rounded(0.).child(content);
            }
        }
    }
    let header = header.child(copy);
    ui::code_surface()
        .radius(13.)
        .child(header)
        .child(content)
}

#[test]
fn copying_a_block_excludes_the_fence_and_surrounding_text() {
    let mut rt = crate::app().headless_runtime((1040., 1024.), rune::Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    crate::timeline::demo(&mut rt.state);
    rt.state.chats[0].history.items[3].body = "说明\n\n~~~rust\nfn main() {}\n~~~\n\n~~~\n无语言代码\n~~~\n\n~~~diff\n-old\n+new\n~~~\n\n    缩进代码\n\n~~~mermaid\nunknown\n~~~".into();
    rt.frame(0.);
    let buttons = rt.find_all_by_role("button", "复制代码");
    let expected = [
        "fn main() {}",
        "无语言代码",
        "-old\n+new",
        "缩进代码",
        "unknown",
    ];
    assert_eq!(buttons.len(), expected.len());
    for (index, (button, code)) in buttons.iter().zip(expected).enumerate() {
        let [x, y, w, h] = button.rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        rt.frame(1. / 60.);
        // The host delivers the clipboard result on the next frame.
        rt.frame(0.);
        assert_eq!(clip.text().unwrap().trim_end_matches('\n'), code);
        assert_eq!(rt.find_all_by_role("button", "已复制").len(), index + 1);
    }
    for _ in 0..105 {
        rt.frame(1. / 60.);
    }
    assert_eq!(
        rt.find_all_by_role("button", "复制代码").len(),
        expected.len()
    );
}
