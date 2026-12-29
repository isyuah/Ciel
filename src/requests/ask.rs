use super::*;
use std::time::Duration;

pub(super) struct Ask {
    pub blocking: bool,
    pub deadline: Option<Instant>,
    pub seconds: u128,
    questions: Vec<Question>,
    page: usize,
}

struct Question {
    id: String,
    header: String,
    text: String,
    options: Vec<(String, String)>,
    custom: bool,
    selected: Option<usize>,
    edit: TextEdit,
}

impl Question {
    fn parse(q: &Value) -> Option<Self> {
        let options: Vec<_> = list(&q["options"])
            .filter_map(|o| {
                Some((
                    o["label"].as_str()?.to_owned(),
                    o["description"].as_str().unwrap_or_default().to_owned(),
                ))
            })
            .collect();
        let mut edit = TextEdit::new("");
        edit.set_secure(q["isSecret"] == true);
        Some(Self {
            id: q["id"].as_str()?.to_owned(),
            header: q["header"].as_str().unwrap_or_default().to_owned(),
            text: q["question"].as_str()?.to_owned(),
            custom: options.is_empty() || q["isOther"] == true,
            selected: options.is_empty().then_some(0),
            options,
            edit,
        })
    }
    fn editing(&self) -> bool {
        self.selected == Some(self.options.len())
    }
    fn count(&self) -> usize {
        self.options.len() + usize::from(self.custom)
    }
    fn answer(&self) -> Option<&str> {
        let i = self.selected?;
        if self.editing() {
            let text = self.edit.text.as_str();
            return (!text.trim().is_empty()).then_some(text);
        }
        Some(&self.options[i].0)
    }
}

impl Ask {
    pub(super) fn composing(&self) -> bool {
        self.questions
            .get(self.page)
            .is_some_and(|q| q.edit.is_composing())
    }
    pub fn new(p: &Value) -> Self {
        let blocking = p["isBlocking"] != false;
        // 0.180's CLI uses 60s of grace and 60s of visible countdown without an explicit timeout.
        let timeout = Duration::from_millis(p["autoResolutionMs"].as_u64().unwrap_or(120_000));
        let deadline = if blocking {
            None
        } else {
            Instant::now().checked_add(timeout)
        };
        let mut questions: Vec<_> = list(&p["questions"]).filter_map(Question::parse).collect();
        let mut seen = HashSet::new();
        if questions.len() != list(&p["questions"]).count()
            || questions.iter().any(|q| !seen.insert(&q.id))
        {
            questions.clear();
        }
        Self {
            blocking,
            deadline,
            seconds: timeout.as_millis().div_ceil(1000),
            questions,
            page: 0,
        }
    }
    pub fn focus(&self, tx: &mut Tx) {
        if let Some(q) = self.questions.get(self.page) {
            if q.editing() {
                tx.focus_and_reveal("ask-input", false);
            } else {
                tx.focus_and_reveal(format!("ask-option-{}", q.selected.unwrap_or(0)), true);
            }
        }
    }
    fn select(&mut self, i: usize, tx: &mut Tx) {
        let q = &mut self.questions[self.page];
        if i < q.count() {
            self.deadline = None;
            q.selected = Some(i);
            q.edit.set_revealed(false);
            self.focus(tx);
        }
    }
    fn step(&mut self, forward: bool, tx: &mut Tx) {
        let len = self.questions.len();
        self.questions[self.page].edit.set_revealed(false);
        self.page = (self.page + if forward { 1 } else { len - 1 }) % len;
        self.focus(tx);
    }
    pub fn result(&self) -> Option<Value> {
        if self.questions.is_empty() {
            return None;
        }
        let mut answers = json!({});
        for q in &self.questions {
            answers[&q.id] = json!({"answers":[q.answer()?]});
        }
        Some(json!({"answers":answers}))
    }
    pub fn transcript(&self) -> String {
        self.questions
            .iter()
            .map(|q| {
                let answer = if q.edit.is_secure() {
                    "••••••"
                } else {
                    q.answer().unwrap()
                };
                format!("{}\n→ {answer}", q.text)
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    pub fn view(&self, token: u64) -> El {
        let skip = button(if self.blocking {
            "取消回答"
        } else {
            "跳过"
        })
        .key("ask-skip")
        .on_press(move |s: &mut State, tx: &mut Tx| finish(s, token, json!({"answers":{}}), tx));
        let Some(q) = self.questions.get(self.page) else {
            return col()
                .child(detail("提问内容不完整，请取消后让 Codex 重新提问。"))
                .child(skip);
        };
        let mut heading = row().w_full().center_y().gap(8.);
        if !q.header.is_empty() {
            heading = heading.child(
                ui::label(&q.header, 12., 590.)
                    .px(7.)
                    .py(3.)
                    .radius(6.)
                    .fill(Color::WHITE.alpha(0.13))
                    .shrink()
                    .truncate(),
            );
        }
        if self.questions.len() > 1 {
            heading = heading.child(detail(format!(
                "{} / {}",
                self.page + 1,
                self.questions.len()
            )));
        }
        heading = heading.child(el().grow(1.)).child(detail(if q.editing() {
            "Enter 继续 · Esc 收起"
        } else {
            "数字或 ↑ ↓ 选择 · Tab 切题"
        }));
        let mut body = col().w_full().gap(5.).child(heading).child(
            ui::label(&q.text, 14.5, 550.)
                .wrap_anywhere()
                .selectable(true),
        );
        for i in 0..q.count() {
            if q.options.is_empty() {
                break;
            }
            let (label, description) = q
                .options
                .get(i)
                .map(|(l, d)| (l.as_str(), d.as_str()))
                .unwrap_or(("其他 / 自定义回答", ""));
            let selected = q.selected == Some(i);
            let mut content = col()
                .grow(1.)
                .shrink()
                .gap(2.)
                .child(ui::label(label, 14., 550.).wrap_anywhere());
            if !description.is_empty() {
                content = content.child(
                    ui::label(description, 12.5, 450.)
                        .color(ui::muted())
                        .wrap_anywhere(),
                );
            }
            let option = row()
                .w_full()
                .center_y()
                .gap(9.)
                .px(9.)
                .py(6.)
                .radius(9.)
                .key(format!("ask-option-{i}"))
                .role("button")
                .focusable(true)
                .label(label.to_owned())
                .fill(Color::WHITE.alpha(if selected { 0.16 } else { 0.035 }))
                .hover_fill(Color::WHITE.alpha(0.13))
                .child(
                    ui::label(
                        if selected {
                            "✓".to_owned()
                        } else {
                            (i + 1).to_string()
                        },
                        13.,
                        580.,
                    )
                    .w(17.),
                )
                .child(content)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(a) = get(s, token) {
                        a.select(i, tx);
                    }
                });
            body = body.child(option);
        }
        if q.editing() {
            let page = self.page;
            let field = input(
                &q.edit,
                "ask-input".into(),
                if q.edit.is_secure() {
                    "输入保密回答"
                } else {
                    "输入回答"
                },
            )
            .on_edit_opt(move |s: &mut State| Some(&mut get(s, token)?.questions[page].edit))
            .on_input_change(move |s: &mut State, _| {
                if let Some(a) = get(s, token) {
                    a.deadline = None;
                }
            });
            let mut line = row().w_full().center_y().gap(4.).child(field);
            if q.edit.is_secure() {
                line = line.child(
                    button(if q.edit.is_revealed() {
                        "隐藏"
                    } else {
                        "显示"
                    })
                    .key("ask-reveal")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if let Some(a) = get(s, token) {
                            let edit = &mut a.questions[page].edit;
                            edit.set_revealed(!edit.is_revealed());
                            a.focus(tx);
                        }
                    }),
                );
            }
            body = body.child(line);
        }
        let mut footer = row()
            .w_full()
            .center_y()
            .gap(5.)
            .child(skip)
            .child(el().grow(1.));
        if self.questions.len() > 1 {
            footer = footer.child(
                button("上一题").on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(a) = get(s, token) {
                        a.step(false, tx);
                    }
                }),
            );
        }
        let done = self.questions.iter().all(|q| q.answer().is_some());
        let label = if done || self.page + 1 == self.questions.len() {
            if self.blocking {
                "提交回答"
            } else {
                "立即确认"
            }
        } else {
            "下一题"
        };
        body.child(
            footer.child(
                button(label)
                    .key("ask-submit")
                    .fill(Color::WHITE.alpha(0.15))
                    .on_press(move |s: &mut State, tx: &mut Tx| advance(s, token, tx)),
            ),
        )
    }
}

fn get(s: &mut State, token: u64) -> Option<&mut Ask> {
    match &mut pending(s, token)?.kind {
        Kind::Ask(a) => Some(a),
        _ => None,
    }
}
fn advance(s: &mut State, token: u64, tx: &mut Tx) {
    let Some(a) = get(s, token) else { return };
    if let Some(result) = a.result() {
        finish(s, token, result, tx);
    } else if a.page + 1 < a.questions.len() && a.questions[a.page].answer().is_some() {
        a.step(true, tx);
    } else if let Some(i) = a.questions.iter().position(|q| q.answer().is_none()) {
        a.page = i;
        a.focus(tx);
        s.toast(format!("请先回答第 {} 题", i + 1));
    }
}
pub fn key(s: &mut State, token: u64, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(a) = get(s, token) else { return false };
    let Some(q) = a.questions.get(a.page) else {
        return false;
    };
    match &event.key {
        Key::Tab => a.step(!event.mods.shift, tx),
        Key::Enter
            if tx.focus_within("interaction")
                && !tx
                    .focused()
                    .is_some_and(|k| k.starts_with("ask-option-") || k == "ask-input") =>
        {
            return false;
        }
        Key::Enter => advance(s, token, tx),
        Key::Up | Key::Down if q.count() > 1 => {
            let n = q.count();
            let next = if event.key == Key::Down {
                q.selected.map_or(0, |i| (i + 1) % n)
            } else {
                (q.selected.unwrap_or(0) + n - 1) % n
            };
            a.select(next, tx);
        }
        Key::Text(t)
            if tx.focused() != Some("ask-input")
                && !q.options.is_empty()
                && t.len() == 1
                && matches!(t.as_bytes()[0], b'1'..=b'9') =>
        {
            a.select((t.as_bytes()[0] - b'1') as usize, tx);
        }
        _ => return false,
    }
    true
}
