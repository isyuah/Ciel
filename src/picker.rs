use crate::Menu;
mod effort;
use crate::chat::Options;
use crate::{State, timeline, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, el, icon, row,
    tok::motion,
};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

#[derive(Default)]
enum Target {
    #[default]
    Session,
    Defaults(Box<Options>),
    AutoTitle,
}

#[derive(Default)]
pub struct Picker {
    pub motion: effort::Motion,
    pub(crate) query: TextEdit,
    found: Vec<String>,
    cursor: usize,
    target: Target,
}
pub(crate) fn effort_name(e: &str) -> &str {
    match e {
        "none" => "关闭",
        "minimal" => "最低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "极高",
        "max" => "最大",
        "ultra" => "极致",
        "persistent" | "persistence" => "持久",
        _ => e,
    }
}
fn speed_name(tier: &str) -> &str {
    match tier {
        "priority" | "fast" => "快速",
        "ultrafast" => "极速",
        "default" => "标准",
        _ => tier,
    }
}
fn options(s: &State) -> &Options {
    match &s.picker.target {
        Target::Defaults(defaults) if s.settings && s.menu == Some(Menu::Model) => defaults,
        _ => &s.current().input.options,
    }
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
fn list_selection(s: &State) -> &str {
    match s.picker.target {
        Target::AutoTitle => &s.prefs.auto_title.model,
        _ => model_name(s),
    }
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
pub(crate) fn display<'a>(s: &'a State, id: &'a str) -> &'a str {
    s.config.model(id)["displayName"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(id)
}
fn effort_tone(level: &str) -> Tone {
    match level {
        "none" | "minimal" | "low" => Tone::Neutral,
        "medium" | "high" => Tone::Accent,
        _ => Tone::Warning,
    }
}

pub struct ModelSummary {
    pub id: String,
    pub display: String,
    pub effort: String,
    pub speed: String,
}

pub fn current_summary(s: &State) -> ModelSummary {
    let id = model_name(s).to_owned();
    let display_name = display(s, &id);
    let display_name = if display_name.is_empty() {
        "默认模型".to_owned()
    } else {
        display_name.to_owned()
    };
    let effort_code = effort(s);
    let effort_label = if effort_code.is_empty() {
        String::new()
    } else {
        effort_name(effort_code).to_owned()
    };
    let tier = speed(s);
    let speed_label = if tier == "default" {
        String::new()
    } else {
        speed_name(tier).to_owned()
    };
    ModelSummary {
        id,
        display: display_name,
        effort: effort_label,
        speed: speed_label,
    }
}

pub(crate) fn route_model_display(s: &State, route: &crate::magpie::Route) -> String {
    let (_, short) = route.split_model();
    for candidate in [route.model.as_str(), short] {
        if let Some(name) = s.config.model(candidate)["displayName"]
            .as_str()
            .filter(|v| !v.is_empty())
        {
            return name.to_owned();
        }
    }
    short.to_owned()
}

pub fn trigger(s: &State) -> El {
    let selected_id = model_name(s);
    let selected_display = display(s, selected_id);
    let selected_display = if selected_display.is_empty() {
        "默认模型"
    } else {
        selected_display
    };
    let selected_effort = effort(s);
    let tier = speed(s);
    let route = (!s.settings)
        .then(|| s.current().runtime.route.as_ref())
        .flatten();
    let (model_differs, effort_differs, actual_display, shown_effort) = match route {
        Some(r) => {
            let (_, short) = r.split_model();
            let actual = route_model_display(s, r);
            let m_diff = !r.model.eq_ignore_ascii_case(selected_id)
                && !short.eq_ignore_ascii_case(selected_id)
                && !actual.eq_ignore_ascii_case(selected_display);
            let e_diff = r
                .effort
                .as_deref()
                .is_some_and(|e| !e.eq_ignore_ascii_case(selected_effort));
            let shown_e = r.effort.as_deref().unwrap_or(selected_effort);
            (m_diff, e_diff, Some(actual), shown_e)
        }
        None => (false, false, None, selected_effort),
    };
    let mut picker = row()
        .key("model")
        .role("button")
        .label(format!("选择模型，{selected_display}"))
        .focusable(true)
        .center_y()
        .shrink()
        .min_w(0.)
        .h(31.)
        .px(7.)
        .gap(5.)
        .radius(9.)
        .hover_fill(Color::WHITE.alpha(0.12))
        .press_scale(0.97)
        .motion(motion::SNAPPY);
    if model_differs && let Some(actual) = actual_display {
        picker = picker
            .child(
                label(selected_display, 12.5, 500.)
                    .key("model-asked")
                    .color(muted())
                    .max_w(118.)
                    .shrink()
                    .truncate(),
            )
            .child(
                icon(&ic::CHEVRON_RIGHT, 11.)
                    .key("model-route-arrow")
                    .color(muted()),
            )
            .child(
                label(actual, 13., 620.)
                    .key("model-actual")
                    .max_w(156.)
                    .shrink()
                    .truncate(),
            );
    } else {
        picker = picker.child(
            label(selected_display, 13., 600.)
                .key("model-selected")
                .min_w(0.)
                .shrink()
                .truncate(),
        );
    }
    if !shown_effort.is_empty() {
        let _ = effort_differs;
        picker = picker.child(
            badge(effort_name(shown_effort), effort_tone(shown_effort))
                .h(19.)
                .px(6.)
                .key("model-effort"),
        );
    }
    if tier != "default" {
        picker = picker.child(
            badge(speed_name(tier), Tone::Success)
                .h(19.)
                .px(6.)
                .key("model-speed"),
        );
    }
    crate::tooltip::Tip::Model.bind(
        picker
            .child(
                icon(&ic::CHEVRON_DOWN, 13.)
                    .key("model-chevron")
                    .color(muted()),
            )
            .on_press(State::show_models),
    )
}
impl State {
    pub fn show_models(&mut self, tx: &mut Tx) {
        let target = if self.settings {
            Target::Defaults(Box::new(Options {
                model: Some(self.config.default_model().to_owned()),
                effort: self.config.values["model_reasoning_effort"]
                    .as_str()
                    .map(str::to_owned),
                speed: self.config.values["service_tier"]
                    .as_str()
                    .map(str::to_owned),
                ..Default::default()
            }))
        } else {
            Target::Session
        };
        self.open_models(target, tx);
    }
    pub(crate) fn show_title_models(&mut self, tx: &mut Tx) {
        self.open_models(Target::AutoTitle, tx);
    }
    fn open_models(&mut self, target: Target, tx: &mut Tx) {
        self.tip = None;
        self.picker.motion = Default::default();
        self.picker.target = target;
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
            .position(|name| name == list_selection(self))
            .unwrap_or(0);
    }
    fn model_options(&mut self) -> &mut Options {
        match &mut self.picker.target {
            Target::Session => &mut self.sessions.current_mut().input.options,
            Target::Defaults(defaults) => defaults,
            Target::AutoTitle => unreachable!("标题模型使用独立的偏好设置"),
        }
    }
    fn save_defaults(&mut self) {
        let defaults = options(self);
        self.write_settings(&[
            ("model", json!(defaults.model)),
            ("model_reasoning_effort", json!(defaults.effort)),
            ("service_tier", json!(defaults.speed)),
        ]);
    }
    fn pick(&mut self, index: usize, tx: &mut Tx) {
        self.picker.cursor = index;
        let id = &self.picker.found[index];
        if matches!(self.picker.target, Target::AutoTitle) {
            if self.prefs.auto_title.model != *id {
                self.prefs.auto_title.model.clone_from(id);
                self.prefs.auto_title.effort = None;
                self.prefs.auto_title.images = false;
                self.save_prefs();
            }
            self.menu = None;
            tx.focus("auto-title-model", false);
            return;
        }
        let model = self.config.model(id);
        if model_name(self) == id {
            return;
        }
        let effort = model["defaultReasoningEffort"].as_str().map(str::to_owned);
        let name = id.clone();
        self.picker.motion = Default::default();
        let options = self.model_options();
        options.model = Some(name);
        options.effort = effort;
        options.speed = None;
        if !self.settings {
            self.sessions.current_mut().runtime.route = None;
        }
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
                self.pick(i, tx);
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
            let current = list_selection(s) == id;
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
            line.on_press(move |s: &mut State, tx: &mut Tx| {
                s.pick(i, tx);
                crate::composer::focus_prompt(s, tx)
            })
        },
    );
    col()
        .key("model-list")
        .shrink()
        .min_h(0.)
        .h(n.min(5) as f32 * 36.)
        .w_full()
        .scroll(ScrollSpec::default())
        .child(rows)
}
pub fn view(s: &State, reduce: bool) -> El {
    let (anchor, side) = match s.picker.target {
        Target::Session => ("model", Side::Top),
        Target::Defaults(_) => ("default-model", Side::Bottom),
        Target::AutoTitle => ("auto-title-model", Side::Bottom),
    };
    let mut panel = popup(anchor, side, Align::End, 374.)
        .padding(12.)
        .gap(9.)
        .child(
            search(&s.picker.query, "model-query", "搜索模型")
                .on_edit(|s: &mut State| &mut s.picker.query)
                .on_input_change(State::filter_models)
                .on_input_key(State::model_key),
        )
        .child(choices(s));
    if matches!(s.picker.target, Target::AutoTitle) {
        return panel;
    }
    let model = s.config.model(model_name(s));
    let levels = s.config.efforts(model_name(s));
    if !levels.is_empty() {
        panel = panel
            .child(el().w_full().h(1.).fill(Color::WHITE.alpha(0.09)))
            .child(effort::view(s, levels, reduce));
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
        let control = segmented(control.on_pick(move |s: &mut State, i, tx| {
            s.model_options().speed = Some(ids[i].clone());
            crate::composer::focus_prompt(s, tx)
        }));
        panel = panel.child(
            row()
                .w_full()
                .center_y()
                .child(label("速度", 13., 540.).grow(1.))
                .child(control),
        );
    }
    if matches!(s.picker.target, Target::Defaults(_)) {
        panel = panel.child(
            row()
                .w_full()
                .justify_between()
                .child(ghost("恢复默认").on_press(|s: &mut State| {
                    s.write_settings(&[
                        ("model", Value::Null),
                        ("model_reasoning_effort", Value::Null),
                        ("service_tier", Value::Null),
                    ])
                }))
                .child(
                    primary("保存默认设置")
                        .key("save-defaults")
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
            "supportedReasoningEfforts": levels.iter().take(if i==0{7}else{4}).map(|e|json!({"reasoningEffort":e})).collect::<Vec<_>>()
        })
    })
    .collect();
    s.picker.found = s.config.names();
    s.menu = Some(Menu::Model);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_and_speed_labels_are_unified_in_chinese() {
        for (code, expected) in [
            ("none", "关闭"),
            ("minimal", "最低"),
            ("low", "低"),
            ("medium", "中"),
            ("high", "高"),
            ("xhigh", "极高"),
            ("max", "最大"),
            ("ultra", "极致"),
            ("persistent", "持久"),
            ("persistence", "持久"),
        ] {
            assert_eq!(effort_name(code), expected);
        }
        assert_eq!(speed_name("default"), "标准");
        assert_eq!(speed_name("priority"), "快速");
        assert_eq!(speed_name("fast"), "快速");
        assert_eq!(speed_name("ultrafast"), "极速");

        let mut s = State::new();
        demo(&mut s);
        s.sessions.current_mut().input.options.effort = Some("xhigh".into());
        s.sessions.current_mut().input.options.speed = Some("priority".into());
        let summary = current_summary(&s);
        assert_eq!(summary.effort, "极高");
        assert_eq!(summary.speed, "快速");
    }

    #[test]
    fn picker_view_renders_consistent_chinese_effort_and_speed_labels() {
        let mut rt = crate::app().headless_runtime((1170., 840.), rune::Env::new(true, 1.));
        demo(&mut rt.state);
        rt.state.sessions.current_mut().input.options.effort = Some("xhigh".into());
        rt.frame(0.05);

        let a11y_label = |rt: &rune::Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(key))
                .and_then(|el| el.label)
        };
        // 7-level model (gpt-6.3)
        assert_eq!(a11y_label(&rt, "effort-low").as_deref(), Some("低"));
        assert_eq!(a11y_label(&rt, "effort-high").as_deref(), Some("高"));
        assert_eq!(a11y_label(&rt, "effort-xhigh").as_deref(), Some("极高"));
        assert_eq!(a11y_label(&rt, "effort-ultra").as_deref(), Some("极致"));
        assert_eq!(a11y_label(&rt, "speed-default").as_deref(), Some("标准"));
        assert_eq!(a11y_label(&rt, "speed-priority").as_deref(), Some("快速"));
        assert_eq!(a11y_label(&rt, "speed-ultrafast").as_deref(), Some("极速"));

        // Switch to 4-level model (gpt-6.2): tick labels must remain Chinese, not flip to English.
        rt.click("model-gpt-6.2");
        rt.frame(0.05);
        assert_eq!(a11y_label(&rt, "effort-low").as_deref(), Some("低"));
        assert_eq!(a11y_label(&rt, "effort-medium").as_deref(), Some("中"));
        assert_eq!(a11y_label(&rt, "effort-high").as_deref(), Some("高"));
        assert_eq!(a11y_label(&rt, "effort-xhigh").as_deref(), Some("极高"));
    }
}
