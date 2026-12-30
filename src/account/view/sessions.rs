use super::*;

pub(super) fn sessions(s: &State) -> El {
    let mut card = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("已保存账户与工作区", 13.5, 590.).grow(1.))
            .children(
                s.account
                    .sessions
                    .as_ref()
                    .map(|list| badge(format!("{} 个账户", list.sessions.len()), Tone::Neutral)),
            ),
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
