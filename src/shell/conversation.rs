use super::*;

pub(super) fn conversation(s: &State, width: f32, height: f32, scale: f32) -> El {
    if let Some(page) = sidebar::task_page(s) {
        return page;
    }
    let c = s.current();
    let title = if s.stress {
        "渲染测试（10,000 条消息）".into()
    } else {
        c.title()
    };
    let mut header = row().w_full().h(45.).center_y().px(8.).gap(4.);
    if s.stress {
        header = header
            .child(
                icon_button(&ic::ARROW_LEFT, "返回对话").on_press(|s: &mut State| s.stress = false),
            )
            .child(label(title, 14., 580.));
    } else if s.nav.deleting(s.sessions.active) {
        header = header.child(
            label(title, 13., 540.)
                .key("chat-title")
                .px(9.)
                .shrink()
                .truncate(),
        );
    } else {
        header = header.children(sidebar::task_link(s)).child(
            button(title)
                .key("chat-title")
                .gap(6.)
                .shrink()
                .child(icon(&ic::CHEVRON_DOWN, 13.).color(muted()))
                .on_press(|s: &mut State| s.menu = Some(Menu::Title)),
        );
    }
    if c.history.cursor.is_some() && !s.stress {
        header = header.child(button("更早的消息").key("earlier").on_press(State::earlier));
    }
    if let Some(parent) = &c.meta.parent {
        let parent = parent.clone();
        header = header.child(
            icon_button(&ic::ARROW_LEFT, "返回父会话")
                .key("parent-thread")
                .on_press(move |s: &mut State| s.open_thread(&parent)),
        );
    }
    let project = sidebar::project_name(s, s.sessions.active);
    if c.meta.thread.is_none() && !s.stress {
        let name = if !project.is_empty() {
            project
        } else if c.workspace.loose {
            "选择项目".into()
        } else {
            c.workspace
                .project
                .file_name()
                .unwrap_or(c.workspace.project.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        header = header.child(
            row()
                .key("chat-project")
                .shrink()
                .min_w(0.)
                .h(28.)
                .px(8.)
                .gap(5.)
                .max_w(185.)
                .center_y()
                .radius(8.)
                .role("button")
                .focusable(true)
                .label("切换项目目录")
                .help(c.workspace.project.to_string_lossy().into_owned())
                .hover_fill(Color::WHITE.alpha(0.11))
                .press_scale(0.97)
                .motion(motion::SNAPPY)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    sidebar::pick_workspace(s, "chat-project", tx);
                })
                .child(icon(&ic::FOLDER, 13.).color(if c.workspace.loose {
                    muted()
                } else {
                    accent()
                }))
                .child(
                    label(name, 12.5, 520.)
                        .color(if c.workspace.loose {
                            muted()
                        } else {
                            Color::WHITE
                        })
                        .shrink()
                        .truncate(),
                )
                .child(icon(&ic::CHEVRON_DOWN, 11.).color(muted())),
        );
    } else if !project.is_empty() {
        header = header.child(
            label(project, 12., 500.)
                .key("chat-project")
                .color(muted())
                .max_w(165.)
                .shrink()
                .truncate()
                .help(c.workspace.project.to_string_lossy().into_owned()),
        );
    }
    if !c.workspace.branch.is_empty() {
        header = header.child(
            row()
                .key("chat-branch")
                .shrink()
                .min_w(0.)
                .gap(4.)
                .center_y()
                .child(icon(&ic::BRANCH, 14.).color(muted()))
                .child(
                    label(&c.workspace.branch, 12., 500.)
                        .max_w(125.)
                        .shrink()
                        .truncate()
                        .help(c.workspace.branch.clone()),
                ),
        );
    }
    header = header
        .child(el().grow(1.))
        .child(crate::git::header(s, width))
        .child(
            icon_button(&ic::MAGNIFYING_GLASS, "查找对话")
                .key("find-message")
                .on_press(crate::search::open),
        );
    if c.meta.thread.is_some() {
        header = header.child(
            icon_button(&ic::DOWNLOAD, "导出 Markdown")
                .key("export-thread")
                .on_press(|s: &mut State, tx: &mut Tx| sidebar::export(s, s.sessions.active, tx)),
        );
    }
    let body = col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .items_center()
        .child(timeline::view(s, width, height, scale))
        .child(
            col()
                .w_full()
                .max_w(width + 60.)
                .px(30.)
                .pt(8.)
                .pb(11.)
                .child(composer::view(s, height, scale)),
        );
    let mut main = surface(s).items_center().child(header).child(body);
    if s.search.local.finding {
        main = main.child(crate::search::bar(s));
    }
    if !s.stress && !c.history.prompts.is_empty() {
        main = main.child(crate::rail::view(s));
    }
    main
}
