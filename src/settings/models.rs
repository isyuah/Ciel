#[cfg(test)]
mod tests;

use super::*;
use crate::picker;

fn title_efforts(s: &State, levels: Vec<String>) -> El {
    let selected = s.prefs.auto_title.effort.as_deref();
    let choices = row()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(4.)
        .justify_end()
        .flex_wrap()
        .child(
            choice("模型默认", selected.is_none())
                .key("auto-title-default")
                .on_press(|s: &mut State| {
                    s.prefs.auto_title.effort = None;
                    s.save_prefs();
                }),
        )
        .children(levels.into_iter().map(|level| {
            let caption = match level.as_str() {
                "none" => "不思考",
                other => picker::effort_name(other),
            };
            choice(caption, selected == Some(level.as_str()))
                .key(format!("auto-title-effort-{level}"))
                .on_press(move |s: &mut State| {
                    s.prefs.auto_title.effort = Some(level.clone());
                    s.save_prefs();
                })
        }));
    bar()
        .key("auto-title-efforts")
        .child(label("推理强度", 14., 520.))
        .child(choices)
}

fn auto_title(s: &State) -> El {
    let prefs = &s.prefs.auto_title;
    let mut card = section_card().key("auto-title").child(
        bar()
            .key("auto-title-header")
            .child(title("自动生成会话标题"))
            .child(badge("所有项目", Tone::Neutral))
            .child(rune::el().grow(1.))
            .child(
                toggle(prefs.enabled, false)
                    .key("auto-title-enabled")
                    .label("自动生成会话标题")
                    .on_press(|s: &mut State| {
                        s.prefs.auto_title.enabled = !s.prefs.auto_title.enabled;
                        s.save_prefs();
                    }),
            ),
    );
    card = card.child(note(
        "新会话首轮完成后，单独调用所选模型，根据首条消息的前 1024 个字符拟定标题。",
    ));
    if !prefs.enabled {
        return card;
    }
    let (name, model) = if prefs.model.is_empty() {
        ("选择模型后生效", secondary("选择标题模型"))
    } else {
        let display = picker::display(s, &prefs.model);
        ("标题模型", secondary(display).help(prefs.model.clone()))
    };
    card = card.child(
        field(
            name,
            model
                .key("auto-title-model")
                .max_w(300.)
                .shrink()
                .on_press(State::show_title_models),
        )
        .key("auto-title-model-row"),
    );
    if prefs.model.is_empty() {
        return card;
    }
    let levels = s.config.efforts(&prefs.model);
    if !levels.is_empty() || prefs.effort.is_some() {
        card = card.child(title_efforts(s, levels));
    }
    card
}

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
    if matches("自动生成会话标题 自动生成标题 标题模型 推理强度 不思考 auto_title")
    {
        rows.push(auto_title(s));
    }
}
