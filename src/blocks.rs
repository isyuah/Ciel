use crate::{State, ui};
use rune::{Color, El, TextStyle, Tx, col, row, text};
use rune_kit::{FenceContext, Markdown, MarkdownRenderers, mermaid};
use rune_theme_opencode::icons as ic;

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
        Copies { id, checked }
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

pub fn wire(markdown: Markdown, native_ui: bool, width: f32, copies: &Copies) -> Markdown {
    let code = copies.clone();
    let diff = copies.clone();
    let diagram = copies.clone();
    markdown
        .renderers(RENDERERS.with(Clone::clone))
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
    let header = row()
        .w_full()
        .center_y()
        .pl(12.)
        .pr(5.)
        .h(34.)
        .child(
            ui::label(language, 12., 500.)
                .color(ui::muted())
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(copy);
    col()
        .w_full()
        .radius(13.)
        .continuous_corners()
        .fill(Color::BLACK.alpha(0.26))
        .child(header)
        .child(card)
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
