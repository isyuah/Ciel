mod card;
mod tracker;
pub use card::{HEADER_HEIGHT, body, footer, header};
pub use tracker::tracker;

use crate::ChatId;
use crate::{
    State,
    chat::{Draft, Options, Outgoing, Request},
    preferences::Generative,
    ui::*,
};
use rune::{Color, El, TextEdit, Tx, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Plan {
    progress: Option<tracker::Progress>,
    creating: Option<Execution>,
}
struct Execution {
    markdown: String,
    options: Options,
    config: Value,
    generative: Generative,
}
impl Plan {
    pub fn creating(&self) -> bool {
        self.creating.is_some()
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
                config: options.thread_config(
                    c.runtime.resolved_model.as_deref(),
                    &self.config,
                    &self.prefs,
                ),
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
        let mut params = c.start_params(project, &plan.config, plan.generative);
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
        let config = plan.config.clone();
        let generative = plan.generative;
        let params = json!({"threadId":thread,"markdown":plan.markdown});
        let c = &mut self.sessions[dest];
        c.configure_session(r);
        c.session.config = config;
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
        .help("切换 Plan 规划模式（Shift+Tab）")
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
