mod diagram;

use crate::{ChatId, State, ui};
use rune::{El, Tx, col, row};
use rune_kit::{Markdown, MarkdownRenderers, mermaid};
use rune_theme_opencode::icons as ic;
use std::{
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
    charts: HashMap<String, diagram::Charts>,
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
            version: self.charts.get(&id).map_or(0, |charts| charts.version),
            id,
            checked,
        }
    }
    pub fn discard_chat(&mut self, chat: ChatId) {
        let prefix = format!("{chat}/");
        self.wrapped.retain(|k, _| !k.starts_with(&prefix));
        self.folded.retain(|k, _| !k.starts_with(&prefix));
        self.charts.retain(|k, _| !k.starts_with(&prefix));
        self.active.retain(|(k, ..)| !k.starts_with(&prefix));
    }
    pub fn trim_memory(&mut self, active: ChatId, visible: bool) {
        if !visible {
            self.charts.clear();
            return;
        }
        let prefix = format!("{active}/");
        self.charts.retain(|k, _| k.starts_with(&prefix));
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
                    s.notices.report(err.to_string());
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
    static RENDERERS: MarkdownRenderers = MarkdownRenderers::new().with_diagram(diagram::fallback);
}

pub fn wire(
    markdown: Markdown,
    native_ui: bool,
    width: f32,
    copies: &Copies,
    s: &State,
    message: usize,
    style: &rune_kit::MarkdownStyle,
) -> Markdown {
    let style = Rc::new(style.clone());
    let wrapped = copies.wrapped.clone();
    let charts = s.copies.charts.get(&copies.id).cloned().unwrap_or_default();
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
                message,
            )
        })
        .code_frame_key((
            native_ui,
            width.to_bits(),
            &copies.id,
            &copies.checked,
            &copies.wrapped,
            &copies.folded,
        ))
        .diff_frame(move |_, frame| {
            with_copy(
                crate::output::fragment(frame.source),
                "diff",
                frame.source,
                &diff,
                Part::Diff(frame.index),
                message,
            )
        })
        .diagram_frame(move |card, frame| {
            if !frame.open {
                if let Some(drawing) = mermaid::drawing(frame.source, &style, width) {
                    return charts.canvas(
                        drawing,
                        &diagram,
                        frame.index,
                        frame.source,
                        &style,
                        width,
                    );
                }
                if mermaid::may_draw(frame.source) {
                    return with_copy(
                        diagram::raw_source(frame.source),
                        "Mermaid",
                        frame.source,
                        &diagram,
                        Part::Fence(frame.index),
                        message,
                    );
                }
            }
            with_copy(
                card,
                "Mermaid",
                frame.source,
                &diagram,
                Part::Fence(frame.index),
                message,
            )
        })
        .diagram_frame_key(copies)
}

fn with_copy(
    card: El,
    language: &str,
    source: &str,
    copies: &Copies,
    part: Part,
    message: usize,
) -> El {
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
    let mut surface = ui::code_surface().radius(13.);
    if let Part::Fence(index) = part
        && language != "Mermaid"
    {
        let id = copies.id.clone();
        header = header.child(
            ui::ghost(if copies.wrapped.contains(&index) {
                "横向滚动"
            } else {
                "换行"
            })
            .h(26.)
            .px(8.)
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
            let key = format!("fence-{id}-{index}");
            surface = surface.key(key.clone());
            header = header.child(
                ui::ghost(if folded { "展开" } else { "收起" })
                    .h(26.)
                    .px(8.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        let id = id.clone();
                        crate::timeline::toggle_block(
                            s,
                            message,
                            key.clone(),
                            !folded,
                            tx,
                            move |s| {
                                let set = s.copies.folded.entry(id).or_default();
                                if !set.remove(&index) {
                                    set.insert(index);
                                }
                            },
                        );
                    }),
            );
            if folded {
                content = col().h(190.).clip_rounded(0.).child(content);
            }
        }
    }
    let header = header.child(copy);
    surface.child(header).child(content)
}

#[test]
fn copying_a_block_excludes_the_fence_and_surrounding_text() {
    let mut rt = crate::app().headless_runtime((1040., 1024.), rune::Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    crate::timeline::demo(&mut rt.state);
    rt.state.sessions[ChatId(0)].history.items[3].body = "说明\n\n~~~rust\nfn main() {}\n~~~\n\n~~~\n无语言代码\n~~~\n\n~~~diff\n-old\n+new\n~~~\n\n    缩进代码\n\n~~~mermaid\nunknown\n~~~".into();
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
