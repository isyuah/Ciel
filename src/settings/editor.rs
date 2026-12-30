use super::*;

pub fn filter_composing(s: &State) -> bool {
    matches!(s.menu, Some(Menu::Setting(_))) && s.panel.setting_filter.is_composing()
}

pub fn clear_filter(s: &mut State, tx: &mut Tx) -> bool {
    if matches!(s.menu, Some(Menu::Setting(_))) && s.panel.setting_filter.clear() {
        tx.focus(SETTING_FILTER_KEY, false);
        return true;
    }
    false
}
impl State {
    fn save_edit(&mut self) {
        if self.panel.editor.is_composing() {
            return;
        }
        let value = self.panel.editor.text.trim();
        match self.menu {
            Some(Menu::Nickname) => {
                self.prefs.nickname = value.into();
                self.save_prefs();
                self.menu = None;
            }
            Some(Menu::EditSetting(i)) => {
                let new = if value.is_empty() {
                    Value::Null
                } else if matches!(FIELDS[i].control, Control::Number) {
                    let Some(number) = value.parse::<i64>().ok().filter(|v| *v > 0) else {
                        self.notices.report("请输入正整数");
                        return;
                    };
                    json!(number)
                } else {
                    json!(value)
                };
                self.write_setting(i, new);
            }
            _ => (),
        }
    }
}
fn setting_choices(s: &State, i: usize) -> Vec<String> {
    match FIELDS[i].control {
        Control::Model => s.config.names(),
        Control::Speed => s.config.model(s.config.default_model())["serviceTiers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect(),
        Control::Effort => s.config.efforts(s.config.default_model()),
        Control::Choice(values) => values.iter().map(|v| v.to_string()).collect(),
        _ => unreachable!(),
    }
}

fn setting_choice_value(i: usize, name: &str) -> Value {
    if matches!(FIELDS[i].control, Control::Toggle) {
        json!(name == "开启")
    } else {
        json!(name)
    }
}

fn setting_filter_clear(s: &mut State, tx: &mut Tx) {
    s.panel.setting_filter.reset();
    tx.focus(SETTING_FILTER_KEY, false);
}

fn setting_filter_changed(s: &mut State, tx: &mut Tx) {
    s.panel.setting_filter.cursor = 0;
    tx.scroll_to_y("setting-choice-list", 0.);
}

fn setting_filter_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(Menu::Setting(i)) = s.menu else {
        return false;
    };
    let field = &FIELDS[i];
    let matches: Vec<String> = setting_choices(s, i)
        .into_iter()
        .filter(|name| s.panel.setting_filter.matches(&[name.as_str()]))
        .collect();
    let mut moved = None;
    let mut picked = None;
    let handled = type_filter::handle_key(
        &mut s.panel.setting_filter,
        key,
        matches.len(),
        |idx| moved = Some(idx),
        |idx| picked = Some(idx),
    );
    if let Some(idx) = moved {
        tx.scroll_key_to(format!("setting-choice-{idx}"), 0.5);
    }
    if let Some(idx) = picked {
        let name = &matches[idx];
        if s.config.permits(field.key, name) {
            let value = setting_choice_value(i, name);
            s.write_setting(i, value);
        }
    }
    handled
}

pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Tab => tab_list(s, popup("settings-title", Side::Bottom, Align::Start, 210.)),
        Menu::Font(slot) => font_picker(s, slot),
        Menu::Setting(i) => {
            let field = &FIELDS[i];
            let all = setting_choices(s, i);
            let filter = &s.panel.setting_filter;
            let active = filter.active();
            let matches: Vec<String> = all
                .iter()
                .filter(|name| filter.matches(&[name.as_str()]))
                .cloned()
                .collect();
            let highlighted = filter.highlighted(matches.len());
            let mut list = col().w_full().gap(2.);
            if !active {
                list = list.child(
                    button("恢复默认")
                        .w_full()
                        .on_press(move |s: &mut State| s.write_setting(i, Value::Null)),
                );
            }
            if matches.is_empty() && active {
                list = list.child(type_filter::empty("没有匹配的选项"));
            } else {
                for (pos, name) in matches.iter().enumerate() {
                    let v = setting_choice_value(i, name);
                    let mut item = button(name)
                        .key(format!("setting-choice-{pos}"))
                        .w_full()
                        .disabled(!s.config.permits(field.key, name))
                        .on_press(move |s: &mut State| s.write_setting(i, v.clone()));
                    if highlighted == Some(pos) {
                        item = item.fill(accent().alpha(0.16));
                    }
                    list = list.child(item);
                }
            }
            popup(&format!("setting-{i}"), Side::Bottom, Align::End, 275.)
                .child(type_filter::bar(
                    filter,
                    SETTING_FILTER_KEY,
                    "筛选选项",
                    matches.len(),
                    all.len(),
                    |s| &mut s.panel.setting_filter.query,
                    setting_filter_changed,
                    setting_filter_key,
                    setting_filter_clear,
                ))
                .child(
                    col()
                        .key("setting-choice-list")
                        .w_full()
                        .max_h(260.)
                        .scroll(ScrollSpec::default())
                        .child(list),
                )
        }
        Menu::EditSetting(_) | Menu::Nickname => {
            let key = if let Menu::EditSetting(i) = m {
                format!("setting-{i}")
            } else {
                "nickname".into()
            };
            let edit = crate::ui::editor(&s.panel.editor, TextStyle::new(14., 480.))
                .key("edit-setting")
                .w_full()
                .color(Color::WHITE)
                .placeholder("留空恢复默认", muted())
                .on_edit(|s: &mut State| &mut s.panel.editor);
            let edit = if matches!(m,Menu::EditSetting(i) if matches!(FIELDS[i].control,Control::Text))
            {
                rune::auto_grow(edit.wrap_anywhere(), 3, 7)
            } else {
                edit.single_line()
                    .h(34.)
                    .on_submit(|s: &mut State, _: &mut Tx| s.save_edit())
            };
            popup(&key, Side::Bottom, Align::End, 340.)
                .padding(12.)
                .gap(8.)
                .child(edit)
                .child(
                    row()
                        .w_full()
                        .child(rune::el().grow(1.))
                        .child(primary("保存").h(30.).on_press(State::save_edit)),
                )
        }
        _ => unreachable!(),
    }
}
