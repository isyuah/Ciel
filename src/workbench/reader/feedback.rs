use super::*;
use crate::ui::*;
use rune::{El, TextStyle, col, row};
use rune_kit::diff::{DiffState, LineRange, Side};
use rune_theme_opencode::icons as ic;

pub(crate) fn diff_code(
    diff: &DiffState,
    range: LineRange,
    path: PathBuf,
) -> Result<Code, &'static str> {
    if range.start.side != range.end.side {
        return Err("请选择变更同一侧的代码行");
    }
    let start = range.start.line.min(range.end.line);
    let end = range.start.line.max(range.end.line);
    let mut at = range.start;
    let mut text = String::new();
    for line in start..=end {
        at.line = line;
        let body = diff
            .line_text(range.file, at)
            .ok_or("选区包含未展开的行，请分段选择")?;
        if line != start {
            text.push('\n');
        }
        text.push_str(body);
    }
    let source = if at.side == Side::Old {
        Source::Before
    } else {
        Source::After
    };
    Ok(Code {
        path,
        start: start as usize,
        end: end as usize,
        source,
        text,
        comment: String::new(),
    })
}

pub(crate) fn insert_code(s: &mut State, code: &Code, previous: Option<&str>, tx: &mut Tx) {
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let existing =
        previous.and_then(|id| edit.pills().find_map(|(r, key)| (key == id).then_some(r)));
    let range = existing.unwrap_or_else(|| {
        let (a, b) = edit.range();
        if previous.is_some() { b..b } else { a..b }
    });
    code.insert(edit, range);
    if s.menu == Some(crate::Menu::Git) {
        s.draft_edited(tx);
        s.toast("已添加到对话草稿");
    } else {
        finish(s, tx);
    }
    s.save_draft(s.sessions.active);
}
fn finish(s: &mut State, tx: &mut Tx) {
    if let Some(panel) = s.workbench.panels.get_mut(&s.sessions.active) {
        panel.files.maximized = false;
    }
    s.input_changed(tx);
    tx.focus("prompt", false);
}
pub(super) fn mention(s: &mut State, id: u64, tx: &mut Tx) {
    let reference = Reference::file(s.workbench.reader.path(id));
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let (a, b) = edit.range();
    reference.insert(edit, a..b);
    finish(s, tx);
    s.save_draft(s.sessions.active);
}
pub(super) fn selected(s: &mut State, id: u64, comment: bool, tx: &mut Tx) {
    let file = tab(s, id);
    let code = file
        .document
        .as_ref()
        .unwrap()
        .snippet(file.path.clone(), comment);
    if comment {
        if file
            .note
            .as_ref()
            .is_none_or(|note| note.previous.is_none() && note.text.text.is_empty())
        {
            file.note = Some(Note {
                location: file.document.as_ref().unwrap().locate(&code),
                code,
                text: TextEdit::default(),
                previous: None,
            });
        }
        tx.focus("file-note", false);
        tx.scroll_key_to("note-editor", 42.);
    } else {
        insert_code(s, &code, None, tx);
    }
}
pub(crate) fn annotate_diff(s: &mut State, code: Code, tx: &mut Tx) {
    open_note(s, code, None, tx);
}
pub(crate) fn revisit(s: &mut State, code: Code, previous: &str, tx: &mut Tx) {
    open_note(s, code, Some(previous.to_owned()), tx);
}
fn open_note(s: &mut State, code: Code, previous: Option<String>, tx: &mut Tx) {
    let location = Location {
        start: code.start,
        end: code.end,
        column: None,
    };
    open(s, code.path.clone(), Some(location), tx);
    let id = active(s).unwrap();
    let file = tab(s, id);
    let location = file.document.as_ref().and_then(|doc| doc.locate(&code));
    if let Some(doc) = &mut file.document
        && let Some(loc) = location
    {
        doc.jump(loc);
    }
    if previous.is_none() || !code.comment.is_empty() || code.source == Source::Before {
        if file
            .note
            .as_ref()
            .is_some_and(|note| !note.text.text.is_empty() && note.text.text != note.code.comment)
        {
            s.toast("请先完成当前文件的批注");
        } else {
            let text = TextEdit::new(code.comment.clone());
            file.note = Some(Note {
                location,
                code,
                text,
                previous,
            });
        }
        tx.focus("file-note", false);
        tx.scroll_key_to("note-editor", 42.);
    }
}
fn save(s: &mut State, id: u64, tx: &mut Tx) {
    let mut note = tab(s, id).note.take().unwrap();
    note.code.comment = note.text.text.trim().to_owned();
    insert_code(s, &note.code, note.previous.as_deref(), tx);
}
pub(crate) fn note_input(text: &TextEdit, key: &str) -> El {
    inset(
        editor(text, TextStyle::new(13., 480.).lh(19.))
            .key(key.to_owned())
            .label("行内批注")
            .placeholder("说明这里需要怎样修改…", muted())
            .color(rune::Color::WHITE)
            .w_full()
            .h(58.)
            .px(9.)
            .py(6.)
            .wrap_anywhere(),
    )
}
pub(super) fn editor_view(id: u64, note: &Note, stale: bool) -> El {
    let mut panel = inline_panel()
        .w_full()
        .padding(6.)
        .gap(4.)
        .key("note-editor");
    if stale {
        let title = if note.code.source == Source::Before {
            "变更前的代码"
        } else {
            "原代码已变化，保留引用时的内容"
        };
        panel = panel
            .child(label(title, 12., 510.).color(Tone::Warning.ink()))
            .child(
                col().w_full().max_h(86.).scroll(Default::default()).child(
                    label(&note.code.text, 12., 450.)
                        .w_full()
                        .wrap_anywhere()
                        .selectable(true),
                ),
            );
    }
    let input = note_input(&note.text, "file-note")
        .on_edit(move |s: &mut State| &mut tab(s, id).note.as_mut().unwrap().text)
        .on_input_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            if event.key == Key::Enter && (event.mods.ctrl || event.mods.cmd) {
                if !tab(s, id)
                    .note
                    .as_ref()
                    .unwrap()
                    .text
                    .text
                    .trim()
                    .is_empty()
                {
                    save(s, id, tx);
                }
                return true;
            }
            false
        });
    let mut controls = row().w_full().gap(5.).center_y().child(
        label(note.code.lines(), 12., 520.)
            .color(muted())
            .grow(1.)
            .shrink()
            .truncate(),
    );
    if note.previous.is_some() {
        controls = controls.child(
            icon_button(&ic::CLOSE, "从草稿移除这条批注")
                .size(24., 24.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let previous = tab(s, id).note.take().unwrap().previous.unwrap();
                    let edit = &mut s.sessions.current_mut().input.draft.text;
                    let range = edit
                        .pills()
                        .find_map(|(r, key)| (key == previous).then_some(r));
                    if let Some(range) = range {
                        edit.set_selection(range.start, range.end);
                        edit.insert("");
                        finish(s, tx);
                    }
                }),
        );
    }
    panel.child(input).child(
        controls
            .child(
                ghost("取消")
                    .h(26.)
                    .on_press(move |s: &mut State| tab(s, id).note = None),
            )
            .child(
                primary(if note.previous.is_some() {
                    "更新批注"
                } else {
                    "添加批注"
                })
                .h(26.)
                .px(8.)
                .key("file-note-save")
                .help("添加到对话草稿  Ctrl+Enter")
                .disabled(note.text.text.trim().is_empty())
                .on_press(move |s: &mut State, tx: &mut Tx| save(s, id, tx)),
            ),
    )
}
