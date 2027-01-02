use crate::ChatId;
use crate::{Menu, State, rpc, ui::*};
use rune::{Color, El, Key, ScrollSpec, TextEdit, Tx, col, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub enum Request {
    Stream(u64),
    Cancel,
    Occurrences(ChatId, u64),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Stream(_) => "thread/search/stream",
            Self::Cancel => "thread/search/stream/cancel",
            Self::Occurrences(..) => "thread/searchOccurrences",
        }
    }
}
#[derive(Default)]
pub struct Search {
    global: Global,
    pub local: Local,
}
#[derive(Default)]
pub struct Local {
    pub finding: bool,
    pub query: TextEdit,
    case: bool,
    matches: Vec<(usize, usize)>,
    pos: usize,
    selected: Option<(String, usize)>,
    pub(crate) source_row: Option<String>,
    target: Option<(String, usize)>,
    earlier: earlier::Earlier,
    query_id: u64,
    revision: u64,
    pub(crate) generation: u64,
}

impl Local {
    pub fn highlight_key(&self) -> (bool, &str, bool, usize) {
        (self.finding, self.query.text.as_str(), self.case, self.pos)
    }
}
#[derive(Default)]
struct Global {
    query: TextEdit,
    title: TextEdit,
    path: TextEdit,
    scope: usize,
    project: Option<std::path::PathBuf>,
    projects_open: bool,
    paging: crate::sidebar::Scroll,
    sources: [Source; 2],
    results: Vec<ChatId>,
    snippets: HashMap<ChatId, String>,
    selected: Option<ChatId>,

    focus: bool,
    due: Option<f64>,
}
#[derive(Default)]
struct Source {
    stream: Option<u64>,
    partial: Vec<ChatId>,
    cursor: Option<String>,
    visited: HashSet<String>,
}
impl Global {
    fn clear_results(&mut self) {
        self.results.clear();
        self.snippets.clear();
        self.selected = None;
        self.sources = Default::default();
        self.paging = Default::default();
    }
    fn discard_partial(&mut self, source: usize) {
        for id in self.sources[source].partial.drain(..) {
            self.snippets.remove(&id);
        }
    }
    fn busy(&self) -> bool {
        self.sources.iter().any(|p| p.stream.is_some())
    }
    fn more(&self) -> bool {
        self.sources.iter().any(|p| p.cursor.is_some())
    }
    fn source(&self, id: u64) -> Option<usize> {
        self.sources.iter().position(|p| p.stream == Some(id))
    }
}
mod earlier;
mod global;
mod local;
mod matching;
#[cfg(test)]
mod tests;
pub use global::{failed, global, notify, response};
pub use local::{bar, close, highlight, markdown, open, source_match, switch};
pub use matching::excerpt;
pub(crate) use matching::matches;
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let global = global::poll(s, tx);
    let local = local::poll(s, tx);
    global || local
}
