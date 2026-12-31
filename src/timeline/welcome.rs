use super::*;

pub(super) fn view(s: &State, width: f32, height: f32) -> El {
    let c = s.current();
    let title = if c.history.loading {
        "正在加载对话…"
    } else if c.busy() {
        "正在思考…"
    } else if c.turn_state.failed && c.turn_state.issue.is_none() {
        "加载失败"
    } else {
        "今天想做点什么？"
    };
    let compact = height < 455.;
    let mut welcome = col()
        .w_full()
        .max_w(width + 60.)
        .px(30.)
        .grow(1.)
        .shrink()
        .min_h(0.)
        .clip_rounded(0.)
        .center()
        .gap(if compact { 8. } else { 15. });
    if !compact {
        welcome = welcome.child(ui::brand(s, 72.).key("welcome-brand"));
    }
    welcome =
        welcome.child(ui::label(title, if compact { 19. } else { 26. }, 580.).key("welcome-title"));
    if c.turn_state.failed && c.turn_state.issue.is_none() && c.meta.thread.is_some() {
        welcome = welcome.child(ui::button("重新加载").on_press(State::earlier));
    }
    if !c.history.loading && !c.busy() && c.meta.thread.is_none() && !s.stress {
        let cwd = c.workspace.project.to_string_lossy();
        let project = crate::sidebar::project_name(s, s.sessions.active);
        let mut trigger = row()
            .key("welcome-project")
            .h(34.)
            .px(12.)
            .gap(7.)
            .max_w((width - 24.).clamp(260., 480.))
            .center_y()
            .radius(10.)
            .role("button")
            .focusable(true)
            .label("切换项目目录")
            .help(format!("点击切换项目目录（{cwd}）"))
            .fill(Color::WHITE.alpha(0.06))
            .border_gradient(1., Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.05))
            .hover_fill(Color::WHITE.alpha(0.12))
            .press_scale(0.98)
            .motion(rune::tok::motion::SNAPPY)
            .on_press(|s: &mut State, tx: &mut Tx| {
                crate::sidebar::pick_workspace(s, "welcome-project", tx);
            })
            .child(rune::icon(&ic::FOLDER, 14.).color(if c.workspace.loose {
                ui::muted()
            } else {
                ui::accent()
            }));
        if !c.workspace.loose && !project.is_empty() {
            trigger = trigger
                .child(ui::label(project, 13., 580.).shrink().truncate())
                .child(
                    ui::label(cwd.as_ref(), 12., 460.)
                        .color(ui::muted())
                        .shrink()
                        .truncate(),
                );
        } else {
            trigger = trigger.child(
                ui::label(cwd.as_ref(), 13., 500.)
                    .color(ui::muted())
                    .shrink()
                    .truncate(),
            );
            if c.workspace.loose {
                trigger = trigger.child(ui::badge("未选项目", ui::Tone::Neutral).h(19.).px(6.));
            }
        }
        trigger = trigger.child(rune::icon(&ic::CHEVRON_DOWN, 12.).color(ui::muted()));
        let mut location = row().center_y().gap(8.).child(trigger);
        if !c.workspace.branch.is_empty() {
            location = location
                .child(rune::icon(&ic::BRANCH, 14.).color(ui::muted()))
                .child(ui::label(&c.workspace.branch, 13., 530.).color(ui::muted()));
        }
        let mut starts = row().center_y().gap(8.);
        for (name, prompt) in [
            ("了解项目", "请介绍这个项目的结构、入口和主要模块。"),
            (
                "审查改动",
                "请审查当前工作区的改动，重点检查潜在缺陷和缺失的测试。",
            ),
            ("规划任务", "请帮我拟定实施计划，目标是"),
        ] {
            starts = starts.child(ui::secondary(name).h(32.).px(13.).focusable(true).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    let draft = &mut s.sessions.current_mut().input.draft;
                    if draft.text.text.is_empty() {
                        draft.text.insert(prompt);
                        s.save_draft(s.sessions.active);
                    }
                    tx.focus("prompt", false);
                },
            ));
        }
        welcome = welcome.child(location.key("welcome-location"));
        if height >= 335. {
            welcome = welcome.child(starts.key("welcome-actions"));
        }
    }
    welcome
}
