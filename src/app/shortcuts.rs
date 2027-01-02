pub(crate) mod bindings;
mod switcher;
#[cfg(test)]
mod tests;

use crate::{Menu, State, items::Kind, queue::EditAction, search};
use rune::{Key, KeyEvent, TextEdit, Tx};
pub(crate) use switcher::{Switcher, modifiers, poll_switcher, switcher};

impl State {
    pub fn start_rename(&mut self, tx: &mut Tx) {
        if self.current().meta.thread.is_none() {
            self.toast("发送第一条消息后即可重命名");
            return;
        }
        crate::auto_title::cancel(self, self.sessions.active, "打开重命名窗口");
        self.rename = TextEdit::new(self.current().title());
        self.menu = Some(Menu::Rename);
        tx.focus("rename", false);
    }
    pub fn open_account(&mut self) {
        if !self.settings {
            self.toggle_settings();
        }
        self.menu = None;
        self.panel.tab = crate::config::Tab::Account;
        self.panel.search = TextEdit::default();
    }
    fn recent_chat(&mut self, back: bool, tx: &mut Tx) {
        let mut ids = self.sessions.recent.clone();
        ids.retain(|&id| !self.sessions[id].meta.deleted);
        if ids.len() < 2 {
            ids = self
                .sessions
                .indexed()
                .filter(|(_, c)| !c.meta.deleted && !c.meta.archived)
                .map(|(i, _)| i)
                .collect();
        }
        if ids.len() < 2 {
            return;
        }
        let index = ids
            .iter()
            .position(|id| *id == self.sessions.active)
            .unwrap_or(0);
        let next = (index + if back { ids.len() - 1 } else { 1 }) % ids.len();
        self.select(ids[next], tx);
        self.sessions.recent = ids;
    }
}
fn escape(s: &mut State, tx: &mut Tx) -> bool {
    if s.link_menu.take().is_some() {
        return true;
    }
    if s.menu == Some(Menu::Palette) {
        s.palette_escape(tx);
        return true;
    }
    if crate::sidebar::clear_menu_filter(s, tx)
        || crate::git::clear_filter(s, tx)
        || crate::settings::clear_filter(s, tx)
    {
        return true;
    }
    if s.menu == Some(Menu::Sidebar) && s.nav.flyout_open() {
        s.menu = Some(Menu::ProjectBrowser);
        tx.focus("project-search", false);
        return true;
    }
    if s.menu.take().is_some() {
        tx.focus(
            if s.settings {
                "settings-search"
            } else if s.active_task().is_some() {
                "task-back"
            } else {
                "prompt"
            },
            false,
        );
        return true;
    }
    if s.workbench.sidebar_overlay == Some(true) {
        s.toggle_sidebar();
        return true;
    }
    if s.settings {
        s.toggle_settings();
        return true;
    }
    if s.active_task().is_some() {
        s.close_task();
        tx.focus("prompt", false);
        return true;
    }
    if s.search.local.finding {
        search::close(s, tx);
        return true;
    }
    if s.suggest.dismiss_reference() {
        tx.focus("prompt", false);
        return true;
    }
    if s.current().input.history_edit.is_some() {
        s.cancel_history_edit(tx);
        return true;
    }
    if s.current().outbox.editing.is_some() {
        s.finish_edit(EditAction::Cancel, tx);
        return true;
    }
    if !s.current().busy() || tx.focused().is_some_and(|f| f != "prompt") {
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    if s.prefs.double_esc
        && !s
            .interrupt_at
            .take()
            .is_some_and(|at| tx.clock() - at < 0.8)
    {
        s.interrupt_at = Some(tx.clock());
        s.toast("再按一次 Esc 中断生成");
    } else {
        s.stop();
        s.notices.toast = None;
    }
    true
}
pub fn handle(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.sessions.switcher.is_some() {
        switcher::key(s, key, tx);
        return true;
    }
    // Rune suppresses capture for the focused editor. Also guard direct
    // dispatch while an interaction is taking focus from the prompt.
    if s.current().input.draft.text.is_composing()
        || s.task_composing()
        || crate::requests::composing(s)
        || (s.menu == Some(Menu::Rename) && s.rename.is_composing())
        || (s.menu == Some(Menu::Palette) && s.palette_composing())
        || crate::sidebar::menu_filter_composing(s)
        || crate::git::filter_composing(s)
        || crate::settings::filter_composing(s)
    {
        return false;
    }
    if bindings::record(s, key, tx) {
        return true;
    }
    if let Some(handled) = bindings::dispatch(s, key, tx) {
        return handled;
    }
    dispatch(s, key, tx)
}
fn dispatch(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::workbench::find::key(s, key, tx) {
        return true;
    }
    // Keep workspace shortcuts reachable while a shell or embedded page owns focus.
    let global = !key.mods.alt
        && match key.key {
            Key::Command('t' | 'p' | 'f') => key.mods.shift,
            Key::Tab => key.mods.ctrl || key.mods.cmd,
            _ => false,
        };
    if !global
        && (crate::terminal::key(s, key, tx)
            || crate::workbench::browser::key(s, key, tx)
            || crate::workbench::reader::key(s, key, tx))
    {
        return true;
    }
    if crate::requests::key(s, key, tx) {
        return true;
    }
    let shift = key.mods.shift;
    if key.key == Key::Escape {
        return escape(s, tx);
    }
    if s.menu.is_none() && key.mods.alt && matches!(key.key, Key::Down | Key::Up) {
        s.recent_chat(key.key == Key::Up, tx);
        return true;
    }
    if key.key == Key::Tab {
        if key.mods.cmd || key.mods.ctrl {
            switcher::start(s, key.mods);
            return true;
        }
        if shift
            && s.menu.is_none()
            && !s.settings
            && s.active_task().is_none()
            && tx.focused().is_none_or(|k| k == "prompt")
        {
            s.toggle_plan(tx);
            return true;
        }
        return false;
    }
    let Key::Command(c) = key.key else {
        return false;
    };
    if key.mods.alt {
        return false;
    }
    match (c, shift) {
        ('p', false) => crate::composer::quick_open(s, tx),
        ('t', true) => crate::workbench::reader::reopen(s, tx),
        ('k', false) => s.toggle_palette(false, tx),
        ('p', true) => s.toggle_palette(true, tx),
        ('n', false) => s.new_here(tx),
        ('n', true) => s.new_loose(tx),
        ('b', false) => s.toggle_sidebar(),
        (',', false) => s.toggle_settings(),
        ('o', false) => crate::shell::open_folder(s, tx),
        ('m', shift) if shift == cfg!(target_os = "macos") => s.show_models(tx),
        ('f', true) => s.global_search(String::new()),
        ('f', false) if !s.settings => {
            s.menu = None;
            search::open(s, tx);
        }
        ('c', true) => {
            if let Some(m) = s
                .current()
                .history
                .items
                .iter()
                .rev()
                .find(|m| m.kind == Kind::Reply)
            {
                tx.copy(m.body.clone());
                s.toast("已复制最新回答");
            }
        }
        ('=' | '+' | '-' | '0', _) => {
            s.prefs.font_size = match c {
                '0' => 15.,
                '-' => (s.prefs.font_size - 1.).max(11.),
                _ => (s.prefs.font_size + 1.).min(26.),
            };
            s.save_prefs();
        }
        _ => return false,
    }
    true
}

fn editor<'a>(s: &'a mut State, key: &str) -> Option<&'a mut TextEdit> {
    match key {
        "settings-search" => Some(&mut s.panel.search),
        "search-threads" => Some(&mut s.nav.query),
        "find-text" => Some(&mut s.search.local.query),
        "prompt" => Some(&mut s.sessions.current_mut().input.draft.text),
        _ => None,
    }
}
pub fn edit(s: &mut State, cmd: usize, tx: &mut Tx) {
    s.menu = None;
    if cmd == 2
        && let Some(selection) = tx.text_selection()
    {
        tx.copy(selection.text().to_string());
        return;
    }
    let Some(key) = s.edit_target.take() else {
        return;
    };
    let Some(field) = editor(s, &key) else {
        return;
    };
    match cmd {
        0 => field.undo(),
        1 => field.redo(),
        2 => tx.copy(field.selected_with_pills(crate::references::copy)),
        3 => {
            let target = key.clone();
            tx.read_clipboard(move |s: &mut State, c, tx| {
                if target == "prompt" && s.paste(c, tx) {
                    return;
                }
                if let Some(field) = editor(s, &target) {
                    field.insert(c.text());
                    changed(s, &target, tx);
                }
            });
        }
        _ => field.set_selection(0, field.text.len()),
    }
    if cmd < 2 {
        changed(s, &key, tx);
    }
    tx.focus(key, false);
}
fn changed(s: &mut State, key: &str, tx: &mut Tx) {
    match key {
        "prompt" => s.input_changed(tx),
        "find-text" => search::open(s, tx),
        "search-threads" => crate::sidebar::filter_changed(s, tx),
        _ => tx.scroll_to_y("settings-body", 0.),
    }
}
pub(super) fn capture(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.desktop.tray.dialog_open() {
        return crate::desktop::tray::captures(s, &key.key);
    }
    if s.updater.open {
        return false;
    }
    if s.sessions.switcher.is_some() {
        return handle(s, key, tx);
    }
    if key.key == Key::Escape && s.link_preview.dismiss() {
        return true;
    }
    if s.link_menu.is_some() && key.key == Key::Escape {
        s.link_menu = None;
        return true;
    }
    if s.viewer.is_some() {
        return s.viewer_key(key, tx);
    }
    handle(s, key, tx)
}
