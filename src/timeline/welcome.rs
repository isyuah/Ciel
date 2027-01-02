use super::*;

const CODEX_INSTALL_URL: &str = "https://developers.openai.com/codex/";

fn open_general_settings(s: &mut State, tx: &mut Tx) {
    if !s.settings {
        s.toggle_settings();
    }
    s.tab(crate::config::Tab::General, tx);
}

fn connection_card(s: &State, max_w: f32) -> El {
    let connecting = s.rpc.server.is_some();
    let (status_badge, status_tone, headline, body) = if connecting {
        (
            "连接中",
            ui::Tone::Accent,
            "正在连接 Codex 服务…",
            "首次启动 Codex 可能需要几秒钟，连接完成后即可开始对话。".to_owned(),
        )
    } else {
        (
            "未连接",
            ui::Tone::Danger,
            "未能启动 Codex 服务",
            format!(
                "当前可执行路径为「{}」。请确认已安装 Codex CLI，或在通用设置中指定正确路径。",
                s.prefs.codex
            ),
        )
    };
    let reconnect = if connecting {
        ui::secondary("重新连接")
    } else {
        ui::primary("重新连接")
    }
    .key("welcome-reconnect")
    .on_press(|s: &mut State, tx: &mut Tx| crate::desktop::tray::restart(s, tx));
    let mut actions = row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(8.)
        .child(reconnect)
        .child(
            ui::secondary("设置 Codex 路径")
                .key("welcome-codex-settings")
                .on_press(open_general_settings),
        );
    if !connecting {
        actions = actions.child(
            ui::ghost("安装 Codex CLI")
                .key("welcome-install-codex")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if let Err(e) = tx.open_url(CODEX_INSTALL_URL) {
                        s.notices.report(e.to_string());
                    }
                }),
        );
    }
    ui::section_card()
        .key("welcome-connection")
        .w_full()
        .max_w(max_w)
        .gap(10.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(ui::badge(status_badge, status_tone))
                .child(ui::label(headline, 14., 590.).shrink().wrap_anywhere()),
        )
        .child(
            ui::label(body, 12.5, 450.)
                .color(ui::muted())
                .wrap_anywhere(),
        )
        .child(actions)
}

fn login_card(max_w: f32) -> El {
    ui::section_card()
        .key("welcome-login")
        .w_full()
        .max_w(max_w)
        .gap(10.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(ui::badge("尚未登录", ui::Tone::Warning))
                .child(ui::label("登录账户以开始对话", 14., 590.).shrink()),
        )
        .child(
            ui::label(
                "支持使用官方 ChatGPT 账户（含设备码授权）或 OpenAI API Key 登录。",
                12.5,
                450.,
            )
            .color(ui::muted())
            .wrap_anywhere(),
        )
        .child(
            row().w_full().center_y().gap(8.).child(
                ui::primary("前往账户登录（ChatGPT / API Key）")
                    .key("welcome-open-account")
                    .on_press(|s: &mut State| s.open_account()),
            ),
        )
}

fn starter_prompts(loose: bool) -> &'static [(&'static str, &'static str, &'static str)] {
    if loose {
        &[
            (
                "规划任务",
                "请帮我拟定实施计划，目标是：",
                "welcome-start-plan",
            ),
            (
                "拆解问题",
                "请帮我分析以下问题并给出可行方案：",
                "welcome-start-analyze",
            ),
            (
                "编写脚本",
                "请帮我编写一个脚本，需求如下：",
                "welcome-start-script",
            ),
        ]
    } else {
        &[
            (
                "了解项目",
                "请介绍这个项目的结构、入口和主要模块。",
                "welcome-start-explore",
            ),
            (
                "审查改动",
                "请审查当前工作区的改动，重点检查潜在缺陷和缺失的测试。",
                "welcome-start-review",
            ),
            (
                "规划任务",
                "请帮我拟定实施计划，目标是：",
                "welcome-start-plan",
            ),
        ]
    }
}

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
    let card_width = (width - 24.).clamp(280., 520.);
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
        welcome = welcome.child(
            ui::secondary("重新加载")
                .key("welcome-reload")
                .on_press(State::earlier),
        );
    }
    if !s.rpc.ready && !rune::is_headless() && !s.stress {
        welcome = welcome.child(connection_card(s, card_width));
    }
    if !c.history.loading && !c.busy() && c.meta.thread.is_none() && !s.stress {
        if s.rpc.ready && s.account.needs_login(&s.config) {
            welcome = welcome.child(login_card(card_width));
        }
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
        for &(name, prompt, key) in starter_prompts(c.workspace.loose) {
            starts = starts.child(
                ui::secondary(name)
                    .key(key)
                    .h(32.)
                    .px(13.)
                    .focusable(true)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        let draft = &mut s.sessions.current_mut().input.draft;
                        if draft.text.text.is_empty() {
                            draft.text.insert(prompt);
                            s.save_draft(s.sessions.active);
                        } else {
                            s.toast("输入框已有内容，请先清空或直接编辑");
                        }
                        tx.focus("prompt", false);
                    }),
            );
        }
        welcome = welcome.child(location.key("welcome-location"));
        if height >= 335. {
            welcome = welcome.child(starts.key("welcome-actions"));
        }
    }
    welcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Tab;
    use serde_json::json;

    #[test]
    fn loose_workspace_hides_project_starters_and_non_empty_draft_toasts() {
        let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
        rt.state.sessions.current_mut().workspace.loose = true;
        rt.frame(0.);
        assert!(rt.find("welcome-start-explore").is_none());
        assert!(rt.find("welcome-start-review").is_none());
        assert!(rt.find("welcome-start-plan").is_some());

        rt.click("welcome-start-plan");
        assert_eq!(
            rt.state.current().input.draft.text.text,
            "请帮我拟定实施计划，目标是："
        );

        rt.click("welcome-start-analyze");
        assert_eq!(
            rt.state.current().input.draft.text.text,
            "请帮我拟定实施计划，目标是："
        );
        assert_eq!(
            rt.state
                .notices
                .toast
                .as_ref()
                .map(|(message, _)| message.as_str()),
            Some("输入框已有内容，请先清空或直接编辑")
        );

        rt.update(|s, _| s.sessions.current_mut().workspace.loose = false);
        rt.frame(0.);
        assert!(rt.find("welcome-start-explore").is_some());
        assert!(rt.find("welcome-start-review").is_some());
    }

    #[test]
    fn login_onboarding_only_shows_after_confirmed_unauthenticated_read() {
        let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
        let requests = crate::test_support::connect(&mut rt.state);
        rt.frame(0.);
        // Still unset / not fetched yet -> must not show login onboarding card.
        assert!(rt.find("welcome-login").is_none());

        requests.try_iter().for_each(drop);
        rt.update(|s, _| crate::account::ready(s));
        let read_req = requests.try_recv().unwrap();
        assert_eq!(read_req["method"], "account/read");
        let sessions_req = requests.try_recv().unwrap();
        assert_eq!(sessions_req["method"], "accountSession/list");
        rt.update(|s, _| {
            s.receive(
                json!({"id": read_req["id"], "result": {"account": null, "requiresOpenaiAuth": true}}),
            )
            .unwrap();
        });
        rt.frame(0.);
        // Still waiting for accountSession/list -> must not show yet.
        assert!(!rt.state.account.needs_login(&rt.state.config));
        assert!(rt.find("welcome-login").is_none());

        rt.update(|s, _| {
            s.receive(
                json!({"id": sessions_req["id"], "result": {"supportsChatgptAccountSwitching": false, "sessions": []}}),
            )
            .unwrap();
        });
        assert!(rt.state.account.needs_login(&rt.state.config));
        rt.frame(0.);
        assert!(rt.find("welcome-login").is_some());
        assert!(rt.find("welcome-open-account").is_some());

        rt.click("welcome-open-account");
        assert!(rt.state.settings);
        assert_eq!(rt.state.panel.tab, Tab::Account);
    }

    #[test]
    fn connection_card_opens_general_settings() {
        let mut rt = rune::Runtime::new(
            State::new(),
            |s, _| connection_card(s, 520.),
            (640., 300.),
            rune::Env::new(true, 1.),
        );
        rt.frame(0.);
        assert!(rt.find("welcome-reconnect").is_some());
        assert!(rt.find("welcome-install-codex").is_some());
        rt.click("welcome-codex-settings");
        assert!(rt.state.settings);
        assert_eq!(rt.state.panel.tab, Tab::General);
    }
}
