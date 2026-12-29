use crate::{State, ui};
use rune::{Color, El, TextStyle, Tx, col, row, text};
use rune_kit::{FenceContext, Markdown, MarkdownRenderers, mermaid};
use rune_theme_opencode::icons as ic;

// Reuse the renderer identity so a delta doesn't invalidate settled Markdown blocks.
thread_local! {
    static RENDERERS: MarkdownRenderers = MarkdownRenderers::new().with_diagram(diagram);
}

pub fn wire(markdown: Markdown, native_ui: bool, width: f32) -> Markdown {
    markdown
        .renderers(RENDERERS.with(Clone::clone))
        .code_frame(move |card, frame| {
            let card = if native_ui && frame.language == Some("ui") && !frame.open {
                crate::parts::render(frame.source, width, card)
            } else {
                card
            };
            with_copy(card, frame.language.unwrap_or_default(), frame.source)
        })
        .code_frame_key((native_ui, width.to_bits()))
        .diff_frame(|card, frame| with_copy(card, "diff", frame.source))
        .diagram_frame(|card, frame| with_copy(card, "Mermaid", frame.source))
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

fn with_copy(card: El, language: &str, source: &str) -> El {
    let code = source.to_owned();
    let copy = ui::icon_button(&ic::COPY, "复制代码")
        .size(28., 28.)
        .on_press(move |_: &mut State, tx: &mut Tx| {
            tx.copy_then(code.clone(), |s: &mut State, result, _| {
                if let Err(err) = result {
                    s.error = Some(err.to_string());
                }
            });
        });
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
        .border_gradient(1., Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.07))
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
    for (button, code) in buttons.iter().zip(expected) {
        let [x, y, w, h] = button.rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
        rt.frame(1. / 60.);
        assert_eq!(clip.text().unwrap().trim_end_matches('\n'), code);
    }
}
