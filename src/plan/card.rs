use crate::{
    ChatId, State,
    items::{Kind, Row},
    ui::*,
};
use rune::{Color, El, FileDialogOptions, Tx, row};
use rune_theme_opencode::icons as ic;

pub const HEADER_HEIGHT: f32 = 54.;

fn can_approve(s: &State, i: usize) -> bool {
    let c = s.current();
    let item = &c.history.items[i];
    !item.live()
        && c.can_change_history()
        && !item.body.is_empty()
        && !c.history.items[i + 1..]
            .iter()
            .any(|m| matches!(m.kind, Kind::User | Kind::Plan))
}

pub fn header(s: &State, id: ChatId, i: usize) -> El {
    let item = &s.sessions[id].history.items[i];
    let copies = s.copies.message(format!("{id}/{}", item.key));
    let head = row()
        .w_full()
        .center_y()
        .gap(7.)
        .child(
            rune::el()
                .size(28., 28.)
                .radius(9.)
                .center()
                .fill(Color::srgba(0x7899f52d))
                .child(rune::icon(&ic::CHECKLIST, 17.).color(Color::srgba(0xb9ccffff))),
        )
        .child(label("实施计划", 15., 600.).grow(1.))
        .child(
            copies.button(crate::blocks::Part::Answer, "复制计划", move |s| {
                s.current().history.items[i].body.clone()
            }),
        )
        .child(icon_button(&ic::FILE_DOCUMENT, "导出计划").on_press(
            move |s: &mut State, tx: &mut Tx| {
                let text = s.current().history.items[i].body.clone();
                tx.save_file(
                    FileDialogOptions::new().filter("Markdown", &["md"]),
                    move |s: &mut State, result, _| match result {
                        Ok(Some(path)) => match std::fs::write(path, text) {
                            Ok(()) => s.toast("已导出计划"),
                            Err(e) => s.notices.report(e.to_string()),
                        },
                        Err(e) => s.notices.report(e.to_string()),
                        _ => (),
                    },
                );
            },
        ));
    let (icon, title) = if item.expanded {
        (&ic::CHEVRON_DOWN, "收起计划")
    } else {
        (&ic::CHEVRON_RIGHT, "展开计划")
    };
    let head = head.child(
        icon_button(icon, title).on_press(move |s: &mut State, tx: &mut Tx| {
            crate::timeline::toggle_row(s, id, Row::PlanHeader(i), tx);
        }),
    );
    let mut panel = plan_header().h(HEADER_HEIGHT).justify_center().child(head);
    if item.expanded {
        panel = panel.sticky_top(0.);
    } else if !can_approve(s, i) {
        panel = panel.radius(16.);
    }
    panel
}

pub fn body(markdown: El) -> El {
    plan_body().pt(14.).child(markdown)
}

pub fn footer(s: &State, i: usize) -> El {
    let c = s.current();
    let expanded = c.history.items[i].expanded;
    let mut panel = plan_footer().pb(14.).gap(12.);
    if can_approve(s, i) {
        panel = panel.pt(12.);
        if expanded {
            panel = panel.child(divider());
        }
        if c.turn_state.plan.creating.is_some() {
            return panel.child(label("正在准备新会话…", 13., 500.));
        }
        panel = panel.child(
            row()
                .key("plan-actions")
                .flex_wrap()
                .w_full()
                .gap(7.)
                .child(
                    primary("批准并开始实现")
                        .on_press(move |s: &mut State| s.execute_plan(i, false)),
                )
                .child(
                    secondary("在新会话中执行")
                        .on_press(move |s: &mut State| s.execute_plan(i, true)),
                )
                .child(
                    ghost("提出修改意见").on_press(|s: &mut State, tx: &mut Tx| {
                        s.set_plan(s.sessions.active, true);
                        tx.focus("prompt", false);
                    }),
                ),
        );
    } else if !expanded {
        return rune::el().h(0.);
    }
    panel
}
