use super::*;
use rune::{Key, KeyEvent, TextEdit};
use std::rc::Rc;

mod search;
use search::{Hit, Search};

pub(super) const FIELD: &str = "command-search";

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Scope {
    #[default]
    All,
    Running,
    Success,
    Failed,
}

impl Scope {
    fn of(item: &Item) -> Self {
        if item.failed() {
            Self::Failed
        } else if item.live() || matches!(item.status.as_str(), "running" | "inProgress") {
            Self::Running
        } else {
            Self::Success
        }
    }
}

#[derive(Default)]
pub(super) struct Filter {
    query: TextEdit,
    scope: Scope,
    search: Search,
    width: f32,
}

impl Hit {
    fn label(&self) -> El {
        label(&self.text, 12., 450.)
            .font(TextStyle::new(12., 450.).mono())
            .highlight_texts(|_| vec![kit(true).find_highlight(self.range.clone(), false)])
            .truncate()
    }
}

impl Filter {
    pub(super) fn active(&self) -> bool {
        self.scope != Scope::All || !self.query.text.is_empty()
    }

    fn includes(&self, item: &Item) -> bool {
        matches!(item.detail, Detail::Command(_))
            && (self.scope == Scope::All || self.scope == Scope::of(item))
            && (self.query.text.is_empty() || self.search.hit(&item.key).is_some())
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    let chat = s.sessions.active;
    let records = &mut s.workbench.panels.get_mut(&chat).unwrap().jobs.records;
    !records.query.text.is_empty()
        && records.search.poll(
            &s.sessions[chat].history,
            &records.query.text,
            s.waker.as_ref().unwrap(),
        )
}

fn filter(s: &mut State) -> &mut Filter {
    &mut s
        .workbench
        .panels
        .get_mut(&s.sessions.active)
        .unwrap()
        .jobs
        .records
}

fn changed(s: &mut State, tx: &mut Tx) {
    filter(s).search.reset();
    tx.scroll_to_instant("agent-command-list", 0., 0.);
    poll(s);
}

pub(in crate::workbench) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !s
        .workbench
        .panel(s.sessions.active)
        .is_some_and(|p| p.activity)
    {
        return false;
    }
    match event.key {
        Key::Command('f') => tx.focus(FIELD, true),
        Key::Escape if tx.focused() == Some(FIELD) => {
            let input = &mut filter(s).query;
            if input.is_composing() {
                return false;
            }
            if input.text.is_empty() {
                tx.focus("terminal-commands", false);
            } else {
                *input = TextEdit::default();
                changed(s, tx);
            }
        }
        _ => return false,
    }
    true
}

fn open(s: &mut State, key: &str, tx: &mut Tx) {
    let chat = s.sessions.active;
    let records = &s.workbench.panels[&chat].jobs.records;
    let term = records
        .search
        .hit(key)
        .filter(|hit| hit.output)
        .map(|_| records.query.text.clone());
    show_output(s, key, tx);
    if let Some(term) = term {
        find::Target::Command(chat).open_with(s, term, tx);
    }
}

fn controls(records: &Filter, first: Option<String>) -> El {
    let narrow = records.width > 0. && records.width < 430.;
    let seg_width = if narrow {
        (records.width - 8.).max(196.)
    } else {
        196.
    };
    let scope = segments(
        "command-state",
        &["全部", "运行中", "成功", "失败"],
        records.scope as usize,
        seg_width,
    )
    .segment_key(0, "commands-all")
    .segment_key(1, "commands-running")
    .segment_key(2, "commands-success")
    .segment_key(3, "commands-failed")
    .on_pick(|s: &mut State, i, tx| {
        filter(s).scope = [Scope::All, Scope::Running, Scope::Success, Scope::Failed][i];
        tx.scroll_to_instant("agent-command-list", 0., 0.);
    });
    let input = search(&records.query, FIELD, "搜索命令或输出")
        .on_edit(|s: &mut State| &mut filter(s).query)
        .on_input_change(changed)
        .on_input_key(move |s: &mut State, event, tx| {
            if event.key != Key::Enter || filter(s).query.is_composing() {
                return false;
            }
            if let Some(key) = &first {
                open(s, key, tx);
            }
            true
        });
    if narrow {
        col()
            .key("command-filters")
            .w_full()
            .gap(6.)
            .py(4.)
            .child(input.w_full())
            .child(segmented(scope))
    } else {
        row()
            .key("command-filters")
            .w_full()
            .center_y()
            .h(41.)
            .gap(6.)
            .child(input.grow(1.).shrink().min_w(0.))
            .child(segmented(scope))
    }
}

pub(super) fn view(s: &State, records: &Filter, mut list: El) -> El {
    let chat = s.sessions.active;
    let history = &s.sessions[chat].history;
    let commands: Rc<[usize]> = history
        .items
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(index, item)| records.includes(item).then_some(index))
        .collect();
    let first = commands
        .first()
        .map(|&index| history.items[index].key.clone());
    if !commands.is_empty() {
        let keys = commands.clone();
        let version = (
            chat,
            history.layout_version(),
            &commands,
            records.scope,
            &records.query.text,
        );
        let rows = commands.clone();
        list = list
            .child(
                row()
                    .key("command-history")
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .pt(4.)
                    .child(label("命令记录", 12., 560.))
                    .child(badge(commands.len().to_string(), Tone::Neutral)),
            )
            .child(
                col()
                    .key("command-history-rows")
                    .w_full()
                    .virtual_rows(
                        commands.len(),
                        if records.query.text.is_empty() {
                            52.
                        } else {
                            70.
                        },
                        move |s: &State, index| {
                            s.sessions[chat].history.items[keys[index]]
                                .key
                                .as_str()
                                .into()
                        },
                        move |s: &State, index| command_row(s, chat, rows[index]),
                    )
                    .virtual_rows_version(version),
            );
    } else {
        let text = if records.search.busy() {
            "正在搜索命令…"
        } else if records.active() {
            "没有匹配的命令"
        } else {
            "当前会话暂无命令记录"
        };
        list = list.child(
            label(text, 12.5, 480.)
                .key("no-commands")
                .color(muted())
                .py(10.),
        );
    }
    if history.cursor.is_some() {
        list = list.child(
            ghost(if history.loading {
                "正在加载…"
            } else {
                "加载更早的命令"
            })
            .key("earlier-commands")
            .disabled(history.loading || !s.rpc.ready)
            .on_press(State::earlier),
        );
    }
    col()
        .key("agent-activity")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(4.)
        .on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
            let Some(panel) = s.workbench.panels.get_mut(&chat) else {
                tx.live_only();
                return;
            };
            if (panel.jobs.records.width - width).abs() < 1. {
                tx.live_only();
            } else {
                panel.jobs.records.width = width;
            }
        })
        .child(controls(records, first))
        .child(list)
}

fn title(item: &Item) -> &str {
    item.title.trim_start_matches("运行  ")
}

fn command_row(s: &State, chat: ChatId, index: usize) -> El {
    let item = &s.sessions[chat].history.items[index];
    let key = &item.key;
    let command = title(item);
    let Detail::Command(info) = &item.detail else {
        unreachable!()
    };
    let cwd = s.sessions[chat].workspace.project.join(&info.cwd);
    let mut details = row().w_full().center_y().gap(6.);
    if let Some(ms) = item.duration_ms {
        details = details.child(
            label(crate::output::duration(ms), 11., 480.)
                .color(muted())
                .key("duration"),
        );
    }
    if let Some(code) = item.exit_code {
        details = details.child(
            label(format!("退出码 {code}"), 11., 480.)
                .color(muted())
                .key("exit-code"),
        );
    }
    let dir = cwd.display().to_string();
    details = details.child(
        label(dir.clone(), 11., 460.)
            .key("directory")
            .color(muted())
            .shrink()
            .min_w(0.)
            .truncate()
            .help(dir),
    );
    let hit = s.workbench.panels[&chat].jobs.records.search.hit(key);
    let row_key = key.clone();
    let mut content = col()
        .key(format!("show-command-{key}"))
        .grow(1.)
        .min_w(0.)
        .shrink()
        .justify_center()
        .px(6.)
        .radius(7.)
        .hover_fill(rune::Color::WHITE.alpha(0.08))
        .focusable(true)
        .role("button")
        .label(command.to_owned())
        .help(command.to_owned())
        .on_press(move |s: &mut State, tx: &mut Tx| open(s, &row_key, tx));
    let title = match hit {
        Some(hit) if !hit.output => hit.label(),
        _ => label(command, 12., 450.)
            .font(TextStyle::new(12., 450.).mono())
            .truncate(),
    };
    content = content.child(title);
    let height = if let Some(hit) = hit.filter(|hit| hit.output) {
        content = content.child(hit.label().key("output-excerpt").color(muted()));
        70.
    } else {
        52.
    };
    content = content.child(details);
    let mut entry = row()
        .key(format!("command-{key}"))
        .w_full()
        .center_y()
        .gap(5.)
        .h(height)
        .child(content.h(height - 2.))
        .child(status_badge(item));
    if item.live() && s.current().turn_state.id.as_deref() == Some(item.turn()) {
        entry = entry.child(
            ghost("中断回合")
                .key(format!("interrupt-turn-{key}"))
                .h(26.)
                .on_press(State::stop),
        );
    }
    if !item.live() && !command.is_empty() {
        let text = command.to_owned();
        entry = entry.child(
            icon_button(&ic::TERMINAL, "在终端重跑")
                .key(format!("rerun-{key}"))
                .size(26., 26.)
                .help(format!("在终端重跑\n{command}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if !cwd.is_dir() {
                        s.toast("原工作目录不存在");
                        return;
                    }
                    let previous = s.workbench.serial;
                    new_terminal_in(s, cwd.clone(), tx);
                    if s.workbench.serial != previous {
                        let id = s.workbench.serial;
                        write(s, id, format!("{}\r", text.trim_end()));
                    }
                }),
        );
    }
    entry
}
