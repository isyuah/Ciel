#[cfg(test)]
mod tests;
mod view;

use super::{group_key, layout, new_member};
use crate::State;
use crate::sidebar::now;
use rune::{TextEdit, Tx};
use serde::{Deserialize, Serialize};

pub(crate) use view::{task_link, task_page};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Brief {
    pub(super) project: Option<String>,
    created: Option<i64>,
    pub(super) updated: i64,
    description: String,
    notes: String,
    todos: Vec<Todo>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Todo {
    text: String,
    done: bool,
}

impl Brief {
    pub(super) fn new(project: Option<String>) -> Self {
        let created = now();
        Self {
            project,
            created: Some(created),
            updated: created,
            ..Self::default()
        }
    }

    pub(super) fn search_text(&self) -> String {
        std::iter::once(self.description.as_str())
            .chain(self.todos.iter().map(|todo| todo.text.as_str()))
            .chain([self.notes.as_str()])
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn progress(&self) -> Option<String> {
        let total = self.todos.len();
        (total > 0).then(|| {
            format!(
                "待办 {}/{total}",
                self.todos.iter().filter(|todo| todo.done).count()
            )
        })
    }

    fn context(&self, name: &str) -> String {
        let mut lines = vec![format!("事项：{name}")];
        if !self.description.trim().is_empty() {
            lines.push(self.description.trim().to_owned());
        }
        for todo in self.todos.iter().filter(|todo| !todo.done) {
            lines.push(format!("- [ ] {}", todo.text));
        }
        format!("{}\n\n", lines.join("\n"))
    }
}

pub(super) struct Page {
    group: u64,
    title: Option<TextEdit>,
    description: TextEdit,
    notes: TextEdit,
    todo: TextEdit,
    editing: Option<(usize, TextEdit)>,
}

impl State {
    pub(crate) fn active_task(&self) -> Option<u64> {
        self.nav.tasks.page.as_ref().map(|page| page.group)
    }

    pub(crate) fn close_task(&mut self) {
        self.nav.tasks.page = None;
    }

    pub(crate) fn task_composing(&self) -> bool {
        self.nav.tasks.page.as_ref().is_some_and(|page| {
            page.title.as_ref().is_some_and(TextEdit::is_composing)
                || page.description.is_composing()
                || page.notes.is_composing()
                || page.todo.is_composing()
                || page
                    .editing
                    .as_ref()
                    .is_some_and(|(_, edit)| edit.is_composing())
        })
    }

    fn task_editor(&mut self) -> &mut Page {
        self.nav.tasks.page.as_mut().unwrap()
    }
}

pub(in crate::sidebar) fn cancel_inline_edit(s: &mut State, tx: &mut Tx) -> bool {
    let Some(page) = s.nav.tasks.page.as_mut() else {
        return false;
    };
    if page.title.is_some() && (page.editing.is_none() || tx.focused() != Some("task-todo-edit")) {
        page.title = None;
        tx.focus("task-back", false);
        return true;
    }
    if page.editing.take().is_some() {
        tx.focus("task-todo", false);
        return true;
    }
    false
}

pub(crate) fn open_task(s: &mut State, group: u64, tx: &mut Tx) {
    if !layout(s).tasks.contains_key(&group_key(group)) {
        s.toast("该事项已移出列表");
        return;
    }
    let key = group_key(group);
    if s.prefs.tasks.item(&key).reminded {
        s.prefs.tasks.items.get_mut(&key).unwrap().reminded = false;
        super::changed(s);
    }
    if s.settings {
        s.toggle_settings();
    }
    if s.search.local.finding {
        crate::search::close(s, tx);
    }
    s.stress = false;
    s.menu = None;
    s.tip = None;
    s.link_menu = None;
    s.sessions.open = None;
    s.sessions.open_restoring = false;
    if s.workbench.sidebar_overlay == Some(true) {
        s.toggle_sidebar();
    }
    if s.active_task() != Some(group) {
        crate::workbench::reveal_conversation(s, tx);
        let brief = s.prefs.tasks.briefs.entry(group).or_default();
        s.nav.tasks.page = Some(Page {
            group,
            title: None,
            description: TextEdit::new(&brief.description),
            notes: TextEdit::new(&brief.notes),
            todo: TextEdit::default(),
            editing: None,
        });
        tx.scroll_to_instant("task-body", 0., 0.);
    }
    tx.focus("task-back", false);
}

fn text_changed(s: &mut State, tx: &mut Tx) {
    let page = s.nav.tasks.page.as_ref().unwrap();
    let brief = s.prefs.tasks.briefs.get_mut(&page.group).unwrap();
    brief.description.clone_from(&page.description.text);
    brief.notes.clone_from(&page.notes.text);
    brief.updated = now();
    s.nav.tasks.invalidate();
    s.task_edited(tx);
}

fn update_todos(s: &mut State, update: impl FnOnce(&mut Vec<Todo>)) {
    let group = s.task_editor().group;
    let brief = s.prefs.tasks.briefs.get_mut(&group).unwrap();
    update(&mut brief.todos);
    brief.updated = now();
    super::changed(s);
}

fn begin_title_edit(s: &mut State, tx: &mut Tx) {
    let group = s.task_editor().group;
    let Some(current) = s.prefs.tasks.groups.get(&group) else {
        return;
    };
    let mut edit = TextEdit::new(current);
    edit.set_selection(0, edit.text.len());
    s.task_editor().title = Some(edit);
    tx.focus("task-title-input", false);
}

fn save_title(s: &mut State, tx: &mut Tx) {
    let Some(page) = s.nav.tasks.page.as_mut() else {
        return;
    };
    let Some(edit) = &page.title else {
        return;
    };
    if edit.is_composing() {
        return;
    }
    let value = edit.text.trim().to_owned();
    if value.is_empty() {
        s.toast("请输入事项名称");
        return;
    }
    let group = page.group;
    page.title = None;
    if s.prefs
        .tasks
        .groups
        .get(&group)
        .is_some_and(|old| *old != value)
    {
        s.prefs.tasks.rename(group, value);
        super::changed(s);
    }
    tx.focus("task-back", false);
}

fn cancel_title_edit(s: &mut State, tx: &mut Tx) {
    if let Some(page) = s.nav.tasks.page.as_mut() {
        page.title = None;
    }
    tx.focus("task-back", false);
}

fn save_todo(s: &mut State, tx: &mut Tx) {
    let page = s.task_editor();
    let text = page.todo.text.trim().to_owned();
    if text.is_empty() || page.todo.is_composing() {
        return;
    }
    page.todo = TextEdit::default();
    update_todos(s, |todos| {
        todos.push(Todo { text, done: false });
    });
    tx.focus("task-todo", false);
    tx.scroll_into_view("task-todo");
}

fn edit_todo(s: &mut State, index: usize, tx: &mut Tx) {
    let group = s.task_editor().group;
    let text = &s.prefs.tasks.briefs[&group].todos[index].text;
    let mut edit = TextEdit::new(text);
    edit.set_selection(0, text.len());
    s.task_editor().editing = Some((index, edit));
    tx.focus("task-todo-edit", false);
    tx.scroll_into_view("task-todo-edit");
}

fn save_todo_edit(s: &mut State, tx: &mut Tx) {
    let Some(page) = s.nav.tasks.page.as_mut() else {
        return;
    };
    let Some((index, edit)) = &page.editing else {
        return;
    };
    if edit.is_composing() {
        return;
    }
    let text = edit.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    let index = *index;
    page.editing = None;
    update_todos(s, |todos| todos[index].text = text);
    tx.focus("task-todo", false);
}

fn cancel_todo_edit(s: &mut State, tx: &mut Tx) {
    if let Some(page) = s.nav.tasks.page.as_mut() {
        page.editing = None;
    }
    tx.focus("task-todo", false);
}

fn remove_todo(s: &mut State, index: usize) {
    let page = s.task_editor();
    if let Some((i, _)) = page.editing {
        if index == i {
            page.editing = None;
        } else if index < i {
            page.editing.as_mut().unwrap().0 = i - 1;
        }
    }
    update_todos(s, |todos| {
        todos.remove(index);
    });
}

fn new_with_context(s: &mut State, group: u64, tx: &mut Tx) {
    let context = s.prefs.tasks.briefs[&group].context(&s.prefs.tasks.groups[&group]);
    new_member(s, group, tx);
    s.sessions.current_mut().input.draft.text.insert(&context);
    s.input_changed(tx);
    s.save_draft(s.sessions.active);
}
