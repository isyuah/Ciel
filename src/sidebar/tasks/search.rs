use super::list::{Layout, Row};
use crate::{ChatId, State, ui::adjacent_group};
use rune::{Key, KeyEvent, Mods, Tx};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Task(u64),
    Chat(ChatId),
}

impl Layout {
    fn target(&self, index: usize) -> Option<Target> {
        match &self.rows[index] {
            Row::Group(key, _) => self.tasks[key].group.map(Target::Task),
            Row::Chat(chat) => Some(Target::Chat(chat.id)),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(in crate::sidebar) struct Cursor(Cell<Option<(usize, Target)>>);

impl Cursor {
    pub(in crate::sidebar) fn clear(&self) {
        self.0.set(None);
    }

    pub(super) fn index(&self) -> Option<usize> {
        self.0.get().map(|(index, _)| index)
    }

    // New pages and activity changes can move a result to another group.
    pub(super) fn relocate(&self, layout: &Layout) {
        if let Some((_, target)) = self.0.get() {
            let index = (0..layout.rows.len()).find(|&i| layout.target(i) == Some(target));
            self.0.set(index.map(|i| (i, target)));
        }
    }
}

pub(in crate::sidebar) fn navigate(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let layout = super::layout(s);
    let Some(&first) = layout.group_starts.first() else {
        return event.key == Key::Tab && matches!(event.mods, Mods::NONE | Mods::SHIFT);
    };
    let cursor = &s.nav.tasks.cursor;
    let current = cursor.index();
    let rows = &layout.rows;
    let index = match (&event.key, event.mods) {
        (Key::Tab, Mods::NONE | Mods::SHIFT) => adjacent_group(
            &layout.group_starts,
            current.unwrap_or(first),
            event.mods.shift,
        ),
        (Key::Down | Key::Up, Mods::NONE) => {
            let mut i = current.unwrap_or(0);
            let step = if event.key == Key::Down {
                1
            } else {
                rows.len() - 1
            };
            loop {
                i = (i + step) % rows.len();
                if layout.target(i).is_some() {
                    break i;
                }
            }
        }
        (Key::Enter, Mods::NONE) => {
            match cursor.0.get() {
                Some((_, Target::Chat(id))) => s.select(id, tx),
                Some((_, Target::Task(id))) => super::open_task(s, id, tx),
                None => return false,
            }
            return true;
        }
        _ => return false,
    };
    cursor.0.set(Some((index, layout.target(index).unwrap())));
    if event.key == Key::Tab {
        tx.scroll_key_to(rows[index - 1].key(), 0.);
    } else {
        tx.scroll_into_view(rows[index].key());
    }
    true
}
