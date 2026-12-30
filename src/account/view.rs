use super::{
    Identity, Op, State,
    login::{self, Login, Session},
};
use crate::ui::*;
use chrono::{DateTime, Local};
use rune::{Color, El, TextStyle, Tx, col, el, icon, row};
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
fn plan_tone(value: &str) -> Tone {
    match value {
        "plus" | "go" | "edu" | "edu_plus" | "sci" => Tone::Accent,
        "pro" | "prolite" | "promax" | "edu_pro" | "sci_plus" => Tone::Success,
        "team"
        | "business"
        | "self_serve_business_prolite"
        | "self_serve_business_usage_based"
        | "enterprise"
        | "ent26"
        | "enterprise_cbp_automation"
        | "enterprise_cbp_usage_based" => Tone::Warning,
        _ => Tone::Neutral,
    }
}
fn logged(s: &State) -> bool {
    s.account
        .profile
        .as_ref()
        .is_some_and(|p| p.account.is_some())
        || s.account.local_chatgpt_session().is_some()
}
fn active_provider(s: &State) -> Option<&str> {
    s.config.values["model_provider"]
        .as_str()
        .filter(|v| !v.is_empty() && *v != "openai")
}
fn session_title(session: &Session) -> String {
    let name = session
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty());
    match (name, session.email.as_deref()) {
        (Some(name), Some(email)) if name != email => format!("{name} ({email})"),
        (name, email) => name.or(email).unwrap_or("ChatGPT 账户").to_owned(),
    }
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
        None => {
            if let Some(session) = s.account.local_chatgpt_session() {
                let who = session
                    .email
                    .as_deref()
                    .or(session.display_name.as_deref())
                    .unwrap_or("ChatGPT 账户");
                if let Some(tier) = s.account.quota.as_ref().and_then(|q| q.plan_type()) {
                    format!("{who} · {}", plan_name(tier))
                } else {
                    who.to_owned()
                }
            } else if profile.requires_openai_auth {
                "需要 OpenAI 登录".into()
            } else {
                "未登录".into()
            }
        }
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

fn account_parts(s: &State) -> (String, Option<(String, Tone)>, Option<String>, (String, Tone)) {
    if !s.rpc.ready {
        return (
            "Codex 未连接".into(),
            None,
            None,
            ("未连接".into(), Tone::Danger),
        );
    }
    let Some(profile) = &s.account.profile else {
        return if s.account.errors.contains_key(&Op::Read) {
            (
                "账户状态未知".into(),
                None,
                None,
                ("读取失败".into(), Tone::Danger),
            )
        } else {
            (
                "正在同步账户信息…".into(),
                None,
                None,
                ("同步中".into(), Tone::Warning),
            )
        };
    };
    match &profile.account {
        Some(Identity::Chatgpt {
            email,
            plan_type,
            workspace_name,
        }) => {
            let who = email.as_deref().unwrap_or("ChatGPT 账户").to_owned();
            let tier = (plan_name(plan_type).to_owned(), plan_tone(plan_type));
            let ws = workspace_name
                .as_deref()
                .filter(|v| !v.is_empty())
                .map(str::to_owned);
            (who, Some(tier), ws, ("已登录".into(), Tone::Success))
        }
        Some(Identity::ApiKey) => (
            "OpenAI API Key".into(),
            Some(("API Key".into(), Tone::Accent)),
            None,
            ("已配置".into(), Tone::Success),
        ),
        Some(Identity::Bedrock) => (
            "Amazon Bedrock".into(),
            Some(("Bedrock".into(), Tone::Accent)),
            None,
            ("已配置".into(), Tone::Success),
        ),
        Some(Identity::Gcp) => (
            "Google Cloud".into(),
            Some(("GCP".into(), Tone::Accent)),
            None,
            ("已配置".into(), Tone::Success),
        ),
        None => {
            if let Some(session) = s.account.local_chatgpt_session() {
                let who = session
                    .email
                    .as_deref()
                    .or(session.display_name.as_deref())
                    .unwrap_or("ChatGPT 账户")
                    .to_owned();
                let tier = s
                    .account
                    .quota
                    .as_ref()
                    .and_then(|q| q.plan_type())
                    .map(|p| (plan_name(p).to_owned(), plan_tone(p)));
                let status = if let Some(p) = active_provider(s) {
                    (format!("本地会话（当前走 {p}）"), Tone::Accent)
                } else {
                    ("本地已登录会话".into(), Tone::Accent)
                };
                (who, tier, None, status)
            } else if profile.requires_openai_auth {
                (
                    "尚未登录 OpenAI 账户".into(),
                    None,
                    None,
                    ("需要登录".into(), Tone::Warning),
                )
            } else if let Some(p) = active_provider(s) {
                (
                    "未绑定官方 ChatGPT 账户".into(),
                    None,
                    None,
                    (format!("外部供应商 {p}"), Tone::Neutral),
                )
            } else {
                (
                    "尚未登录".into(),
                    None,
                    None,
                    ("未登录".into(), Tone::Neutral),
                )
            }
        }
    }
}

fn avatar_monogram(name: &str, tone: Tone, size: f32) -> El {
    let ch = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    let (bg, stroke, ink) = tone.colors();
    el().size(size, size)
        .radius(size / 2.)
        .center()
        .fill(bg)
        .border(1., stroke)
        .child(label(ch, (size * 0.42).max(12.), 640.).color(ink))
}

pub fn menu_header(s: &State) -> El {
    let (who, plan, _ws, (status_text, status_tone)) = account_parts(s);
    let top = row()
        .w_full()
        .center_y()
        .gap(7.)
        .child(avatar_monogram(&who, status_tone, 28.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(2.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(5.)
                        .child(label(&who, 12.5, 580.).grow(1.).shrink().truncate())
                        .children(plan.map(|(text, tone)| badge(text, tone).h(18.).px(6.))),
                )
                .child(
                    label(status_text, 11.5, 490.)
                        .color(status_tone.ink())
                        .truncate(),
                ),
        );
    let mut box_el = col()
        .w_full()
        .gap(7.)
        .radius(10.)
        .fill(Color::WHITE.alpha(0.045))
        .border(0.8, Color::WHITE.alpha(0.08))
        .padding(9.)
        .child(top);
    if let Some(quota) = &s.account.quota {
        let bucket = &quota.buckets[&quota.default_id];
        if let Some(reason) = bucket.blocked() {
            box_el = box_el.child(badge(reason, Tone::Danger));
        } else if let Some(w) = bucket.primary.as_ref().or(bucket.secondary.as_ref()) {
            let remaining = w.remaining();
            let tint = quota_color(remaining);
            let bar = row()
                .w_full()
                .h(4.)
                .radius(2.)
                .fill(Color::WHITE.alpha(0.09))
                .child(el().grow(remaining as f32).h_full().radius(2.).fill(tint))
                .child(el().grow((100. - remaining) as f32));
            box_el = box_el.child(
                col()
                    .w_full()
                    .gap(4.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .child(
                                label(w.name("当前窗口"), 11.5, 490.)
                                    .color(Color::WHITE.alpha(0.64))
                                    .grow(1.),
                            )
                            .child(label(format!("剩余 {:.0}%", remaining), 11.5, 600.).color(tint)),
                    )
                    .child(bar),
            );
        }
    }
    box_el
}

fn detail(value: impl Into<String>) -> El {
    label(value, 12.5, 450.)
        .color(Color::WHITE.alpha(0.66))
        .wrap_anywhere()
}
fn fail(s: &State, op: Op) -> Option<El> {
    s.account.errors.get(&op).map(|error| {
        row()
            .key(format!("account-error-{op:?}"))
            .w_full()
            .center_y()
            .gap(7.)
            .radius(9.)
            .fill(Tone::Danger.colors().0)
            .border(0.8, Tone::Danger.colors().1)
            .px(10.)
            .py(7.)
            .child(icon(&ic::WARNING, 14.).color(Tone::Danger.ink()))
            .child(
                label(error, 12.5, 500.)
                    .color(Tone::Danger.colors().2)
                    .grow(1.)
                    .shrink()
                    .wrap_anywhere(),
            )
    })
}
fn provider(s: &State) -> Option<El> {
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

fn start_controls(s: &State) -> El {
    match &s.account.login {
        Login::Key(input) => {
            let entry = crate::ui::editor(input, TextStyle::new(14., 470.))
                .single_line()
                .key("account-key")
                .label("OpenAI API Key")
                .placeholder("sk-… 输入 OpenAI API Key", muted())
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
                .fill(if is_solid() {
                    Color::srgba(0x121212ff)
                } else {
                    Color::BLACK.alpha(0.32)
                })
                .border(1., Color::WHITE.alpha(0.14))
                .radius(9.)
                .px(10.)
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
                .child(
                    ghost("取消").on_press(|s: &mut State| s.account.login = Login::Idle),
                )
        }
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
        Login::Waiting { url, code, .. } => {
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
                .child(
                    primary("重新打开")
                        .on_press(|s: &mut State, tx: &mut Tx| login::open(s, tx)),
                )
                .child(ghost("取消授权").on_press(|s: &mut State| login::cancel(s)));
            let mut flow = col().w_full().gap(8.).child(link);
            if let Some(code) = code {
                flow = flow.child(
                    inset(row())
                        .w_full()
                        .center()
                        .py(10.)
                        .child(
                            label(code, 20., 660.)
                                .font(TextStyle::new(20., 660.).mono())
                                .selectable(true),
                        ),
                );
            }
            flow
        }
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
        Login::Idle if logged(s) => {
            let mut actions = row().w_full().flex_wrap().gap(7.).center_y();
            if s.account
                .sessions
                .as_ref()
                .is_some_and(|list| list.supports_chatgpt_account_switching)
            {
                actions = actions.child(secondary("添加账户").key("account-add").on_press(
                    |s: &mut State| login::start(s, Op::Add, json!({"switchToAddedAccount":true})),
                ));
            }
            actions.child(
                danger("退出登录")
                    .key("account-logout")
                    .on_press(|s: &mut State| login::start(s, Op::Logout, Value::Null)),
            )
        }
        Login::Idle => row()
            .w_full()
            .flex_wrap()
            .gap(7.)
            .child(
                primary("ChatGPT 登录")
                    .key("account-login-chatgpt")
                    .on_press(|s: &mut State| {
                        login::start(s, Op::Start, json!({"type":"chatgpt"}))
                    }),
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
            ),
    }
}

fn sessions(s: &State) -> El {
    let mut card = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("已保存账户与工作区", 13.5, 590.).grow(1.))
            .children(s.account.sessions.as_ref().map(|list| {
                badge(format!("{} 个账户", list.sessions.len()), Tone::Neutral)
            })),
    );
    let Some(list) = &s.account.sessions else {
        return card.child(fail(s, Op::Sessions).unwrap_or_else(|| detail("正在读取账户列表…")));
    };
    if list.sessions.is_empty() {
        return card.child(detail("此设备没有已保存的账户。"));
    }
    for (index, session) in list.sessions.iter().enumerate() {
        card = card.child(session_row(
            s,
            list.active(session),
            list.supports_chatgpt_account_switching,
            index,
            session,
        ));
    }
    card
}
fn session_row(s: &State, active: bool, switching: bool, index: usize, session: &Session) -> El {
    let title = session_title(session);
    let mut body = col()
        .w_full()
        .gap(6.)
        .radius(10.)
        .fill(Color::WHITE.alpha(if active { 0.055 } else { 0.025 }))
        .border(
            0.8,
            if active {
                Tone::Success.colors().1
            } else {
                Color::WHITE.alpha(0.07)
            },
        )
        .padding(10.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(avatar_monogram(
                    &title,
                    if active { Tone::Success } else { Tone::Neutral },
                    26.,
                ))
                .child(label(title, 13., 570.).grow(1.).shrink().wrap_anywhere())
                .child(if active {
                    badge("当前账户", Tone::Success)
                } else {
                    badge("已保存", Tone::Neutral)
                }),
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
                "默认工作区"
            });
        let current = active && s.account.active_workspace() == Some(workspace.account_id.as_str());
        let enabled = !current
            && (switching || active)
            && !workspace.is_deactivated
            && !s.account.busy()
            && matches!(s.account.login, Login::Idle);
        let trailing = if workspace.is_deactivated {
            badge("已停用", Tone::Danger)
        } else if current {
            badge("当前工作区", Tone::Success)
        } else if !switching && !active {
            badge("不支持跨账户切换", Tone::Neutral)
        } else {
            let label_text = if workspace.can_access_with_session == Some(false) {
                "登录并切换"
            } else {
                "切换"
            };
            secondary(label_text).h(26.).px(10.)
        };
        let mut item = row()
            .w_full()
            .center_y()
            .gap(8.)
            .px(10.)
            .py(6.)
            .radius(8.)
            .fill(if is_solid() {
                Color::srgba(0x151515ff)
            } else {
                Color::BLACK.alpha(0.22)
            })
            .border(0.8, Color::WHITE.alpha(0.08))
            .child(label(name, 12.5, 520.).grow(1.).shrink().wrap_anywhere())
            .child(trailing);
        if enabled {
            let session_id = session.session_id.clone();
            let account_id = workspace.account_id.clone();
            let action_label = if workspace.can_access_with_session == Some(false) {
                "登录并切换"
            } else {
                "切换"
            };
            item = item
                .key(format!("account-workspace-{index}-{wi}"))
                .role("button")
                .focusable(true)
                .label(format!("{action_label} · {name}"))
                .hover_fill(Color::WHITE.alpha(0.1))
                .on_press(move |s: &mut State| login::switch(s, &session_id, &account_id));
        }
        body = body.child(item);
    }
    body
}

fn quota_color(remaining: f64) -> Color {
    if remaining <= 10. {
        Color::srgba(0xff7c85ff)
    } else if remaining <= 25. {
        Color::srgba(0xffc966ff)
    } else {
        Color::srgba(0x5ee0b4ff)
    }
}

fn format_reset_clock(reset: i64) -> Option<String> {
    DateTime::from_timestamp(reset, 0)
        .map(|dt| dt.with_timezone(&Local).format("%m-%d %H:%M").to_string())
}

fn quota_window(title: &str, window: &super::quota::Window, now: i64) -> El {
    let remaining = window.remaining();
    let tint = quota_color(remaining);
    let progress = row()
        .w_full()
        .h(7.)
        .radius(3.5)
        .fill(if is_solid() {
            Color::srgba(0x111111ff)
        } else {
            Color::BLACK.alpha(0.34)
        })
        .border(0.8, Color::WHITE.alpha(0.10))
        .child(el().grow(remaining as f32).h_full().radius(3.5).fill(tint))
        .child(el().grow((100. - remaining) as f32));
    let reset_relative = window
        .resets_at
        .map(|at| remaining_time(at as i64, now))
        .unwrap_or_else(|| "重置时间未知".into());
    let reset_clock = window
        .resets_at
        .and_then(|at| format_reset_clock(at as i64));
    col()
        .w_full()
        .gap(6.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(badge(title, Tone::Neutral))
                .child(el().grow(1.))
                .child(
                    label(format!("剩余 {:.0}%", remaining), 14., 640.)
                        .color(tint),
                ),
        )
        .child(progress)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(
                    label(reset_relative, 11.5, 470.)
                        .color(Color::WHITE.alpha(0.6))
                        .grow(1.),
                )
                .children(reset_clock.map(|clock| {
                    label(format!("预计 {clock} 重置"), 11.5, 500.)
                        .font(TextStyle::new(11.5, 500.).mono())
                        .color(Color::WHITE.alpha(0.54))
                })),
        )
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
        return section_card()
            .child(label("使用限额", 13.5, 590.))
            .child(fail(s, Op::Limits).unwrap_or_else(|| detail("正在读取用量…")));
    };
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("使用限额", 13.5, 590.))
            .children(
                snapshot
                    .plan_type()
                    .map(|p| badge(plan_name(p), plan_tone(p))),
            )
            .child(el().grow(1.))
            .child(
                ghost("刷新")
                    .h(26.)
                    .on_press(|s: &mut State| super::load_usage(s)),
            ),
    );
    if snapshot.allowed == Some(false) {
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(7.)
                .radius(9.)
                .fill(Tone::Warning.colors().0)
                .border(0.8, Tone::Warning.colors().1)
                .px(10.)
                .py(7.)
                .child(icon(&ic::REFRESH, 14.).color(Tone::Warning.ink()))
                .child(
                    label("当前套餐用量暂不可用，请检查账户状态。", 12.5, 500.)
                        .color(Tone::Warning.colors().2),
                ),
        );
    }
    for (id, bucket) in &snapshot.buckets {
        let name = bucket
            .limit_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(if id == &snapshot.default_id {
                "Codex 额度"
            } else {
                id
            });
        let blocked = bucket.blocked();
        let mut section = inset(col().w_full().gap(10.).padding(11.))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(label(name, 13., 580.).grow(1.))
                    .child(if let Some(reason) = blocked {
                        badge(reason, Tone::Danger)
                    } else {
                        badge("正常可用", Tone::Success)
                    }),
            );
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
            if bucket.primary.is_some() {
                section = section.child(divider());
            }
            section = section.child(quota_window(
                &secondary.name("较长窗口"),
                secondary,
                s.account.now,
            ));
        }
        if let Some(credits) = &bucket.credits {
            let (balance, tone) = if credits.unlimited {
                ("不限量".to_owned(), Tone::Success)
            } else if let Some(v) = credits.balance.as_deref() {
                (v.to_owned(), Tone::Accent)
            } else if credits.has_credits {
                ("有可用额度".into(), Tone::Success)
            } else {
                ("无附加额度".into(), Tone::Neutral)
            };
            section = section
                .child(divider())
                .child(kv_row("附加 Credits", badge(balance, tone)));
        }
        if let Some(limit) = &bucket.individual_limit {
            let unit = if limit.unit.as_deref() == Some("usd") {
                "美元"
            } else {
                "点数"
            };
            section = section.child(divider());
            if limit.limit == "unlimited" {
                section = section.child(kv_text("个人支出上限", format!("不限额（已用 {} {unit}）", limit.used)));
            } else {
                section = section.child(kv_text(
                    "个人支出上限",
                    format!(
                        "{} / {} {unit}（剩余 {:.0}%，{}）",
                        limit.used,
                        limit.limit,
                        limit.remaining_percent.clamp(0., 100.),
                        remaining_time(limit.resets_at as i64, s.account.now)
                    ),
                ));
            }
        }
        body = body.child(section);
    }
    if let Some(count) = snapshot.reset_credits.filter(|count| *count > 0) {
        body = body.child(kv_row(
            "可用重置额度",
            badge(format!("{count} 次"), Tone::Accent),
        ));
    }
    if let Some(error) = fail(s, Op::Limits) {
        body = body.child(error);
    }
    body
}

fn compact_tokens(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1_000_000_000.)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.)
    } else {
        n.to_string()
    }
}

fn format_duration_sec(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

fn usage(s: &State) -> El {
    let Some(usage) = &s.account.usage else {
        return section_card()
            .child(label("近期用量", 13.5, 590.))
            .child(fail(s, Op::Usage).unwrap_or_else(|| detail("正在读取 Token 统计…")));
    };
    let summary = &usage.summary;
    let days = usage.daily_usage_buckets.as_deref().unwrap_or_default();
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("近期用量", 13.5, 590.).grow(1.))
            .children((!days.is_empty()).then(|| {
                badge(format!("近 {} 个活跃日", days.len().min(14)), Tone::Neutral)
            })),
    );
    let mut top_stats = row().w_full().gap(8.);
    let mut has_top = false;
    if let Some(tokens) = summary.lifetime_tokens {
        top_stats = top_stats.child(stat_card(
            "累计 Token",
            compact_tokens(tokens),
            Some(number(tokens)),
        ));
        has_top = true;
    }
    if let Some(tokens) = summary.peak_daily_tokens {
        top_stats = top_stats.child(stat_card(
            "单日峰值",
            compact_tokens(tokens),
            Some(number(tokens)),
        ));
        has_top = true;
    }
    if has_top {
        body = body.child(top_stats);
    }

    let mut bottom_stats = row().w_full().gap(8.);
    let mut has_bottom = false;
    if summary.longest_streak_days.is_some() || summary.current_streak_days.is_some() {
        let longest = summary.longest_streak_days.unwrap_or(0);
        let current = summary.current_streak_days.unwrap_or(0);
        bottom_stats = bottom_stats.child(stat_card(
            "最长连续活跃",
            format!("{longest} 天"),
            Some(format!("当前连续 {current} 天")),
        ));
        has_bottom = true;
    }
    if let Some(seconds) = summary.longest_running_turn_sec {
        bottom_stats = bottom_stats.child(stat_card(
            "最长单轮耗时",
            format_duration_sec(seconds),
            Some(format!("{} 分 {} 秒", seconds / 60, seconds % 60)),
        ));
        has_bottom = true;
    }
    if has_bottom {
        body = body.child(bottom_stats);
    }

    if !days.is_empty() {
        let recent: Vec<_> = days.iter().rev().take(14).collect::<Vec<_>>().into_iter().rev().collect();
        let peak = recent.iter().map(|d| d.tokens).max().unwrap_or(1).max(1);
        let sum: u64 = recent.iter().map(|d| d.tokens).sum();
        let mut bars = row().w_full().h(76.).gap(5.).items_end();
        for (idx, day) in recent.iter().enumerate() {
            let ratio = (day.tokens as f64 / peak as f64).clamp(0., 1.);
            let height = ((ratio * 64.) as f32).max(5.);
            let is_peak = day.tokens == peak;
            let fill = if is_peak {
                Color::srgba(0x7aa8ffff)
            } else if idx + 1 == recent.len() {
                Color::srgba(0x5ee0b4dd)
            } else {
                Color::WHITE.alpha(0.28)
            };
            bars = bars.child(
                col()
                    .grow(1.)
                    .h_full()
                    .justify_end()
                    .help(format!("{} · {} Token", day.start_date, number(day.tokens)))
                    .child(
                        el().w_full()
                            .h(height)
                            .radius(4.)
                            .fill(fill)
                            .hover_fill(Color::srgba(0x9bc4ffff)),
                    ),
            );
        }
        let first_date = recent.first().map(|d| d.start_date.as_str()).unwrap_or("");
        let last_date = recent.last().map(|d| d.start_date.as_str()).unwrap_or("");
        let chart_card = inset(col())
            .w_full()
            .gap(8.)
            .padding(11.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        label("每日 Token 趋势", 12., 550.)
                            .color(Color::WHITE.alpha(0.75))
                            .grow(1.),
                    )
                    .child(
                        label(format!("区间合计 {}", compact_tokens(sum)), 11.5, 510.)
                            .font(TextStyle::new(11.5, 510.).mono())
                            .color(Color::WHITE.alpha(0.58)),
                    ),
            )
            .child(bars)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        label(first_date, 11., 470.)
                            .font(TextStyle::new(11., 470.).mono())
                            .color(Color::WHITE.alpha(0.5))
                            .grow(1.),
                    )
                    .child(
                        label(last_date, 11., 470.)
                            .font(TextStyle::new(11., 470.).mono())
                            .color(Color::WHITE.alpha(0.5)),
                    ),
            );
        body = body.child(chart_card);
    } else if !has_top && !has_bottom {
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
        return section_card()
            .child(label("工作区消息", 13.5, 590.))
            .child(fail(s, Op::Messages).unwrap_or_else(|| detail("正在读取工作区公告…")));
    };
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .child(label("工作区消息", 13.5, 590.).grow(1.))
            .children((!messages.messages.is_empty()).then(|| {
                badge(format!("{} 条", messages.messages.len()), Tone::Accent)
            })),
    );
    body = body.children(fail(s, Op::Messages));
    if !messages.feature_enabled && messages.messages.is_empty() {
        return body.child(detail("此账户当前没有工作区公告服务。"));
    }
    if messages.messages.is_empty() {
        return body.child(detail("目前没有需要处理的工作区消息。"));
    }
    for message in &messages.messages {
        let is_headline = message.message_type == "headline";
        body = body.child(
            col()
                .w_full()
                .gap(6.)
                .radius(10.)
                .fill(if is_headline {
                    Tone::Accent.colors().0
                } else if is_solid() {
                    Color::srgba(0x151515ff)
                } else {
                    Color::BLACK.alpha(0.22)
                })
                .border(
                    0.8,
                    if is_headline {
                        Tone::Accent.colors().1
                    } else {
                        Color::WHITE.alpha(0.07)
                    },
                )
                .padding(10.)
                .child(badge(
                    if is_headline { "工作区提醒" } else { "工作区公告" },
                    if is_headline { Tone::Accent } else { Tone::Neutral },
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
    let mut header_bar = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label("账户与使用情况", 15.5, 630.).grow(1.));
    if s.rpc.ready && !s.account.busy() && !s.account.pending.contains_key(&Op::Read) {
        header_bar = header_bar.child(
            icon_button(&ic::REFRESH, "刷新账户信息")
                .on_press(|s: &mut State| super::refresh(s, true)),
        );
    }

    let (who, plan, workspace, (status_text, status_tone)) = account_parts(s);
    let mut title_line = row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(6.)
        .child(label(&who, 14.5, 610.).shrink().wrap_anywhere());
    if let Some((plan_text, tone)) = plan {
        title_line = title_line.child(badge(plan_text, tone));
    }
    if let Some(ws) = workspace {
        title_line = title_line.child(badge(ws, Tone::Neutral));
    }

    let mut hero = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(11.)
            .child(avatar_monogram(&who, status_tone, 38.))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .gap(5.)
                    .child(title_line)
                    .child(row().child(badge(status_text, status_tone))),
            ),
    );
    if !s.rpc.ready {
        return col()
            .w_full()
            .gap(11.)
            .child(header_bar)
            .children(provider(s))
            .child(hero);
    }
    hero = hero.children(fail(s, Op::Read));
    if s.account.profile.is_some()
        || s.account.busy()
        || !matches!(s.account.login, Login::Idle)
        || s.account.errors.contains_key(&Op::Read)
    {
        hero = hero.child(divider()).child(start_controls(s));
    }
    for op in [Op::Start, Op::Add, Op::Switch, Op::Cancel, Op::Logout] {
        hero = hero.children(fail(s, op));
    }

    let mut root = col()
        .w_full()
        .gap(11.)
        .child(header_bar)
        .children(provider(s))
        .child(hero);

    if s.account.has_chatgpt() {
        root = root
            .child(quota(s))
            .child(usage(s))
            .child(sessions(s))
            .child(messages(s));
    } else {
        root = root.child(sessions(s));
        if logged(s) {
            root = root.child(detail(
                "登录 ChatGPT 账户后可查看套餐配额与近期 Token 用量。",
            ));
        }
    }
    root
}
