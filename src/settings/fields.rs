use super::*;

pub(super) fn field(name: &str, control: El) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .min_h(43.)
        .child(label(name, 14., 520.).grow(1.).shrink().truncate())
        .child(control)
}
fn option(value: impl Into<String>) -> El {
    let text = value.into();
    secondary(&text).h(31.).px(11.).max_w(280.)
}
pub(super) fn editor(value: impl Into<String>, key: &str, menu: Menu) -> El {
    let value = value.into();
    option(if value.is_empty() {
        "默认".into()
    } else {
        value.clone()
    })
    .key(key.to_owned())
    .on_press(move |s: &mut State, tx: &mut Tx| {
        s.panel.editor = TextEdit::new(value.clone());
        s.menu = Some(menu);
        tx.focus("edit-setting", false);
    })
}
fn display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "开启".into()
            } else {
                "关闭".into()
            }
        }
        other => other.to_string(),
    }
}
pub(super) fn shared(s: &State, i: usize) -> El {
    let Setting {
        label: name,
        key,
        control: kind,
        ..
    } = FIELDS[i];
    let anchor = format!("setting-{i}");
    let value = display(s.config.value(key));
    let locked = s.config.locked(key);
    let mut inherited = None;
    let editable = locked.is_none() && s.config.can_edit(s).is_ok();
    let control = if matches!(kind, Control::Toggle) {
        let local = s.config.explicit_value(key);
        let checked = s.config.value(key).as_bool().unwrap_or(false);
        if local.is_null() {
            inherited = Some(if checked { "开启" } else { "关闭" }.to_owned());
        }
        let mut group = row().center_y().gap(8.);
        if !local.is_null() {
            group = group.child(
                ghost("恢复默认")
                    .h(28.)
                    .px(9.)
                    .key(format!("default-{key}"))
                    .on_press(move |s: &mut State| s.write_setting(i, Value::Null)),
            );
        }
        group.child(
            toggle(checked, !editable)
                .key(anchor)
                .label(name)
                .on_press(move |s: &mut State| s.write_setting(i, json!(!checked))),
        )
    } else if let Control::Segments { options, default } = kind {
        // The effective value can originate from a parent layer even when this file is empty.
        let local = display(s.config.explicit_value(key));
        let selected = options
            .iter()
            .position(|(id, _)| *id == local)
            .map_or(0, |i| i + 1);
        if selected == 0 {
            let effective = options
                .iter()
                .find(|(id, _)| *id == value)
                .map(|(_, name)| *name)
                .unwrap_or(if value.is_empty() { default } else { &value });
            inherited = Some(effective.to_owned());
        }
        let names = std::iter::once("默认")
            .chain(options.iter().map(|(_, name)| *name))
            .collect::<Vec<_>>();
        segmented(
            segments(
                &anchor,
                &names,
                selected,
                if names.len() > 3 { 264. } else { 206. },
            )
            .segment_key(0, format!("default-{key}"))
            .on_pick(move |s: &mut State, pick, _| {
                let next = if pick == 0 {
                    Value::Null
                } else {
                    json!(options[pick - 1].0)
                };
                s.write_setting(i, next);
            }),
        )
    } else if matches!(kind, Control::Text | Control::Number) {
        editor(value, &anchor, Menu::EditSetting(i))
    } else {
        option(if value.is_empty() {
            "默认".into()
        } else {
            value
        })
        .key(anchor)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.panel.setting_filter.reset();
            s.menu = Some(Menu::Setting(i));
            tx.focus(SETTING_FILTER_KEY, false);
        })
    };
    let source = s.config.source(key);
    let source_tone = if source.contains("项目") {
        Tone::Accent
    } else if source.contains("用户") {
        Tone::Success
    } else {
        Tone::Neutral
    };
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .min_h(52.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(4.)
                .child(label(name, 14., 550.))
                .children(inherited.map(|v| {
                    row()
                        .key(format!("inherited-{key}"))
                        .center_y()
                        .gap(6.)
                        .child(badge("继承", Tone::Neutral).h(18.).px(6.))
                        .child(
                            label(v, 12., 470.)
                                .color(Color::WHITE.alpha(0.68))
                                .shrink()
                                .wrap_anywhere(),
                        )
                }))
                .child(
                    row()
                        .key(format!("source-{key}"))
                        .center_y()
                        .flex_wrap()
                        .gap(6.)
                        .child(
                            label(key, 11.5, 480.)
                                .font(TextStyle::new(11.5, 480.).mono())
                                .color(Color::WHITE.alpha(0.55)),
                        )
                        .child(badge(source, source_tone).h(18.).px(6.)),
                ),
        )
        .child(if let Some(reason) = locked {
            control.disabled(true).opacity(0.45).help(reason)
        } else {
            control.disabled(s.config.can_edit(s).is_err())
        })
}
