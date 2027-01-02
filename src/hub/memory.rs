use super::*;
use rune::el;

#[derive(Default)]
pub(super) struct Memory {
    pub(super) changing: Option<String>,
    modes: HashMap<String, bool>,
    status: Option<(u64, bool)>,
    summary: Option<String>,
}
pub(super) fn load(s: &mut State) {
    s.hub.memory.status = None;
    s.hub.memory.summary = None;
    send(s, Op::Memory, json!({}));
    if let Some(thread) = loaded(s) {
        send(s, Op::Summary, json!({"threadId":thread}));
    } else if s.hub.thread.is_some() {
        s.subscribe_for_memory(s.hub.chat);
    }
}
fn set(s: &mut State, enable: bool) {
    let thread = s.hub.thread.clone().unwrap();
    s.hub.memory.changing = Some(thread.clone());
    send(
        s,
        Op::Mode(enable),
        json!({"threadId":thread,"mode":if enable {"enabled"} else {"disabled"}}),
    );
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    match op {
        Op::Memory => {
            if let (Some(n), Some(ready)) =
                (r["v2ConsolidatedThreads"].as_u64(), r["v2Ready"].as_bool())
            {
                s.hub.memory.status = Some((n, ready));
            } else {
                s.hub.warn("记忆状态数据不完整");
            }
        }
        Op::Summary => {
            if let Some(thread) = s.hub.thread.clone() {
                let parsed_mode = r["mode"]
                    .as_str()
                    .or_else(|| r["memoryMode"].as_str())
                    .and_then(|mode| match mode {
                        "enabled" => Some(true),
                        "disabled" => Some(false),
                        _ => None,
                    })
                    .or_else(|| {
                        r["summary"]
                            .as_str()
                            .filter(|text| !text.trim().is_empty())
                            .map(|_| true)
                    });
                if let Some(enabled) = parsed_mode {
                    s.hub.memory.modes.insert(thread, enabled);
                }
            }
            s.hub.memory.summary = Some(
                r["summary"]
                    .as_str()
                    .unwrap_or("当前会话暂无可用记忆摘要")
                    .into(),
            );
        }
        Op::Mode(enable) => {
            let thread = s.hub.memory.changing.take().unwrap();
            s.hub.memory.modes.insert(thread.clone(), enable);
            s.toast(if enable {
                "已启用会话记忆"
            } else {
                "已停用会话记忆"
            });
            if visible(s, Tab::Memory) && s.hub.thread.as_ref() == Some(&thread) {
                load(s);
            }
        }
        Op::Reset => {
            s.hub.memory.summary = None;
            s.toast("已清空跨会话记忆");
            if visible(s, Tab::Memory) {
                load(s);
            }
        }
        _ => unreachable!(),
    }
}
pub(super) fn view(s: &State) -> El {
    let h = &s.hub;
    let m = &h.memory;
    let mut global = card().child(
        bar()
            .child(heading("跨会话记忆"))
            .child(el().grow(1.))
            .child(
                danger_action("清空全部记忆…", h.busy(), |s| {
                    confirm(
                        s,
                        "清空所有会话的记忆？此操作无法撤销。".into(),
                        Op::Reset,
                        Value::Null,
                    )
                })
                .key("hub-reset"),
            ),
    );
    if let Some((count, ready)) = m.status {
        let (state, tone) = if ready {
            ("已就绪", crate::ui::Tone::Success)
        } else {
            ("尚未就绪", crate::ui::Tone::Warning)
        };
        global = global.child(
            rune::row()
                .w_full()
                .center_y()
                .flex_wrap()
                .gap(6.)
                .child(crate::ui::badge("Memory V2", crate::ui::Tone::Neutral))
                .child(crate::ui::badge(state, tone))
                .child(crate::ui::badge(
                    format!("已整合 {count} 个会话"),
                    crate::ui::Tone::Neutral,
                )),
        );
    }
    let mut body = scroll("hub-memory-body").child(global);
    if let Some(thread) = &h.thread {
        let mode = m.modes.get(thread).copied();
        let locked = h.busy() || loaded(s).is_none();
        let mut current = card().child(heading(s.current().title())).child(
            bar()
                .child(note("当前会话记忆"))
                .child(el().grow(1.))
                .child(
                    action(
                        if mode == Some(true) {
                            "已启用"
                        } else {
                            "启用"
                        },
                        locked || mode == Some(true),
                        |s| set(s, true),
                    )
                    .key("hub-memory-on"),
                )
                .child(
                    action(
                        if mode == Some(false) {
                            "已停用"
                        } else {
                            "停用"
                        },
                        locked || mode == Some(false),
                        |s| set(s, false),
                    )
                    .key("hub-memory-off"),
                ),
        );
        if let Some(summary) = &m.summary {
            current = current.child(note(summary));
        } else if h.pending.contains_key(&Op::Summary)
            || s.current().session.subscription.changing()
        {
            current = current.child(note("正在读取会话记忆…"));
        }
        body = body.child(current);
    } else {
        body = body.child(note("开始对话后可以查看摘要和设置单会话记忆模式"));
    }
    column().child(body)
}
