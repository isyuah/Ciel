use super::{ChatId, Group, State, Terminal, Workbench, browser, reader};
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf, time::Duration};

#[derive(Serialize, Deserialize)]
pub(super) enum StoredTab {
    File(reader::StoredFile),
    Browser {
        url: String,
        size: [u32; 2],
        #[serde(default)]
        viewport: browser::Viewport,
    },
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    files: StoredGroup<StoredTab>,
    terminals: StoredGroup<StoredTerminal>,
    activity: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredTerminal {
    cwd: PathBuf,
    shell: crate::terminal::Shell,
    title: Option<String>,
}

// Runtime tab IDs are process-local. Persist selection and pinning by position.
#[derive(Serialize, Deserialize)]
struct StoredGroup<T> {
    tabs: Vec<T>,
    selected: Option<usize>,
    pinned: usize,
    open: bool,
    maximized: bool,
}
impl<T> StoredGroup<T> {
    fn capture(group: &Group, store: impl Fn(u64) -> T) -> Self {
        Self {
            tabs: group.tabs.iter().copied().map(store).collect(),
            selected: group.tabs.iter().position(|&id| Some(id) == group.selected),
            pinned: group.pinned,
            open: group.open,
            maximized: group.maximized,
        }
    }
    fn restore(self, activity: bool, mut load: impl FnMut(T) -> Option<u64>) -> Group {
        let mut group = Group::default();
        for (index, item) in self.tabs.into_iter().enumerate() {
            let Some(id) = load(item) else {
                continue;
            };
            if Some(index) == self.selected {
                group.selected = Some(id);
            }
            if index < self.pinned {
                group.pinned += 1;
            }
            group.tabs.push(id);
        }
        group.selected = group.selected.or_else(|| group.tabs.last().copied());
        group.open = self.open && (activity || group.selected.is_some());
        group.maximized = self.maximized && group.open;
        group
    }
}

impl Workbench {
    pub(crate) fn has_workspace(&self, chat: ChatId) -> bool {
        self.panels.get(&chat).is_some_and(|panel| {
            panel.activity || !panel.files.tabs.is_empty() || !panel.term.tabs.is_empty()
        })
    }
    pub(crate) fn snapshot(&self, chat: ChatId) -> serde_json::Result<Option<String>> {
        let Some(panel) = self.panels.get(&chat) else {
            return Ok(None);
        };
        if panel.files.tabs.is_empty() && panel.term.tabs.is_empty() && !panel.activity {
            return Ok(None);
        }
        let files = StoredGroup::capture(&panel.files, |id| match self.browser.tabs.get(&id) {
            Some(page) => browser::stored(page),
            None => StoredTab::File(self.reader.stored(id)),
        });
        let terminals = StoredGroup::capture(&panel.term, |id| {
            let term = &self.terminals[&id];
            StoredTerminal {
                cwd: term.cwd().to_owned(),
                shell: term.profile.shell,
                title: term.title.clone(),
            }
        });
        serde_json::to_string(&Snapshot {
            files,
            terminals,
            activity: panel.activity,
        })
        .map(Some)
    }
    pub(crate) fn restore(
        &mut self,
        chat: ChatId,
        body: &str,
        browser_enabled: bool,
    ) -> serde_json::Result<()> {
        let saved: Snapshot = serde_json::from_str(body)?;
        let mut paths = HashSet::new();
        let files = saved.files.restore(false, |tab| {
            self.serial += 1;
            let id = self.serial;
            match tab {
                StoredTab::File(file)
                    if file.path.is_absolute() && paths.insert(file.path.clone()) =>
                {
                    self.reader.restore(chat, id, file);
                    Some(id)
                }
                StoredTab::Browser {
                    url,
                    size,
                    viewport,
                } if browser_enabled => self.browser.restore(chat, id, url, size, viewport),
                _ => None,
            }
        });
        if let Some(id) = files.selected {
            if self.browser.tabs.contains_key(&id) {
                self.browser.recent.insert(chat, id);
            } else {
                self.reader.remember(chat, id);
            }
        }
        // Only the visible terminal starts a new shell, after the RPC connection is ready.
        let terminals =
            saved
                .terminals
                .restore(saved.activity, |StoredTerminal { cwd, shell, title }| {
                    if !cwd.is_absolute() || !cwd.is_dir() {
                        return None;
                    }
                    let profile = crate::terminal::profiles()
                        .iter()
                        .find(|p| p.shell == shell)?;
                    let mut term = Terminal::new(cwd, profile);
                    term.title = title;
                    self.serial += 1;
                    self.terminals.insert(self.serial, term);
                    Some(self.serial)
                });
        let panel = self.panels.entry(chat).or_default();
        if panel.term.tabs.is_empty() {
            panel.activity = saved.activity;
        }
        panel.files.merge(files);
        panel.term.merge(terminals);
        if panel.files.maximized {
            panel.term.maximized = false;
        }
        Ok(())
    }

    pub(super) fn mark_changed(&mut self, chat: ChatId, tx: &mut Tx) {
        let delay = Duration::from_millis(500);
        self.dirty.insert(chat, tx.clock() + delay.as_secs_f64());
        tx.wake_after(delay);
    }
}

pub(super) fn mark_changed(s: &mut State, tx: &mut Tx) {
    s.workbench.mark_changed(s.sessions.active, tx);
    if s.current().meta.thread.is_none() {
        s.nav.invalidate();
    }
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) {
    let now = tx.clock();
    let mut due = Vec::new();
    s.workbench.dirty.retain(|&chat, at| {
        if *at <= now {
            due.push(chat);
            false
        } else {
            tx.wake_after(Duration::from_secs_f64(*at - now));
            true
        }
    });
    for chat in due {
        s.save_workspace(chat);
    }
}

pub(crate) fn flush(s: &mut State) {
    // A caret move or shell directory report can be the last interaction before exit.
    s.workbench.dirty.clear();
    let chats: Vec<_> = s.workbench.panels.keys().copied().collect();
    for chat in chats {
        s.save_workspace(chat);
    }
}
