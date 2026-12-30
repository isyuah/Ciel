use super::*;

pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    if matches(
        "默认模型 model 推理强度 model_reasoning_effort 速度 service_tier Fast 持久 Persistent",
    ) {
        let mut values = [
            s.config.default_model(),
            s.config.values["model_reasoning_effort"]
                .as_str()
                .unwrap_or_default(),
            s.config.values["service_tier"].as_str().unwrap_or_default(),
        ]
        .into_iter()
        .filter(|v| !v.is_empty());
        rows.push(field(
            "默认模型与推理",
            secondary(values.next().unwrap_or("选择模型"))
                .gap(6.)
                .children(values.map(|value| badge(value, Tone::Neutral)))
                .key("default-model")
                .on_press(State::show_models),
        ));
    }
    if matches("供应商 model_provider Magpie") {
        let provider = s.config.values["model_provider"].as_str().unwrap_or("默认");
        rows.push(field(
            "模型供应商",
            row()
                .center_y()
                .gap(6.)
                .child(badge(provider, Tone::Accent))
                .child(badge("由 Magpie 管理", Tone::Neutral)),
        ));
    }
}
