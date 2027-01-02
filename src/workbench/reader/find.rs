use super::{Document, Tab, TextEdit};
use regex::{Regex, RegexBuilder};
use rune::{Latest, Waker};
use std::{ops::Range, sync::Arc};

// Checkpoints cap both the number of matches and the byte span scanned by
// one navigation step. File offsets and counts fit in u32 under the 16 MiB cap.
#[derive(Default)]
struct Matches {
    pattern: Option<Regex>,
    invalid: bool,
    checkpoints: Vec<(u32, u32)>,
    count: usize,
    current: usize,
}

impl Matches {
    fn scan(text: &str, query: &str, anchor: usize, case: bool) -> Self {
        let Ok(pattern) = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(!case)
            .build()
        else {
            return Self {
                invalid: true,
                ..Self::default()
            };
        };
        let mut matches = Self::default();
        for (index, found) in pattern.find_iter(text).enumerate() {
            let offset = found.start();
            if matches.checkpoints.last().is_none_or(|&(n, byte)| {
                index - n as usize >= 256 || offset - byte as usize >= 64 * 1024
            }) {
                matches.checkpoints.push((index as u32, offset as u32));
            }
            if offset <= anchor {
                matches.current = index;
            }
            matches.count += 1;
        }
        matches.pattern = Some(pattern);
        matches
    }

    fn range(&self, text: &str) -> Range<usize> {
        let at = self
            .checkpoints
            .partition_point(|&(n, _)| n as usize <= self.current);
        let (base, offset) = self.checkpoints[at - 1];
        let offset = offset as usize;
        let found = self
            .pattern
            .as_ref()
            .unwrap()
            .find_iter(&text[offset..])
            .nth(self.current - base as usize)
            .unwrap();
        offset + found.start()..offset + found.end()
    }
    fn between(&self, text: &str, visible: Range<usize>) -> Vec<Range<usize>> {
        let Some(pattern) = &self.pattern else {
            return Vec::new();
        };
        let i = self
            .checkpoints
            .partition_point(|&(_, byte)| byte as usize <= visible.start);
        let Some(&(_, base)) = self.checkpoints.get(i.saturating_sub(1)) else {
            return Vec::new();
        };
        let base = base as usize;
        // Bound both ends even when the next occurrence is megabytes away.
        let end = text.ceil_char_boundary(
            visible
                .end
                .saturating_add(pattern.as_str().len() * 4)
                .min(text.len()),
        );
        if base >= end {
            return Vec::new();
        }
        pattern
            .find_iter(&text[base..end])
            .map(|m| base + m.start()..base + m.end())
            .filter(|range| range.end > visible.start && range.start < visible.end)
            .collect()
    }
}

pub(super) struct Find {
    pub query: TextEdit,
    pub hit: Option<usize>,
    pub case: bool,
    job: Latest<Matches>,
    source: Option<Arc<str>>,
    matches: Matches,
    select: Option<(usize, usize)>,
    step: isize,
}

impl Find {
    pub fn new(wake: Waker) -> Self {
        Self {
            query: TextEdit::default(),
            hit: None,
            case: false,
            job: Latest::new(wake),
            source: None,
            matches: Matches::default(),
            select: None,
            step: 0,
        }
    }
    pub fn highlights(&self, doc: &Document, y: f32, height: f32) -> Vec<Range<usize>> {
        let start = doc
            .layout
            .read_anchor_at((y - 80.).max(0.))
            .map_or(0, |a| a.byte);
        let end = doc
            .layout
            .visual_row_at_y(y + height + 80.)
            .map_or(doc.edit.text.len(), |row| row.byte_end);
        self.matches.between(&doc.edit.text, start..end)
    }
    pub fn position(&self) -> (usize, usize) {
        let count = self.matches.count;
        ((self.matches.current + 1).min(count), count)
    }
    pub fn invalid(&self) -> bool {
        self.matches.invalid
    }
    pub fn pending(&self) -> bool {
        self.job.is_busy()
    }
    pub fn release_source(&mut self) {
        self.source = None;
    }
    pub fn request(&mut self, doc: &Document, reload: bool) {
        self.matches = Matches::default();
        self.hit = None;
        self.step = 0;
        self.select = (!reload).then(|| doc.edit.range());
        if reload || self.query.text.is_empty() {
            self.release_source();
        }
        if self.query.text.is_empty() {
            self.job.cancel();
            return;
        }
        let source = self
            .source
            .get_or_insert_with(|| Arc::from(doc.edit.text.as_str()))
            .clone();
        let anchor = if reload { doc.edit.range().0 } else { 0 };
        let case = self.case;
        self.job.request(self.query.text.clone(), move |query| {
            Matches::scan(&source, &query, anchor, case)
        });
    }
    pub fn poll(&mut self, doc: &mut Document) -> bool {
        let Some(matches) = self.job.take() else {
            return false;
        };
        self.matches = matches;
        let select = self.select.take() == Some(doc.edit.range());
        self.move_to(doc, self.step, select);
        true
    }
    fn move_to(&mut self, doc: &mut Document, step: isize, select: bool) {
        let hits = &mut self.matches;
        if hits.count == 0 {
            return;
        }
        hits.current = (hits.current as isize + step).rem_euclid(hits.count as isize) as usize;
        let range = hits.range(&doc.edit.text);
        let start = range.start;
        self.hit = Some(start);
        if select {
            doc.edit.set_selection(start, range.end);
            doc.reveal = Some(start);
        }
    }
}

impl Tab {
    pub(super) fn search(&mut self) {
        self.find
            .as_mut()
            .unwrap()
            .request(self.document.as_ref().unwrap(), false);
    }
    pub(super) fn seek(&mut self, step: isize) {
        let find = self.find.as_mut().unwrap();
        let doc = self.document.as_mut().unwrap();
        if find.pending() {
            find.step += step;
            find.select = Some(doc.edit.range());
        } else {
            find.move_to(doc, step, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_case_folding_keeps_byte_ranges_and_highlights_each_hit() {
        let text = "aK k K";
        let all = Matches::scan(text, "k", 0, false);
        assert_eq!(all.between(text, 0..text.len()), vec![1..4, 5..6, 7..8]);
        assert_eq!(all.range(text), 1..4);
        assert_eq!(Matches::scan(text, "k", 0, true).count, 1);
    }
    #[test]
    fn dense_results_keep_exact_counts_and_seek_across_checkpoints() {
        let text = "a".repeat(16 * 1024 * 1024);
        let mut matches = Matches::scan(&text, "a", 257, true);
        assert_eq!(matches.count, text.len());
        assert!(std::mem::size_of_val(matches.checkpoints.as_slice()) <= 1024 * 1024);
        assert_eq!(matches.range(&text).start, 257);
        for index in [255, 256, text.len() - 1, 0] {
            matches.current = index;
            assert_eq!(matches.range(&text).start, index);
        }
    }
}
