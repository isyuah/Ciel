use super::*;

pub(super) fn titlebar(s: &State, cx: &mut Cx<State>) -> El {
    let insets = cx.chrome_insets();
    // Reserve room for the native caption buttons even at maximum UI zoom.
    let compact = cx.window_size().0 - insets.leading - insets.trailing < 540.;
    cx.caption_color(ink());
    let mut bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_HEIGHT)
        .pl(insets.leading + 6.)
        .pr(insets.trailing)
        .center_y()
        .window_drag()
        .child(
            icon_button(
                &ic::SIDEBAR,
                if s.sidebar_visible() {
                    "收起侧栏"
                } else {
                    "展开侧栏"
                },
            )
            .key("toggle-sidebar")
            .no_window_drag()
            .on_press(|s: &mut State| s.toggle_sidebar()),
        );
    if !is_solid() && !is_dark() {
        bar = bar.fill(glass_fill(0.32));
    }
    if !cfg!(target_os = "macos") {
        for (name, menu) in [
            ("文件", Menu::File),
            ("编辑", Menu::Edit),
            ("视图", Menu::View),
            ("帮助", Menu::Help),
        ] {
            bar = bar.child(
                button(name)
                    .key(format!("top-{menu:?}"))
                    .no_window_drag()
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if menu == Menu::Edit {
                            s.edit_target = tx.focused().map(str::to_owned);
                        }
                        s.menu = Some(menu);
                    }),
            );
        }
    }
    let (conn_text, conn_tone) = if s.rpc.ready {
        ("已连接", Tone::Success)
    } else if s.rpc.server.is_some() {
        ("连接中", Tone::Warning)
    } else {
        ("已断开", Tone::Danger)
    };
    let (conn_bg, conn_stroke, conn_ink) = conn_tone.colors();
    bar = bar.child(
        row()
            .key("top-Connection")
            .h(26.)
            .px(10.)
            .ml(4.)
            .gap(6.)
            .center_y()
            .radius(13.)
            .fill(conn_bg)
            .border(0.8, conn_stroke)
            .hover_fill(hover())
            .role("button")
            .focusable(true)
            .label(format!("Codex {conn_text}"))
            .press_scale(0.97)
            .motion(motion::SNAPPY)
            .no_window_drag()
            .on_press(|s: &mut State| s.menu = Some(Menu::Connection))
            .children((!compact).then(|| label("Codex", 12.5, 560.).key("connection-name")))
            .child(
                label(conn_text, 12., 520.)
                    .key("connection-state")
                    .color(conn_ink),
            ),
    );
    bar = bar.child(el().grow(1.));
    if !s.settings {
        bar = bar
            .child(
                icon_button(&ic::FOLDER, "项目文件树")
                    .key("project-tree")
                    .no_window_drag()
                    .on_press(crate::workbench::tree::open),
            )
            .child(
                icon_button(&ic::FILE_DOCUMENT, "文件预览")
                    .help(shortcut_help("文件预览", "Ctrl+P"))
                    .key("toggle-files")
                    .no_window_drag()
                    .on_press(crate::workbench::reader::toggle),
            );
        if s.prefs.browser.enabled {
            bar = bar.child(
                icon_button(&ic::GLOBE, "内置浏览器")
                    .key("toggle-browser")
                    .no_window_drag()
                    .on_press(crate::workbench::browser::toggle_panel),
            );
        }
        let jobs = crate::workbench::running_jobs(s);
        if jobs > 0 {
            bar = bar.child(
                badge(format!("后台 {jobs}"), Tone::Accent)
                    .key("active-jobs")
                    .no_window_drag()
                    .focusable(true)
                    .role("button")
                    .label(format!("查看当前会话的 {jobs} 个后台进程"))
                    .on_press(crate::workbench::show_commands),
            );
        }
        let active = s.workbench.open(s.sessions.active);
        bar = bar.child(
            icon_button(
                if active {
                    &ic::TERMINAL_ACTIVE
                } else {
                    &ic::TERMINAL
                },
                "切换终端工作区",
            )
            .help(shortcut_help("切换终端工作区", "Ctrl+`"))
            .key("toggle-terminal")
            .no_window_drag()
            .on_press(crate::workbench::toggle),
        );
    }
    if let Some(update) = crate::update::title(s, compact) {
        bar = bar.child(update).child(el().w(8.));
    }
    bar
}
