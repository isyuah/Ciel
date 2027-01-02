use super::*;
use editing::Tool;
use feedback::Action;
use rune::{Key, KeyEvent, TextStyle};

pub(super) const HEIGHT: f32 = 112.;

fn tools(v: &Viewer) -> El {
    let editor = &v.editor;
    let busy = v.pending.is_some();
    let choices = [
        Tool::Pan,
        Tool::Crop,
        Tool::Pen,
        Tool::Arrow,
        Tool::Text,
        Tool::Erase,
    ];
    let tools = segments(
        "picture-tools",
        &["移动", "框选", "画笔", "箭头", "文字", "擦除"],
        choices
            .iter()
            .position(|&tool| tool == editor.tool)
            .unwrap(),
        312.,
    )
    .on_pick(move |s: &mut State, index, tx| {
        let editor = &mut s.viewer.as_mut().unwrap().editor;
        editor.commit_caption();
        editor.tool = choices[index];
        tx.focus("image-canvas", false);
    });
    let mut bar = row()
        .key("markup-tools")
        .w_full()
        .h(36.)
        .center_y()
        .gap(5.)
        .child(segmented(tools).disabled(busy))
        .child(
            ghost("撤销")
                .key("picture-undo")
                .help(shortcut_help("撤销批注", "Ctrl+Z"))
                .disabled(busy || editor.drawing.edits.is_empty())
                .on_press(|s: &mut State| s.viewer.as_mut().unwrap().editor.history(false)),
        )
        .child(
            ghost("重做")
                .key("picture-redo")
                .help(shortcut_help("重做批注", "Ctrl+Shift+Z"))
                .disabled(busy || editor.redo.is_empty())
                .on_press(|s: &mut State| s.viewer.as_mut().unwrap().editor.history(true)),
        )
        .child(el().grow(1.).key("toolbar-space"));
    if busy {
        bar = bar.child(pending_label("正在处理图片…").key("picture-busy"));
    } else if let Some(region) = editor.region() {
        bar = bar
            .child(
                label(format!("{} × {}", region.width, region.height), 12., 500.)
                    .key("crop-size")
                    .color(muted()),
            )
            .child(
                ghost("清除选区")
                    .key("clear-crop")
                    .on_press(|s: &mut State| {
                        s.viewer.as_mut().unwrap().editor.push(Edit::Crop(None));
                    }),
            )
            .child(label("同时附上原图", 13., 500.).key("original-label"))
            .child(
                toggle(editor.drawing.include_original, false)
                    .key("include-original")
                    .label("同时附上原图")
                    .on_press(|s: &mut State| {
                        let editor = &mut s.viewer.as_mut().unwrap().editor;
                        editor.drawing.include_original = !editor.drawing.include_original;
                        editor.changed = true;
                    }),
            );
    } else if editor.tool == Tool::Text && editor.caption.is_none() {
        bar = bar.child(
            label("点击图片放置文字", 12., 500.)
                .key("text-hint")
                .color(muted()),
        );
    }
    bar
}

fn finish_caption(s: &mut State, tx: &mut Tx) {
    s.viewer.as_mut().unwrap().editor.commit_caption();
    tx.focus("image-canvas", false);
}

pub(super) fn feedback_bar(v: &Viewer, ready: bool) -> El {
    let editor_state = &v.editor;
    let busy = v.pending.is_some();
    let mut bar = row().key("picture-actions").w_full().center_y().gap(8.);
    if let Some(note) = &editor_state.caption {
        let input = search(&note.text, "picture-caption", "输入图片上的文字…")
            .on_edit_opt(|s: &mut State| {
                Some(&mut s.viewer.as_mut()?.editor.caption.as_mut()?.text)
            })
            .on_input_key(|s: &mut State, event: &KeyEvent, tx: &mut Tx| {
                if event.key == Key::Enter && !s.viewer.as_ref().unwrap().editor.composing() {
                    finish_caption(s, tx);
                    return true;
                }
                false
            });
        bar = bar
            .child(input.grow(1.).shrink().min_w(0.))
            .child(
                ghost("取消")
                    .key("cancel-caption")
                    .on_press(|s: &mut State| {
                        s.viewer.as_mut().unwrap().editor.caption = None;
                    }),
            )
            .child(
                primary("完成文字")
                    .key("add-caption")
                    .disabled(note.text.text.trim().is_empty())
                    .on_press(finish_caption),
            );
    } else {
        let input = editor(&editor_state.prompt, TextStyle::new(14., 470.).lh(20.))
            .key("picture-prompt")
            .label("图片反馈")
            .wrap_anywhere()
            .h(52.)
            .px(12.)
            .py(6.)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .placeholder("针对这张图片提问或描述修改意见…", muted())
            .color(crate::ui::ink())
            .disabled(busy)
            .on_edit_opt(|s: &mut State| Some(&mut s.viewer.as_mut()?.editor.prompt))
            .on_input_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
                if event.key != Key::Enter || s.viewer.as_ref().unwrap().editor.composing() {
                    return false;
                }
                if event.mods.shift {
                    s.viewer.as_mut().unwrap().editor.prompt.insert("\n");
                } else if ready {
                    feedback::apply(s, Action::Send, tx);
                }
                true
            });
        let title = if v.draft_index.is_some() {
            "更新附件"
        } else if editor_state.region().is_some() {
            "引用选区"
        } else {
            "引用"
        };
        bar = bar
            .child(input)
            .child(
                secondary(title)
                    .key("picture-reference")
                    .disabled(busy || !ready)
                    .help("将图片与文字放入对话草稿")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        feedback::apply(s, Action::Reference, tx)
                    }),
            )
            .child(
                primary("发送")
                    .key("picture-send")
                    .disabled(busy || !ready)
                    .help("单独发送当前图片和反馈  Enter")
                    .on_press(|s: &mut State, tx: &mut Tx| feedback::apply(s, Action::Send, tx)),
            );
    }
    inline_panel()
        .key("picture-feedback")
        .max_w(800.)
        .h(HEIGHT)
        .padding(10.)
        .gap(4.)
        .child(tools(v))
        .child(bar)
}
