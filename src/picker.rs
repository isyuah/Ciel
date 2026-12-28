use crate::chat::Options;
use crate::{State, timeline, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, el, icon, row,
    tok::motion,
};
use rune_kit::headless::Slider;
use rune_theme_opencode::{icons as ic, kit};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Picker {
    query: TextEdit,
    found: Vec<String>,
    cursor: usize,
    defaults: Option<Options>,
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
fn options(s: &State) -> &Options {
    s.picker
        .defaults
        .as_ref()
        .filter(|_| s.settings && s.menu == Some(Menu::Model))
        .unwrap_or(&s.current().options)
}
fn model_name(s: &State) -> &str {
    if s.settings {
        return options(s)
            .model
            .as_deref()
            .unwrap_or_else(|| s.config.default_model());
    }
    s.model_name()
}
fn effort(s: &State) -> &str {
    let model = s.config.model(model_name(s));
    let configured = options(s)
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
    let model = s.config.model(model_name(s));
    let value = options(s)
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
    let mut name = display(s, model_name(s)).to_owned();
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
        self.picker.defaults = self.settings.then(|| Options {
            model: Some(self.config.default_model().to_owned()),
            effort: self.config.values["model_reasoning_effort"]
                .as_str()
                .map(str::to_owned),
            speed: self.config.values["service_tier"]
                .as_str()
                .map(str::to_owned),
            ..Default::default()
        });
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
            .position(|name| name == model_name(self))
            .unwrap_or(0);
    }
    fn model_options(&mut self) -> &mut Options {
        self.picker
            .defaults
            .as_mut()
            .unwrap_or(&mut self.chats[self.active].options)
    }
    fn save_defaults(&mut self) {
        let defaults = self.picker.defaults.as_ref().unwrap();
        self.write_settings(&[
            ("model", json!(defaults.model)),
            ("model_reasoning_effort", json!(defaults.effort)),
            ("service_tier", json!(defaults.speed)),
        ]);
    }
    fn pick(&mut self, index: usize) {
        self.picker.cursor = index;
        let id = &self.picker.found[index];
        let model = self.config.model(id);
        if model_name(self) == id {
            return;
        }
        let effort = model["defaultReasoningEffort"].as_str().map(str::to_owned);
        let name = id.clone();
        let options = self.model_options();
        options.model = Some(name);
        options.effort = effort;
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
                if !self.settings {
                    self.menu = None;
                    tx.focus("prompt", false);
                }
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
            let current = model_name(s) == id;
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
fn constellation(index: usize, count: usize, persistent: bool) -> El {
    const WIDTH: f32 = 350.;
    const KNOB: f32 = 42.;
    let x = (WIDTH - KNOB) * index as f32 / (count - 1) as f32;
    let mut sky = el().size(WIDTH, 34.).radius(17.).linear_gradient(
        std::f32::consts::FRAC_PI_2,
        [
            (0., Color::srgba(0x372062ff)),
            (0.52, Color::srgba(0x76419eff)),
            (1., Color::srgba(0x644bb6ff)),
        ],
    );
    let mut seed = 49u32;
    let mut random = |span| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) % span
    };
    for i in 0..48 {
        let size = if i % 6 == 0 { 3.2 } else { 1.8 };
        let px = random(333u32);
        let py = random(27u32);
        let star = el()
            .absolute(px as f32 + 6., py as f32 + 3.)
            .size(size, size)
            .radius(size / 2.)
            .fill(Color::srgba(0xe8deffff))
            .looping(
                rune::LoopSpec::opacity(
                    1.7 + (i % 7) as f64 * 0.34,
                    (i % 9) as f64 * 0.13,
                    0.12,
                    0.92,
                )
                .fps(30.),
            );
        sky = sky.child(star);
    }
    let track = el()
        .absolute(0., 4.)
        .size(WIDTH, 34.)
        .radius(17.)
        .fill(Color::WHITE.alpha(0.085))
        .border(1., Color::WHITE.alpha(0.09));
    let fill = el()
        .key("star-track")
        .absolute(0., 4.)
        .size(x + KNOB / 2., 34.)
        .clip_x()
        .frame_motion(motion::SNAPPY)
        .child(sky);
    let knob = el()
        .key("star-knob")
        .absolute(x, 0.)
        .size(KNOB, KNOB)
        .radius(21.)
        .fill(Color::WHITE)
        .center()
        .frame_motion(motion::SNAPPY)
        .child(
            label(
                if persistent { "∞" } else { "✦" },
                if persistent { 24. } else { 19. },
                590.,
            )
            .color(Color::srgba(0x5835aeff)),
        );
    el().size(WIDTH, KNOB).child(track).child(fill).child(knob)
}
fn slider(s: &State, levels: Vec<String>) -> El {
    let current = effort(s);
    let at = levels.iter().position(|name| name == current).unwrap_or(0);
    let mut block = col()
        .key(format!("effort-{}", model_name(s)))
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
        let descriptors = &s.config.model(model_name(s))["supportedReasoningEfforts"];
        for (i, name) in levels.iter().enumerate() {
            let choice = name.clone();
            let detail = descriptors[i]["description"].as_str().unwrap_or(name);
            scale = scale.child(
                label(effort_name(name), 12., 530.)
                    .color(if i == at { accent() } else { muted() })
                    .key(format!("effort-{name}"))
                    .help(detail.to_owned())
                    .on_press(move |s: &mut State| s.model_options().effort = Some(choice.clone())),
            );
        }
        block = block
            .child(
                Slider::new("reasoning-effort", at as f32)
                    .range(0.0..=(levels.len() - 1) as f32)
                    .step(1.)
                    .label("推理强度")
                    .knob_size(42.)
                    .keyboard_step(1.)
                    .value_text(effort_name(current))
                    .content(constellation(at, levels.len(), current == "persistent"))
                    .on_change(move |s: &mut State, v, _| {
                        s.model_options().effort = Some(levels[v.round() as usize].clone())
                    })
                    .build(),
            )
            .child(scale);
    }
    appear(block)
}
pub fn view(s: &State) -> El {
    let mut panel = popup(
        if s.settings { "default-model" } else { "model" },
        if s.settings { Side::Bottom } else { Side::Top },
        Align::End,
        374.,
    )
    .padding(12.)
    .gap(9.)
    .child(
        search(&s.picker.query, "model-query", "搜索模型")
            .on_edit(|s: &mut State| &mut s.picker.query)
            .on_input_change(State::filter_models)
            .on_input_key(State::model_key),
    )
    .child(choices(s));
    let model = s.config.model(model_name(s));
    let levels = s.config.efforts(model_name(s));
    if !levels.is_empty() {
        panel = panel
            .child(el().w_full().h(1.).fill(Color::WHITE.alpha(0.09)))
            .child(slider(s, levels));
    }
    if let Some(tiers) = model["serviceTiers"].as_array()
        && !tiers.is_empty()
    {
        let mut ids = vec!["default".to_owned()];
        ids.extend(
            tiers
                .iter()
                .filter_map(|t| t["id"].as_str().map(str::to_owned))
                .filter(|v| v != "default"),
        );
        let names = ids.iter().map(|id| speed_name(id)).collect::<Vec<_>>();
        let selected = ids.iter().position(|id| id == speed(s)).unwrap_or(0);
        let mut control = segments("speed", &names, selected, 264.).label("速度");
        for (i, id) in ids.iter().enumerate() {
            control = control.segment_key(i, format!("speed-{id}"));
        }
        let control = control
            .on_pick(move |s: &mut State, i, _| s.model_options().speed = Some(ids[i].clone()))
            .build(kit(true));
        panel = panel.child(
            row()
                .w_full()
                .center_y()
                .child(label("速度", 13., 540.).grow(1.))
                .child(control),
        );
    }
    if s.settings {
        panel = panel.child(
            row()
                .w_full()
                .justify_between()
                .child(button("恢复默认").on_press(|s: &mut State| {
                    s.write_settings(&[
                        ("model", Value::Null),
                        ("model_reasoning_effort", Value::Null),
                        ("service_tier", Value::Null),
                    ])
                }))
                .child(
                    button("保存默认设置")
                        .key("save-defaults")
                        .fill(accent().alpha(0.17))
                        .on_press(State::save_defaults),
                ),
        );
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
