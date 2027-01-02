use super::*;
use crate::history_actions::HistoryAction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Menu {
    Browser,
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
    GlobalSearch,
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

fn top_menu(s: &State, m: Menu) -> El {
    let mut panel = popup(&format!("top-{m:?}"), Side::Bottom, Align::Start, 205.);
    match m {
        Menu::Connection => {
            panel = panel
                .child(
                    action(&ic::RESET, "重启 Codex 服务", false)
                        .on_press(crate::desktop::tray::restart),
                )
                .child(
                    action(&ic::REFRESH, "刷新会话列表", false)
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
                    action(&ic::NEW_SESSION, "新聊天     Ctrl+N", false).on_press(State::new_here),
                )
                .child(
                    action(&ic::NEW_SESSION, "无项目聊天     Ctrl+Shift+N", false)
                        .on_press(State::new_loose),
                )
                .child(
                    action(&ic::OPEN_FILE, "快速打开文件…     Ctrl+P", false)
                        .on_press(composer::quick_open),
                )
                .child(
                    action(&ic::ARROW_UNDO_DOWN, "恢复文件标签     Ctrl+Shift+T", false)
                        .on_press(crate::workbench::reader::reopen),
                )
                .child(action(&ic::FOLDER, "打开项目…     Ctrl+O", false).on_press(open_folder))
                .child(
                    action(&ic::RESET, "重启 Codex 服务", false)
                        .on_press(crate::desktop::tray::restart),
                )
                .child(
                    action(&ic::SETTINGS_GEAR, "设置     Ctrl+,", false).on_press(
                        |s: &mut State| {
                            s.menu = None;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        },
                    ),
                )
                .child(action(&ic::CLOSE, "关闭窗口", false).on_press(crate::desktop::tray::close));
        }
        Menu::Edit => {
            for (i, name) in [
                "撤销     Ctrl+Z",
                "重做     Ctrl+Y",
                "复制     Ctrl+C",
                "粘贴     Ctrl+V",
                "全选     Ctrl+A",
            ]
            .into_iter()
            .enumerate()
            {
                panel = panel.child(button(name).on_press(move |s: &mut State, tx: &mut Tx| {
                    crate::app::shortcuts::edit(s, i, tx)
                }));
            }
        }
        Menu::View => {
            panel = panel
                .child(
                    action(
                        &ic::TERMINAL,
                        "终端工作区     Ctrl+`",
                        s.workbench.open(s.sessions.active),
                    )
                    .on_press(crate::workbench::toggle),
                )
                .child(
                    action(&ic::PLUS, "新建终端     Ctrl+Shift+`", false)
                        .on_press(crate::workbench::new_terminal),
                )
                .child(
                    action(&ic::CONSOLE, "Agent 命令与后台进程", false)
                        .on_press(crate::workbench::show_commands),
                )
                .child(action(&ic::SIDEBAR, "切换侧栏     Ctrl+B", false).on_press(
                    |s: &mut State| {
                        s.toggle_sidebar();
                        s.menu = None;
                    },
                ))
                .child(
                    action(&ic::PHOTO, "壁纸与外观", false)
                        .key("appearance")
                        .on_press(|s: &mut State| {
                            s.menu = None;
                            s.panel.tab = Tab::Appearance;
                            if !s.settings {
                                s.toggle_settings();
                            }
                        }),
                )
                .child(
                    action(&ic::FLASK, "渲染测试", s.stress)
                        .key("stress")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            if s.settings {
                                s.toggle_settings();
                            }
                            s.menu = None;
                            s.stress = !s.stress;
                            tx.scroll_to_bottom_instant("timeline");
                        }),
                )
        }
        _ => {
            panel = panel
                .child(label(concat!("Ciel   ", env!("CARGO_PKG_VERSION")), 14., 580.).padding(10.))
                .child(action(&ic::REFRESH, "检查更新", false).on_press(crate::update::open))
                .child(action(&ic::HELP, "Codex 文档", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        if let Err(e) = tx.open_url("https://developers.openai.com/codex/") {
                            s.notices.report(e.to_string());
                        }
                    },
                ))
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
        Menu::Browser => crate::workbench::browser::menu(s),
        Menu::Resend(i, generation) => crate::history_actions::confirm_resend(s, i, generation),
        Menu::Revert(i) => crate::history_actions::confirm(s, i),
        Menu::Rename => popup("chat-title", Side::Bottom, Align::Start, 290.)
            .child(
                search(&s.rename, "rename", "对话标题")
                    .on_edit(|s: &mut State| &mut s.rename)
                    .on_submit(|s: &mut State, _: &mut Tx| rename(s)),
            )
            .child(button("保存").on_press(rename)),
        Menu::User | Menu::Sidebar => sidebar::menu(s, m),
        Menu::Activity => sidebar::activity_panel(s),
        Menu::ProjectBrowser => sidebar::flyout(s, window),
        Menu::Git => crate::git::view(s, window.0),
        Menu::Hub => crate::hub::view(s),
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
