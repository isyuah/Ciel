use crate::items::{Command, Detail, History, Item};
use rune::{Latest, Waker};
use rune_kit::search::{Fold, FoldScratch, FoldSearcher};
use std::{collections::HashMap, ops::Range};

#[derive(Default)]
pub(super) struct Search {
    generation: u64,
    before: Option<usize>,
    worker: Latest<Vec<(String, Scan)>>,
    results: HashMap<String, Scan>,
}

struct Scan {
    revision: u64,
    hit: Option<Hit>,
}

pub(super) struct Hit {
    pub output: bool,
    pub text: String,
    pub range: Range<usize>,
}

impl Hit {
    fn first(
        search: &FoldSearcher,
        scratch: &mut FoldScratch,
        title: &str,
        body: &str,
        live: bool,
    ) -> Option<Self> {
        let log = Command::decode(body, live);
        let line = log
            .lines()
            .find(|line| search.contains(line.text(), scratch));
        let text = line.map_or(title, |line| line.text());
        let range = search.find(text, scratch).into_iter().next()?;
        let start = text.ceil_char_boundary(range.start.saturating_sub(24));
        let end = text.floor_char_boundary(start + 320);
        Some(Self {
            output: line.is_some(),
            text: text[start..end].replace(['\r', '\n'], " "),
            range: range.start - start..range.end.min(end) - start,
        })
    }
}

impl Search {
    pub(super) fn reset(&mut self) {
        self.worker.cancel();
        self.before = None;
        self.results.clear();
    }

    pub(super) fn busy(&self) -> bool {
        self.worker.is_busy()
    }

    pub(super) fn hit(&self, key: &str) -> Option<&Hit> {
        self.results.get(key)?.hit.as_ref()
    }

    fn needs_scan(&self, item: &Item) -> bool {
        matches!(item.detail, Detail::Command(_))
            && self
                .results
                .get(&item.key)
                .is_none_or(|scan| scan.revision != item.revision())
    }

    pub(super) fn poll(&mut self, history: &History, query: &str, waker: &Waker) -> bool {
        if self.generation != history.generation() {
            self.generation = history.generation();
            self.reset();
        }
        let ready = self.worker.take();
        let changed = ready.is_some();
        if let Some(results) = ready {
            self.results.extend(results);
        } else if self.busy() {
            return false;
        }

        // Scan newest first. Resume before the previous batch so a streaming
        // command cannot starve older records. Never split an ANSI stream.
        let mut pending = Vec::new();
        let mut bytes = 0;
        let count = history.items.len();
        let before = self.before.take().unwrap_or(count);
        for index in (0..before).rev().chain((before..count).rev()) {
            let item = &history.items[index];
            if !self.needs_scan(item) {
                continue;
            }
            pending.push((
                item.key.clone(),
                item.revision(),
                super::title(item).to_owned(),
                item.body.clone(),
                item.live(),
            ));
            bytes += item.title.len() + item.body.len();
            if bytes >= 2 * 1024 * 1024 || pending.len() == 256 {
                self.before = Some(index);
                break;
            }
        }
        if pending.is_empty() {
            return changed;
        }
        self.worker.set_waker(waker.clone());
        self.worker.request(query.to_owned(), move |term| {
            let search = FoldSearcher::new(Fold::default(), &term);
            let mut scratch = FoldScratch::default();
            pending
                .into_iter()
                .map(|(key, revision, title, body, live)| {
                    let hit = Hit::first(&search, &mut scratch, &title, &body, live);
                    (key, Scan { revision, hit })
                })
                .collect()
        });
        true
    }
}
