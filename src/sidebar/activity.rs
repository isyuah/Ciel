mod model;
#[cfg(test)]
mod tests;

use super::{project_name, rows::relative, sync, view::scroll};
use crate::{ChatId, Menu, State, ui};
use model::{Agents, Entry, Rows, Snapshot};
pub(super) use model::{Status, root};
use rune::{Align, Color, El, ScrollSpec, Side, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};
use ui::{Tone, badge, label, muted};

#[derive(Default)]
pub(super) struct Inbox {
    revision: u64,
    cache: RefCell<Option<Rc<Snapshot>>>,
    expanded: HashSet<ChatId>,
    layout: Cell<u64>,
}

impl Inbox {
    pub(super) fn invalidate(&mut self) {
        self.revision += 1;
    }

    fn toggle(&mut self, id: ChatId) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.layout_changed();
    }

    fn layout_changed(&self) {
        self.layout.set(self.layout.get() + 1);
    }
}

impl Status {
    pub(super) fn style(self) -> (&'static str, Tone) {
        match self {
            Self::Approval => ("等待审批", Tone::Warning),
            Self::Input => ("等待输入", Tone::Warning),
            Self::Error => ("出错", Tone::Danger),
            Self::Compacting => ("压缩中", Tone::Accent),
            Self::Running => ("进行中", Tone::Accent),
            Self::Unread => ("未读", Tone::Accent),
            Self::Completed => ("已完成", Tone::Success),
            Self::Read => ("已读", Tone::Neutral),
            Self::Idle => ("暂无活动", Tone::Neutral),
        }
    }

    pub(super) fn icon(self, size: f32) -> El {
        let symbol = match self {
            Self::Approval => &ic::SHIELD,
            Self::Input => &ic::HELP,
            Self::Error => &ic::WARNING,
            Self::Compacting => &ic::COLLAPSE,
            Self::Running => {
                return icon(&ic::REFRESH, size).looping(rune::LoopSpec::rotation(1.25));
            }
            Self::Unread => &ic::NOTIFICATIONS,
            Self::Completed | Self::Read => &ic::CHECK,
            Self::Idle => &ic::CHECKLIST,
        };
        icon(symbol, size)
    }
}

pub(super) fn button(s: &State) -> El {
    let feed = Snapshot::get(s);
    let (status, tone) = feed.priority.style();
    let help = if feed.count == 0 {
        "查看全局活动".to_owned()
    } else {
        format!("全局活动，{} 个对话，{status}", feed.count)
    };
    let count = match feed.count {
        0 => "活动".into(),
        1..=99 => feed.count.to_string(),
        _ => "99+".into(),
    };
    let mut trigger = row()
        .key("activity")
        .size(64., 30.)
        .center()
        .gap(6.)
        .radius(9.)
        .role("button")
        .focusable(true)
        .label(&help)
        .help(help)
        .hover_fill(Color::WHITE.alpha(0.13))
        .child(feed.priority.icon(16.).color(tone.ink()))
        .child(label(count, 12.5, 590.).color(tone.ink()))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.tip = None;
            s.menu = (s.menu != Some(Menu::Activity)).then_some(Menu::Activity);
            if s.menu.is_some() {
                s.nav.inbox.expanded.clear();
                tx.scroll_to_instant("activity-list", 0., 0.);
            }
        });
    if s.menu == Some(Menu::Activity) {
        trigger = trigger.fill(Color::WHITE.alpha(0.15));
    }
    trigger
}

fn read_toggle(id: ChatId, unread: bool) -> El {
    let toggle = if unread {
        badge("未读", Tone::Accent)
            .child(icon(&ic::CHECK, 12.).color(Tone::Accent.ink()))
            .role("button")
            .label("标为已读")
            .help("标为已读")
            .focusable(true)
            .hover_fill(Color::WHITE.alpha(0.16))
    } else {
        ui::icon_button(&ic::OUTLINE_EYE_SLASH, "标为未读")
            .size(24., 24.)
            .group_opacity(0., 1.)
    };
    toggle
        .key(format!("activity-mark-{id}"))
        .on_press(move |s: &mut State| sync::mark(s, id, !unread))
}

fn title(s: &State, id: ChatId) -> String {
    let c = &s.sessions[id];
    if c.meta.subagent && !c.meta.nickname.is_empty() {
        c.meta.nickname.clone()
    } else {
        c.title()
    }
}

fn context(s: &State, item: &Entry, agents: Agents, now: i64) -> El {
    let mut project = project_name(s, item.id);
    if project.is_empty()
        && let Some(folder) = s.sessions[item.id].workspace.project.file_name()
    {
        project = folder.to_string_lossy().into_owned();
    }
    let mut details = row().key("context").w_full().center_y().gap(7.);
    if !project.is_empty() {
        details = details.child(
            label(project, 11.5, 490.)
                .key("project")
                .color(muted())
                .shrink()
                .truncate(),
        );
    }
    if agents.count > 0 {
        details = details.child(
            label(format!("{} 个子智能体", agents.count), 11.5, 490.)
                .key("agents")
                .color(muted()),
        );
        if agents.unread > 0 {
            details = details.child(
                label(format!("{} 未读", agents.unread), 11.5, 490.)
                    .key("unread-agents")
                    .color(Tone::Accent.ink()),
            );
        }
    }
    details.child(el().key("spacer").grow(1.)).child(
        label(relative(item.updated, now), 11.5, 450.)
            .key("time")
            .color(muted().alpha(0.72)),
    )
}

fn heading(s: &State, item: &Entry, current: Option<&str>, name: &str) -> El {
    let id = item.id;
    let c = &s.sessions[id];
    let (status, tone) = item.status.style();
    let mut text = label(name, 13., if c.meta.unread { 650. } else { 520. })
        .grow(1.)
        .shrink()
        .min_w(0.)
        .truncate()
        .help(name.to_owned());
    if item.target == id {
        text = text.key(format!("activity-target-{id}"));
    } else {
        text = text.key("parent-title");
    }
    let mut line = row()
        .key("heading")
        .w_full()
        .h(24.)
        .center_y()
        .gap(7.)
        .child(text);
    if let Some(caption) = current {
        line = line.child(label(caption, 11.5, 510.).key("current").color(muted()));
    }
    if item.target != id {
        let target = item.target;
        let action = format!("打开子会话 {}，{status}", title(s, target));
        line = line.child(
            badge(status, tone)
                .key(format!("activity-target-{id}"))
                .role("button")
                .label(&action)
                .help(action)
                .focusable(true)
                .hover_fill(Color::WHITE.alpha(0.16))
                .child(icon(&ic::ARROW_UP_RIGHT, 12.).color(tone.ink()))
                .on_press(move |s: &mut State, tx: &mut Tx| s.select(target, tx)),
        );
    } else if item.status != Status::Unread {
        line = line.child(badge(status, tone).key("status"));
    }
    if c.meta.thread.is_some() {
        line = line.child(read_toggle(id, c.meta.unread));
    }
    line
}

fn entry(s: &State, item: &Entry, now: i64) -> El {
    let id = item.id;
    let expanded = s.nav.inbox.expanded.contains(&id);
    let current = if id == s.sessions.active && !s.stress {
        Some("当前")
    } else if !expanded && item.agents.is_some_and(|agents| agents.current) {
        Some("当前组")
    } else {
        None
    };
    let name = title(s, id);
    let mut line = row()
        .w_full()
        .h(item.height() - 2.)
        .pl(if item.agents.is_some() { 9. } else { 30. })
        .pr(9.)
        .center_y()
        .radius(9.)
        .gap(7.)
        .role("button")
        .focusable(true)
        .label(&name)
        .hover_group()
        .hover_fill(Color::WHITE.alpha(0.1))
        .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx));
    if current.is_some() {
        line = line.fill(Color::WHITE.alpha(0.09));
    }
    let mut text = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(heading(s, item, current, &name));
    if let Some(agents) = item.agents {
        if agents.count > 0 {
            let (arrow, help) = if expanded {
                (&ic::CHEVRON_DOWN, "收起子智能体")
            } else {
                (&ic::CHEVRON_RIGHT, "展开子智能体")
            };
            line = line.child(
                ui::icon_button(arrow, help)
                    .key(format!("activity-expand-{id}"))
                    .size(22., 28.)
                    .on_press(move |s: &mut State| s.nav.inbox.toggle(id)),
            );
        } else {
            let (_, tone) = item.status.style();
            line = line.child(item.status.icon(16.).key("status-icon").color(tone.ink()));
        }
        text = text.child(context(s, item, agents, now));
    } else {
        line = line.child(icon(&ic::BRANCH, 14.).key("branch").color(muted()));
    }
    line = line.child(text.key("title"));
    el().w_full().h(item.height()).center_y().child(line)
}

pub(super) fn panel(s: &State) -> El {
    let feed = Snapshot::get(s);
    let header = row()
        .w_full()
        .px(9.)
        .h(34.)
        .center_y()
        .gap(8.)
        .child(label("全局活动", 14., 600.).grow(1.))
        .child(label(format!("{} 个活动对话", feed.count), 12., 490.).color(muted()));
    let panel = col()
        .key("activity-panel")
        .w_full()
        .shrink()
        .min_h(0.)
        .gap(4.)
        .child(header)
        .child(ui::divider());
    ui::reveal(ui::floating_panel(), Side::Bottom)
        .anchored_fit("activity", Side::Bottom, Align::Start, 6.)
        .w(374.)
        .padding(7.)
        .hit()
        .child(panel.child(list(feed.rows(&s.nav.inbox))))
}

fn list(feed: Rc<Rows>) -> El {
    if feed.entries.is_empty() {
        return el()
            .key("activity-empty")
            .w_full()
            .h(64.)
            .center()
            .child(label("暂无活动或未读对话", 13., 470.).color(muted()));
    }
    let keys = feed.clone();
    let heights = feed.clone();
    let now = super::now();
    let version = feed.version;
    let height = feed.height.min(424.);
    let list = col()
        .w_full()
        .key("activity-rows")
        .virtual_rows(
            feed.entries.len(),
            54.,
            move |_: &State, i| format!("activity-{}", keys.entries[i].id).into(),
            move |s: &State, i| entry(s, &feed.entries[i], now),
        )
        .virtual_rows_version(version)
        .virtual_row_heights(move |_: &State, i| heights.entries[i].height())
        .virtual_row_heights_version(version);
    scroll(
        col()
            .key("activity-list")
            .w_full()
            .h(height)
            .shrink()
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .child(list),
    )
}
