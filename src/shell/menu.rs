use super::*;
use crate::history_actions::HistoryAction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Menu {
    Browser,
    WebPage(u64),
    Terminal(u64),
    File,
    Edit,
    View,
    Help,
    Connection,
    User,
    Title,
    Revert(usize),
    Resend(usize, u64),
    Rename,
    Sidebar,
    Activity,
    ProjectBrowser,
    Hub,
    Git,
    Tree,
    GlobalSearch,
    Export(crate::ChatId),
    Permission,
    Context,
    Model,
    Commands,
    Palette,
    Workbench(crate::workbench::TabMenu),
    QuickOpen,
    Files,
    Skills,
    Font(usize),
    Setting(usize),
    EditSetting(usize),
    Nickname,
    Tab,
}
pub fn open_folder(s: &mut State, tx: &mut Tx) {
    s.menu = None;
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, tx| match answer {
            Ok(Some(dir)) => sidebar::open(s, dir, tx),
            Err(error) => s.notices.report(error.to_string()),
            Ok(None) => (),
        },
    );
}

fn menu_item(symbol: &'static rune::Icon, title: &str, selected: bool, keys: Option<&str>) -> El {
    let mut item = action(symbol, title, selected);
    if let Some(keys) = keys {
        item = item.child(el().grow(1.)).child(keycap(keys));
    }
    item
}

fn top_menu(s: &State, m: Menu) -> El {
    let width = match m {
        Menu::File | Menu::View => 260.,
        _ => 224.,
    };
    let mut panel = popup(&format!("top-{m:?}"), Side::Bottom, Align::Start, width);
    match m {
        Menu::Connection => {
            panel = panel
                .child(
                    menu_item(&ic::RESET, "重启 Codex 服务", false, None)
                        .on_press(crate::desktop::tray::restart),
                )
                .child(
                    menu_item(&ic::REFRESH, "刷新会话列表", false, None)
                        .disabled(!s.rpc.ready || s.sessions.loading)
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            s.sessions.cursor = None;
                            s.threads();
                        }),
                );
        }
        Menu::File => {
            panel = panel
                .child(
                    menu_item(&ic::NEW_SESSION, "新聊天", false, Some("Ctrl+N"))
                        .on_press(State::new_here),
                )
                .child(
                    menu_item(&ic::NEW_SESSION, "无项目聊天", false, Some("Ctrl+Shift+N"))
                        .on_press(State::new_loose),
                )
                .child(
                    menu_item(&ic::OPEN_FILE, "快速打开文件…", false, Some("Ctrl+P"))
                        .on_press(composer::quick_open),
                )
                .child(
                    menu_item(
                        &ic::ARROW_UNDO_DOWN,
                        "恢复文件标签",
                        false,
                        Some("Ctrl+Shift+T"),
                    )
                    .on_press(crate::workbench::reader::reopen),
                )
                .child(
                    menu_item(&ic::FOLDER, "打开项目…", false, Some("Ctrl+O"))
                        .on_press(open_folder),
                )
                .child(divider())
                .child(
                    menu_item(&ic::RESET, "重启 Codex 服务", false, None)
                        .on_press(crate::desktop::tray::restart),
                )
                .child(
                    menu_item(&ic::SETTINGS_GEAR, "设置", false, Some("Ctrl+,"))
                        .key("file-settings")
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        }),
                )
                .child(divider())
                .child(
                    menu_item(&ic::CLOSE, "关闭窗口", false, None)
                        .on_press(crate::desktop::tray::close),
                );
        }
        Menu::Edit => {
            let items: [(&'static rune::Icon, &str, &str); 5] = [
                (&ic::OUTLINE_UNDO, "撤销", "Ctrl+Z"),
                (&ic::OUTLINE_ROTATE_CLOCKWISE, "重做", "Ctrl+Y"),
                (&ic::COPY, "复制", "Ctrl+C"),
                (&ic::OUTLINE_TEXT, "粘贴", "Ctrl+V"),
                (&ic::CHECKLIST, "全选", "Ctrl+A"),
            ];
            for (i, (symbol, name, keys)) in items.into_iter().enumerate() {
                if i == 2 {
                    panel = panel.child(divider());
                }
                panel = panel.child(menu_item(symbol, name, false, Some(keys)).on_press(
                    move |s: &mut State, tx: &mut Tx| crate::app::shortcuts::edit(s, i, tx),
                ));
            }
        }
        Menu::View => {
            panel = panel
                .child(
                    menu_item(
                        &ic::TERMINAL,
                        "终端工作区",
                        s.workbench.open(s.sessions.active),
                        Some("Ctrl+`"),
                    )
                    .on_press(crate::workbench::toggle),
                )
                .child(
                    menu_item(&ic::PLUS, "新建终端", false, Some("Ctrl+Shift+`"))
                        .on_press(crate::workbench::new_terminal),
                )
                .child(
                    menu_item(&ic::CONSOLE, "Agent 命令与后台进程", false, None)
                        .on_press(crate::workbench::show_commands),
                )
                .child(divider())
                .child(
                    menu_item(&ic::SIDEBAR, "切换侧栏", false, Some("Ctrl+B")).on_press(
                        |s: &mut State| {
                            s.toggle_sidebar();
                            s.menu = None;
                        },
                    ),
                )
                .child(
                    menu_item(&ic::PHOTO, "壁纸与外观", false, None)
                        .key("appearance")
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            s.panel.tab = Tab::Appearance;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        }),
                )
        }
        _ => {
            panel = panel
                .child(
                    row()
                        .w_full()
                        .px(10.)
                        .py(8.)
                        .center_y()
                        .gap(6.)
                        .child(label("Ciel", 14., 600.))
                        .child(badge(env!("CARGO_PKG_VERSION"), Tone::Neutral)),
                )
                .child(divider())
                .child(
                    menu_item(&ic::REFRESH, "检查更新", false, None).on_press(crate::update::open),
                )
        }
    }
    panel
}
fn title_menu(s: &State) -> El {
    let c = s.current();
    let mut menu = popup("chat-title", Side::Bottom, Align::Start, 248.);
    if c.meta.thread.is_some() {
        let pinned = sidebar::pinned(s, s.sessions.active);
        menu = menu
            .child(
                action(
                    &ic::STATUS,
                    if pinned {
                        "取消置顶"
                    } else {
                        "置顶对话"
                    },
                    false,
                )
                .on_press(|s: &mut State| {
                    sidebar::toggle_pin(s, s.sessions.active);
                    s.menu = None;
                }),
            )
            .child(action(&ic::PENCIL_LINE, "重命名", false).on_press(State::start_rename))
            .child(
                action(&ic::FOLDER, "项目与会话操作", false)
                    .on_press(|s: &mut State| sidebar::context(s, s.sessions.active)),
            )
            .child(action(&ic::COLLAPSE, "压缩上下文", false).on_press(State::compact));
        if let Some(&last) = c.history.prompts.last() {
            menu = menu
                .child(
                    action(&ic::BRANCH, "创建会话分支", false)
                        .key("fork-thread")
                        .on_press(move |s: &mut State| {
                            s.change_history(HistoryAction::ForkAt(last))
                        }),
                )
                .child(
                    action(&ic::RESET, "撤销上一轮…", false)
                        .key("undo-turn")
                        .on_press(move |s: &mut State| s.confirm_revert(last)),
                );
        }
    }
    if c.meta.thread.is_none() {
        menu = menu.child(
            action(&ic::FOLDER, "切换项目目录…", false)
                .key("switch-project")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    sidebar::pick_workspace(s, "chat-title", tx)
                }),
        );
    }
    menu.child(action(&ic::FOLDER_ADD_LEFT, "选择项目并新建对话", false).on_press(open_folder))
        .child(action(&ic::NEW_SESSION, "新建无项目对话", false).on_press(
            |s: &mut State, tx: &mut Tx| {
                s.new_in(
                    std::env::home_dir().unwrap_or_else(|| s.current().workspace.project.clone()),
                    crate::chat::WorkspaceKind::Loose,
                    tx,
                )
            },
        ))
}
fn rename(s: &mut State) {
    if !s.rename.is_composing() && !s.rename.text.trim().is_empty() {
        s.menu = None;
        s.chat_request(
            Request::Name,
            serde_json::json!({"threadId":s.current().meta.thread,"name":s.rename.text.trim()}),
        );
    }
}
pub(super) fn overlay(s: &State, m: Menu, reduce: bool, window: (f32, f32)) -> El {
    match m {
        Menu::File | Menu::Edit | Menu::View | Menu::Help | Menu::Connection => top_menu(s, m),
        Menu::Title => title_menu(s),
        Menu::Terminal(id) => crate::terminal::context_menu(s, id),
        Menu::WebPage(id) => crate::workbench::browser::context_menu(s, id),
        Menu::Browser => crate::workbench::browser::menu(s),
        Menu::Resend(i, generation) => crate::history_actions::confirm_resend(s, i, generation),
        Menu::Revert(i) => crate::history_actions::confirm(s, i),
        Menu::Rename => popup("chat-title", Side::Bottom, Align::Start, 300.)
            .padding(12.)
            .gap(10.)
            .child(label("重命名对话", 14., 600.))
            .child(
                search(&s.rename, "rename", "对话标题")
                    .on_edit(|s: &mut State| &mut s.rename)
                    .on_submit(|s: &mut State, _: &mut Tx| rename(s)),
            )
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(6.)
                    .child(ghost("取消").on_press(|s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        tx.focus("prompt", false);
                    }))
                    .child(primary("保存").on_press(rename)),
            ),
        Menu::User | Menu::Sidebar => sidebar::menu(s, m),
        Menu::Activity => sidebar::activity_panel(s),
        Menu::ProjectBrowser => sidebar::flyout(s, window),
        Menu::Tree => crate::workbench::tree::view(s, window.0),
        Menu::Git => crate::git::view(s, window.0),
        Menu::Hub => crate::hub::view(s),
        Menu::Export(id) => crate::sidebar::export_options(s, id),
        Menu::GlobalSearch => crate::search::global(s),
        Menu::Context => crate::tooltip::context(s).panel().hit(),
        Menu::Model => crate::picker::view(s, reduce),
        Menu::Palette => crate::palette::view(s, window.1),
        Menu::Workbench(menu) => crate::workbench::tab_menu(s, menu),
        Menu::QuickOpen | Menu::Permission | Menu::Commands | Menu::Files | Menu::Skills => {
            composer::menu(s, m)
        }
        _ => settings::menu(s, m),
    }
}
