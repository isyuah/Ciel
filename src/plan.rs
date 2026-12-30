use crate::ChatId;
use crate::{
    State,
    chat::{Draft, Options, Outgoing, Request},
    items::Kind,
    preferences::Generative,
    ui::*,
};
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Plan {
    steps: Vec<Step>,
    explanation: Option<String>,
    expanded: bool,
    creating: Option<Execution>,
}
struct Execution {
    markdown: String,
    options: Options,
    generative: Generative,
}
#[derive(serde::Deserialize)]
struct Step {
    step: String,
    status: Status,
}
#[derive(serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Status {
    Pending,
    InProgress,
    Completed,
}
impl Plan {
    pub fn update(&mut self, p: &Value) {
        if let Ok(steps) = serde_json::from_value(p["plan"].clone()) {
            self.steps = steps;
            self.explanation = p["explanation"].as_str().map(str::to_owned);
        }
    }
    pub fn finish(&mut self) {
        self.steps.clear();
        self.explanation = None;
    }
    pub fn cancel(&mut self) {
        self.creating = None;
    }
}
impl State {
    pub fn toggle_plan(&mut self, tx: &mut Tx) {
        self.menu = None;
        if !self.config.collaboration {
            self.toast("此连接尚未提供 Plan 模式");
            return;
        }
        self.set_plan(self.sessions.active, !self.current().input.options.plan);
        crate::composer::focus_prompt(self, tx);
    }
    pub fn set_plan(&mut self, id: ChatId, enabled: bool) {
        let chat = &mut self.sessions[id];
        chat.input.options.plan = enabled;
        if let Some(thread) = &chat.meta.thread
            && chat.outbox.editing.is_none()
        {
            if enabled {
                self.prefs.plan_threads.insert(thread.clone());
            } else {
                self.prefs.plan_threads.remove(thread);
            }
            self.save_prefs();
        }
    }
    pub fn send_generated(&mut self, id: ChatId, prompt: String) {
        let c = &mut self.sessions[id];
        c.outbox.next_message += 1;
        c.outbox.queue.push_back(Outgoing {
            id: c.outbox.next_message,
            draft: Draft {
                text: TextEdit::new(prompt),
                ..Default::default()
            },
            options: c.input.options.clone(),
            mode: crate::chat::SendMode::Queue,
        });
        c.outbox.state.resume();
        self.save_draft(id);
        self.advance(id);
    }
    fn execute_plan(&mut self, i: usize, new: bool) {
        let id = self.sessions.active;
        let c = &mut self.sessions[id];
        if !c.can_change_history() || c.turn_state.plan.creating.is_some() || c.meta.archived {
            return;
        }
        if new {
            let mut options = c.input.options.clone();
            options.plan = false;
            c.turn_state.plan.creating = Some(Execution {
                markdown: c.history.items[i].body.clone(),
                options,
                generative: self.prefs.generative,
            });
            let params = json!({"cwd":c.workspace.project,"excludeOrigins":true});
            self.chat_request(Request::PlanProject(id), params);
        } else {
            self.set_plan(id, false);
            self.send_generated(id, "请按上述已批准的计划开始实现，并验证结果。".into());
        }
    }
    pub fn start_plan_thread(&mut self, id: ChatId, project: &Value) {
        let c = &self.sessions[id];
        let plan = c.turn_state.plan.creating.as_ref().unwrap();
        let mut params = c.start_params(project, &plan.options, plan.generative);
        params["model"] = json!(plan.options.model);
        self.chat_request(Request::NewPlan(id), params);
    }
    pub fn prepare_plan(&mut self, id: ChatId, r: &Value) {
        let Some(thread) = r["thread"]["id"].as_str() else {
            self.sessions[id].turn_state.plan.cancel();
            self.notices.report("新会话缺少 ID");
            return;
        };
        self.register(&r["thread"]);
        let dest = self.sessions.threads[thread];
        let plan = self.sessions[id].turn_state.plan.creating.as_ref().unwrap();
        let options = plan.options.clone();
        let generative = plan.generative;
        let params = json!({"threadId":thread,"markdown":plan.markdown});
        let c = &mut self.sessions[dest];
        c.configure_session(r, options.controls.config());
        c.session.generative = Some(generative);
        c.history.loading = true;
        c.input.options = options;
        self.chat_request(Request::PreparePlan(id, dest), params);
    }
    pub fn plan_prepared(&mut self, id: ChatId, dest: ChatId, r: &Value) {
        self.sessions[id].turn_state.plan.cancel();
        self.sessions[dest].history.loading = false;
        let Some(prompt) = r["prompt"].as_str().filter(|p| !p.is_empty()) else {
            self.notices.report("未能准备计划执行指令");
            return;
        };
        self.sessions.select_branch = Some((id, dest));
        self.send_generated(dest, prompt.to_owned());
    }
}
pub fn toggle(s: &State) -> El {
    let on = s.current().input.options.plan;
    let tint = if on {
        Color::srgba(0xc2d8ffff)
    } else {
        Color::WHITE.alpha(0.70)
    };
    let pill = row()
        .key("plan-mode")
        .h(28.)
        .px(9.)
        .center_y()
        .gap(5.)
        .radius(14.)
        .role("button")
        .label("Plan")
        .hover_fill(Color::WHITE.alpha(0.10))
        .help("切换 Plan 规划模式 · Shift+Tab")
        .child(rune::icon(&ic::CHECKLIST, 16.).color(tint))
        .child(label("Plan", 12.5, 560.).color(tint))
        .on_press(State::toggle_plan);
    if on {
        let (bg, stroke, _) = Tone::Accent.colors();
        pill.fill(bg).border(0.8, stroke)
    } else {
        pill
    }
}
pub fn banner() -> El {
    let (bg, stroke, ink) = Tone::Accent.colors();
    row()
        .key("plan-banner")
        .w_full()
        .px(10.)
        .py(6.)
        .center_y()
        .gap(8.)
        .radius(10.)
        .fill(bg)
        .border(0.8, stroke)
        .child(rune::icon(&ic::CHECKLIST, 15.).color(ink))
        .child(badge("Plan 规划模式", Tone::Accent).h(20.).px(7.))
        .child(
            label("仅输出方案，不直接改代码", 12.5, 510.)
                .color(ink)
                .grow(1.)
                .shrink()
                .wrap_anywhere(),
        )
        .child(
            ghost("退出")
                .h(26.)
                .px(8.)
                .child(keycap("Shift+Tab"))
                .on_press(State::toggle_plan),
        )
}
pub fn tracker(s: &State) -> Option<El> {
    let p = &s.current().turn_state.plan;
    if p.steps.is_empty() {
        return None;
    }
    let done = p
        .steps
        .iter()
        .filter(|st| st.status == Status::Completed)
        .count();
    let label_text = p
        .steps
        .iter()
        .find(|st| st.status == Status::InProgress)
        .map(|st| st.step.as_str())
        .unwrap_or_default();
    let progress = done as f32 / p.steps.len() as f32;
    let bar = row()
        .size(58., 5.)
        .radius(3.)
        .fill(Color::WHITE.alpha(0.12))
        .child(
            rune::el()
                .size(58. * progress, 5.)
                .radius(3.)
                .fill(Color::srgba(0xa8bfffff)),
        );
    let head = row()
        .key("plan-progress")
        .role("button")
        .label("任务进度")
        .focusable(true)
        .w_full()
        .center_y()
        .gap(10.)
        .child(bar)
        .child(
            rune::text(format!("{done} / {}", p.steps.len()))
                .font(rune::TextStyle::new(12., 540.).mono())
                .color(Color::WHITE),
        )
        .child(label(label_text, 13., 520.).truncate().shrink().grow(1.))
        .child(
            rune::icon(
                if p.expanded {
                    &ic::CHEVRON_DOWN
                } else {
                    &ic::CHEVRON_RIGHT
                },
                14.,
            )
            .color(muted()),
        )
        .on_press(|s: &mut State| {
            let plan = &mut s.sessions.current_mut().turn_state.plan;
            plan.expanded = !plan.expanded;
        });
    let mut card = inline_panel()
        .px(12.)
        .py(8.)
        .radius(12.)
        .gap(8.)
        .child(head);
    if p.expanded {
        let mut steps = col()
            .w_full()
            .gap(4.)
            .max_h(150.)
            .scroll(ScrollSpec::default());
        if let Some(note) = &p.explanation {
            steps = steps.child(label(note, 13., 480.).wrap_anywhere().color(muted()));
        }
        for st in &p.steps {
            let active = st.status == Status::InProgress;
            let marker = match st.status {
                Status::Completed => rune::icon(&ic::CHECK, 14.).color(Color::srgba(0x9de4baff)),
                Status::InProgress => rune::el().size(8., 8.).radius(4.).fill(accent()).shadow(
                    0.,
                    6.,
                    accent().alpha(0.75),
                ),
                Status::Pending => rune::el()
                    .size(8., 8.)
                    .radius(4.)
                    .border(1., Color::WHITE.alpha(0.48)),
            };
            steps = steps.child(
                row()
                    .w_full()
                    .gap(8.)
                    .py(2.)
                    .center_y()
                    .opacity(if st.status == Status::Completed {
                        0.68
                    } else {
                        1.
                    })
                    .child(rune::el().size(16., 18.).center().child(marker))
                    .child(
                        label(&st.step, 13., if active { 590. } else { 480. })
                            .color(if active { Color::WHITE } else { muted() })
                            .shrink()
                            .wrap_anywhere(),
                    ),
            );
        }
        card = card.child(divider()).child(steps);
    }
    Some(card)
}
pub fn card(s: &State, i: usize, body: El, copies: &crate::blocks::Copies) -> El {
    let c = s.current();
    let item = &c.history.items[i];
    let mut panel = col()
        .w_full()
        .padding(14.)
        .gap(12.)
        .radius(16.)
        .continuous_corners()
        .fill(if is_solid() {
            Color::srgba(0x1f1f1fff)
        } else {
            Color::srgba(0x141414cc)
        })
        .border_gradient(
            1.,
            Color::WHITE.alpha(if is_solid() { 0.14 } else { 0.16 }),
            Color::WHITE.alpha(0.05),
        );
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
    let fold = if item.expanded {
        &ic::CHEVRON_RIGHT
    } else {
        &ic::CHEVRON_DOWN
    };
    panel = panel.child(head.child(icon_button(fold, "展开或收起计划").on_press(
        move |s: &mut State| {
            s.sessions.current_mut().history.toggle_plan(i);
        },
    )));
    if !item.expanded {
        panel = panel.child(body);
    }
    if !item.live()
        && !c.meta.archived
        && c.can_change_history()
        && !item.body.is_empty()
        && !c.history.items[i + 1..]
            .iter()
            .any(|m| matches!(m.kind, Kind::User | Kind::Plan))
    {
        if c.turn_state.plan.creating.is_some() {
            return panel.child(label("正在准备新会话…", 13., 500.));
        }
        panel = panel.child(divider()).child(
            row()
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
    }
    panel
}
#[test]
fn progress_is_scoped_to_turn() {
    let mut p = Plan::default();
    p.update(&json!({"plan":[{"step":"构建","status":"inProgress"}]}));
    assert_eq!(p.steps.len(), 1);
    p.finish();
    assert!(p.steps.is_empty());
}
