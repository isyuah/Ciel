use super::{Detail, History, Item, Progress, UserPart};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

// Only pages prepended with a server cursor are recoverable. The initial page
// and live tail never enter this stack.
pub(super) struct OlderPage {
    cursor: String,
    // Answer transcripts can be inserted inside an already loaded page.
    next_key: String,
    visited: bool,
}

fn vec_bytes<T>(values: &Vec<T>, heap: impl Fn(&T) -> usize) -> usize {
    values.capacity() * size_of::<T>() + values.iter().map(heap).sum::<usize>()
}

fn map_bytes<T>(map: &HashMap<String, T>) -> usize {
    map.capacity() * (size_of::<(String, T)>() + 1)
        + map.keys().map(String::capacity).sum::<usize>()
}

fn json_bytes(value: &Value) -> usize {
    match value {
        Value::Array(values) => vec_bytes(values, json_bytes),
        Value::Object(fields) => {
            fields.len() * size_of::<(String, Value)>()
                + fields
                    .iter()
                    .map(|(k, v)| k.capacity() + json_bytes(v))
                    .sum::<usize>()
        }
        Value::String(s) => s.capacity(),
        _ => 0,
    }
}

impl Item {
    fn heap_bytes(&self) -> usize {
        let progress = match &self.live {
            Some(Progress::Tool(message)) => message.capacity(),
            _ => 0,
        };
        let detail = match &self.detail {
            Detail::Reasoning { content, .. } => content.capacity(),
            Detail::Command(cmd) => {
                cmd.cwd.capacity()
                    + cmd
                        .service
                        .get()
                        .and_then(Option::as_ref)
                        .map_or(0, String::capacity)
                    + vec_bytes(&cmd.interactions, |(id, text)| {
                        id.capacity() + text.capacity()
                    })
                    + cmd
                        .log
                        .get()
                        .map_or(0, |_| self.body.len().saturating_mul(2) + 4096)
            }
            Detail::Tool {
                integration,
                arguments,
                ..
            } => arguments.capacity() + integration.as_ref().map_or(0, |call| call.heap_bytes()),
            Detail::Search(search) => {
                search.action.capacity()
                    + search.url.capacity()
                    + vec_bytes(&search.results, json_bytes)
            }
            Detail::Agents {
                targets,
                model,
                effort,
            } => {
                model.capacity()
                    + effort.capacity()
                    + vec_bytes(targets, |a| {
                        a.thread.capacity()
                            + a.path.capacity()
                            + a.status.capacity()
                            + a.message.capacity()
                    })
            }
            _ => 0,
        };
        self.key.capacity()
            + self.title.capacity()
            + self.body.capacity()
            + self.status.capacity()
            + progress
            + detail
            + vec_bytes(&self.questions, json_bytes)
            + vec_bytes(&self.references, |(_, r)| {
                r.name.capacity() + r.path.capacity()
            })
            + vec_bytes(&self.remote_inputs, |(_, v)| json_bytes(v))
            + vec_bytes(&self.skills, |r| r.name.capacity() + r.path.capacity())
            + vec_bytes(&self.changes, |change| change.heap_bytes())
            + vec_bytes(&self.user_parts, |part| match part {
                UserPart::Image(path) => path.capacity(),
                UserPart::ImageData(bytes) => bytes.len(),
                UserPart::ImageUrl(url)
                | UserPart::Audio(url)
                | UserPart::File(url)
                | UserPart::Skill(url) => url.capacity(),
            })
    }
    pub(super) fn release_view(&mut self) {
        if let Detail::Command(cmd) = &mut self.detail {
            cmd.log.take();
            cmd.service.take();
        }
        for change in &mut self.changes {
            change.release_view();
        }
    }
}

impl History {
    pub(super) fn rename_boundary(&mut self, old: &str, new: &str) {
        for page in &mut self.older {
            if page.next_key == old {
                page.next_key = new.to_owned();
            }
        }
    }

    pub fn discard(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            layout_version: self.layout_version + 1,
            ..Self::default()
        };
    }

    // Reconstruct the terminal and diff views lazily when the user returns.
    pub fn release_views(&mut self) {
        for item in &mut self.items {
            item.release_view();
        }
    }

    pub fn release_collapsed_views(&mut self) {
        let mut group_open = false;
        let mut in_group = false;
        for item in &mut self.items {
            if matches!(item.kind, super::Kind::Work(_)) {
                if !in_group {
                    in_group = true;
                    group_open = item.group_open;
                }
                if !group_open || !item.expanded {
                    item.release_view();
                }
            } else {
                in_group = false;
                group_open = false;
            }
        }
    }

    pub fn heap_bytes(&self) -> usize {
        vec_bytes(&self.items, Item::heap_bytes)
            + self.rows.capacity() * size_of::<super::Row>()
            + self.headers.capacity() * size_of::<(usize, u8)>()
            + self.prompts.capacity() * size_of::<usize>()
            + self.cursor.as_ref().map_or(0, String::capacity)
            + self.followed.as_ref().map_or(0, String::capacity)
            + map_bytes(&self.index)
            + map_bytes(&self.turns)
            + map_bytes(&self.agent_events)
            + self
                .agent_events
                .values()
                .map(|events| events.capacity() * size_of::<(usize, usize)>())
                .sum::<usize>()
            + vec_bytes(&self.older, |page| {
                page.cursor.capacity() + page.next_key.capacity()
            })
    }

    pub fn prepend_page(&mut self, items: Vec<Item>, cursor: Option<String>) {
        let previous = self.items.len();
        self.prepend(items);
        let count = self.items.len() - previous;
        if let Some(cursor) = cursor
            && count > 0
            && previous > 0
        {
            self.older.push(OlderPage {
                cursor,
                next_key: self.items[count].key.clone(),
                visited: false,
            });
        }
    }

    pub fn observe_first(&mut self, index: usize) {
        self.first_visible = Some(index);
        // The front page can be prefetched before the preceding one is read.
        let page = self
            .older
            .partition_point(|p| self.index[&p.next_key] > index);
        if page > 0 {
            self.older[page - 1].visited = true;
        }
    }

    pub fn can_trim(&self) -> bool {
        self.first_visible.is_some_and(|visible| {
            self.older
                .last()
                .is_some_and(|page| page.visited && self.index[&page.next_key] <= visible)
        })
    }

    pub fn trim_older(&mut self, budget: usize) -> Option<String> {
        let visible = self.first_visible?;
        let mut bytes = self.heap_bytes();
        let mut cut = 0;
        let mut cursor = None;
        while bytes > budget
            && let Some(page) = self.older.last()
        {
            let end = self.index[&page.next_key];
            if end > visible || !page.visited {
                break;
            }
            for item in &self.items[cut..end] {
                bytes -= size_of::<Item>() + item.heap_bytes();
            }
            cut = end;
            cursor = Some(self.older.pop().unwrap().cursor);
        }
        let cursor = cursor?;
        self.items = self.items.split_off(cut);
        let retained: HashSet<_> = self.items.iter().map(Item::turn).collect();
        self.turns
            .retain(|turn, _| retained.contains(turn.as_str()));
        self.turns.shrink_to_fit();
        self.reindex();
        self.agent_events.shrink_to_fit();
        self.rows.shrink_to_fit();
        self.headers.shrink_to_fit();
        self.prompts.shrink_to_fit();
        Some(cursor)
    }
}
