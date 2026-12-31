mod activity;
mod layout;
mod process;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    ChatId, State, rpc,
    terminal::{Status, Terminal},
};
use rune::Tx;
use serde_json::Value;
use std::collections::HashMap;

pub use activity::show as show_commands;
pub use layout::{Layout, Preferences};
pub use process::{Request, failed, notify, resize, response, shutdown, write};
pub use view::view;

#[derive(Default)]
pub struct Workbench {
    panels: HashMap<ChatId, Panel>,
    terminals: HashMap<u64, Terminal>,
    serial: u64,
}

#[derive(Default)]
struct Panel {
    open: bool,
    maximized: bool,
    tabs: Vec<u64>,
    selected: Option<u64>,
    activity: bool,
    jobs: activity::Jobs,
}

impl Workbench {
    fn panel(&self, chat: ChatId) -> Option<&Panel> {
        self.panels.get(&chat).filter(|p| p.open)
    }
    pub fn open(&self, chat: ChatId) -> bool {
        self.panel(chat).is_some()
    }
    pub fn active(&self, chat: ChatId) -> Option<u64> {
        self.panel(chat).filter(|p| !p.activity)?.selected
    }
    pub fn terminal(&mut self, id: u64) -> Option<&mut Terminal> {
        self.terminals.get_mut(&id)
    }
    pub fn running(&self) -> bool {
        self.terminals
            .values()
            .any(|term| !matches!(term.status, Status::Finished(_)))
    }
    pub fn adopt(&mut self, old: ChatId, chat: ChatId) {
        let Some(mut previous) = self.panels.remove(&old) else {
            return;
        };
        let panel = self.panels.entry(chat).or_default();
        if panel.tabs.is_empty() && !panel.activity {
            panel.activity = previous.activity;
        }
        panel.open |= previous.open;
        panel.maximized |= previous.maximized;
        panel.selected = panel.selected.or(previous.selected);
        panel.tabs.append(&mut previous.tabs);
        if !panel.activity && panel.selected.is_none() {
            panel.selected = panel.tabs.first().copied();
        }
        if panel.tabs.is_empty() && !panel.activity {
            panel.open = false;
            panel.maximized = false;
            panel.selected = None;
        }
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
            let Some(index) = panel.tabs.iter().position(|&tab| tab == id) else {
                continue;
            };
            panel.tabs.remove(index);
            if panel.selected == Some(id) {
                panel.selected = panel.tabs.get(index).or_else(|| panel.tabs.last()).copied();
            }
            if panel.tabs.is_empty() && !panel.activity {
                panel.open = false;
                panel.maximized = false;
                panel.selected = None;
            }
            return;
        }
    }
    pub fn disconnect(&mut self) {
        self.terminals
            .retain(|_, term| !matches!(term.status, Status::Closing(_)));
        for term in self.terminals.values_mut() {
            term.disconnect();
        }
        for panel in self.panels.values_mut() {
            panel.jobs = Default::default();
        }
    }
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
        && (!panel.tabs.is_empty() || panel.activity)
    {
        panel.open = true;
        if !panel.activity {
            focus(panel.selected.unwrap(), tx);
        }
    } else {
        new_terminal(s, tx);
    }
}

fn hide(s: &mut State, tx: &mut Tx) {
    let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
    panel.open = false;
    panel.maximized = false;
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
    panel.open = true;
    panel.activity = false;
    panel.selected = Some(id);
    focus(id, tx);
}

pub fn new_terminal(s: &mut State, tx: &mut Tx) {
    if s.settings {
        s.toggle_settings();
    }
    s.menu = None;
    let cwd = s.current().workspace.project.clone();
    if !cwd.is_absolute() {
        s.toast("请先选择项目目录");
        return;
    }
    let bench = &mut s.workbench;
    bench.serial += 1;
    let id = bench.serial;
    bench.terminals.insert(id, Terminal::new(cwd));
    bench
        .panels
        .entry(s.sessions.active)
        .or_default()
        .tabs
        .push(id);
    select(s, id, tx);
}

fn close(s: &mut State, id: u64, tx: &mut Tx) {
    let chat = s.sessions.active;
    let panel = s.workbench.panels.get_mut(&chat).unwrap();
    let Some(index) = panel.tabs.iter().position(|&tab| tab == id) else {
        return;
    };
    panel.tabs.remove(index);
    if panel.selected == Some(id) {
        panel.selected = panel.tabs.get(index).or_else(|| panel.tabs.last()).copied();
    }
    if !panel.activity {
        if let Some(next) = panel.selected {
            focus(next, tx);
        } else {
            hide(s, tx);
        }
    }
    process::close(s, chat, id);
}

pub fn discard(s: &mut State, chat: ChatId) {
    if let Some(panel) = s.workbench.panels.remove(&chat) {
        for id in panel.tabs {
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
    crate::references::Inline::Text(content).insert(
        edit,
        start..end,
        &format!("终端输出（{} 行）", content.lines().count()),
    );
    s.input_changed(tx);
    s.save_draft(s.sessions.active);
    if let Some(panel) = s.workbench.panels.get_mut(&s.sessions.active) {
        panel.maximized = false;
    }
    tx.focus("prompt", false);
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = activity::poll(s, tx);
    if let Some(id) = s.workbench.active(s.sessions.active)
        && !s.settings
    {
        let term = s.workbench.terminal(id).unwrap();
        if let Some(reply) = term.screen.flush_sync(tx) {
            write(s, id, reply);
            changed = true;
        }
    }
    changed
}
