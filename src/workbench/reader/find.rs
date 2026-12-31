use super::{Document, Tab, TextEdit};
use rune::{Latest, Waker};
use std::sync::Arc;

// Checkpoints cap both the number of matches and the byte span scanned by
// one navigation step. File offsets and counts fit in u32 under the 16 MiB cap.
#[derive(Default)]
struct Matches {
    checkpoints: Vec<(u32, u32)>,
    count: usize,
    current: usize,
}

impl Matches {
    fn scan(text: &str, query: &str, anchor: usize) -> Self {
        let mut matches = Self::default();
        for (index, (offset, _)) in text.match_indices(query).enumerate() {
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
        matches
    }

    fn offset(&self, text: &str, query: &str) -> usize {
        let at = self
            .checkpoints
            .partition_point(|&(n, _)| n as usize <= self.current);
        let (base, offset) = self.checkpoints[at - 1];
        let offset = offset as usize;
        offset
            + text[offset..]
                .match_indices(query)
                .nth(self.current - base as usize)
                .unwrap()
                .0
    }
}

pub(super) struct Find {
    pub query: TextEdit,
    pub hit: Option<usize>,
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
            job: Latest::new(wake),
            source: None,
            matches: Matches::default(),
            select: None,
            step: 0,
        }
    }
    pub fn position(&self) -> (usize, usize) {
        let count = self.matches.count;
        ((self.matches.current + 1).min(count), count)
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
        self.job.request(self.query.text.clone(), move |query| {
            Matches::scan(&source, &query, anchor)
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
        let start = hits.offset(&doc.edit.text, &self.query.text);
        self.hit = Some(start);
        if select {
            doc.edit.set_selection(start, start + self.query.text.len());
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
    fn dense_results_keep_exact_counts_and_seek_across_checkpoints() {
        let text = "a".repeat(16 * 1024 * 1024);
        let mut matches = Matches::scan(&text, "a", 257);
        assert_eq!(matches.count, text.len());
        assert_eq!(matches.checkpoints.len(), 65536);
        assert_eq!(matches.offset(&text, "a"), 257);
        for index in [255, 256, text.len() - 1, 0] {
            matches.current = index;
            assert_eq!(matches.offset(&text, "a"), index);
        }
    }
}
