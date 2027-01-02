use super::{Detail, History, Item};
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(3500);

pub struct Sample {
    summary: bool,
    start: usize,
    next: Instant,
    pending: bool,
}

fn heading(line: &str) -> Option<&str> {
    let line = line.trim().trim_start_matches('#').trim();
    if matches!(line, "" | "*" | "<" | "<!" | "<!-") || line.starts_with("<!--") {
        return None;
    }
    if let Some(bold) = line.strip_prefix("**") {
        let (title, _) = bold.split_once("**")?;
        return (!title.trim().is_empty()).then_some(title.trim());
    }
    Some(line)
}

fn latest(text: &str) -> Option<(usize, &str)> {
    let mut start = text.len();
    text.split_inclusive('\n').rev().find_map(|line| {
        start -= line.len();
        Some((start, heading(line)?))
    })
}

impl Item {
    pub(super) fn sample_thought(&mut self, now: Instant) {
        let Detail::Reasoning {
            sample, content, ..
        } = &mut self.detail
        else {
            return;
        };
        if self.live.is_none() {
            return;
        }
        let Some((summary, start)) = latest(&self.body)
            .map(|(i, _)| (true, i))
            .or_else(|| latest(content).map(|(i, _)| (false, i)))
        else {
            return;
        };
        if let Some(previous) = sample
            && now < previous.next
        {
            previous.pending = (previous.summary, previous.start) != (summary, start);
            return;
        }
        *sample = Some(Sample {
            summary,
            start,
            next: now + INTERVAL,
            pending: false,
        });
    }

    pub fn thought_title(&self) -> Option<&str> {
        let Detail::Reasoning {
            sample, content, ..
        } = &self.detail
        else {
            return None;
        };
        if self.live()
            && let Some(sample) = sample
        {
            let text = if sample.summary { &self.body } else { content };
            return heading(text[sample.start..].lines().next()?);
        }
        latest(&self.body)
            .or_else(|| latest(content))
            .map(|(_, title)| title)
    }

    pub fn reasoning_sections(&self) -> impl Iterator<Item = &str> {
        let Detail::Reasoning { content, .. } = &self.detail else {
            unreachable!()
        };
        let title = self.thought_title();
        [&self.body, content]
            .into_iter()
            .enumerate()
            .filter_map(move |(index, text)| {
                let value = text.trim();
                if value.is_empty() || index == 1 && content == &self.body {
                    return None;
                }
                let plain = value.trim_start_matches('#').trim().trim_matches('*');
                (Some(plain) != title).then_some(text.as_str())
            })
    }
}

impl History {
    pub(crate) fn poll_thoughts(&mut self, turn: &str, now: Instant, tx: &mut rune::Tx) -> bool {
        let mut changed = false;
        for item in self
            .items
            .iter_mut()
            .rev()
            .take_while(|item| item.turn() == turn)
        {
            if item.live()
                && let Detail::Reasoning {
                    sample: Some(sample),
                    ..
                } = &item.detail
                && sample.pending
            {
                if sample.next > now {
                    tx.wake_after(sample.next - now);
                } else {
                    item.sample_thought(now);
                    item.revision += 1;
                    changed = true;
                }
            }
        }
        changed
    }
}
