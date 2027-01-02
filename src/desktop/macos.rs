use crate::{State, composer, config::Tab, shell, update, workbench};
use rune::{App, Label, MenuItem};

pub(crate) fn menu(mut app: App<State>) -> App<State> {
    // Rune installs the standard Edit and Window commands, including their key equivalents.
    rune::set_labels(|label| {
        Some(
            match label {
                Label::Menu("File") => "文件",
                Label::Menu("Edit") => "编辑",
                Label::Menu("View") => "视图",
                Label::Menu("Window") => "窗口",
                Label::Menu("Help") => "帮助",
                Label::Cut => "剪切",
                Label::Copy => "复制",
                Label::Paste => "粘贴",
                Label::SelectAll => "全选",
                Label::Undo => "撤销",
                Label::Redo => "重做",
                Label::Minimize => "最小化",
                Label::Zoom => "缩放",
                Label::Close => "关闭",
                Label::BringAllToFront => "前置全部窗口",
                Label::About(_) => "关于 Ciel",
                Label::Services => "服务",
                Label::Hide(_) => "隐藏 Ciel",
                Label::HideOthers => "隐藏其他",
                Label::ShowAll => "显示全部",
                Label::Quit(_) => "退出 Ciel",
                _ => return None,
            }
            .into(),
        )
    });
    // Keep keyboard dispatch in Ciel so rebinding a command takes effect immediately.
    for item in [
        MenuItem::new("设置…", |s: &mut State, _| {
            if !s.settings {
                s.toggle_settings();
            }
        }),
        MenuItem::new("新聊天", State::new_here).menu("File"),
        MenuItem::new("无项目聊天", State::new_loose).menu("File"),
        MenuItem::new("打开项目…", shell::open_folder).menu("File"),
        MenuItem::new("快速打开文件…", composer::quick_open).menu("File"),
        MenuItem::new("恢复文件标签", workbench::reader::reopen).menu("File"),
        MenuItem::separator().menu("File"),
        MenuItem::new("重启 Codex 服务", super::tray::restart).menu("File"),
        MenuItem::new("终端工作区", workbench::toggle).menu("View"),
        MenuItem::new("新建终端", workbench::new_terminal).menu("View"),
        MenuItem::new("Agent 命令与后台进程", workbench::show_commands).menu("View"),
        MenuItem::separator().menu("View"),
        MenuItem::new("切换侧栏", |s: &mut State, _| s.toggle_sidebar()).menu("View"),
        MenuItem::new("壁纸与外观", |s: &mut State, _| {
            s.panel.tab = Tab::Appearance;
            if !s.settings {
                s.toggle_settings();
            }
        })
        .menu("View"),
        MenuItem::new("检查更新…", |s, _| update::open(s)).menu("Help"),
    ] {
        app = app.menu_item(item);
    }
    app
}
