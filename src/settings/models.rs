#[cfg(test)]
mod tests;

use super::*;
use crate::{auto_title::Modalities, picker};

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
        "新会话首轮成功后，单独调用所选模型拟定标题。首条消息的文字最多发送 1024 个字符。",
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
    let levels = s.config.efforts(&prefs.model);
    if !levels.is_empty() || prefs.effort.is_some() {
        card = card.child(title_efforts(s, levels));
    }
    let model = s.config.model(&prefs.model);
    let modes = Modalities::for_model(model);
    let hint = if prefs.model.is_empty() {
        "选择支持图片输入的标题模型后可开启。"
    } else if !modes.images {
        if model["inputModalities"]
            .as_array()
            .is_none_or(Vec::is_empty)
        {
            "尚未确认标题模型支持图片输入，仅发送文字。"
        } else {
            "当前标题模型不支持图片输入。"
        }
    } else if !modes.text {
        "此模型仅接收图片。开启后使用首条消息的前两张图片，最长边缩至 768 像素。"
    } else {
        "开启后，首条消息的前两张图片也会发给标题模型，最长边缩至 768 像素。"
    };
    card.child(
        field(
            "允许发送图片",
            toggle(prefs.images && modes.images, !modes.images)
                .key("auto-title-images")
                .label("允许发送图片给标题模型")
                .on_press(|s: &mut State| {
                    s.prefs.auto_title.images = !s.prefs.auto_title.images;
                    s.save_prefs();
                }),
        )
        .key("auto-title-images-row"),
    )
    .child(note(hint).key("auto-title-images-hint"))
}

fn is_magpie_provider(s: &State, provider: &str) -> bool {
    let entry = &s.config.values["model_providers"][provider];
    provider.eq_ignore_ascii_case("magpie")
        || entry["name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case("magpie"))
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
        let raw_provider = s.config.values["model_provider"]
            .as_str()
            .filter(|v| !v.is_empty());
        let provider = raw_provider.unwrap_or("默认");
        let is_magpie = raw_provider.is_some_and(|p| is_magpie_provider(s, p));
        let mut badges = row()
            .center_y()
            .gap(6.)
            .child(badge(provider, Tone::Accent).key("provider-name"));
        if is_magpie {
            badges = badges.child(badge("由 Magpie 管理", Tone::Neutral).key("provider-magpie"));
        }
        rows.push(field("模型供应商", badges));
    }
    if matches("暴露音频读取工具 试听 音频输入 listen_audio MCP") {
        rows.push(
            col()
                .key("audio-tool")
                .w_full()
                .child(field(
                    "暴露音频读取工具",
                    toggle(s.prefs.expose_audio_tool, false)
                        .key("expose-audio-tool")
                        .label("暴露音频读取工具")
                        .on_press(|s: &mut State| {
                            s.prefs.expose_audio_tool = !s.prefs.expose_audio_tool;
                            s.save_prefs();
                        }),
                ))
                .child(note("让支持音频输入的模型试听工作区和临时目录中的音频片段，检查录音和剪辑效果。所有项目从下一轮生效。")),
        );
    }
    if matches("自动生成会话标题 自动生成标题 标题模型 允许发送图片 推理强度 不思考 auto_title")
    {
        rows.push(auto_title(s));
    }
}
