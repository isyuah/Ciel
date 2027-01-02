use super::HistoryAction;
use crate::{
    State,
    blocks::{Copies, Part},
    items::Kind,
    ui::*,
};
use rune::{Color, El, Tx, el, row};
use rune_theme_opencode::icons as ic;

pub fn message_actions(s: &State, i: usize, copies: &Copies) -> El {
    let bar = row()
        .center_y()
        .gap(1.)
        .radius(10.)
        .px(2.)
        .group_opacity(0., 1.)
        .motion(rune::tok::motion::SNAPPY);
    let mut bar = if is_solid() {
        bar.fill(Color::srgba(0x212121ff))
            .border(1., Color::WHITE.alpha(0.12))
    } else {
        bar.fill(Color::srgba(0x101010cc))
            .border(0.8, Color::WHITE.alpha(0.14))
    };
    let history = &s.current().history;
    let item = &history.items[i];
    if let Some(time) = item
        .started_ms
        .or_else(|| history.turns.get(item.turn())?.start)
        .and_then(crate::timing::local_time)
    {
        bar = bar.child(label(time, 12., 470.).px(6.).color(muted()));
    }
    if !item.body.is_empty() {
        bar = bar.child(
            copies
                .button(Part::Answer, "复制原消息", move |s| {
                    s.current().history.items[i].body.clone()
                })
                .size(27., 27.),
        );
    }
    if s.current().can_change_history() {
        bar = bar
            .child(
                icon_button(&ic::PENCIL_LINE, "编辑并重发")
                    .size(27., 27.)
                    .key(format!("edit-{i}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.edit_message(i, tx)),
            )
            .child(
                icon_button(&ic::RESET, "回退到这一轮之前")
                    .size(27., 27.)
                    .key(format!("revert-{i}"))
                    .on_press(move |s: &mut State| s.confirm_revert(i)),
            );
    }
    bar.pin(None, None, Some(5.), Some(0.))
}

pub fn answer_actions(s: &State, i: usize, copies: &Copies) -> El {
    let c = s.current();
    let h = &c.history;
    let item = &h.items[i];
    let mut bar = row().center_y().gap(2.);
    if !item.body.is_empty() {
        bar = bar.child(copies.button(Part::Answer, "复制回答", move |s| {
            s.current().history.items[i].body.clone()
        }));
    }
    if c.can_change_history() {
        bar = bar.child(
            icon_button(&ic::BRANCH, "从此处创建分支")
                .key(format!("fork-{i}"))
                .on_press(move |s: &mut State| s.change_history(HistoryAction::ForkAt(i))),
        );
        if h.items.last().unwrap().turn() == item.turn()
            && let Some(&first) = h
                .prompts
                .iter()
                .rev()
                .take_while(|&&j| h.items[j].turn() == item.turn())
                .last()
        {
            bar = bar.child(
                icon_button(&ic::REFRESH, "重新生成")
                    .key(format!("regenerate-{i}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.regenerate(first, tx)),
            );
        }
    }
    if let Some(duration) = h.turns.get(item.turn()).and_then(|time| time.elapsed(item)) {
        bar = bar.child(
            label(duration, 12., 450.)
                .color(muted())
                .group_opacity(0., 1.),
        );
    }
    bar
}

pub fn confirm_resend(s: &State, index: usize, generation: u64) -> El {
    let c = s.current();
    let h = &c.history;
    let cancel = secondary("取消").on_press(|s: &mut State, tx: &mut Tx| {
        s.menu = None;
        tx.focus("prompt", false);
    });
    let mut panel = floating_panel()
        .w(432.)
        .shrink()
        .min_h(0.)
        .scroll(rune::ScrollSpec::default())
        .padding(18.)
        .gap(12.)
        .hit();
    if h.generation() != generation {
        return dialog_layer().child(
            panel
                .child(label("会话已更新，请重新选择消息", 14., 530.))
                .child(cancel),
        );
    }
    let item = &h.items[index];
    let turns = h.items[index..]
        .iter()
        .map(|m| m.turn())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let title = if c.input.history_edit.is_some() {
        "发送编辑后的消息"
    } else {
        "重新生成回答"
    };
    panel = panel
        .child(label(title, 16., 620.))
        .child(label(&item.body, 13., 520.).truncate().color(muted()))
        .child(label("新分支从本轮之前开始，原会话完整保留。", 13., 500.).wrap_anywhere())
        .child(
            label(
                format!("回退重发将移除原会话从本轮起的 {turns} 轮记录，包含同轮插队消息。"),
                13.,
                500.,
            )
            .color(Tone::Warning.ink())
            .wrap_anywhere(),
        )
        .child(
            label("两种方式均使用当前工作区的文件。", 13., 460.)
                .color(muted())
                .wrap_anywhere(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.)
                .child(cancel)
                .child(danger("回退并重发").key("resend-original").on_press(
                    |s: &mut State, tx: &mut Tx| s.confirm_resend(super::Destination::Original, tx),
                ))
                .child(primary("在新分支重发").key("resend-branch").on_press(
                    |s: &mut State, tx: &mut Tx| s.confirm_resend(super::Destination::Branch, tx),
                )),
        );
    dialog_layer().child(appear(panel))
}

pub fn confirm(s: &State, i: usize) -> El {
    let c = s.current();
    let Some(item) = c
        .history
        .items
        .get(i)
        .filter(|item| item.kind == Kind::User)
    else {
        return el()
            .pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .center()
            .child(secondary("消息已更新，关闭").on_press(|s: &mut State| s.menu = None));
    };
    let title = "回退到这一轮之前？";
    let warning = "将移除这一轮和之后的全部对话记录，包括同轮插队的消息。";
    let mut panel = floating_panel()
        .w(456.)
        .shrink()
        .min_h(0.)
        .scroll(rune::ScrollSpec::default())
        .padding(17.)
        .gap(12.)
        .hit()
        .child(label(title, 16., 620.))
        .child(label(&item.body, 13., 520.).truncate().color(accent()))
        .child(label(warning, 13., 460.).wrap_anywhere().color(muted()));
    panel = panel.child(crate::git::checkpoint(s, i));
    let key = item.key.clone();
    let confirm = danger("仅回退对话")
        .key("confirm-revert")
        .on_press(move |s: &mut State| {
            if !s
                .current()
                .history
                .items
                .get(i)
                .is_some_and(|m| m.key == key)
            {
                s.menu = None;
                s.toast("消息已更新，请重新选择");
                return;
            }
            s.change_history(HistoryAction::RevertBefore(i));
        });
    let cancel = secondary("取消")
        .focusable(true)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.menu = None;
            tx.focus("prompt", false);
        });
    panel = panel.child(
        row()
            .key("confirm-revert-actions")
            .w_full()
            .justify_end()
            .gap(6.)
            .child(cancel)
            .child(confirm),
    );
    dialog_layer().child(appear(panel))
}
