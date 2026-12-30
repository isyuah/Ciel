use super::*;
use rune::{ScrollSpec, col};

#[derive(Default)]
pub(super) struct Progress {
    steps: Vec<Step>,
    explanation: Option<String>,
    expanded: bool,
    outcome: Option<Outcome>,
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Completed,
    Interrupted,
    Failed,
    Ended,
}
impl Outcome {
    fn badge(self) -> El {
        match self {
            Self::Completed => badge("已完成", Tone::Success),
            Self::Interrupted => badge("已中断", Tone::Warning),
            Self::Failed => badge("失败", Tone::Danger),
            Self::Ended => badge("已结束", Tone::Neutral),
        }
    }
}
impl Plan {
    pub fn update(&mut self, p: &Value) {
        if let Ok(steps) = serde_json::from_value::<Vec<Step>>(p["plan"].clone())
            && !steps.is_empty()
        {
            let progress = self.progress.get_or_insert_default();
            progress.steps = steps;
            progress.explanation = p["explanation"].as_str().map(str::to_owned);
        }
    }
    pub fn finish(&mut self, status: &str) {
        if let Some(progress) = &mut self.progress {
            progress.outcome = Some(match status {
                "completed" => Outcome::Completed,
                "interrupted" => Outcome::Interrupted,
                "failed" => Outcome::Failed,
                _ => Outcome::Ended,
            });
        }
    }
    pub fn clear_progress(&mut self) {
        self.progress = None;
    }
}

pub fn tracker(s: &State) -> Option<El> {
    let p = s.current().turn_state.plan.progress.as_ref()?;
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
        .unwrap_or("任务进度");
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
    let mut head = row()
        .key("plan-progress")
        .role("button")
        .label("任务进度")
        .focusable(true)
        .grow(1.)
        .shrink()
        .center_y()
        .gap(10.)
        .child(bar)
        .child(
            rune::text(format!("{done} / {}", p.steps.len()))
                .font(rune::TextStyle::new(12., 540.).mono())
                .color(Color::WHITE),
        )
        .child(label(label_text, 13., 520.).truncate().shrink().grow(1.));
    if let Some(outcome) = p.outcome {
        head = head.child(outcome.badge().key("plan-outcome"));
    }
    head = head
        .child(
            rune::icon(
                if p.expanded {
                    &ic::CHEVRON_DOWN
                } else {
                    &ic::CHEVRON_RIGHT
                },
                14.,
            )
            .key("plan-chevron")
            .color(muted()),
        )
        .on_press(|s: &mut State| {
            let plan = s
                .sessions
                .current_mut()
                .turn_state
                .plan
                .progress
                .as_mut()
                .unwrap();
            plan.expanded = !plan.expanded;
        });
    let mut title = row().w_full().center_y().gap(6.).child(head);
    if p.outcome.is_some() {
        title = title.child(
            icon_button(&ic::CLOSE_SMALL, "关闭任务进度")
                .key("dismiss-plan-progress")
                .size(24., 24.)
                .on_press(|s: &mut State| {
                    s.sessions.current_mut().turn_state.plan.clear_progress()
                }),
        );
    }
    let mut card = inline_panel()
        .key("plan-tracker")
        .px(12.)
        .py(8.)
        .radius(12.)
        .gap(8.)
        .child(title);
    if p.expanded {
        let mut steps = col()
            .w_full()
            .gap(4.)
            .max_h(150.)
            .scroll(ScrollSpec::default());
        if let Some(note) = &p.explanation {
            steps = steps.child(
                label(note, 13., 480.)
                    .key("explanation")
                    .wrap_anywhere()
                    .color(muted()),
            );
        }
        for (index, st) in p.steps.iter().enumerate() {
            let active = st.status == Status::InProgress;
            let marker = match st.status {
                Status::Completed => rune::icon(&ic::CHECK, 14.).color(Color::srgba(0x9de4baff)),
                Status::InProgress => rune::icon(&ic::ARROW_RIGHT, 14.).color(accent()),
                Status::Pending => rune::icon(&ic::DASH, 14.).color(muted()),
            };
            steps = steps.child(
                row()
                    .key(format!("step-{index}"))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn start(s: &mut State) {
        s.notification(ChatId(0), "turn/started", &json!({"turn":{"id":"a"}}));
        s.notification(ChatId(0), "turn/plan/updated", &json!({
            "turnId":"a", "explanation":"提交前验证",
            "plan":[{"step":"构建","status":"completed"}, {"step":"验证","status":"inProgress"}, {"step":"提交","status":"pending"}]
        }));
    }

    #[test]
    fn snapshots_keep_the_last_steps_until_the_next_turn() {
        for (status, outcome) in [
            ("completed", Outcome::Completed),
            ("interrupted", Outcome::Interrupted),
            ("failed", Outcome::Failed),
        ] {
            let mut s = State::new();
            start(&mut s);
            s.notification(
                ChatId(0),
                "turn/completed",
                &json!({"turn":{"id":"a","status":status}}),
            );
            s.notification(
                ChatId(0),
                "turn/plan/updated",
                &json!({"turnId":"a","plan":[{"step":"late","status":"pending"}]}),
            );
            let snapshot = s.current().turn_state.plan.progress.as_ref().unwrap();
            assert_eq!(snapshot.outcome, Some(outcome));
            assert_eq!(snapshot.explanation.as_deref(), Some("提交前验证"));
            assert!(snapshot.steps.iter().map(|step| &step.status).eq([
                &Status::Completed,
                &Status::InProgress,
                &Status::Pending
            ]));
            assert!(tracker(&s).is_some());
            s.notification(ChatId(0), "turn/started", &json!({"turn":{"id":"b"}}));
            assert!(tracker(&s).is_none());
        }
    }

    #[test]
    fn interrupted_progress_can_be_reviewed_and_dismissed() {
        let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
        start(&mut rt.state);
        rt.frame(0.);
        rt.update(|s, _| s.disconnect_chats(&std::io::Error::other("offline")));
        rt.frame(0.);
        rt.settle_all();
        rt.click("plan-progress");
        rt.frame(0.);
        let snapshot = rt
            .state
            .current()
            .turn_state
            .plan
            .progress
            .as_ref()
            .unwrap();
        assert_eq!(snapshot.outcome, Some(Outcome::Interrupted));
        assert!(snapshot.expanded);
        rt.settle_all();
        rt.click("dismiss-plan-progress");
        rt.frame(0.);
        assert!(tracker(&rt.state).is_none());
    }
}
