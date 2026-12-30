#[cfg(test)]
use crate::ChatId;
use crate::{
    State,
    items::{Detail, Item, Kind},
    ui,
};
use rune::{Color, El, LiveText, Tx, col, el, row};
use std::collections::{HashMap, HashSet};

// Only mounted, running cards publish ticks. LiveText keeps Markdown and row heights cached.
#[derive(Default)]
pub struct Timers {
    mounted: HashMap<String, (u64, LiveText)>,
    second: i64,
}
impl Timers {
    fn label(&self, key: String, start: u64) -> El {
        let text = self
            .mounted
            .get(&key)
            .map(|(_, text)| text.clone())
            .unwrap_or_else(|| LiveText::new("0 秒"));
        let remove = key.clone();
        ui::label("", 12., 450.)
            .key(key.clone())
            .size(90., 18.)
            .color(ui::muted())
            .live_text(&text)
            .on_mount(move |s: &mut State, tx| {
                s.timeline
                    .timers
                    .mounted
                    .insert(key.clone(), (start, text.clone()));
                s.timeline.timers.second = -1;
                tx.request_poll();
                tx.live_only();
            })
            .on_unmount(move |s: &mut State, tx| {
                s.timeline.timers.mounted.remove(&remove);
                tx.live_only();
            })
    }
    pub fn poll(&mut self, tx: &mut Tx) {
        if self.mounted.is_empty() || !tx.window_visible() {
            return;
        }
        let now = tx.unix_ms().max(0);
        let second = now / 1000;
        tx.wake_at_unix((second + 1) * 1000);
        if self.second == second {
            return;
        }
        self.second = second;
        for (start, label) in self.mounted.values() {
            let elapsed = (now as u64).saturating_sub(*start) / 1000;
            label.set(if elapsed < 60 {
                format!("{elapsed} 秒")
            } else {
                crate::output::duration(elapsed * 1000)
            });
        }
    }
}

#[derive(Default)]
struct Member<'a> {
    id: &'a str,
    name: &'a str,
    role: &'a str,
    task: &'a str,
    model: &'a str,
    effort: &'a str,
    status: &'a str,
    update: &'a str,
    start: Option<u64>,
    end: Option<u64>,
}
impl Member<'_> {
    fn running(&self) -> bool {
        matches!(
            self.status,
            "started" | "interacted" | "running" | "pendingInit" | "active"
        )
    }
    fn badge(&self) -> (&'static str, Color) {
        let (name, color) = match self.status {
            "completed" | "idle" => ("已完成", 0x84dcc3ff),
            "errored" | "systemError" | "failed" => ("失败", 0xff989fff),
            "interrupted" => ("已中断", 0xffcc83ff),
            "notFound" => ("未找到", 0xff989fff),
            "shutdown" => ("已关闭", 0xb8b9c8ff),
            "waitingOnApproval" => ("等待审批", 0xffcc83ff),
            "waitingOnUserInput" => ("等待输入", 0xffcc83ff),
            "pendingInit" => ("启动中", 0x9fcfffff),
            _ if self.running() => ("运行中", 0x9fcfffff),
            _ => ("状态未知", 0xb8b9c8ff),
        };
        (name, Color::srgba(color))
    }
}
fn members<'a>(s: &'a State, steps: &'a [Item]) -> Vec<Member<'a>> {
    let history = &s.current().history;
    let mut seen = HashSet::new();
    let mut members = Vec::new();
    for step in steps {
        let Detail::Agents { targets, .. } = &step.detail else {
            continue;
        };
        for target in targets {
            let id = target.thread.as_str();
            if id.is_empty() || !seen.insert(id) {
                continue;
            }
            let mut m = Member {
                id,
                name: id,
                ..Default::default()
            };
            for &(index, slot) in &history.agent_events[id] {
                let item = &history.items[index];
                let Detail::Agents {
                    targets,
                    model,
                    effort,
                } = &item.detail
                else {
                    unreachable!()
                };
                let event = &targets[slot];
                if !event.path.is_empty() {
                    m.name = &event.path;
                }
                if !event.status.is_empty() {
                    m.status = &event.status;
                } else if item.failed() {
                    m.status = &item.status;
                } else if m.status.is_empty() && item.live() {
                    m.status = "pendingInit";
                }
                if !item.body.is_empty() && m.task.is_empty() {
                    m.task = &item.body;
                }
                if !model.is_empty() {
                    m.model = model;
                }
                if !effort.is_empty() {
                    m.effort = effort;
                }
                if !event.message.is_empty() {
                    m.update = &event.message;
                }
                m.start = m.start.or(item.started_ms);
                if m.running() {
                    m.end = None;
                } else if !m.status.is_empty() && m.end.is_none() {
                    m.end = item.completed_ms.or_else(|| {
                        item.started_ms
                            .map(|t| t.saturating_add(item.duration_ms.unwrap_or_default()))
                    });
                }
            }
            if let Some(&idx) = s.sessions.threads.get(id) {
                let c = &s.sessions[idx];
                m.role = &c.meta.agent_role;
                if !c.meta.nickname.is_empty() {
                    m.name = &c.meta.nickname;
                } else if !c.meta.name.is_empty() {
                    m.name = &c.meta.name;
                }
                if m.task.is_empty() {
                    m.task = &c.meta.preview;
                }
                if m.model.is_empty() {
                    m.model = c
                        .runtime
                        .resolved_model
                        .as_deref()
                        .or(c.input.options.model.as_deref())
                        .unwrap_or_default();
                }
                if m.effort.is_empty() {
                    m.effort = c.input.options.effort.as_deref().unwrap_or_default();
                }
                if c.turn_state.failed || c.meta.status == "systemError" {
                    m.status = "errored";
                } else if c.waiting() {
                    m.status = if c.meta.status == "waitingOnUserInput" {
                        "waitingOnUserInput"
                    } else {
                        "waitingOnApproval"
                    };
                } else if c.busy() || c.meta.status == "active" {
                    m.status = "running";
                } else if c.meta.status == "idle" && (m.running() || m.status.is_empty()) {
                    m.status = "idle";
                }
                if let Some(first) = c.history.items.first() {
                    m.start = m.start.or(first.started_ms);
                }
                if !m.running() && !c.waiting() {
                    m.end = m.end.or_else(|| c.history.items.last()?.completed_ms);
                }
                if let Some(issue) = &c.turn_state.issue {
                    m.update = &issue.detail;
                } else if let Some(last) = c
                    .history
                    .items
                    .last()
                    .filter(|v| v.kind != Kind::User && !v.body.is_empty())
                {
                    m.update = &last.body;
                }
            }
            members.push(m);
        }
    }
    members
}
pub fn summary(s: &State, steps: &[Item]) -> (String, El) {
    let agents = members(s, steps);
    let total = agents.len();
    let live = agents.iter().filter(|a| a.running()).count();
    let done = agents
        .iter()
        .filter(|a| matches!(a.status, "completed" | "idle"))
        .count();
    let title = if total == 0 {
        steps[0].title.clone()
    } else if live > 0 {
        format!("{live} / {total} 个智能体运行中")
    } else if done == total {
        format!("{total} 个智能体已完成")
    } else {
        format!("{total} 个智能体 · {done} 个已完成")
    };
    let mut cluster = row().center_y().gap(2.);
    for a in agents.iter().take(4) {
        let color = a.badge().1;
        cluster = cluster.child(
            el().size(18., 18.)
                .radius(9.)
                .center()
                .fill(color.alpha(0.2))
                .child(
                    ui::label(a.name.chars().next().unwrap().to_string(), 11., 660.).color(color),
                ),
        );
    }
    let line = row()
        .center_y()
        .gap(7.)
        .child(cluster)
        .child(ui::label(&title, 13., 560.));
    (title, line)
}
pub fn panel(s: &State, steps: &[Item]) -> El {
    let mut panel = col().w_full().pl(25.).gap(5.);
    for a in members(s, steps) {
        let (status, color) = a.badge();
        let id = a.id.to_owned();
        let mut line = row()
            .center_y()
            .w_full()
            .flex_wrap()
            .gap(6.)
            .child(ui::label(a.name, 13., 590.).shrink().truncate())
            .children(
                (!a.role.is_empty()).then(|| ui::badge(a.role, ui::Tone::Accent).h(19.).px(6.)),
            )
            .children(
                (!a.model.is_empty()).then(|| ui::badge(a.model, ui::Tone::Neutral).h(19.).px(6.)),
            )
            .children(
                (!a.effort.is_empty())
                    .then(|| ui::badge(a.effort, ui::Tone::Neutral).h(19.).px(6.)),
            )
            .child(
                ui::label(status, 11.5, 560.)
                    .color(color)
                    .fill(color.alpha(0.14))
                    .border(0.6, color.alpha(0.32))
                    .px(7.)
                    .py(2.)
                    .radius(9.),
            );
        if let Some(start) = a.start
            && (a.running() || matches!(a.status, "waitingOnApproval" | "waitingOnUserInput"))
        {
            let timer = format!("timer-{}-{id}-{start}", steps[0].key);
            line = line.child(s.timeline.timers.label(timer, start));
        } else if let Some(ms) = a
            .end
            .zip(a.start)
            .and_then(|(end, start)| end.checked_sub(start))
            .filter(|&ms| ms > 0)
        {
            line = line.child(ui::label(crate::output::duration(ms), 12., 450.).color(ui::muted()));
        }
        let mut card = col()
            .w_full()
            .px(9.)
            .py(9.)
            .gap(5.)
            .radius(10.)
            .fill(Color::WHITE.alpha(0.05))
            .hover_fill(Color::WHITE.alpha(0.1))
            .child(line)
            .help(a.id)
            .key(format!("agent-{}-{id}", steps[0].key))
            .on_press(move |s: &mut State| s.open_thread(&id));
        for value in [a.task, a.update].into_iter().filter(|v| !v.is_empty()) {
            card = card.child(
                ui::label(value.chars().take(320).collect::<String>(), 13., 450.)
                    .wrap_anywhere()
                    .selectable(true)
                    .color(ui::muted()),
            );
        }
        panel = panel.child(card);
    }
    for step in steps
        .iter()
        .filter(|v| matches!(&v.detail, Detail::Agents{targets,..} if targets.is_empty()))
    {
        panel = panel.child(
            row()
                .gap(6.)
                .child(ui::label(&step.title, 13., 540.))
                .child(crate::output::badge(step)),
        );
        if !step.body.is_empty() {
            panel = panel.child(
                ui::label(&step.body, 13., 450.)
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
    }
    panel
}

#[test]
fn collaboration_has_its_own_disclosure_and_tracks_later_results() {
    use crate::items::Row;
    use serde_json::json;
    let mut s = State::new();
    let h = &mut s.sessions[ChatId(0)].history;
    for v in [
        json!({"id":"a","type":"collabAgentToolCall","receiverThreadIds":["kid"],"prompt":"inspect","model":"model"}),
        json!({"id":"b","type":"subAgentActivity","agentThreadId":"kid","agentPath":"Euler","kind":"started"}),
        json!({"id":"c","type":"commandExecution"}),
        json!({"id":"d","type":"collabAgentToolCall","agentsStates":{"kid":{"status":"completed","message":"done"}}}),
    ] {
        h.snapshot(Item::parse("t", &v, false).unwrap());
    }
    assert_eq!(
        h.rows,
        [Row::Group(0, 2), Row::Group(2, 3), Row::Group(3, 4)]
    );
    h.expand(1);
    assert_eq!(h.rows[1], Row::Agents(0, 2));
    assert_eq!(h.group_start(2), 2);
    let steps = &s.current().history.items[..2];
    assert_eq!(summary(&s, steps).0, "1 个智能体已完成");
    let m = &members(&s, steps)[0];
    assert_eq!(
        (m.name, m.task, m.model, m.update),
        ("Euler", "inspect", "model", "done")
    );
    let mut rt = rune::Runtime::new(
        s,
        |s, _| panel(s, &s.current().history.items[..2]),
        (600., 400.),
        rune::Env::new(true, 1.),
    );
    rt.click("agent-t/a-kid");
    assert_eq!(rt.state.sessions.open.as_ref().unwrap().1, "kid");
}

#[test]
fn elapsed_time_follows_visible_agents_then_freezes_at_completion() {
    use serde_json::json;
    use std::time::{Duration, UNIX_EPOCH};
    let mut rt = crate::app().headless_runtime((1020., 780.), rune::Env::new(true, 1.));
    let h = &mut rt.state.sessions[ChatId(0)].history;
    let event = json!({"id":"start","type":"subAgentActivity","agentThreadId":"kid","kind":"started","startedAtMs":1000});
    h.snapshot(Item::parse("t", &event, false).unwrap());
    h.expand(0);
    rt.set_wall_time(UNIX_EPOCH + Duration::from_secs(6));
    rt.frame(0.);
    rt.frame(0.01);
    let text = &rt.state.timeline.timers.mounted.values().next().unwrap().1;
    assert_eq!(&*text.get(), "5 秒");
    let event = json!({"id":"done","type":"subAgentActivity","agentThreadId":"kid","kind":"completed","completedAtMs":8000});
    rt.update(move |s, _| {
        s.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse("t", &event, false).unwrap());
    });
    rt.frame(0.02);
    assert!(rt.state.timeline.timers.mounted.is_empty());
    let member = &members(&rt.state, &rt.state.current().history.items)[0];
    assert_eq!(member.end.unwrap() - member.start.unwrap(), 7000);
}
