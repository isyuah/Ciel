use crate::{State, timeline, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, el, icon, row,
    tok::motion,
};
use rune_kit::Slider;
use rune_theme_opencode::{icons as ic, kit};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Picker {
    query: TextEdit,
    found: Vec<String>,
    cursor: usize,
}
fn effort_name(e: &str) -> &str {
    match e {
        "none" => "关闭",
        "minimal" => "最低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "极高",
        "max" => "最大",
        "ultra" => "Ultra",
        "persistent" => "持久",
        _ => e,
    }
}
fn speed_name(tier: &str) -> &str {
    match tier {
        "priority" | "fast" => "Fast",
        "ultrafast" => "Ultra Fast",
        "default" => "标准",
        _ => tier,
    }
}
fn effort(s: &State) -> &str {
    let model = s.config.model(s.model_name());
    let configured = s
        .current()
        .options
        .effort
        .as_deref()
        .or_else(|| s.config.values["model_reasoning_effort"].as_str());
    configured
        .filter(|e| {
            model["supportedReasoningEfforts"]
                .as_array()
                .is_some_and(|items| items.iter().any(|v| v["reasoningEffort"] == *e))
        })
        .or_else(|| model["defaultReasoningEffort"].as_str())
        .unwrap_or_default()
}
fn speed(s: &State) -> &str {
    let model = s.config.model(s.model_name());
    let value = s
        .current()
        .options
        .speed
        .as_deref()
        .or_else(|| s.config.values["service_tier"].as_str())
        .or_else(|| model["defaultServiceTier"].as_str())
        .unwrap_or("default");
    let value = if value == "fast" { "priority" } else { value };
    if model["serviceTiers"]
        .as_array()
        .is_some_and(|tiers| tiers.iter().any(|v| v["id"] == value))
    {
        value
    } else {
        "default"
    }
}
fn display<'a>(s: &'a State, id: &'a str) -> &'a str {
    s.config.model(id)["displayName"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(id)
}
pub fn caption(s: &State) -> String {
    let mut name = display(s, s.model_name()).to_owned();
    if name.is_empty() {
        name = "默认模型".into();
    }
    let effort = effort(s);
    let tier = speed(s);
    if !effort.is_empty() {
        name.push_str(" · ");
        name.push_str(effort_name(effort));
    }
    if tier != "default" {
        name.push_str(" · ");
        name.push_str(speed_name(tier));
    }
    name
}
impl State {
    pub fn show_models(&mut self, tx: &mut Tx) {
        self.picker.query = TextEdit::new("");
        self.menu = Some(Menu::Model);
        self.filter_models(tx);
        tx.focus("model-query", false);
    }
    fn filter_models(&mut self, tx: &mut Tx) {
        self.refresh_models();
        tx.scroll_to_y("model-list", self.picker.cursor as f32 * 36.);
    }
    pub fn refresh_models(&mut self) {
        let query = self.picker.query.text.trim().to_lowercase();
        self.picker.found = self
            .config
            .names()
            .into_iter()
            .filter(|name| {
                name.to_lowercase().contains(&query)
                    || display(self, name).to_lowercase().contains(&query)
            })
            .collect();
        self.picker.cursor = self
            .picker
            .found
            .iter()
            .position(|name| name == self.model_name())
            .unwrap_or(0);
    }
    fn pick(&mut self, index: usize) {
        self.picker.cursor = index;
        let id = &self.picker.found[index];
        let model = self.config.model(id);
        if self.model_name() == id {
            return;
        }
        let options = &mut self.chats[self.active].options;
        options.model = Some(id.clone());
        options.effort = model["defaultReasoningEffort"].as_str().map(str::to_owned);
        options.speed = None;
    }
    fn model_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if self.picker.query.is_composing() || self.picker.found.is_empty() {
            return false;
        }
        let i = self.picker.cursor;
        let n = self.picker.found.len();
        match key.key {
            Key::Down => self.picker.cursor = (i + 1) % n,
            Key::Up => self.picker.cursor = (i + n - 1) % n,
            Key::Enter => {
                self.pick(i);
                self.menu = None;
                tx.focus("prompt", false);
                return true;
            }
            _ => return false,
        }
        tx.scroll_key_to(
            format!("model-{}", self.picker.found[self.picker.cursor]),
            0.5,
        );
        true
    }
}
fn choices(s: &State) -> El {
    let n = s.picker.found.len();
    if n == 0 {
        return label(
            if s.config.names().is_empty() {
                "等待 Codex 返回模型"
            } else {
                "没有匹配的模型"
            },
            13.,
            500.,
        )
        .padding(12.);
    }
    let rows = col().w_full().key("model-rows").virtual_rows(
        n,
        36.,
        |s: &State, i| format!("model-{}", s.picker.found[i]).into(),
        |s: &State, i| {
            let id = &s.picker.found[i];
            let current = s.model_name() == id;
            let mut line = row()
                .w_full()
                .h(36.)
                .center_y()
                .px(9.)
                .gap(9.)
                .radius(9.)
                .motion(motion::SNAPPY)
                .hover_fill(Color::WHITE.alpha(0.12))
                .press_scale(0.98)
                .help(id.clone())
                .child(icon(&ic::MODELS, 16.).color(if current { accent() } else { muted() }))
                .child(
                    label(display(s, id), 14., 520.)
                        .shrink()
                        .truncate()
                        .grow(1.),
                );
            if i == s.picker.cursor {
                line = line.fill(accent().alpha(0.13));
            }
            if let Some(modes) = s.config.model(id)["inputModalities"].as_array() {
                for (mode, sym) in [
                    ("image", &ic::OUTLINE_PHOTO),
                    ("audio", &ic::OUTLINE_WAVE_AUDIO),
                ] {
                    if modes.iter().any(|v| v == mode) {
                        line = line.child(icon(sym, 14.).color(muted()));
                    }
                }
            }
            if current {
                line = line.child(icon(&ic::CHECK, 15.).color(accent()));
            }
            line.on_press(move |s: &mut State| s.pick(i))
        },
    );
    col()
        .key("model-list")
        .h(n.min(5) as f32 * 36.)
        .w_full()
        .scroll(ScrollSpec::default())
        .child(rows)
}
fn slider(s: &State, levels: Vec<String>) -> El {
    let current = effort(s);
    let at = levels.iter().position(|name| name == current).unwrap_or(0);
    let mut block = col()
        .key(format!("effort-{}", s.model_name()))
        .w_full()
        .gap(5.)
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("推理强度", 13., 540.).grow(1.))
                .child(
                    label(
                        if current == "persistent" {
                            "Persistent · 持久"
                        } else {
                            effort_name(current)
                        },
                        13.,
                        630.,
                    )
                    .color(accent()),
                ),
        );
    if levels.len() > 1 {
        let mut scale = row().w_full().justify_between();
        let descriptors = &s.config.model(s.model_name())["supportedReasoningEfforts"];
        for (i, name) in levels.iter().enumerate() {
            let choice = name.clone();
            let detail = descriptors[i]["description"].as_str().unwrap_or(name);
            scale = scale.child(
                label(effort_name(name), 12., 530.)
                    .color(if i == at { accent() } else { muted() })
                    .key(format!("effort-{name}"))
                    .help(detail.to_owned())
                    .on_press(move |s: &mut State| {
                        s.chats[s.active].options.effort = Some(choice.clone())
                    }),
            );
        }
        block = block
            .child(
                Slider::new("reasoning-effort", at as f32)
                    .range(0.0..=(levels.len() - 1) as f32)
                    .step(1.)
                    .label("推理强度")
                    .hide_label()
                    .fill()
                    .on_change(move |s: &mut State, v, _| {
                        s.chats[s.active].options.effort = Some(levels[v.round() as usize].clone())
                    })
                    .build(kit(true))
                    .w_full(),
            )
            .child(scale);
    }
    appear(block)
}
pub fn view(s: &State) -> El {
    let mut panel = popup("model", Side::Top, Align::End, 374.)
        .padding(12.)
        .gap(9.)
        .child(
            search(&s.picker.query, "model-query", "搜索模型")
                .on_edit(|s: &mut State| &mut s.picker.query)
                .on_input_change(State::filter_models)
                .on_input_key(State::model_key),
        )
        .child(choices(s));
    let model = s.config.model(s.model_name());
    let levels = s.config.efforts(s.model_name());
    if !levels.is_empty() {
        panel = panel
            .child(el().w_full().h(1.).fill(Color::WHITE.alpha(0.09)))
            .child(slider(s, levels));
    }
    if let Some(tiers) = model["serviceTiers"].as_array()
        && !tiers.is_empty()
    {
        let mut line = row()
            .w_full()
            .center_y()
            .gap(3.)
            .child(label("速度", 13., 540.).grow(1.));
        for tier in std::iter::once(&Value::Null).chain(tiers.iter()) {
            let id = tier["id"].as_str().unwrap_or("default");
            let choice = id.to_owned();
            let mut b =
                button(speed_name(id))
                    .key(format!("speed-{id}"))
                    .on_press(move |s: &mut State| {
                        s.chats[s.active].options.speed = Some(choice.clone())
                    });
            if let Some(description) = tier["description"].as_str() {
                b = b.help(description.to_owned());
            }
            if id == speed(s) {
                b = b.fill(accent().alpha(0.21));
            }
            line = line.child(b);
        }
        panel = panel.child(line);
    }
    panel
}
pub fn demo(s: &mut State) {
    timeline::demo(s);
    let levels = [
        "low",
        "medium",
        "high",
        "xhigh",
        "max",
        "ultra",
        "persistent",
    ];
    s.config.models = [
        "gpt-6.3", "gpt-6.2", "gpt-6.1", "gpt-6", "gpt-5.5", "gpt-5.4",
    ]
    .iter()
    .enumerate()
    .map(|(i, id)| {
        json!({
            "model":id, "isDefault":i==0, "displayName":id.to_uppercase(),
            "defaultReasoningEffort":"high", "inputModalities":["text","image","audio"],
            "serviceTiers":[{"id":"priority"},{"id":"ultrafast"}],
            "supportedReasoningEfforts": levels.map(|e|json!({"reasoningEffort":e}))
        })
    })
    .collect();
    s.picker.found = s.config.names();
    s.menu = Some(Menu::Model);
}
