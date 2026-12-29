use super::*;
use rune_theme_opencode::icons as ic;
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
    pub fn header(&self) -> El {
        let name = self
            .questions
            .get(self.page)
            .map(|q| q.header.as_str())
            .filter(|v| !v.is_empty())
            .unwrap_or("等待回答");
        let mut head = row().w_full().center_y().gap(6.).child(
            ui::label(name, 12., 570.)
                .color(Color::srgba(0xc6d9ffff))
                .px(9.)
                .py(4.)
                .radius(9.)
                .fill(Color::srgba(0x7394ff22))
                .shrink()
                .truncate(),
        );
        if self.questions.len() > 1 {
            head = head.child(detail(format!(
                "{} / {}",
                self.page + 1,
                self.questions.len()
            )));
            let mut dots = row().center_y().gap(4.).max_w(72.).shrink().clip_x();
            for (i, q) in self.questions.iter().enumerate() {
                dots = dots.child(el().size(6., 6.).radius(3.).fill(if q.answer().is_some() {
                    Color::srgba(0x91e4bbff)
                } else if self.page == i {
                    ui::accent()
                } else {
                    Color::WHITE.alpha(0.20)
                }));
            }
            head = head.child(dots);
        }
        head.child(el().grow(1.))
            .child(ui::keycap("↑↓"))
            .child(ui::keycap("1–9"))
            .child(ui::keycap("Tab"))
    }
    pub fn view(&self, token: u64) -> El {
        let skip = ui::ghost(if self.blocking {
            "取消回答"
        } else {
            "跳过"
        })
        .key("ask-skip")
        .on_press(move |s: &mut State, tx: &mut Tx| finish(s, token, json!({"answers":{}}), tx));
        let page = self.page;
        let Some(q) = self.questions.get(page) else {
            return col()
                .child(detail("提问内容不完整，请取消后让 Codex 重新提问。"))
                .child(skip);
        };
        let mut body = col()
            .key(format!("questions-{page}"))
            .w_full()
            .gap(6.)
            .max_h(216.)
            .scroll(ScrollSpec::default())
            .child(
                ui::label(&q.text, 15., 580.)
                    .wrap_anywhere()
                    .selectable(true)
                    .pb(4.),
            );
        for (i, (name, description)) in q.options.iter().enumerate() {
            let selected = q.selected == Some(i);
            let title = name.strip_suffix("(Recommended)").map(str::trim_end);
            let mut line = row().center_y().gap(6.).child(
                ui::label(title.unwrap_or(name), 13.5, 560.)
                    .shrink()
                    .wrap_anywhere(),
            );
            if title.is_some() {
                line = line.child(
                    ui::label("推荐", 11., 530.)
                        .color(Color::srgba(0xabe3ccff))
                        .px(6.)
                        .py(2.)
                        .fill(Color::srgba(0x72dba31c))
                        .radius(7.),
                );
            }
            let mut content = col().grow(1.).shrink().gap(3.).child(line);
            if !description.is_empty() {
                content = content.child(
                    ui::label(description, 12., 460.)
                        .color(Color::WHITE.alpha(0.66))
                        .wrap_anywhere(),
                );
            }
            body = body.child(
                ui::option_card(selected)
                    .key(format!("ask-option-{i}"))
                    .focusable(true)
                    .role("button")
                    .label(name.clone())
                    .child(marker(i, selected))
                    .child(content)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if let Some(a) = get(s, token)
                            && a.page == page
                        {
                            a.select(i, tx);
                        }
                    }),
            );
        }
        if q.custom {
            let i = q.options.len();
            let field = input(
                &q.edit,
                "ask-input".into(),
                if q.edit.is_secure() {
                    "其他，输入保密回答…"
                } else {
                    "其他，直接输入自定义回答…"
                },
            )
            .fill(Color::TRANSPARENT)
            .px(0.)
            .h(26.)
            .on_edit_opt(move |s: &mut State| Some(&mut get(s, token)?.questions[page].edit))
            .on_input_change(move |s: &mut State, _| {
                if let Some(a) = get(s, token) {
                    a.deadline = None;
                    a.questions[page].selected = Some(i);
                }
            });
            let mut custom = ui::option_card(q.editing())
                .key("ask-custom")
                .cursor(rune::Cursor::Text)
                .child(marker(i, q.editing()))
                .child(field)
                .on_press_within(move |s: &mut State, tx: &mut Tx| {
                    if let Some(a) = get(s, token)
                        && a.page == page
                    {
                        if !a.questions[page].editing() {
                            a.select(i, tx);
                        } else {
                            tx.focus("ask-input", false);
                        }
                    }
                });
            if q.edit.is_secure() {
                let eye = if q.edit.is_revealed() {
                    &ic::OUTLINE_EYE_SLASH
                } else {
                    &ic::EYE
                };
                custom = custom.child(
                    ui::icon_button(eye, "显示或隐藏回答")
                        .size(26., 26.)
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
            body = body.child(custom);
        }
        let mut footer = row().w_full().center_y().gap(6.).child(skip);
        if self.deadline.is_some() {
            footer = footer.child(detail(format!("{} 秒后跳过", self.seconds)));
        }
        footer = footer.child(el().grow(1.));
        if page > 0 {
            footer = footer.child(ui::secondary("上一题").on_press(
                move |s: &mut State, tx: &mut Tx| {
                    if let Some(a) = get(s, token) {
                        a.step(false, tx);
                    }
                },
            ));
        }
        let done = self.questions.iter().all(|q| q.answer().is_some());
        let title = if done { "提交回答" } else { "下一题" };
        let disabled = q.answer().is_none();
        let submit = ui::primary(title)
            .key("ask-submit")
            .disabled(disabled)
            .opacity(if disabled { 0.38 } else { 1. })
            .on_press(move |s: &mut State, tx: &mut Tx| advance(s, token, tx));
        col()
            .w_full()
            .gap(10.)
            .child(body)
            .child(ui::divider())
            .child(footer.child(submit))
    }
}
fn marker(i: usize, selected: bool) -> El {
    let badge = el().size(22., 22.).center();
    if selected {
        badge
            .radius(11.)
            .fill(Color::WHITE.alpha(0.93))
            .child(rune::icon(&ic::CHECK, 14.).color(Color::BLACK))
    } else {
        badge
            .radius(6.)
            .fill(Color::WHITE.alpha(0.08))
            .child(ui::label((i + 1).to_string(), 11.5, 530.).color(ui::muted()))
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
