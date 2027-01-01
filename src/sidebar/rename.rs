use super::{
    Group,
    listing::{Entry, entries},
    sync,
};
use crate::ChatId;
use crate::{State, ui::search};
use rune::{El, Key, TextEdit, Tx};

pub(super) fn begin_rename(s: &mut State, id: ChatId, tx: &mut Tx) {
    crate::auto_title::cancel(s, id, "侧栏重命名");
    s.menu = None;
    s.tip = None;
    s.sidebar = true;
    s.nav.rename = Some(id);
    s.nav.name = TextEdit::new(s.sessions[id].title());
    s.nav.name.set_selection(0, s.nav.name.text.len());
    s.nav.archived = s.sessions[id].meta.archived;
    if s.nav.flyout_open() {
        super::browser::dock(s, tx);
    }
    if let Some(browser) = &mut s.nav.browser {
        browser.query = TextEdit::default();
    }
    s.nav.query = TextEdit::default();
    if s.prefs.tasks.enabled && !s.nav.archived {
        return super::tasks::reveal(s, id, tx);
    }
    let mut current = id;
    loop {
        let chat = &s.sessions[current];
        if let Some(project) = &chat.workspace.project_id {
            s.nav.closed.remove(&Group::Project(project.clone()));
        }
        if let Some(section) = chat.workspace.section["id"].as_str() {
            s.nav.closed.remove(&Group::Section(section.into()));
        }
        let Some(&parent) = chat
            .meta
            .parent
            .as_ref()
            .and_then(|p| s.sessions.threads.get(p))
        else {
            break;
        };
        if !s.nav.expanded.insert(parent) {
            break;
        }
        current = parent;
    }
    s.nav.folds.clear();
    super::persist_closed(s);
    s.nav.invalidate();
    let y = entries(s)
        .iter()
        .take_while(|e| !matches!(e,Entry::Chat(i,..) if *i==id))
        .map(Entry::height)
        .sum::<f32>();
    tx.scroll_to_instant("history", 0., (y - 60.).max(0.));
    tx.focus("nav-rename", false);
}
fn finish_rename(s: &mut State, id: ChatId) {
    if s.nav.rename != Some(id) || s.nav.name.is_composing() {
        return;
    }
    s.nav.rename = None;
    s.nav.tasks.invalidate();
    let name = s.nav.name.text.trim();
    if !name.is_empty() && name != s.sessions[id].title() {
        sync::rename(s, id, name.to_owned());
    }
}
pub(super) fn rename(s: &State, id: ChatId) -> El {
    search(&s.nav.name, "nav-rename", "对话标题")
        .h(33.)
        .on_edit(|s: &mut State| &mut s.nav.name)
        .on_submit(move |s: &mut State, _: &mut Tx| finish_rename(s, id))
        .on_focus_change(move |s: &mut State, focused, _| {
            if !focused {
                finish_rename(s, id);
            }
        })
        .on_input_key(|s: &mut State, key, _| {
            if key.key == Key::Escape && !s.nav.name.is_composing() {
                s.nav.rename = None;
                s.nav.tasks.invalidate();
                return true;
            }
            false
        })
}
