use crate::{ChatId, State, sidebar, ui};
use rune::{El, Key, KeyEvent, Mods, Tx, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::cmp::Reverse;

// Leave room for the native window buttons at 840 × 590 and 160% UI zoom.
const VISIBLE: usize = 5;

pub(crate) struct Switcher {
    // Keep the origin at index zero so a full cycle cancels without reselecting it.
    ids: Vec<ChatId>,
    selected: usize,
    ctrl: bool,
}

fn available(s: &State, id: ChatId) -> bool {
    let meta = &s.sessions[id].meta;
    !meta.deleted && !meta.archived && !s.nav.deleting(id)
}

pub(super) fn start(s: &mut State, mods: Mods) {
    let origin = s.sessions.active;
    let candidates = || {
        s.sessions.indexed().filter(|(id, chat)| {
            *id != origin
                && available(s, *id)
                && (chat.meta.thread.is_some() || s.has_local_session(*id))
        })
    };
    let mut recent: Vec<_> = candidates()
        .filter_map(|(id, _)| Some((Reverse(s.visit_order(id)?), id)))
        .collect();
    // Before the first switch there may be no other visits yet.
    if recent.is_empty() {
        recent.extend(
            candidates()
                .filter(|(_, chat)| !chat.meta.subagent)
                .map(|(id, chat)| (Reverse(chat.meta.updated), id)),
        );
        if recent.is_empty() {
            return;
        }
    }
    recent.sort_unstable();
    let mut ids = Vec::with_capacity(recent.len() + 1);
    ids.push(origin);
    ids.extend(recent.into_iter().map(|(_, id)| id));
    s.tip = None;
    s.link_preview.dismiss();
    s.link_menu = None;
    s.sessions.switcher = Some(Switcher {
        selected: if mods.shift { ids.len() - 1 } else { 1 },
        ids,
        ctrl: mods.ctrl,
    });
}

fn commit(s: &mut State, target: ChatId, tx: &mut Tx) {
    let Some(switcher) = s.sessions.switcher.take() else {
        return;
    };
    let origin = switcher.ids[0];
    if target != origin && available(s, target) {
        s.select(target, tx);
    }
}

pub(super) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) {
    let switcher = s.sessions.switcher.as_mut().unwrap();
    let len = switcher.ids.len();
    match event.key {
        Key::Escape => s.sessions.switcher = None,
        Key::Tab => {
            let step = if event.mods.shift { len - 1 } else { 1 };
            switcher.selected = (switcher.selected + step) % len;
        }
        Key::Down => {
            switcher.selected = (switcher.selected + 1) % len;
        }
        Key::Up => {
            switcher.selected = (switcher.selected + len - 1) % len;
        }
        Key::Enter => {
            if !poll_switcher(s, tx) {
                let target = s.sessions.switcher.as_ref().unwrap();
                let target = target.ids[target.selected];
                commit(s, target, tx);
            }
        }
        _ => tx.live_only(),
    }
}

pub(crate) fn poll_switcher(s: &mut State, tx: &mut Tx) -> bool {
    let Some(switcher) = &s.sessions.switcher else {
        return false;
    };
    let origin = switcher.ids[0];
    let selected = switcher.ids[switcher.selected];
    // Rune also clears held modifiers on blur. Never treat that as confirmation.
    if s.desktop.focused == Some(false)
        || !tx.window_visible()
        || !s.desktop.tray.visible()
        || s.desktop.tray.dialog_open()
        || s.updater.open
        || s.viewer.is_some()
        || origin != s.sessions.active
        || s.current().meta.deleted
        || s.nav.deleting(origin)
        || (selected != origin && !available(s, selected))
    {
        s.sessions.switcher = None;
        return true;
    }
    false
}

pub(crate) fn modifiers(s: &mut State, mods: Mods, tx: &mut Tx) {
    let Some(switcher) = &s.sessions.switcher else {
        tx.live_only();
        return;
    };
    let held = if switcher.ctrl { mods.ctrl } else { mods.cmd };
    if held {
        tx.live_only();
        return;
    }
    if !poll_switcher(s, tx) {
        let switcher = s.sessions.switcher.take().unwrap();
        if switcher.selected != 0 {
            s.select(switcher.ids[switcher.selected], tx);
        }
    }
}

pub(crate) fn switcher(s: &State) -> Option<El> {
    let switcher = s.sessions.switcher.as_ref()?;
    let count = switcher.ids.len();
    let selected = switcher.selected;
    let header = row()
        .key("switch-header")
        .w_full()
        .center_y()
        .h(32.)
        .px(10.)
        .child(ui::label("切换对话", 14., 590.).grow(1.))
        .child(ui::label(format!("{} / {count}", selected + 1), 12., 500.).color(ui::muted()));
    let mut panel = ui::floating_panel()
        .role("dialog")
        .label("切换对话")
        .w_full()
        .max_w(488.)
        .padding(10.)
        .gap(5.)
        .hit()
        .child(header);
    let start = selected
        .saturating_sub(VISIBLE / 2)
        .min(count.saturating_sub(VISIBLE));
    for (i, &id) in switcher.ids.iter().enumerate().skip(start).take(VISIBLE) {
        let project = sidebar::project_name(s, id);
        let title = if s.sessions[id].meta.thread.is_none() {
            s.local_title(id)
        } else {
            s.sessions[id].title()
        };
        let (symbol, tint) = if i == selected {
            (&ic::ARROW_RIGHT, ui::accent())
        } else {
            (&ic::SPEECH_BUBBLE, ui::muted())
        };
        let mut line = ui::option_card(i == selected)
            .key(format!("switch-chat-{id}"))
            .role("option")
            .label(&title)
            .a11y_selected(i == selected)
            .h(40.)
            .on_press(move |s: &mut State, tx: &mut Tx| commit(s, id, tx))
            .child(icon(symbol, 16.).color(tint))
            .child(ui::label(title, 14., 530.).grow(1.).shrink().truncate());
        if !project.is_empty() {
            line = line.child(
                ui::label(project, 12., 480.)
                    .key("project")
                    .max_w(130.)
                    .truncate()
                    .color(ui::muted()),
            );
        }
        if id == s.sessions.active {
            line = line.child(ui::badge("当前", ui::Tone::Neutral).key("current"));
        }
        panel = panel.child(line);
    }
    let footer = row()
        .key("switch-footer")
        .w_full()
        .center_y()
        .h(30.)
        .px(10.)
        .gap(6.)
        .child(ui::label("松开", 12., 480.).color(ui::muted()))
        .child(ui::keycap(if switcher.ctrl { "Ctrl" } else { "⌘" }))
        .child(ui::label("切换", 12., 480.).color(ui::muted()).grow(1.))
        .child(ui::keycap("Shift+Tab"))
        .child(ui::label("反向", 12., 480.).color(ui::muted()))
        .child(ui::keycap("Esc"))
        .child(ui::label("取消", 12., 480.).color(ui::muted()));
    Some(
        ui::dialog_layer()
            .key("chat-switcher")
            .child(
                el().key("chat-switcher-scrim")
                    .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .hit()
                    .on_press(|s: &mut State| s.sessions.switcher = None),
            )
            .child(panel.child(footer)),
    )
}
