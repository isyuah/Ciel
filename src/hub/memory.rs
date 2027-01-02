use super::*;
use rune::el;
mod store;

#[derive(Default)]
pub(super) struct Memory {
    pub(super) changing: Option<String>,
    modes: HashMap<String, bool>,
    status: Option<(u64, bool)>,
    summary: Option<String>,
    input: rune::TextEdit,
    query: String,
    page: store::Page,
    offset: usize,
    selected: Option<usize>,
    confirming: bool,
    loading_thread: Option<String>,
    loading: Option<rune::Latest<anyhow::Result<store::Page>>>,
    deleting: Option<rune::Latest<anyhow::Result<()>>>,
}
fn browse(s: &mut State, offset: usize) {
    let (Some(root), Some(wake)) = (s.config.home.clone(), s.waker.clone()) else {
        return;
    };
    let thread = s.hub.thread.clone();
    let m = &mut s.hub.memory;
    m.selected = None;
    m.confirming = false;
    m.loading_thread = thread.clone();
    m.offset = offset;
    m.page = Default::default();
    let job = rune::Latest::new(wake);
    job.request(m.query.clone(), move |query| {
        store::load(&root, thread.as_deref(), &query, offset)
    });
    m.loading = Some(job);
}
fn search(s: &mut State) {
    let m = &mut s.hub.memory;
    m.query = m.input.text.trim().into();
    browse(s, 0);
}
pub(super) fn poll(s: &mut State) -> bool {
    let m = &mut s.hub.memory;
    if let Some(result) = m.deleting.as_ref().and_then(rune::Latest::take) {
        m.deleting = None;
        match result {
            Ok(()) => {
                s.toast("已删除所选原始记忆");
                if visible(s, Tab::Memory) {
                    load(s);
                }
            }
            Err(error) => report(s, format!("删除记忆失败，{error}")),
        }
        return true;
    }
    if let Some(result) = m.loading.as_ref().and_then(rune::Latest::take) {
        m.loading = None;
        if !visible(s, Tab::Memory) {
            return false;
        }
        let m = &mut s.hub.memory;
        if m.loading_thread != s.hub.thread {
            return false;
        }
        match result {
            Ok(page) => {
                if let (Some(thread), Some(mode)) = (&s.hub.thread, page.mode.as_deref()) {
                    m.modes.insert(thread.clone(), mode == "enabled");
                }
                m.page = page;
            }
            Err(error) => report(s, format!("读取本地记忆失败，{error}")),
        }
        return true;
    }
    false
}

pub(super) fn load(s: &mut State) {
    search(s);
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
                        if s.hub.memory.page.mode.is_some() {
                            return None;
                        }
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
            current = current.child(markdown(summary));
        } else if h.pending.contains_key(&Op::Summary)
            || s.current().session.subscription.changing()
        {
            current = current.child(note("正在读取会话记忆…"));
        }
        body = body.child(current);
    } else {
        body = body.child(note("开始对话后可以查看摘要和设置单会话记忆模式"));
    }
    if s.config.home.is_some() {
        body = body.child(library(s));
    }
    column().child(body)
}
fn library(s: &State) -> El {
    let m = &s.hub.memory;
    let locked = s.hub.busy() || m.deleting.is_some();
    let mut list = card().child(heading("本地原始记忆")).child(
        bar()
            .child(
                ui::search(&m.input, "memory-query", "搜索会话、正文或摘要")
                    .grow(1.)
                    .shrink()
                    .on_edit(|s: &mut State| &mut s.hub.memory.input)
                    .on_submit(|s: &mut State, _| search(s)),
            )
            .child(action("搜索", locked, search)),
    );
    if m.loading.is_some() {
        return list.child(note("正在读取记忆…"));
    }
    if let Some(i) = m.selected {
        let record = &m.page.records[i];
        let mut actions = bar().child(ghost_action("返回列表", locked, |s| {
            s.hub.memory.selected = None;
            s.hub.memory.confirming = false;
        }));
        if m.confirming {
            actions = actions
                .child(note("仅删除本条原始记忆，已整合摘要可能保留内容。").shrink())
                .child(ghost_action("取消", locked, |s| {
                    s.hub.memory.confirming = false
                }))
                .child(danger_action("确认删除", locked, move |s| {
                    let m = &mut s.hub.memory;
                    let job = rune::Latest::new(s.waker.clone().unwrap());
                    job.request(m.page.records[i].clone(), |record| store::delete(&record));
                    m.deleting = Some(job);
                }));
        } else {
            actions = actions.child(danger_action("删除这条记忆…", locked, |s| {
                s.hub.memory.confirming = true
            }));
        }
        return list
            .child(actions)
            .child(note(&record.thread))
            .child(markdown(&record.raw))
            .child(heading("会话摘要"))
            .child(markdown(&record.summary));
    }
    for (i, record) in m.page.records.iter().enumerate() {
        let title = if record.title.is_empty() {
            &record.thread
        } else {
            &record.title
        };
        list = list.child(
            bar()
                .key(format!("memory-{}-{}", record.version, record.thread))
                .child(ui::badge(record.version, ui::Tone::Neutral))
                .child(
                    ui::label(title, 13., 510.)
                        .grow(1.)
                        .shrink()
                        .truncate()
                        .help(record.thread.clone()),
                )
                .child(ghost_action("查看", locked, move |s| {
                    s.hub.memory.selected = Some(i)
                })),
        );
    }
    if m.page.records.is_empty() {
        list = list.child(note("暂无匹配的原始记忆"));
    }
    let offset = m.offset;
    list.child(
        bar()
            .child(ghost_action("上一页", locked || offset == 0, move |s| {
                browse(s, offset - store::PAGE)
            }))
            .child(note(format!("第 {} 页", 1 + offset / store::PAGE)))
            .child(ghost_action(
                "下一页",
                locked || !m.page.next,
                move |s| browse(s, offset + store::PAGE),
            )),
    )
}
