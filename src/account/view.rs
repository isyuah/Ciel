use super::{
    Identity, Op, State,
    login::{self, Login, Session},
};
use crate::ui::*;
use chrono::{DateTime, Local};
use rune::{Color, El, TextStyle, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

mod auth;
mod header;
mod identity;
pub(super) mod local;
mod messages;
mod quota;
mod sessions;
mod usage;

use auth::*;
use header::avatar_monogram;
pub use header::{menu_header, sidebar_quota};
#[cfg(test)]
pub(super) use identity::account_summary;
use identity::*;
use messages::messages;
use quota::quota;
use sessions::sessions;
use usage::usage;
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

    let AccountSummary {
        who,
        plan,
        status: (status_text, status_tone),
        workspace,
    } = account_summary(s);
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
            .child(hero)
            .child(local::view(s));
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
        .child(hero)
        .child(local::view(s));

    if s.account.has_chatgpt() {
        root = root
            .child(quota(s))
            .child(usage(s))
            .child(sessions(s))
            .child(messages(s));
    } else {
        root = root.child(sessions(s));
        if logged(s) {
            root = root.child(detail("登录 ChatGPT 账户后可查看套餐配额。"));
        }
    }
    root
}
