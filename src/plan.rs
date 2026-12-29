use crate::{
    State,
    chat::{Draft, Outgoing},
    items::Kind,
    rpc::Request,
    ui::*,
};
use rune::{Color, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row};
use rune_kit::{Markdown, MarkdownStyle};
use rune_theme_opencode::{icons as ic, kit};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Plan {
    steps: Vec<Step>,
    explanation: Option<String>,
    expanded: bool,
    creating: Option<String>,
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
        self.set_plan(self.active, !self.current().options.plan);
        crate::composer::focus_prompt(self, tx);
    }
    pub fn set_plan(&mut self, id: usize, enabled: bool) {
        let chat = &mut self.chats[id];
        chat.options.plan = enabled;
        if let Some(thread) = &chat.thread
            && chat.editing.is_none()
        {
            if enabled {
                self.prefs.plan_threads.insert(thread.clone());
            } else {
                self.prefs.plan_threads.remove(thread);
            }
            self.save_prefs();
        }
    }
    pub fn send_generated(&mut self, id: usize, prompt: String) {
        let c = &mut self.chats[id];
        c.next_message += 1;
        c.queue.push_back(Outgoing {
            id: c.next_message,
            draft: Draft {
                text: TextEdit::new(prompt),
                files: vec![],
            },
            options: c.options.clone(),
            steer: false,
        });
        c.paused = false;
        self.save_draft(id);
        self.advance(id);
    }
    fn execute_plan(&mut self, i: usize, new: bool) {
        let id = self.active;
        let c = &mut self.chats[id];
        if !c.can_change_history() || c.plan.creating.is_some() || c.archived {
            return;
        }
        let markdown = c.history.items[i].body.clone();
        if new {
            c.plan.creating = Some(markdown);
            let params = json!({"cwd":c.project,"projectId":c.project_id,"model":c.options.model});
            self.request(Request::NewPlan(id), params);
        } else {
            self.set_plan(id, false);
            self.send_generated(
                id,
                format!("请按以下已批准的计划开始实现，并验证结果。\n\n{markdown}"),
            );
        }
    }
    pub fn prepare_plan(&mut self, id: usize, r: &Value) {
        let Some(thread) = r["thread"]["id"].as_str() else {
            self.chats[id].plan.cancel();
            self.error = Some("新会话缺少 ID".into());
            return;
        };
        self.register(&r["thread"]);
        let dest = self.rpc.threads[thread];
        let options = self.chats[id].options.clone();
        let c = &mut self.chats[dest];
        c.resumed = true;
        c.read = true;
        c.loading = true;
        c.options = options;
        c.options.plan = false;
        c.resolved_model = r["model"].as_str().map(str::to_owned);
        let params = json!({"threadId":thread,"markdown":self.chats[id].plan.creating});
        self.request(Request::PreparePlan(id, dest), params);
    }
    pub fn plan_prepared(&mut self, id: usize, dest: usize, r: &Value) {
        self.chats[id].plan.cancel();
        self.chats[dest].loading = false;
        let Some(prompt) = r["prompt"].as_str().filter(|p| !p.is_empty()) else {
            self.error = Some("未能准备计划执行指令".into());
            return;
        };
        self.rpc.select_branch = Some((id, dest));
        self.send_generated(dest, prompt.to_owned());
    }
}
pub fn toggle(s: &State) -> El {
    let on = s.current().options.plan;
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
        pill.fill(Color::srgba(0x5b82f62b))
            .border_gradient(1., Color::srgba(0x95b6ff66), Color::srgba(0x5b82f624))
            .child(
                rune::el()
                    .size(5., 5.)
                    .radius(3.)
                    .fill(tint)
                    .shadow(0., 5., tint),
            )
    } else {
        pill
    }
}
pub fn banner() -> El {
    row()
        .w_full()
        .px(9.)
        .center_y()
        .gap(6.)
        .radius(10.)
        .fill(Color::srgba(0x5b82f618))
        .child(rune::icon(&ic::CHECKLIST, 16.).color(Color::srgba(0xbcd4ffff)))
        .child(
            label("Plan 规划模式 · 仅输出方案，不直接改代码", 12.5, 520.)
                .color(Color::srgba(0xc4d9ffff))
                .grow(1.)
                .shrink()
                .wrap_anywhere(),
        )
        .child(
            ghost("退出")
                .child(keycap("Shift+Tab"))
                .on_press(State::toggle_plan),
        )
}
pub fn tracker(s: &State) -> El {
    let p = &s.current().plan;
    if p.steps.is_empty() {
        return rune::el();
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
    let mut card = col().w_full().gap(5.).child(
        button(format!(
            "{}  已完成 {done} / {}   {label_text}",
            if p.expanded { "▾" } else { "▸" },
            p.steps.len()
        ))
        .key("plan-progress")
        .on_press(|s: &mut State| {
            let plan = &mut s.chats[s.active].plan;
            plan.expanded = !plan.expanded;
        }),
    );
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
            let status = match st.status {
                Status::Pending => "○",
                Status::InProgress => "◉ 进行中",
                Status::Completed => "✓",
            };
            steps =
                steps.child(label(format!("{status}   {}", st.step), 13., 500.).wrap_anywhere());
        }
        card = card.child(steps);
    }
    card
}
pub fn card(s: &State, i: usize, width: f32) -> El {
    let c = s.current();
    let item = &c.history.items[i];
    let copies = s.copies.message(item.key.clone());
    let mut panel = col()
        .w_full()
        .gap(8.)
        .radius(14.)
        .padding(13.)
        .fill(Color::BLACK.alpha(0.27));
    let head = row()
        .w_full()
        .center_y()
        .child(
            button(if item.expanded {
                "▸  实施计划"
            } else {
                "▾  实施计划"
            })
            .grow(1.)
            .on_press(move |s: &mut State| {
                let item = &mut s.chats[s.active].history.items[i];
                item.expanded = !item.expanded;
                item.revision += 1;
            }),
        )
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
                            Err(e) => s.error = Some(e.to_string()),
                        },
                        Err(e) => s.error = Some(e.to_string()),
                        _ => (),
                    },
                );
            },
        ));
    panel = panel.child(head);
    if !item.expanded {
        let style = MarkdownStyle::from_kit(kit(true)).text(Color::WHITE);
        let md = crate::links::wire(Markdown::borrowed(), s, i);
        panel = panel.child(
            crate::blocks::wire(md, false, width - 26., &copies, s, &style)
                .selectable(true)
                .wrap_anywhere(true)
                .render_str(&style, &item.body),
        );
    }
    if !item.live()
        && !c.archived
        && c.can_change_history()
        && !item.body.is_empty()
        && !c.history.items[i + 1..]
            .iter()
            .any(|m| matches!(m.kind, Kind::User | Kind::Plan))
    {
        if c.plan.creating.is_some() {
            return panel.child(label("正在准备新会话…", 13., 500.));
        }
        panel = panel.child(
            row()
                .w_full()
                .gap(3.)
                .child(
                    button("批准并开始实现")
                        .fill(Color::WHITE.alpha(0.16))
                        .on_press(move |s: &mut State| s.execute_plan(i, false)),
                )
                .child(
                    button("在新会话中执行此计划")
                        .on_press(move |s: &mut State| s.execute_plan(i, true)),
                )
                .child(
                    button("提出修改意见").on_press(|s: &mut State, tx: &mut Tx| {
                        s.set_plan(s.active, true);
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
