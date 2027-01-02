use super::*;
use crate::Menu;
use rune::{Align, Key, Side, TextEdit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabMenu {
    Profiles,
    List(Kind),
    Tab(Kind, u64),
    Rename(u64),
}

pub(crate) fn menu(s: &State, menu: TabMenu) -> El {
    match menu {
        TabMenu::Profiles => popup("terminal-profiles", Side::Bottom, Align::End, 214.).children(
            crate::terminal::profiles().iter().map(|profile| {
                action(&ic::TERMINAL, &profile.name, false)
                    .key(format!("shell-{:?}", profile.shell))
                    .on_press(move |s: &mut State, tx: &mut Tx| launch(s, profile, tx))
            }),
        ),
        TabMenu::List(kind) => list(s, kind),
        TabMenu::Tab(kind, id) => context(s, kind, id),
        TabMenu::Rename(id) => rename(s, id),
    }
}

fn list(s: &State, kind: Kind) -> El {
    let panel = &s.workbench.panels[&s.sessions.active];
    let group = match kind {
        Kind::Terminal => &panel.term,
        Kind::File => &panel.files,
    };
    let prefix = kind.prefix();
    popup(&format!("{prefix}-list"), Side::Bottom, Align::End, 286.)
        .max_h(368.)
        .children(group.tabs.iter().enumerate().map(|(index, &id)| {
            let (title, path, icon, closing) = describe(s, kind, id);
            let selected = group.selected == Some(id) && (kind == Kind::File || !panel.activity);
            let icon = if index < group.pinned {
                &ic::ARROW_UP
            } else {
                icon
            };
            action(icon, &title, selected)
                .key(format!("{prefix}-pick-{id}"))
                .help(path)
                .disabled(closing)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    kind.select(s, id, tx);
                })
        }))
}

pub(super) fn begin_rename(s: &mut State, id: u64, tx: &mut Tx) {
    s.workbench.rename = TextEdit::new(s.workbench.terminals[&id].caption(id));
    s.menu = Some(Menu::Workbench(TabMenu::Rename(id)));
    tx.focus("terminal-title", true);
}

fn rename(s: &State, id: u64) -> El {
    let save = move |s: &mut State, tx: &mut Tx| {
        let name = s.workbench.rename.text.trim();
        s.workbench.terminals.get_mut(&id).unwrap().title =
            (!name.is_empty()).then(|| name.to_owned());
        s.menu = None;
        select(s, id, tx);
    };
    popup(
        &format!("terminal-tab-{id}"),
        Side::Bottom,
        Align::Start,
        274.,
    )
    .padding(10.)
    .gap(8.)
    .child(
        search(&s.workbench.rename, "terminal-title", "留空恢复默认名称")
            .on_edit(|s: &mut State| &mut s.workbench.rename)
            .on_input_key(move |s: &mut State, k, tx| {
                if k.key != Key::Enter || s.workbench.rename.is_composing() {
                    return false;
                }
                save(s, tx);
                true
            }),
    )
    .child(
        row()
            .w_full()
            .justify_end()
            .gap(6.)
            .child(ghost("取消").on_press(|s: &mut State| s.menu = None))
            .child(primary("保存").key("terminal-save-name").on_press(save)),
    )
}

#[derive(Clone, Copy)]
enum Close {
    This,
    Others,
    Right,
    All,
}

fn context(s: &State, kind: Kind, id: u64) -> El {
    let panel = &s.workbench.panels[&s.sessions.active];
    let terminal = kind == Kind::Terminal;
    let group = if terminal { &panel.term } else { &panel.files };
    let index = group.tabs.iter().position(|&tab| tab == id).unwrap();
    let pinned = index < group.pinned;
    let mut menu = popup(
        &format!("{}-tab-{id}", kind.prefix()),
        Side::Bottom,
        Align::Start,
        236.,
    );
    if terminal {
        menu = menu
            .child(
                action(&ic::PENCIL_LINE, "重命名终端", false)
                    .key("terminal-rename")
                    .on_press(move |s: &mut State, tx: &mut Tx| begin_rename(s, id, tx)),
            )
            .child(
                action(&ic::COPY, "复制终端当前目录", false)
                    .key("copy-terminal-cwd")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        tx.copy(s.workbench.terminals[&id].cwd().display().to_string());
                    }),
            );
    } else if !s.workbench.browser.tabs.contains_key(&id) {
        menu = file_actions(menu, s, id);
    }
    menu = menu.child(
        action(
            &ic::ARROW_UP,
            if pinned {
                "取消固定"
            } else {
                "固定标签"
            },
            false,
        )
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.menu = None;
            kind.group(s).pin(id);
            mark_changed(s, tx);
            tx.scroll_into_view(format!("{}-tab-{id}", kind.prefix()));
        }),
    );
    let start = group.pinned;
    for (op, title, enabled) in [
        (
            Close::This,
            if terminal {
                "关闭终端并结束进程"
            } else {
                "关闭标签"
            },
            true,
        ),
        (
            Close::Others,
            "关闭其他标签",
            group.tabs.len() - start > usize::from(!pinned),
        ),
        (
            Close::Right,
            "关闭右侧标签",
            (index + 1).max(start) < group.tabs.len(),
        ),
        (Close::All, "关闭全部未固定标签", start < group.tabs.len()),
    ] {
        let mut entry = action(&ic::CLOSE, title, false).disabled(!enabled);
        if terminal {
            entry = entry.help("关闭终端会结束对应进程，批量关闭保留固定标签");
        }
        menu = menu.child(entry.on_press(move |s: &mut State, tx: &mut Tx| {
            s.menu = None;
            let group = kind.group(s);
            let targets: Vec<_> = match op {
                Close::This => vec![id],
                Close::Others => group.tabs[start..]
                    .iter()
                    .copied()
                    .filter(|&other| other != id)
                    .collect(),
                Close::Right => group.tabs[(index + 1).max(start)..].to_vec(),
                Close::All => group.tabs[start..].to_vec(),
            };
            if terminal && !matches!(op, Close::This) {
                crate::desktop::tray::close_terminals(s, targets, tx);
                return;
            }
            for tab in targets.into_iter().rev() {
                match kind {
                    Kind::Terminal => close(s, tab, tx),
                    Kind::File => reader::close(s, tab, tx),
                }
            }
        }));
    }
    menu
}

fn file_actions(mut menu: El, s: &State, id: u64) -> El {
    let path = s.workbench.reader.path(id);
    menu = menu.child(
        action(&ic::COPY, "复制文件路径", false)
            .key("copy-tab-path")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                tx.copy(s.workbench.reader.path(id).display().to_string());
            }),
    );
    let root = &s.current().workspace.project;
    if root.is_absolute()
        && let Some(base) = path
            .ancestors()
            .find(|dir| crate::sidebar::same_path(root, dir))
    {
        let relative = path.strip_prefix(base).unwrap().display().to_string();
        menu = menu.child(
            action(&ic::COPY, "复制相对路径", false)
                .key("copy-tab-relative")
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    tx.copy(relative.clone());
                }),
        );
    }
    menu.child(
        action(&ic::FOLDER, "在资源管理器中显示", false)
            .key("reveal-tab-file")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                if let Err(error) = tx.reveal_path(s.workbench.reader.path(id)) {
                    s.notices.report(error.to_string());
                }
            }),
    )
    .child(
        action(&ic::TERMINAL, "在文件所在目录新建终端", false)
            .key("terminal-at-file")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                let dir = s.workbench.reader.path(id).parent().unwrap().to_owned();
                new_terminal_in(s, dir, tx);
            }),
    )
}
