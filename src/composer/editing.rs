use super::{attachments, preview};
use crate::ChatId;
use crate::{
    State,
    chat::Draft,
    references::{Inline, Reference},
};
use rune::{ClipboardContent, Key, KeyEvent, PointerPress, TextEdit, Tx};

pub(super) struct Recall {
    chat: ChatId,
    editing: Option<u64>,
    original: Draft,
    // Use stable item keys: loading earlier turns shifts every index in the timeline.
    key: String,
}

pub(super) fn recall(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(event.key, Key::Up | Key::Down)
        || event.mods.shift
        || event.mods.ctrl
        || event.mods.alt
        || event.mods.cmd
        || event.mods.logo
        || s.menu.is_some()
    {
        return false;
    }
    let c = s.current();
    let edit = &c.input.draft.text;
    let editing = c.outbox.editing.as_ref().map(|e| e.id);
    let old = s
        .suggest
        .recall
        .as_ref()
        .filter(|recall| recall.chat == s.sessions.active && recall.editing == editing);
    let (a, b) = edit.range();
    if a != b {
        return false;
    }
    if event.key == Key::Up && a != 0 {
        if tx.input_at_visual_edge("prompt", true) != Some(true) {
            return false;
        }
        s.sessions.current_mut().input.draft.text.set_caret(0);
        tx.follow_edge();
        return true;
    }
    let history = &c.history;
    let prompts = &history.prompts;
    let index = old
        .and_then(|r| prompts.iter().rposition(|&i| history.items[i].key == r.key))
        .unwrap_or(prompts.len());
    let next = match event.key {
        Key::Up if index > 0 => index - 1,
        Key::Down if index < prompts.len() => index + 1,
        _ => return old.is_some(),
    };
    let mut draft = if next == prompts.len() {
        s.suggest.recall.take().unwrap().original
    } else {
        let item = &history.items[prompts[next]];
        let draft = match crate::history_actions::restore(item) {
            Ok(draft) => draft,
            Err(error) => {
                s.toast(error);
                return true;
            }
        };
        let key = item.key.clone();
        if old.is_some() {
            s.suggest.recall.as_mut().unwrap().key = key;
        } else {
            s.suggest.recall = Some(Recall {
                chat: s.sessions.active,
                editing,
                original: std::mem::take(&mut s.sessions.current_mut().input.draft),
                key,
            });
        }
        draft
    };
    draft.text.focused = true;
    s.sessions.current_mut().input.draft = draft;
    s.save_draft(s.sessions.active);
    tx.follow_edge();
    true
}

pub(super) fn insert_text(edit: &mut TextEdit, text: &str) -> bool {
    let lines = text.lines().count();
    if (lines <= 25 && text.chars().nth(2000).is_none()) || text.trim().is_empty() {
        return false;
    }
    let (a, b) = edit.range();
    Inline::Text(text).insert(edit, a..b, &format!("粘贴文本（{lines} 行）"));
    true
}

impl State {
    pub fn paste_prompt(&mut self, content: &ClipboardContent, tx: &mut Tx) -> bool {
        self.suggest.recall = None;
        if self.paste(content, tx) {
            return true;
        }
        if content.has_own_pills()
            || !insert_text(
                &mut self.sessions.current_mut().input.draft.text,
                content.text(),
            )
        {
            return false;
        }
        self.input_changed(tx);
        true
    }
}

use std::cell::RefCell;

struct PillClick {
    chat: ChatId,
    id: String,
    at: f64,
}

thread_local! {
    static LAST_PILL_CLICK: RefCell<Option<PillClick>> = const { RefCell::new(None) };
}

fn clear_last_pill_click() {
    LAST_PILL_CLICK.with(|cell| *cell.borrow_mut() = None);
}

fn is_double_click(s: &State, id: &str, tx: &Tx) -> bool {
    let now = tx.clock();
    let interval = tx.double_click_interval();
    LAST_PILL_CLICK.with(|cell| {
        let mut slot = cell.borrow_mut();
        let matched = slot.as_ref().is_some_and(|prev| {
            prev.chat == s.sessions.active
                && prev.id == id
                && now >= prev.at
                && now - prev.at <= interval
        });
        if matched {
            *slot = None;
            true
        } else {
            *slot = Some(PillClick {
                chat: s.sessions.active,
                id: id.to_owned(),
                at: now,
            });
            false
        }
    })
}

pub(super) fn replace(s: &mut State, id: &str, text: &str, tx: &mut Tx) -> bool {
    clear_last_pill_click();
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let Some(range) = edit
        .pills()
        .find_map(|(span, key)| (key == id).then_some(span))
    else {
        return false;
    };
    edit.set_selection(range.start, range.end);
    edit.insert(text);
    if !text.is_empty() {
        edit.set_selection(range.start, edit.focus);
    }
    s.suggest.recall = None;
    s.suggest.preview = None;
    s.menu = None;
    s.draft_edited(tx);
    tx.focus("prompt", false);
    tx.follow_edge();
    true
}

pub(super) fn expand(s: &mut State, id: &str, _: PointerPress, tx: &mut Tx) -> bool {
    if let Some(mark) = Inline::decode(id) {
        return match mark {
            Inline::Text(text) | Inline::Terminal(text) => {
                if is_double_click(s, id, tx) {
                    replace(s, id, text, tx)
                } else {
                    preview::toggle(s, id, tx);
                    true
                }
            }
            Inline::Web(_) => {
                clear_last_pill_click();
                preview::toggle(s, id, tx);
                true
            }
            Inline::Image(url) => {
                clear_last_pill_click();
                let Some(part) = crate::items::image_part(url) else {
                    s.toast("无法读取引用的图片");
                    return true;
                };
                s.viewer = Some(attachments::Viewer::from_parts(
                    std::rc::Rc::new(vec![part]),
                    0,
                ));
                true
            }
            Inline::Audio(url) => {
                clear_last_pill_click();
                if url.starts_with("https://") || url.starts_with("http://") {
                    if let Err(error) = tx.open_url(url) {
                        s.toast(error.to_string());
                    }
                    true
                } else {
                    false
                }
            }
        };
    }
    clear_last_pill_click();
    if let Some(code) = crate::references::Code::decode(id) {
        crate::workbench::reader::revisit(s, code, id, tx);
        return true;
    }
    let Some(reference) = Reference::decode(id) else {
        return false;
    };
    let path = s.current().workspace.project.join(reference.path);
    if reference.kind == crate::references::Kind::Mention && path.is_file() {
        crate::links::open_local(s, path, None, tx);
        return true;
    }
    if let Err(error) = tx.reveal_path(path) {
        s.toast(error.to_string());
    }
    true
}

pub(super) fn remove(s: &mut State, id: &str, _: PointerPress, tx: &mut Tx) -> bool {
    replace(s, id, "", tx)
}
