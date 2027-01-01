use super::*;

#[derive(Clone, Copy)]
pub(crate) enum TabCommand {
    Select(Kind, u64),
    Dock(Kind),
    Maximize(Kind),
    Rename,
    Find,
}

impl TabCommand {
    pub(crate) fn run(self, s: &mut State, tx: &mut Tx) {
        // A tab may have closed in the background since the palette opened.
        let chat = s.sessions.active;
        if !s.workbench.panels.contains_key(&chat) {
            return;
        }
        match self {
            Self::Select(kind, id) => {
                if kind.group(s).tabs.contains(&id) {
                    kind.select(s, id, tx);
                }
            }
            Self::Dock(kind) => kind.change_dock(s, tx),
            Self::Maximize(kind) => {
                if kind.group(s).open {
                    kind.maximize(s, tx);
                }
            }
            Self::Rename => {
                if let Some(id) = s.workbench.active(chat) {
                    menu::begin_rename(s, id, tx);
                }
            }
            Self::Find => {
                if let Some(target) = find::active(s) {
                    target.open(s, tx);
                }
            }
        }
    }
}

pub(crate) fn tab_commands(
    s: &State,
    mut add: impl FnMut(TabCommand, &'static rune::Icon, &str, &str, &str),
) {
    let chat = s.sessions.active;
    let Some(panel) = s.workbench.panels.get(&chat) else {
        return;
    };
    if let Some(target) = find::active(s) {
        let title = match target {
            find::Target::Terminal(_) => "查找终端输出",
            find::Target::Command(_) => "查找 Agent 命令输出",
        };
        add(
            TabCommand::Find,
            &ic::MAGNIFYING_GLASS,
            title,
            "Ctrl+F",
            "find output 搜索",
        );
    }
    if s.workbench.active(chat).is_some() {
        add(
            TabCommand::Rename,
            &ic::PENCIL_LINE,
            "重命名终端标签",
            "",
            "rename terminal tab",
        );
    }
    for (kind, name, group, visible) in [
        (Kind::Terminal, "终端", &panel.term, s.workbench.open(chat)),
        (
            Kind::File,
            "预览",
            &panel.files,
            reader::active(s).is_some(),
        ),
    ] {
        if visible {
            let (icon, verb) = if group.maximized {
                (&ic::COLLAPSE, "还原")
            } else {
                (&ic::OUTLINE_MAXIMIZE, "最大化")
            };
            add(
                TabCommand::Maximize(kind),
                icon,
                &format!("{verb}{name}面板"),
                "",
                "workspace maximize restore 工作区",
            );
            let (icon, side) = if s.prefs.workbench.right == (kind == Kind::Terminal) {
                (&ic::LAYOUT_BOTTOM, "底部")
            } else {
                (&ic::LAYOUT_RIGHT, "右侧")
            };
            add(
                TabCommand::Dock(kind),
                icon,
                &format!("将{name}面板停靠到{side}"),
                "",
                "workspace dock 工作区",
            );
        }
        for &id in &group.tabs {
            let (title, path, icon, closing) = describe(s, kind, id);
            if closing {
                continue;
            }
            let label = if s.workbench.browser.tabs.contains_key(&id) {
                "网页"
            } else if kind == Kind::File {
                "文件"
            } else {
                "终端"
            };
            add(
                TabCommand::Select(kind, id),
                icon,
                &format!("切换到{label}  {title}"),
                &path,
                "switch tab 标签",
            );
        }
    }
}
