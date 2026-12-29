use super::{
    Identity, Op, State,
    login::{self, Login, Session},
};
use crate::ui::*;
use rune::{Color, El, TextStyle, Tx, col, el, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

fn plan_name(value: &str) -> &str {
    match value {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro",
        "prolite" => "Pro Lite",
        "promax" => "Pro Max",
        "team" => "Team",
        "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => {
            "Business"
        }
        "enterprise" | "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => {
            "Enterprise"
        }
        "edu" | "edu_plus" | "edu_pro" => "Education",
        "sci" | "sci_plus" => "Science",
        "unknown" => "未知套餐",
        "hc_consumption" => "用量计费",
        "law" => "法律",
        "finserv" => "金融服务",
        _ => value,
    }
}
fn logged(s: &State) -> bool {
    s.account
        .profile
        .as_ref()
        .is_some_and(|p| p.account.is_some())
}
fn identity(s: &State) -> String {
    if !s.rpc.ready {
        return "Codex 未连接".into();
    }
    let Some(profile) = &s.account.profile else {
        return if s.account.errors.contains_key(&Op::Read) {
            "账户状态未知"
        } else {
            "账户状态正在同步"
        }
        .into();
    };
    match &profile.account {
        None if profile.requires_openai_auth => "需要 OpenAI 登录".into(),
        None => "未登录".into(),
        Some(Identity::Chatgpt {
            email,
            plan_type,
            workspace_name,
        }) => {
            let who = email.as_deref().unwrap_or("ChatGPT 账户");
            let tier = plan_name(plan_type);
            match workspace_name.as_deref().filter(|name| !name.is_empty()) {
                Some(workspace) => format!("{who} · {tier} · {workspace}"),
                None => format!("{who} · {tier}"),
            }
        }
        Some(Identity::ApiKey) => "OpenAI API Key".into(),
        Some(Identity::Bedrock) => "Amazon Bedrock".into(),
        Some(Identity::Gcp) => "Google Cloud".into(),
    }
}
pub fn summary(s: &State) -> String {
    let mut title = identity(s);
    if let Some(quota) = &s.account.quota {
        let bucket = &quota.buckets[&quota.default_id];
        if let Some(reason) = bucket.blocked() {
            title.push_str(" · ");
            title.push_str(reason);
        } else if quota.allowed == Some(false) {
            title.push_str(" · 用量受限");
        }
        for (window, name) in [(&bucket.primary, "当前"), (&bucket.secondary, "长期")] {
            if let Some(w) = window {
                title.push_str(&format!(" · {}剩余 {:.0}%", w.name(name), w.remaining()));
            }
        }
    }
    if let Some(day) = s
        .account
        .usage
        .as_ref()
        .and_then(|u| u.daily_usage_buckets.as_ref())
        .and_then(|days| days.last())
    {
        title.push_str(&format!(
            " · {} 用量 {} Token",
            day.start_date,
            number(day.tokens)
        ));
    }
    title
}
fn detail(value: impl Into<String>) -> El {
    label(value, 12.5, 450.).color(muted()).wrap_anywhere()
}
fn fail(s: &State, op: Op) -> Option<El> {
    s.account
        .errors
        .get(&op)
        .map(|error| detail(error).key(format!("account-error-{op:?}")))
}
fn provider(s: &State) -> Option<El> {
    let name = s.config.values["model_provider"]
        .as_str()
        .filter(|v| !v.is_empty() && *v != "openai")?;
    Some(
        col()
            .w_full()
            .gap(5.)
            .radius(11.)
            .fill(Color::WHITE.alpha(0.045))
            .padding(11.)
            .child(label("CLI 模型供应商", 13., 570.))
            .child(detail(format!("当前会话配置 · {name}")))
            .child(detail("由 Codex CLI 管理，外部供应商设置保持只读")),
    )
}

fn start_controls(s: &State) -> El {
    match &s.account.login {
        Login::Key(input) => {
            let entry = crate::ui::editor(input, TextStyle::new(14., 470.))
                .single_line()
                .key("account-key")
                .label("OpenAI API Key")
                .placeholder("OpenAI API Key", muted())
                .on_edit_opt(|s: &mut State| match &mut s.account.login {
                    Login::Key(edit) => Some(edit),
                    _ => None,
                })
                .on_input_key(|s: &mut State, event: &rune::KeyEvent, _| {
                    if matches!(&s.account.login,Login::Key(edit) if edit.is_composing()) {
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
                .fill(Color::WHITE.alpha(0.07))
                .radius(8.)
                .px(9.)
                .h(37.);
            row()
                .w_full()
                .center_y()
                .gap(5.)
                .child(entry.grow(1.).shrink())
                .child(
                    button("登录")
                        .key("account-key-submit")
                        .focusable(true)
                        .on_press(|s: &mut State| login::submit_key(s)),
                )
                .child(
                    button("取消")
                        .focusable(true)
                        .on_press(|s: &mut State| s.account.login = Login::Idle),
                )
        }
        Login::Starting { cancel, .. } => row()
            .w_full()
            .center_y()
            .gap(8.)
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
            .child(
                button("取消")
                    .focusable(true)
                    .on_press(|s: &mut State| login::cancel(s)),
            ),
        Login::Waiting { url, code, .. } => {
            if s.account.pending.contains_key(&Op::Cancel) {
                return detail("正在取消授权…");
            }
            if !login::official(url) {
                return button("重试取消无效授权").on_press(login::cancel);
            }
            let link = row()
                .w_full()
                .center_y()
                .gap(7.)
                .child(detail(if code.is_some() {
                    "设备码"
                } else {
                    "浏览器授权"
                }))
                .child(
                    detail(if code.is_some() {
                        "官方设备码登录已准备就绪"
                    } else {
                        "官方 ChatGPT 授权页已准备就绪"
                    })
                    .grow(1.)
                    .shrink(),
                )
                .child(
                    button("重新打开")
                        .focusable(true)
                        .on_press(|s: &mut State, tx: &mut Tx| login::open(s, tx)),
                );
            let mut flow = col().w_full().gap(6.).child(link);
            if let Some(code) = code {
                flow = flow.child(
                    label(code, 18., 620.)
                        .font(TextStyle::new(18., 620.).mono())
                        .selectable(true),
                );
            }
            flow.child(
                row().w_full().child(
                    button("取消授权")
                        .focusable(true)
                        .on_press(move |s: &mut State| login::cancel(s)),
                ),
            )
        }
        Login::Idle if s.account.busy() => detail(if s.account.pending.contains_key(&Op::Logout) {
            "正在退出登录…"
        } else {
            "正在登录…"
        }),
        Login::Idle if logged(s) => {
            let mut actions = row().w_full().gap(6.);
            if s.account
                .sessions
                .as_ref()
                .is_some_and(|list| list.supports_chatgpt_account_switching)
            {
                actions = actions.child(button("添加账户").key("account-add").on_press(
                    |s: &mut State| login::start(s, Op::Add, json!({"switchToAddedAccount":true})),
                ));
            }
            actions.child(
                button("退出登录")
                    .key("account-logout")
                    .on_press(|s: &mut State| login::start(s, Op::Logout, Value::Null)),
            )
        }
        Login::Idle => {
            row()
                .w_full()
                .gap(5.)
                .child(
                    button("ChatGPT 登录")
                        .key("account-login-chatgpt")
                        .on_press(|s: &mut State| {
                            login::start(s, Op::Start, json!({"type":"chatgpt"}))
                        }),
                )
                .child(button("设备码登录").key("account-login-device").on_press(
                    |s: &mut State| login::start(s, Op::Start, json!({"type":"chatgptDeviceCode"})),
                ))
                .child(
                    button("API Key 登录")
                        .key("account-login-key")
                        .on_press(login::edit_key),
                )
        }
    }
}

fn sessions(s: &State) -> El {
    let mut rows = col()
        .w_full()
        .gap(5.)
        .child(label("已保存账户与工作区", 13., 550.));
    let Some(list) = &s.account.sessions else {
        return rows.child(fail(s, Op::Sessions).unwrap_or_else(|| detail("正在读取账户列表…")));
    };
    if list.sessions.is_empty() {
        return rows.child(detail("此设备没有已保存的账户。"));
    }
    for (index, session) in list.sessions.iter().enumerate() {
        rows = rows.child(session_row(
            s,
            list.active(session),
            list.supports_chatgpt_account_switching,
            index,
            session,
        ));
    }
    rows
}
fn session_row(s: &State, active: bool, switching: bool, index: usize, session: &Session) -> El {
    let name = session
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty());
    let title = match (name, session.email.as_deref()) {
        (Some(name), Some(email)) if name != email => format!("{name} · {email}"),
        (name, email) => name.or(email).unwrap_or("已保存账户").to_owned(),
    };
    let mut body = col()
        .w_full()
        .gap(4.)
        .radius(10.)
        .fill(Color::WHITE.alpha(if active { 0.07 } else { 0.035 }))
        .padding(8.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(label(title, 13., 550.).grow(1.).shrink().wrap_anywhere())
                .child(detail(if active { "当前账户" } else { "已保存" })),
        );
    if session.workspaces.is_empty() {
        return body.child(detail("暂无工作区，请刷新账户信息。"));
    }
    for (wi, workspace) in session.workspaces.iter().enumerate() {
        let name = workspace
            .name
            .as_deref()
            .filter(|n| !n.is_empty())
            .unwrap_or(if workspace.kind.as_deref() == Some("personal") {
                "个人工作区"
            } else {
                "工作区"
            });
        let current = active && s.account.active_workspace() == Some(workspace.account_id.as_str());
        let enabled = !current
            && (switching || active)
            && !workspace.is_deactivated
            && !s.account.busy()
            && matches!(s.account.login, Login::Idle);
        let status = if workspace.is_deactivated {
            "已停用"
        } else if current {
            "当前工作区"
        } else if !switching && !active {
            "客户端不支持跨账户切换"
        } else if workspace.can_access_with_session == Some(false) {
            "登录并切换"
        } else {
            "切换"
        };
        let mut item = row()
            .w_full()
            .center_y()
            .gap(8.)
            .px(9.)
            .py(6.)
            .radius(9.)
            .child(label(name, 13., 510.).grow(1.).shrink().wrap_anywhere())
            .child(detail(status));
        if enabled {
            let session_id = session.session_id.clone();
            let account_id = workspace.account_id.clone();
            item = item
                .key(format!("account-workspace-{index}-{wi}"))
                .role("button")
                .focusable(true)
                .label(format!("{status} · {name}"))
                .hover_fill(Color::WHITE.alpha(0.1))
                .on_press(move |s: &mut State| login::switch(s, &session_id, &account_id));
        }
        body = body.child(item);
    }
    body
}

fn quota_window(title: &str, window: &super::quota::Window, now: i64) -> El {
    let remaining = window.remaining();
    let tint = if remaining <= 10. {
        Color::srgba(0xff868aff)
    } else if remaining <= 25. {
        Color::srgba(0xffcc7aff)
    } else {
        Color::srgba(0x83d5c6ff)
    };
    let progress = row()
        .w_full()
        .h(5.)
        .radius(3.)
        .fill(Color::WHITE.alpha(0.08))
        .child(el().grow(remaining as f32).h_full().radius(3.).fill(tint))
        .child(el().grow((100. - remaining) as f32));
    let resets = window
        .resets_at
        .map(|at| remaining_time(at as i64, now))
        .unwrap_or_else(|| "重置时间未知".into());
    col()
        .w_full()
        .gap(5.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(7.)
                .child(label(title, 12.5, 540.).grow(1.))
                .child(label(format!("剩余 {:.0}%", remaining), 12.5, 580.).color(tint))
                .child(detail(resets)),
        )
        .child(progress)
}
fn remaining_time(reset: i64, now: i64) -> String {
    let remaining = reset.saturating_sub(now);
    if remaining <= 0 {
        return "等待服务器刷新".into();
    }
    let days = remaining / 86400;
    let hours = remaining / 3600 % 24;
    let minutes = remaining % 3600 / 60;
    if days > 0 {
        format!("{days} 天 {hours} 小时后重置")
    } else if hours > 0 {
        format!("{hours} 小时 {minutes} 分钟后重置")
    } else {
        format!("{minutes} 分 {} 秒后重置", remaining % 60)
    }
}
fn quota(s: &State) -> El {
    let Some(snapshot) = &s.account.quota else {
        return col()
            .w_full()
            .gap(5.)
            .child(label("使用限额", 13., 550.))
            .child(fail(s, Op::Limits).unwrap_or_else(|| detail("正在读取用量…")));
    };
    let mut body = col().w_full().gap(8.).child(
        row()
            .w_full()
            .center_y()
            .child(label("使用限额", 13., 550.).grow(1.))
            .child(
                button("刷新")
                    .focusable(true)
                    .on_press(|s: &mut State| super::load_usage(s)),
            ),
    );
    if snapshot.allowed == Some(false) {
        body = body.child(detail("当前套餐用量暂不可用，请检查账户状态。"));
    }
    for (id, bucket) in &snapshot.buckets {
        let name = bucket
            .limit_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(if id == &snapshot.default_id {
                "Codex"
            } else {
                id
            });
        let mut section = col()
            .w_full()
            .gap(7.)
            .radius(10.)
            .fill(Color::WHITE.alpha(0.045))
            .padding(9.)
            .child(label(name, 12.5, 570.));
        if let Some(blocked) = bucket.blocked() {
            section = section.child(detail(blocked));
        }
        if bucket.primary.is_none()
            && bucket.secondary.is_none()
            && bucket.individual_limit.is_none()
            && bucket.credits.is_none()
        {
            section = section.child(detail("暂无额度信息"));
        }
        if let Some(primary) = &bucket.primary {
            section = section.child(quota_window(
                &primary.name("当前窗口"),
                primary,
                s.account.now,
            ));
        }
        if let Some(secondary) = &bucket.secondary {
            section = section.child(quota_window(
                &secondary.name("较长窗口"),
                secondary,
                s.account.now,
            ));
        }
        if let Some(credits) = &bucket.credits {
            let balance = if credits.unlimited {
                "不限量".to_owned()
            } else {
                credits
                    .balance
                    .as_deref()
                    .map(|v| format!("余额 {v}"))
                    .unwrap_or_else(|| {
                        if credits.has_credits {
                            "有可用额度".into()
                        } else {
                            "无可用额度".into()
                        }
                    })
            };
            section = section.child(detail(balance));
        }
        if let Some(limit) = &bucket.individual_limit {
            let unit = if limit.unit.as_deref() == Some("usd") {
                "美元"
            } else {
                "点数"
            };
            let text = if limit.limit == "unlimited" {
                format!("支出不限额 · 已用 {} {unit}", limit.used)
            } else {
                format!(
                    "已用 {} / {} {unit} · 剩余 {:.0}% · {}",
                    limit.used,
                    limit.limit,
                    limit.remaining_percent.clamp(0., 100.),
                    remaining_time(limit.resets_at as i64, s.account.now)
                )
            };
            section = section.child(detail(text));
        }
        body = body.child(section);
    }
    if let Some(count) = snapshot.reset_credits.filter(|count| *count > 0) {
        body = body.child(detail(format!("可用重置额度 · {count}")));
    }
    if let Some(error) = fail(s, Op::Limits) {
        body = body.child(error);
    }
    body
}
fn usage(s: &State) -> El {
    let Some(usage) = &s.account.usage else {
        return col()
            .w_full()
            .gap(5.)
            .child(label("近期用量", 13., 550.))
            .child(fail(s, Op::Usage).unwrap_or_else(|| detail("正在读取 Token 统计…")));
    };
    let summary = &usage.summary;
    let mut body = col().w_full().gap(5.).child(label("近期用量", 13., 550.));
    if let Some(tokens) = summary.lifetime_tokens {
        body = body.child(detail(format!("累计 Token · {}", number(tokens))));
    }
    if let Some(tokens) = summary.peak_daily_tokens {
        body = body.child(detail(format!("单日峰值 · {}", number(tokens))));
    }
    if let Some(days) = summary.current_streak_days {
        body = body.child(detail(format!("当前活跃连续天数 · {days}")));
    }
    if let Some(days) = summary.longest_streak_days {
        body = body.child(detail(format!("最长连续活跃 · {days} 天")));
    }
    if let Some(seconds) = summary.longest_running_turn_sec {
        body = body.child(detail(format!(
            "最长单轮 · {} 分 {} 秒",
            seconds / 60,
            seconds % 60
        )));
    }
    let days = usage.daily_usage_buckets.as_deref().unwrap_or_default();
    if !days.is_empty() {
        body = body.child(detail("最近每日 Token"));
        for day in days.iter().rev().take(7) {
            body = body.child(detail(format!(
                "{} · {}",
                day.start_date,
                number(day.tokens)
            )));
        }
    } else if summary.lifetime_tokens.is_none() {
        body = body.child(detail("暂无 Token 统计。"));
    }
    if let Some(error) = fail(s, Op::Usage) {
        body = body.child(error);
    }
    body
}
fn number(n: u64) -> String {
    let text = n.to_string();
    let mut output = String::with_capacity(text.len() + text.len() / 3);
    for (i, ch) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            output.push(',');
        }
        output.push(ch);
    }
    output
}
fn messages(s: &State) -> El {
    let Some(messages) = &s.account.messages else {
        return col()
            .w_full()
            .gap(5.)
            .child(label("工作区消息", 13., 550.))
            .child(fail(s, Op::Messages).unwrap_or_else(|| detail("正在读取工作区公告…")));
    };
    let mut body = col().w_full().gap(6.).child(label("工作区消息", 13., 550.));
    body = body.children(fail(s, Op::Messages));
    if !messages.feature_enabled && messages.messages.is_empty() {
        return body.child(detail("此账户当前没有工作区公告服务。"));
    }
    if messages.messages.is_empty() {
        return body.child(detail("目前没有需要处理的工作区消息。"));
    }
    for message in &messages.messages {
        body = body.child(
            col()
                .w_full()
                .gap(4.)
                .radius(9.)
                .fill(if message.message_type == "headline" {
                    Color::srgba(0x7770ff22)
                } else {
                    Color::WHITE.alpha(0.045)
                })
                .padding(9.)
                .child(label(
                    if message.message_type == "headline" {
                        "工作区提醒"
                    } else {
                        "工作区公告"
                    },
                    12.,
                    570.,
                ))
                .child(
                    label(&message.message_body, 13., 470.)
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    body
}
pub fn view(s: &State) -> El {
    let mut card = col()
        .w_full()
        .gap(10.)
        .radius(14.)
        .continuous_corners()
        .fill(Color::WHITE.alpha(0.035))
        .padding(13.)
        .child(label("账户与使用情况", 15., 620.))
        .children(provider(s));
    let mut header = row().w_full().center_y().gap(8.).child(
        label(identity(s), 14., 580.)
            .grow(1.)
            .shrink()
            .wrap_anywhere(),
    );
    if !s.rpc.ready {
        return card.child(header);
    }
    if !s.account.busy() && !s.account.pending.contains_key(&Op::Read) {
        header = header.child(
            icon_button(&ic::REFRESH, "刷新账户信息")
                .on_press(|s: &mut State| super::refresh(s, true)),
        );
    }
    card = card.child(header).children(fail(s, Op::Read));
    if s.account.profile.is_some()
        || s.account.busy()
        || !matches!(s.account.login, Login::Idle)
        || s.account.errors.contains_key(&Op::Read)
    {
        card = card.child(start_controls(s));
    }
    for op in [Op::Start, Op::Add, Op::Switch, Op::Cancel, Op::Logout] {
        card = card.children(fail(s, op));
    }
    card = card.child(sessions(s));
    if s.account.chatgpt() {
        card = card.child(quota(s)).child(usage(s)).child(messages(s));
    } else if logged(s) {
        card = card.child(detail(
            "登录 ChatGPT 账户后可查看套餐配额与近期 Token 用量。",
        ));
    }
    card
}
