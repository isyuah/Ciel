mod activity;
pub(crate) mod browser;
pub(crate) mod find;
mod layout;
mod process;
pub(crate) mod reader;
mod tabs;
pub(crate) mod tree;
pub(crate) use tabs::{TabCommand, TabMenu, menu as tab_menu, tab_commands};
#[cfg(test)]
mod tests;
mod view;
mod workspace;

use crate::{
    ChatId, State, rpc,
    terminal::{Status, Terminal},
};
use rune::Tx;
use serde_json::Value;
use std::collections::HashMap;
use workspace::{StoredTab, mark_changed};

pub(crate) use activity::running as running_jobs;
pub use activity::{show as show_commands, show_output};
pub use layout::{Layout, Preferences};
pub use process::{Request, failed, notify, resize, response, shutdown_terminals, write};
use tabs::Group;
pub(crate) use workspace::flush;

#[derive(Default)]
pub struct Workbench {
    rename: rune::TextEdit,
    panels: HashMap<ChatId, Panel>,
    terminals: HashMap<u64, Terminal>,
    serial: u64,
    pub(crate) sidebar_overlay: Option<bool>,
    pub(crate) reader: reader::Reader,
    browser: browser::Browser,
    tree: tree::Tree,
    dirty: HashMap<ChatId, f64>,
}

#[derive(Default)]
struct Panel {
    term: Group,
    files: Group,
    activity: bool,
    jobs: activity::Jobs,
}

impl Workbench {
    pub(crate) fn directory_changed(&mut self, chat: ChatId, cwd: &std::path::Path) {
        self.revoke_browser(chat);
        let Some(panel) = self.panels.get_mut(&chat) else {
            return;
        };
        panel.files.open = false;
        panel.files.maximized = false;
        // Existing shells may have live child processes. Select a shell scoped to the new cwd.
        if let Some(selected) = panel.term.selected {
            let next = panel
                .term
                .tabs
                .iter()
                .copied()
                .find(|id| {
                    let term = &self.terminals[id];
                    term.cwd() == cwd
                        && matches!(
                            term.status,
                            Status::New | Status::Running | Status::Starting
                        )
                })
                .unwrap_or_else(|| {
                    let profile = self.terminals[&selected].profile;
                    self.serial += 1;
                    self.terminals
                        .insert(self.serial, Terminal::new(cwd.to_owned(), profile));
                    panel.term.tabs.push(self.serial);
                    self.serial
                });
            panel.term.selected = Some(next);
        }
    }
    pub(crate) fn revoke_browser(&mut self, chat: ChatId) {
        self.browser.revoke(chat);
    }
    fn panel(&self, chat: ChatId) -> Option<&Panel> {
        self.panels
            .get(&chat)
            .filter(|p| p.term.open && !p.files.maximized)
    }
    pub fn open(&self, chat: ChatId) -> bool {
        self.panel(chat).is_some()
    }
    pub fn active(&self, chat: ChatId) -> Option<u64> {
        self.panel(chat).filter(|p| !p.activity)?.term.selected
    }
    pub fn terminal_ref(&self, id: u64) -> Option<&Terminal> {
        self.terminals.get(&id)
    }
    pub fn terminal(&mut self, id: u64) -> Option<&mut Terminal> {
        self.terminals.get_mut(&id)
    }
    pub(crate) fn live_terminals(&self, targets: Option<&[u64]>) -> Vec<(u64, String)> {
        let mut names: Vec<_> = self
            .terminals
            .iter()
            .filter(|(id, term)| {
                matches!(term.status, Status::Starting | Status::Running)
                    && targets.is_none_or(|ids| ids.contains(id))
            })
            .map(|(&id, term)| (id, term.caption(id)))
            .collect();
        names.sort_unstable_by_key(|&(id, _)| id);
        names
    }
    pub(crate) fn unsaved(&self, chat: ChatId) -> bool {
        self.panels
            .get(&chat)
            .is_some_and(|panel| panel.files.tabs.iter().any(|&id| self.reader.dirty(id)))
    }
    #[cfg(any(test, not(target_os = "linux")))]
    pub fn running(&self) -> bool {
        self.terminals
            .values()
            .any(|term| !matches!(term.status, Status::New | Status::Finished(_)))
    }
    pub fn adopt(&mut self, old: ChatId, chat: ChatId) {
        self.dirty.remove(&old);
        self.browser.adopt(old, chat);
        let Some(mut previous) = self.panels.remove(&old) else {
            return;
        };
        self.dirty.insert(chat, 0.);
        let panel = self.panels.entry(chat).or_default();
        if panel.term.tabs.is_empty() && !panel.activity {
            panel.activity = previous.activity;
        }
        panel.term.merge(previous.term);
        for id in previous.files.tabs.clone() {
            if !self.reader.dirty(id)
                && panel
                    .files
                    .tabs
                    .iter()
                    .any(|&other| self.reader.same_file(other, id))
            {
                self.reader.close(id);
                previous.files.remove(id);
            }
        }
        panel.files.merge(previous.files);
        if panel.files.maximized {
            panel.term.maximized = false;
        }
        self.reader.adopt(old, chat);
        for term in self.terminals.values_mut() {
            if let Status::Closing(owner) = &mut term.status
                && *owner == old
            {
                *owner = chat;
            }
        }
    }
    pub(super) fn remove_terminal(&mut self, id: u64) {
        for panel in self.panels.values_mut() {
            if panel.term.remove(id) {
                if panel.activity {
                    panel.term.open = true;
                }
                return;
            }
        }
    }
    pub fn disconnect(&mut self) {
        self.browser.disconnect();
        self.terminals
            .retain(|_, term| !matches!(term.status, Status::Closing(_) | Status::Reaping { .. }));
        for term in self.terminals.values_mut() {
            if !matches!(term.status, Status::New) {
                term.disconnect();
            }
        }
        for panel in self.panels.values_mut() {
            panel.jobs = Default::default();
        }
    }
}

pub fn shutdown(s: &mut State) {
    s.workbench.browser.shutdown();
    s.workbench.terminals.retain(|_, term| term.local.is_none());
    shutdown_terminals(s);
}

pub fn toggle(s: &mut State, tx: &mut Tx) {
    s.menu = None;
    if s.settings {
        s.toggle_settings();
    }
    let chat = s.sessions.active;
    if s.workbench.open(chat) {
        hide(s, tx);
    } else if let Some(panel) = s.workbench.panels.get_mut(&chat)
        && (!panel.term.tabs.is_empty() || panel.activity)
    {
        panel.files.maximized = false;
        panel.term.open = true;
        if !panel.activity {
            focus(panel.term.selected.unwrap(), tx);
        }
        mark_changed(s, tx);
    } else {
        new_terminal(s, tx);
    }
}

pub(crate) fn reveal_conversation(s: &mut State, tx: &mut Tx) {
    s.close_task();
    if let Some(panel) = s.workbench.panels.get_mut(&s.sessions.active)
        && (panel.term.maximized || panel.files.maximized)
    {
        panel.term.maximized = false;
        panel.files.maximized = false;
        mark_changed(s, tx);
    }
}

fn hide(s: &mut State, tx: &mut Tx) {
    let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
    panel.term.open = false;
    panel.term.maximized = false;
    mark_changed(s, tx);
    tx.focus("prompt", false);
}

fn focus(id: u64, tx: &mut Tx) {
    tx.focus(crate::terminal::FOCUS, false);
    tx.scroll_into_view(format!("terminal-tab-{id}"));
}

fn select(s: &mut State, id: u64, tx: &mut Tx) {
    if s.workbench
        .terminal(id)
        .is_some_and(|term| matches!(term.status, Status::Closing(_)))
    {
        return;
    }
    let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
    panel.files.maximized = false;
    panel.term.open = true;
    panel.activity = false;
    panel.term.selected = Some(id);
    mark_changed(s, tx);
    focus(id, tx);
}

pub fn new_terminal(s: &mut State, tx: &mut Tx) {
    new_terminal_in(s, s.current().workspace.project.clone(), tx);
}

pub(crate) fn new_terminal_in(s: &mut State, cwd: std::path::PathBuf, tx: &mut Tx) -> Option<u64> {
    let profiles = crate::terminal::profiles();
    if let Some(profile) = profiles
        .iter()
        .find(|p| Some(p.shell) == s.prefs.workbench.shell)
        .or_else(|| profiles.first())
    {
        launch_in(s, profile, cwd, tx)
    } else {
        s.toast("未找到可用的终端程序");
        None
    }
}

pub fn launch(s: &mut State, profile: &'static crate::terminal::Profile, tx: &mut Tx) {
    launch_in(s, profile, s.current().workspace.project.clone(), tx);
}

fn launch_in(
    s: &mut State,
    profile: &'static crate::terminal::Profile,
    cwd: std::path::PathBuf,
    tx: &mut Tx,
) -> Option<u64> {
    if s.settings {
        s.toggle_settings();
    }
    s.menu = None;
    if !cwd.is_absolute() {
        s.toast("请先选择项目目录");
        return None;
    }
    Some(insert_terminal(s, Terminal::new(cwd, profile), tx))
}

fn insert_terminal(s: &mut State, term: Terminal, tx: &mut Tx) -> u64 {
    let bench = &mut s.workbench;
    bench.serial += 1;
    let id = bench.serial;
    bench.terminals.insert(id, term);
    bench
        .panels
        .entry(s.sessions.active)
        .or_default()
        .term
        .tabs
        .push(id);
    select(s, id, tx);
    id
}

pub(crate) fn close(s: &mut State, id: u64, tx: &mut Tx) {
    let chat = s.sessions.active;
    let panel = s.workbench.panels.get_mut(&chat).unwrap();
    if !panel.term.remove(id) {
        return;
    }
    if panel.activity {
        panel.term.open = true;
    }
    if !panel.activity {
        if let Some(next) = panel.term.selected {
            focus(next, tx);
        } else {
            hide(s, tx);
        }
    }
    process::close(s, chat, id);
    mark_changed(s, tx);
}

pub fn discard(s: &mut State, chat: ChatId) {
    s.workbench.dirty.remove(&chat);
    if !s.sessions[chat].meta.deleted {
        s.delete_workspace(chat);
    }
    s.workbench.revoke_browser(chat);
    if let Some(panel) = s.workbench.panels.remove(&chat) {
        s.workbench.reader.discard(chat);
        for id in panel.files.tabs {
            s.workbench.reader.close(id);
            s.workbench.browser.close(id);
        }
        for id in panel.term.tabs {
            process::close(s, chat, id);
        }
    }
}

pub fn quote(s: &mut State, content: String, tx: &mut Tx) {
    let content = content.trim_end();
    if content.is_empty() {
        s.toast("没有可引用的终端输出");
        return;
    }
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let (start, end) = edit.range();
    crate::references::Inline::Terminal(content).insert(
        edit,
        start..end,
        &format!("终端输出（{} 行）", content.lines().count()),
    );
    finish_reference(s, tx);
}

pub(crate) fn finish_reference(s: &mut State, tx: &mut Tx) {
    reveal_conversation(s, tx);
    s.input_changed(tx);
    s.save_draft(s.sessions.active);
    crate::composer::focus_prompt(s, tx);
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    workspace::poll(s, tx);
    process::retry_cleanup(s, std::time::Instant::now(), tx);
    let mut changed = activity::poll(s, tx);
    for term in s.workbench.terminals.values_mut() {
        changed |= term.poll_local(tx);
    }
    changed |= reader::poll(s, tx);
    changed |= tree::poll(s);
    changed |= browser::poll(s, tx);
    if let Some(id) = s.workbench.active(s.sessions.active)
        && !s.settings
    {
        let term = s.workbench.terminal(id).unwrap();
        if let Some(reply) = term.screen.flush_sync(tx) {
            write(s, id, reply);
            changed = true;
        }
    }
    changed |= find::poll(s, tx);
    changed
}
