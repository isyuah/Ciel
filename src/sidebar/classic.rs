use super::{
    listing::{Entry, entries},
    sync,
};
use crate::{ChatId, State, ui};
use rune::{El, Key, KeyEvent, Mods, Tx, row};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Classic {
    pub cursor: Option<ChatId>,
    pub selection: Option<HashSet<ChatId>>,
}

fn visible(s: &State) -> impl Iterator<Item = ChatId> + '_ {
    entries(s).iter().filter_map(|entry| match entry {
        Entry::Chat(id, ..) if !s.nav.deleting(*id) => Some(*id),
        _ => None,
    })
}

pub(super) fn navigate(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods != Mods::NONE || !matches!(key.key, Key::Up | Key::Down | Key::Enter) {
        return false;
    }
    let ids = visible(s).collect::<Vec<_>>();
    if ids.is_empty() {
        return false;
    }
    let index = s
        .nav
        .classic
        .cursor
        .and_then(|curr| ids.iter().position(|id| *id == curr));
    let next = match key.key {
        Key::Enter => {
            let Some(i) = index else {
                return false;
            };
            if !toggle(s, ids[i]) {
                s.select(ids[i], tx);
            }
            return true;
        }
        Key::Down => index.map_or(0, |i| (i + 1) % ids.len()),
        _ => (index.unwrap_or(0) + ids.len() - 1) % ids.len(),
    };
    let id = ids[next];
    s.nav.classic.cursor = Some(id);
    tx.scroll_into_view(format!("nav-{id}"));
    true
}

fn eligible(s: &State, id: ChatId) -> bool {
    let c = &s.sessions[id];
    c.meta.thread.is_some()
        && !c.meta.deleted
        && !c.meta.subagent
        && !c.busy()
        && !c.waiting()
        && c.meta.status != "active"
        && !s.nav.deleting(id)
        && c.meta.archived == s.nav.archived
}
pub(super) fn toggle(s: &mut State, id: ChatId) -> bool {
    if s.nav.classic.selection.is_none() {
        return false;
    }
    if eligible(s, id) {
        let ids = s.nav.classic.selection.as_mut().unwrap();
        if !ids.remove(&id) {
            ids.insert(id);
        }
    } else {
        s.toast("仅支持选择已保存且空闲的主对话");
    }
    true
}
fn apply(s: &mut State, archive: bool) {
    let ids = s.nav.classic.selection.take().unwrap();
    let mut skipped = 0;
    for id in ids {
        if !eligible(s, id) {
            skipped += 1;
            continue;
        }
        if archive {
            sync::archive(s, id, !s.nav.archived);
        } else {
            sync::mark_read(s, id);
        }
    }
    if skipped > 0 {
        s.toast(format!("已跳过 {skipped} 个状态发生变化的对话"));
    }
}
pub(super) fn actions(s: &State) -> El {
    let count = s.nav.classic.selection.as_ref().unwrap().len();
    let locked = count == 0 || !s.rpc.ready;
    row()
        .key("classic-actions")
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(3.)
        .child(ui::badge(count.to_string(), ui::Tone::Accent))
        .child(
            ui::ghost("全选")
                .px(5.)
                .help("选择列表中全部空闲主对话")
                .on_press(|s: &mut State| {
                    let ids = visible(s).filter(|id| eligible(s, *id)).collect();
                    s.nav.classic.selection = Some(ids);
                }),
        )
        .child(
            ui::ghost("已读")
                .px(5.)
                .disabled(locked)
                .on_press(|s: &mut State| apply(s, false)),
        )
        .child(
            ui::secondary(if s.nav.archived {
                "取消归档"
            } else {
                "归档"
            })
            .px(5.)
            .disabled(locked)
            .on_press(|s: &mut State| apply(s, true)),
        )
        .child(
            ui::ghost("退出")
                .px(5.)
                .on_press(|s: &mut State| s.nav.classic.selection = None),
        )
}
