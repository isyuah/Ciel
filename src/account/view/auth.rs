use super::*;

pub(super) fn provider(s: &State) -> Option<El> {
    let name = active_provider(s)?;
    Some(
        section_card()
            .gap(6.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(label("CLI 模型供应商", 13., 590.))
                    .child(badge(name, Tone::Accent))
                    .child(el().grow(1.))
                    .child(badge("只读", Tone::Neutral)),
            )
            .child(detail(
                "当前对话模型由 Codex CLI 外部供应商配置接管；下方配额与 Token 统计对应本机官方 ChatGPT 账户。",
            )),
    )
}

pub(super) fn start_controls(s: &State) -> El {
    match &s.account.login {
        Login::Key(input) => key_entry(input),
        Login::Starting { cancel, .. } => row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(icon(&ic::REFRESH, 14.).color(Tone::Warning.ink()))
            .child(
                label(
                    if *cancel {
                        "正在取消登录…"
                    } else {
                        "正在启动官方授权…"
                    },
                    13.,
                    520.,
                )
                .grow(1.),
            )
            .child(secondary("取消").on_press(|s: &mut State| login::cancel(s))),
        Login::Waiting { url, code, .. } => authorization(s, url, code.as_deref()),
        Login::Idle if s.account.busy() => row()
            .w_full()
            .center_y()
            .gap(7.)
            .child(icon(&ic::REFRESH, 14.).color(Tone::Warning.ink()))
            .child(detail(if s.account.pending.contains_key(&Op::Logout) {
                "正在退出登录…"
            } else {
                "正在登录…"
            })),
        Login::Idle if logged(s) => account_actions(s),
        Login::Idle => login_methods(),
    }
}

fn key_entry(input: &rune::TextEdit) -> El {
    let entry = search(input, "account-key", "sk-… 输入 OpenAI API Key")
        .label("OpenAI API Key")
        .on_edit_opt(|s: &mut State| match &mut s.account.login {
            Login::Key(edit) => Some(edit),
            _ => None,
        })
        .on_input_key(|s: &mut State, event: &rune::KeyEvent, _| {
            if matches!(&s.account.login, Login::Key(edit) if edit.is_composing()) {
                return false;
            }
            if event.key == rune::Key::Enter {
                login::submit_key(s);
                true
            } else if event.key == rune::Key::Escape {
                s.account.login = Login::Idle;
                true
            } else {
                false
            }
        })
        .h(34.);
    row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(entry.grow(1.).shrink())
        .child(
            primary("登录")
                .key("account-key-submit")
                .on_press(|s: &mut State| login::submit_key(s)),
        )
        .child(ghost("取消").on_press(|s: &mut State| s.account.login = Login::Idle))
}

fn authorization(s: &State, url: &str, code: Option<&str>) -> El {
    if s.account.pending.contains_key(&Op::Cancel) {
        return detail("正在取消授权…");
    }
    if !login::official(url) {
        return danger("重试取消无效授权").on_press(login::cancel);
    }
    let link = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(badge(
            if code.is_some() {
                "设备码"
            } else {
                "浏览器授权"
            },
            Tone::Accent,
        ))
        .child(
            detail(if code.is_some() {
                "官方设备码登录已准备就绪"
            } else {
                "官方 ChatGPT 授权页已准备就绪"
            })
            .grow(1.)
            .shrink(),
        )
        .child(primary("重新打开").on_press(|s: &mut State, tx: &mut Tx| login::open(s, tx)))
        .child(ghost("取消授权").on_press(|s: &mut State| login::cancel(s)));
    let mut flow = col().w_full().gap(8.).child(link);
    if let Some(code) = code {
        let value = code.to_owned();
        flow = flow.child(
            inset(row())
                .w_full()
                .center()
                .gap(12.)
                .py(10.)
                .child(
                    label(code, 20., 660.)
                        .font(TextStyle::new(20., 660.).mono())
                        .selectable(true),
                )
                .child(secondary("复制设备码").key("copy-device-code").on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        tx.copy(value.clone());
                        s.toast("已复制设备码");
                    },
                )),
        );
    }
    flow
}

fn account_actions(s: &State) -> El {
    if s.account.confirm_logout {
        return row()
            .key("account-logout-confirm-bar")
            .w_full()
            .flex_wrap()
            .gap(7.)
            .center_y()
            .child(
                detail("确定要退出当前登录的账户吗？")
                    .key("account-logout-prompt")
                    .grow(1.)
                    .shrink(),
            )
            .child(
                ghost("取消")
                    .key("account-logout-cancel")
                    .on_press(|s: &mut State| s.account.confirm_logout = false),
            )
            .child(
                danger("确认退出登录")
                    .key("account-logout-confirm")
                    .on_press(|s: &mut State| {
                        s.account.confirm_logout = false;
                        login::start(s, Op::Logout, Value::Null);
                    }),
            );
    }
    let mut actions = row()
        .key("account-actions-bar")
        .w_full()
        .flex_wrap()
        .gap(7.)
        .center_y();
    if s.account
        .sessions
        .as_ref()
        .is_some_and(|list| list.supports_chatgpt_account_switching)
    {
        actions = actions.child(secondary("添加账户").key("account-add").on_press(
            |s: &mut State| {
                s.account.confirm_logout = false;
                login::start(s, Op::Add, json!({"switchToAddedAccount":true}));
            },
        ));
    }
    actions.child(
        danger("退出登录")
            .key("account-logout")
            .on_press(|s: &mut State| s.account.confirm_logout = true),
    )
}

fn login_methods() -> El {
    row()
        .w_full()
        .flex_wrap()
        .gap(7.)
        .child(
            primary("ChatGPT 登录")
                .key("account-login-chatgpt")
                .on_press(|s: &mut State| login::start(s, Op::Start, json!({"type":"chatgpt"}))),
        )
        .child(
            secondary("设备码登录")
                .key("account-login-device")
                .on_press(|s: &mut State| {
                    login::start(s, Op::Start, json!({"type":"chatgptDeviceCode"}))
                }),
        )
        .child(
            secondary("API Key 登录")
                .key("account-login-key")
                .on_press(login::edit_key),
        )
}
