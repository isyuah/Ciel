mod editing;
pub(super) mod feedback;
mod find;
mod source;
#[cfg(test)]
mod tests;
mod view;

use super::{ChatId, State, Tx, tabs};
use crate::{
    link_preview::local::Location,
    references::{Code, Reference, Source},
};
pub(crate) use feedback::{annotate_diff, diff_code, insert_code, note_input, revisit};
use find::Find;
use rune::{Key, KeyEvent, TextEdit};
use source::{Document, Loaded, Position, Watch};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
pub(super) use view::view;

#[derive(Default)]
pub(crate) struct Reader {
    docs: HashMap<u64, Tab>,
    recent: HashMap<ChatId, Vec<PathBuf>>,
    closed: HashMap<ChatId, Vec<Closed>>,
    watch: Option<Watch>,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct StoredFile {
    pub(super) path: PathBuf,
    offset: [f32; 2],
    wrap: bool,
    selection: [Position; 2],
}
impl StoredFile {
    fn into_tab(self, note: Option<Note>) -> Tab {
        Tab {
            path: self.path,
            offset: self.offset.map(|v| v.max(0.)),
            wrap: self.wrap,
            selection: self.selection,
            note,
            ..Default::default()
        }
    }
}
impl Reader {
    pub(super) fn stored(&self, id: u64) -> StoredFile {
        let file = &self.docs[&id];
        StoredFile {
            path: file.path.clone(),
            offset: file.offset,
            wrap: file.wrap,
            selection: file
                .document
                .as_ref()
                .map_or(file.selection, Document::selection),
        }
    }
    pub(super) fn restore(&mut self, chat: ChatId, id: u64, saved: StoredFile) {
        self.docs.insert(id, saved.into_tab(None));
        self.remember(chat, id);
    }
    pub fn recent(&self, chat: ChatId) -> &[PathBuf] {
        self.recent.get(&chat).map_or(&[], Vec::as_slice)
    }
    pub(super) fn remember(&mut self, chat: ChatId, id: u64) {
        let path = &self.docs[&id].path;
        let recent = self.recent.entry(chat).or_default();
        recent.retain(|p| p != path);
        recent.insert(0, path.clone());
        recent.truncate(30);
    }
    pub(super) fn path(&self, id: u64) -> &Path {
        &self.docs[&id].path
    }
    pub(crate) fn unsaved(&self) -> impl Iterator<Item = &Path> {
        self.docs
            .values()
            .filter(|file| file.dirty)
            .map(|f| f.path.as_path())
    }
    pub(super) fn dirty(&self, id: u64) -> bool {
        self.docs.get(&id).is_some_and(|f| f.dirty)
    }
    pub(super) fn moved(&mut self, path: &Path, dest: Option<&Path>) -> Vec<u64> {
        let mut affected = Vec::new();
        for (&id, file) in &mut self.docs {
            if file.path == path {
                affected.push(id);
                self.watch.take_if(|w| w.id == id);
                if let Some(dest) = dest {
                    file.path = dest.to_owned();
                    file.preview =
                        matches!(source::extension(dest).as_str(), "md" | "markdown" | "svg");
                    file.image = None;
                    file.document = None;
                    file.find = None;
                    file.goto = None;
                    file.baseline = None;
                }
            }
        }
        for entries in self.recent.values_mut() {
            entries.retain_mut(|p| {
                if p != path {
                    return true;
                }
                if let Some(dest) = dest {
                    *p = dest.to_owned();
                }
                dest.is_some()
            });
        }
        for entries in self.closed.values_mut() {
            entries.retain(|e| e.file.path != path);
        }
        affected
    }
    pub(super) fn same_file(&self, a: u64, b: u64) -> bool {
        self.docs
            .get(&a)
            .zip(self.docs.get(&b))
            .is_some_and(|(a, b)| a.path == b.path)
    }
    pub(super) fn adopt(&mut self, old: ChatId, chat: ChatId) {
        if let Some(previous) = self.closed.remove(&old) {
            let closed = self.closed.entry(chat).or_default();
            closed.extend(previous);
            closed.truncate(30);
        }
        if let Some(previous) = self.recent.remove(&old) {
            let recent = self.recent.entry(chat).or_default();
            for path in previous {
                if !recent.contains(&path) {
                    recent.push(path);
                }
            }
            recent.truncate(30);
        }
    }
    pub(super) fn discard(&mut self, chat: ChatId) {
        self.recent.remove(&chat);
        self.closed.remove(&chat);
    }
    pub(super) fn close(&mut self, id: u64) {
        self.docs.remove(&id);
        self.watch.take_if(|w| w.id == id);
    }
}

struct Closed {
    file: StoredFile,
    note: Option<Note>,
}
struct Note {
    location: Option<Location>,
    code: Code,
    text: TextEdit,
    previous: Option<String>,
}
#[derive(Default)]
struct Tab {
    path: PathBuf,
    document: Option<Document>,
    error: Option<String>,
    target: Option<Location>,
    note: Option<Note>,
    find: Option<Find>,
    offset: [f32; 2],
    selection: [Position; 2],
    width: f32,
    height: f32,
    baseline: Option<String>,
    dirty: bool,
    conflict: Option<String>,
    saving: Option<rune::Latest<Result<source::Version, String>>>,
    confirm_close: bool,
    goto: Option<TextEdit>,
    preview: bool,
    image: Option<crate::media::ImageLoad>,
    wrap: bool,
}
impl Tab {
    fn update(&mut self, result: Result<Loaded, String>) {
        if self.dirty {
            self.conflict = match result {
                Ok(loaded) if loaded.version == self.document.as_ref().unwrap().version => None,
                Ok(_) => Some("文件在外部已更改，保存已暂停".into()),
                Err(e) => Some(e),
            };
            return;
        }
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        self.error = None;
        self.conflict = None;
        if self
            .document
            .as_ref()
            .is_some_and(|doc| doc.version == loaded.version)
        {
            return;
        }
        let mut doc = Document::new(loaded);
        if let Some(loc) = self.target.take() {
            doc.jump(loc);
        } else if let Some(old) = &self.document {
            doc.restore(old);
        } else {
            doc.restore_selection(self.selection);
        }
        if let Some(note) = &mut self.note {
            note.location = doc.locate(&note.code);
            if self.document.is_none()
                && let Some(loc) = note.location
            {
                doc.jump(loc);
            }
        }
        if let Some(find) = &mut self.find {
            find.request(&doc, true);
        }
        if self.baseline.is_some() {
            self.baseline = Some(doc.edit.text.clone());
        }
        self.document = Some(doc);
    }
}

pub(super) fn active(s: &State) -> Option<u64> {
    let panel = s.workbench.panels.get(&s.sessions.active)?;
    panel
        .files
        .selected
        .filter(|_| panel.files.open && !panel.term.maximized && !s.settings)
}
fn tab(s: &mut State, id: u64) -> &mut Tab {
    s.workbench.reader.docs.get_mut(&id).unwrap()
}

pub fn open(s: &mut State, path: PathBuf, location: Option<Location>, tx: &mut Tx) {
    if s.settings {
        s.toggle_settings();
    }
    s.menu = None;
    s.tip = None;
    s.link_menu = None;
    s.link_preview.dismiss();
    let bench = &mut s.workbench;
    let files = &mut bench.panels.entry(s.sessions.active).or_default().files;
    let id = if let Some(&id) = files.tabs.iter().find(|&&id| {
        bench
            .reader
            .docs
            .get(&id)
            .is_some_and(|doc| doc.path == path)
    }) {
        id
    } else {
        bench.serial += 1;
        let id = bench.serial;
        let file = if let Some(closed) = bench.reader.closed.get_mut(&s.sessions.active)
            && let Some(index) = closed.iter().position(|item| item.file.path == path)
        {
            let saved = closed.remove(index);
            saved.file.into_tab(saved.note)
        } else {
            Tab {
                preview: matches!(source::extension(&path).as_str(), "md" | "markdown" | "svg"),
                path,
                wrap: true,
                ..Default::default()
            }
        };
        bench.reader.docs.insert(id, file);
        files.tabs.push(id);
        id
    };
    let file = tab(s, id);
    if let Some(loc) = location {
        file.preview = false;
        if let Some(doc) = &mut file.document {
            doc.jump(loc);
        } else {
            file.target = Some(loc);
        }
    }
    select(s, id, tx);
}
pub(super) fn select(s: &mut State, id: u64, tx: &mut Tx) {
    let chat = s.sessions.active;
    if let Some(page) = s.workbench.browser.tabs.get(&id) {
        tx.focus(
            if page.url.is_empty() {
                "web-address"
            } else {
                "web-page"
            },
            false,
        );
        super::browser::reveal(s, chat, id, tx);
        return;
    }
    let panel = s.workbench.panels.get_mut(&chat).unwrap();
    panel.term.maximized = false;
    panel.files.open = true;
    panel.files.selected = Some(id);
    s.workbench.reader.remember(chat, id);
    crate::workbench::mark_changed(s, tx);
    tx.focus(format!("file-select-{id}"), false);
    tx.scroll_into_view(format!("file-tab-{id}"));
    tx.request_poll();
}
pub(super) fn close(s: &mut State, id: u64, tx: &mut Tx) {
    if s.workbench.reader.dirty(id) {
        select(s, id, tx);
        tab(s, id).confirm_close = true;
        return;
    }
    let files = &mut s
        .workbench
        .panels
        .get_mut(&s.sessions.active)
        .unwrap()
        .files;
    if !files.remove(id) {
        return;
    }
    let next = files.selected;
    if s.workbench.browser.tabs.contains_key(&id) {
        s.workbench.browser.close(id);
    } else {
        close_document(s, id);
    }
    if let Some(next) = next {
        select(s, next, tx);
    } else {
        tx.focus("prompt", false);
        crate::workbench::mark_changed(s, tx);
    }
}
fn close_document(s: &mut State, id: u64) {
    let reader = &mut s.workbench.reader;
    let file = reader.stored(id);
    let note = reader.docs.get_mut(&id).unwrap().note.take();
    let closed = reader.closed.entry(s.sessions.active).or_default();
    closed.insert(0, Closed { file, note });
    closed.truncate(30);
    reader.close(id);
}
pub(super) fn hide(s: &mut State, tx: &mut Tx) {
    let files = &mut s
        .workbench
        .panels
        .get_mut(&s.sessions.active)
        .unwrap()
        .files;
    files.open = false;
    files.maximized = false;
    crate::workbench::mark_changed(s, tx);
    tx.focus("prompt", false);
}
pub fn reopen(s: &mut State, tx: &mut Tx) {
    let path = s
        .workbench
        .reader
        .closed
        .get(&s.sessions.active)
        .and_then(|closed| closed.first())
        .map(|item| item.file.path.clone());
    if let Some(path) = path {
        open(s, path, None, tx);
    } else {
        s.toast("没有最近关闭的文件");
    }
}
pub fn toggle(s: &mut State, tx: &mut Tx) {
    if active(s).is_some() {
        hide(s, tx);
    } else if let Some(id) = s
        .workbench
        .panels
        .get(&s.sessions.active)
        .and_then(|p| p.files.selected)
    {
        select(s, id, tx);
    } else {
        crate::composer::quick_open(s, tx);
    }
}
fn start_find(s: &mut State, id: u64, tx: &mut Tx) {
    let wake = s.waker.clone().unwrap();
    let file = tab(s, id);
    if let Some(doc) = &file.document {
        file.preview = false;
        file.goto = None;
        let selected = doc.edit.selected();
        let find = file.find.get_or_insert_with(|| Find::new(wake));
        if !selected.is_empty() && !selected.contains('\n') && selected.len() <= 256 {
            find.query = TextEdit::new(selected);
            file.search();
        }
        tx.focus("file-find", true);
    }
}
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(id) = active(s).filter(|id| s.workbench.reader.docs.contains_key(id)) else {
        return false;
    };
    if s.menu.is_some() || !tx.focus_within("reader") {
        return false;
    }
    match event.key {
        Key::Command('f') if !event.mods.shift => start_find(s, id, tx),
        Key::Command('s') if !event.mods.shift && !event.mods.alt => editing::save(s, id),
        Key::Command('g') if !event.mods.shift && tab(s, id).document.is_some() => {
            let file = tab(s, id);
            file.preview = false;
            file.goto = Some(TextEdit::default());
            tx.focus("file-goto", false);
        }
        Key::Escape if tab(s, id).goto.take().is_some() => tx.focus(format!("source-{id}"), false),
        Key::Command('w') if !event.mods.shift && !event.mods.alt => {
            if !tx.key_repeat() {
                close(s, id, tx);
            }
        }
        Key::Escape if tx.focused() == Some("file-note") => {
            tab(s, id).note = None;
            tx.focus(format!("file-select-{id}"), false);
        }
        Key::Escape if tab(s, id).find.take().is_some() => {
            tx.focus(format!("file-select-{id}"), false)
        }
        _ => return false,
    }
    true
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = editing::poll_saves(s, tx);
    let active = active(s);
    let reader = &mut s.workbench.reader;
    if let Some(watch) = reader.watch.take_if(|w| Some(w.id) != active) {
        let file = reader.docs.get_mut(&watch.id).unwrap();
        if let Some(find) = &mut file.find {
            find.release_source();
        }
        if let Some(doc) = &mut file.document {
            doc.clear_comments();
        }
    }
    let Some(id) = active.filter(|id| reader.docs.get(id).is_some_and(|f| f.saving.is_none()))
    else {
        return changed;
    };
    if reader.watch.as_ref().is_none_or(|w| w.id != id) {
        match Watch::start(id, reader.path(id).to_owned(), s.waker.clone()) {
            Ok(watch) => reader.watch = Some(watch),
            Err(error) => {
                reader.docs.get_mut(&id).unwrap().error = Some(error.to_string());
                return true;
            }
        }
    }
    let updates = &reader.watch.as_ref().unwrap().updates;
    let file = reader.docs.get_mut(&id).unwrap();
    if let Ok(result) = updates.try_recv() {
        if let Ok(Loaded {
            image: Some(bytes), ..
        }) = result
        {
            file.error = None;
            file.image = Some(crate::media::ImageLoad::new(
                s.cache.as_ref().unwrap().load_scaled(bytes, 2048., 1.),
            ));
        } else {
            file.update(result);
            if source::extension(&file.path) == "svg"
                && let Some(doc) = &file.document
            {
                file.image = Some(crate::media::ImageLoad::new(
                    s.cache
                        .as_ref()
                        .unwrap()
                        .load_scaled(doc.edit.text.as_bytes(), 2048., 1.),
                ));
            }
        }
        changed = true;
    }
    changed |= file
        .image
        .as_mut()
        .is_some_and(crate::media::ImageLoad::poll);
    if let (Some(find), Some(doc)) = (&mut file.find, &mut file.document) {
        changed |= find.poll(doc);
    }
    changed
}
