use super::*;
use rune_theme_opencode::icons as ic;
use rune_url::Url;

pub(super) enum Elicitation {
    Form(Vec<Field>),
    Url { opened: bool },
    Unsupported,
}

pub(super) struct Field {
    name: String,
    title: String,
    required: bool,
    schema: Value,
    input: Control,
}

enum Control {
    Edit(Box<TextEdit>),
    Choices {
        options: Vec<(String, Value)>,
        selected: Vec<usize>,
        multi: bool,
    },
    Unsupported,
}

fn options(schema: &Value) -> Vec<(String, Value)> {
    if let Some(values) = schema["enum"].as_array() {
        return values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let label = schema["enumNames"][i]
                    .as_str()
                    .or_else(|| v.as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                (label, v.clone())
            })
            .collect();
    }
    if schema["type"] == "boolean" {
        return vec![("是".into(), json!(true)), ("否".into(), json!(false))];
    }
    list(&schema["oneOf"])
        .chain(list(&schema["anyOf"]))
        .filter_map(|o| {
            let value = o.get("const")?;
            let label = o["title"]
                .as_str()
                .or_else(|| value.as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            Some((label, value.clone()))
        })
        .collect()
}

impl Field {
    fn new(name: &str, schema: &Value, required: bool) -> Self {
        let multi = schema["type"] == "array";
        let options = options(if multi { &schema["items"] } else { schema });
        let default = &schema["default"];
        let input = if !options.is_empty() {
            let selected = options
                .iter()
                .enumerate()
                .filter_map(|(i, (_, value))| {
                    (if multi {
                        list(default).any(|v| v == value)
                    } else {
                        default == value
                    })
                    .then_some(i)
                })
                .collect();
            Control::Choices {
                options,
                selected,
                multi,
            }
        } else if matches!(
            schema["type"].as_str(),
            Some("string" | "number" | "integer")
        ) && schema["enum"].is_null()
        {
            let initial = if default.is_number() {
                default.to_string()
            } else {
                default.as_str().unwrap_or_default().to_owned()
            };
            let mut edit = TextEdit::new(initial);
            edit.set_secure(
                schema["format"] == "password"
                    || schema["writeOnly"] == true
                    || schema["isSecret"] == true,
            );
            Control::Edit(Box::new(edit))
        } else {
            Control::Unsupported
        };
        Self {
            name: name.to_owned(),
            title: schema["title"].as_str().unwrap_or(name).to_owned(),
            required,
            schema: schema.clone(),
            input,
        }
    }
    fn choose(&mut self, index: usize) {
        if let Control::Choices {
            selected, multi, ..
        } = &mut self.input
        {
            if let Some(i) = selected.iter().position(|&j| j == index) {
                selected.remove(i);
            } else {
                if !*multi {
                    selected.clear();
                }
                selected.push(index);
            }
        }
    }
    fn value(&self) -> Result<Option<Value>, &'static str> {
        let schema = &self.schema;
        let value = match &self.input {
            Control::Unsupported if self.required => return Err("暂不支持此必填字段类型"),
            Control::Unsupported => None,
            Control::Edit(edit) if edit.text.is_empty() => None,
            Control::Edit(edit) => {
                let text = edit.text.as_str();
                if schema["type"] == "string" {
                    let len = text.chars().count() as u64;
                    if schema["minLength"].as_u64().is_some_and(|min| len < min)
                        || schema["maxLength"].as_u64().is_some_and(|max| len > max)
                    {
                        return Err("字符数超出范围");
                    }
                    match schema["format"].as_str() {
                        Some("email")
                            if text.contains(char::is_whitespace)
                                || !text.split_once('@').is_some_and(|(a, b)| {
                                    !a.is_empty() && !b.is_empty() && !b.contains('@')
                                }) =>
                        {
                            return Err("请输入有效的邮箱地址");
                        }
                        Some("uri") if Url::parse(text).is_err() => return Err("请输入有效的 URI"),
                        Some("date") if !valid_date(text) => {
                            return Err("请按 YYYY-MM-DD 输入有效日期");
                        }
                        Some("date-time") if !valid_timestamp(text) => {
                            return Err("请填写带时区的日期和时间");
                        }
                        _ => (),
                    }
                    Some(json!(text))
                } else {
                    let number = text
                        .trim()
                        .parse::<serde_json::Number>()
                        .map_err(|_| "请输入有效数字")?;
                    if schema["type"] == "integer" && !number.is_i64() && !number.is_u64() {
                        return Err("请输入整数");
                    }
                    let n = number.as_f64().unwrap();
                    if schema["minimum"].as_f64().is_some_and(|min| n < min)
                        || schema["maximum"].as_f64().is_some_and(|max| n > max)
                    {
                        return Err("数值超出范围");
                    }
                    Some(Value::Number(number))
                }
            }
            Control::Choices { selected, .. } if selected.is_empty() => None,
            Control::Choices {
                options,
                selected,
                multi: true,
            } => {
                let n = selected.len() as u64;
                if schema["minItems"].as_u64().is_some_and(|min| n < min)
                    || schema["maxItems"].as_u64().is_some_and(|max| n > max)
                {
                    return Err("选择的数量超出范围");
                }
                Some(Value::Array(
                    selected.iter().map(|&i| options[i].1.clone()).collect(),
                ))
            }
            Control::Choices {
                options, selected, ..
            } => Some(options[selected[0]].1.clone()),
        };
        if self.required && value.is_none() {
            return Err("请填写此项");
        }
        Ok(value)
    }
    fn view(&self, token: u64, i: usize) -> El {
        let id = format!("mcp-field-{i}");
        let mut title = self.title.clone();
        if self.required {
            title.push_str(" *");
        }
        let mut body = col()
            .w_full()
            .gap(4.)
            .child(ui::label(title, 14., 560.).wrap_anywhere());
        if let Some(text) = self.schema["description"].as_str() {
            body = body.child(detail(text));
        }
        let mut hints = vec![];
        for (k, label) in [
            ("minLength", "最少字符"),
            ("maxLength", "最多字符"),
            ("minimum", "最小值"),
            ("maximum", "最大值"),
            ("minItems", "最少选择"),
            ("maxItems", "最多选择"),
        ] {
            if self.schema[k].is_number() {
                hints.push(format!("{label} {}", self.schema[k]));
            }
        }
        if !hints.is_empty() {
            let mut strip = row().w_full().flex_wrap().gap(5.);
            for hint in hints {
                strip = strip.child(ui::badge(hint, ui::Tone::Neutral).h(19.).px(6.));
            }
            body = body.child(strip);
        }
        match &self.input {
            Control::Edit(edit) => {
                let placeholder = match self.schema["type"].as_str() {
                    Some("integer") => "输入整数",
                    Some("number") => "输入数字",
                    _ => match self.schema["format"].as_str() {
                        Some("date") => "YYYY-MM-DD",
                        Some("date-time") => "YYYY-MM-DDThh:mm:ssZ",
                        Some("email") => "电子邮箱",
                        Some("uri") => "URI",
                        _ => "输入内容",
                    },
                };
                let field = input(edit, id, placeholder)
                    .label(self.title.clone())
                    .on_edit_opt(move |s: &mut State| edit_at(s, token, i));
                let mut line = row().w_full().gap(5.).center_y().child(field);
                if edit.is_secure() {
                    let eye = if edit.is_revealed() {
                        &ic::OUTLINE_EYE_SLASH
                    } else {
                        &ic::EYE
                    };
                    line = line.child(
                        ui::icon_button(eye, "显示或隐藏内容")
                            .size(28., 28.)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                if let Some(edit) = edit_at(s, token, i) {
                                    edit.set_revealed(!edit.is_revealed());
                                    tx.focus(format!("mcp-field-{i}"), false);
                                }
                            }),
                    );
                }
                body.child(line)
            }
            Control::Choices {
                options, selected, ..
            } => {
                for (j, (label, _)) in options.iter().enumerate() {
                    let option = choice(label, selected.contains(&j)).key(if j == 0 {
                        id.clone()
                    } else {
                        format!("{id}-{j}")
                    });
                    body = body.child(option.on_press(move |s: &mut State| {
                        if let Some(field) = field_at(s, token, i) {
                            field.choose(j);
                        }
                    }));
                }
                body
            }
            Control::Unsupported => body.child(detail("暂不支持此字段类型")),
        }
    }
}

fn field_at(s: &mut State, token: u64, i: usize) -> Option<&mut Field> {
    if let Kind::Mcp(Elicitation::Form(fields)) = &mut pending(s, token)?.kind {
        return fields.get_mut(i);
    }
    None
}
fn edit_at(s: &mut State, token: u64, i: usize) -> Option<&mut TextEdit> {
    if let Control::Edit(edit) = &mut field_at(s, token, i)?.input {
        return Some(edit);
    }
    None
}
fn content(fields: &[Field]) -> Result<Value, (usize, String)> {
    let mut result = json!({});
    for (i, field) in fields.iter().enumerate() {
        if let Some(v) = field
            .value()
            .map_err(|e| (i, format!("{}：{e}", field.title)))?
        {
            result[&field.name] = v;
        }
    }
    Ok(result)
}
fn respond(s: &mut State, token: u64, action: &str, content: Value, tx: &mut Tx) {
    finish(
        s,
        token,
        json!({"action":action,"content":content,"_meta":null}),
        tx,
    );
}
fn accept(s: &mut State, token: u64, tx: &mut Tx) {
    let Some(entry) = pending(s, token) else {
        return;
    };
    match &mut entry.kind {
        Kind::Mcp(Elicitation::Form(fields)) => match content(fields) {
            Ok(value) => respond(s, token, "accept", value, tx),
            Err((i, message)) => {
                tx.focus_and_reveal(format!("mcp-field-{i}"), true);
                s.toast(message);
            }
        },
        Kind::Mcp(Elicitation::Url { opened }) if !*opened => {
            let url = entry.params["url"].as_str().unwrap_or_default();
            if !Url::parse(url)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
            {
                s.toast("仅支持打开有效的 HTTP 或 HTTPS 地址");
                return;
            }
            match tx.open_url(url) {
                Ok(()) => {
                    *opened = true;
                    tx.focus("prompt", false);
                }
                Err(e) => s.toast(format!("无法打开浏览器，{e}")),
            }
        }
        Kind::Mcp(Elicitation::Url { .. }) => respond(s, token, "accept", Value::Null, tx),
        _ => (),
    }
}
impl Elicitation {
    pub fn new(p: &Value) -> Self {
        match p["mode"].as_str() {
            Some("form" | "openai/form" | "openaiForm") => {
                let schema = &p["requestedSchema"];
                let Some(props) = schema["properties"].as_object() else {
                    return Self::Unsupported;
                };
                let required = &schema["required"];
                if list(required).any(|v| v.as_str().is_none_or(|k| !props.contains_key(k))) {
                    return Self::Unsupported;
                }
                Self::Form(
                    props
                        .iter()
                        .map(|(name, schema)| {
                            Field::new(name, schema, list(required).any(|v| v == name))
                        })
                        .collect(),
                )
            }
            Some("url") => Self::Url { opened: false },
            _ => Self::Unsupported,
        }
    }
    pub fn view(&self, entry: &Pending) -> El {
        let p = &entry.params;
        let token = entry.token;
        let mut body = col()
            .w_full()
            .gap(7.)
            .child(ui::label(p["serverName"].as_str().unwrap_or("MCP"), 14., 600.).wrap_anywhere());
        for k in ["title", "description", "message"] {
            if let Some(text) = p[k].as_str() {
                body = body.child(detail(text));
            }
        }
        let action = match self {
            Self::Form(fields) => {
                for (i, field) in fields.iter().enumerate() {
                    body = body.child(field.view(token, i));
                }
                Some("提交")
            }
            Self::Url { opened } => {
                body = body.child(
                    detail(p["url"].as_str().unwrap_or_default()).color(Color::srgba(0xbde9ffff)),
                );
                Some(if *opened {
                    "已完成，确认"
                } else {
                    "在浏览器中打开"
                })
            }
            Self::Unsupported => {
                body = body.child(detail("当前客户端无法处理此验证方式或表单格式。"));
                None
            }
        };
        let mut footer = row().gap(6.).center_y();
        if let Some(label) = action {
            footer = footer.child(
                ui::primary(label)
                    .h(30.)
                    .px(12.)
                    .key("mcp-submit")
                    .on_press(move |s: &mut State, tx: &mut Tx| accept(s, token, tx)),
            );
        }
        footer = footer
            .child(
                ui::danger("拒绝")
                    .h(30.)
                    .px(11.)
                    .key("mcp-decline")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        respond(s, token, "decline", Value::Null, tx)
                    }),
            )
            .child(ui::ghost("取消").h(30.).key("mcp-cancel").on_press(
                move |s: &mut State, tx: &mut Tx| respond(s, token, "cancel", Value::Null, tx),
            ));
        body.child(footer)
    }
}

fn valid_date(text: &str) -> bool {
    if !text.is_ascii() || text.len() != 10 || &text[4..5] != "-" || &text[7..8] != "-" {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        text[..4].parse::<u32>(),
        text[5..7].parse::<u8>(),
        text[8..].parse::<u8>(),
    ) else {
        return false;
    };
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u8::from(leap),
        _ => 0,
    };
    (1..=days).contains(&day)
}
fn valid_timestamp(text: &str) -> bool {
    let Some((date, time)) = text.split_once(['T', 't']) else {
        return false;
    };
    if !valid_date(date) {
        return false;
    }
    let part = |s: &str, max: u8| {
        s.len() == 2
            && s.bytes().all(|c| c.is_ascii_digit())
            && s.parse::<u8>().is_ok_and(|n| n <= max)
    };
    let clock = if let Some(clock) = time.strip_suffix(['Z', 'z']) {
        clock
    } else if let Some((clock, offset)) = time.split_once(['+', '-'])
        && let Some((h, m)) = offset.split_once(':')
        && part(h, 23)
        && part(m, 59)
    {
        clock
    } else {
        return false;
    };
    let Some((h, ms)) = clock.split_once(':') else {
        return false;
    };
    let Some((m, s)) = ms.split_once(':') else {
        return false;
    };
    let seconds = if let Some((s, fraction)) = s.split_once('.') {
        if fraction.is_empty() || !fraction.bytes().all(|c| c.is_ascii_digit()) {
            return false;
        }
        s
    } else {
        s
    };
    part(h, 23) && part(m, 59) && part(seconds, 60)
}

#[test]
fn form_preserves_typed_defaults_and_checks_required_fields() {
    let p = json!({"mode":"openai/form","requestedSchema":{"properties":{
        "name":{"type":"string","minLength":2},"ok":{"type":"boolean","default":false},
        "count":{"type":"integer","minimum":0,"default":3},"empty":{"type":"string"},
        "color":{"type":"string","oneOf":[{"title":"绿色","const":"green"}],"default":"green"},
        "tags":{"type":"array","items":{"anyOf":[{"const":"x","title":"标签"}]},"minItems":1}
    },"required":["name","ok","tags"]}});
    let Elicitation::Form(mut fields) = Elicitation::new(&p) else {
        panic!()
    };
    assert!(content(&fields).is_err());
    for field in &mut fields {
        if field.name == "name"
            && let Control::Edit(edit) = &mut field.input
        {
            edit.insert("用户");
        }
        if field.name == "tags" {
            field.choose(0);
        }
    }
    assert_eq!(
        content(&fields).unwrap(),
        json!({"name":"用户","ok":false,"count":3,"tags":["x"],"color":"green"})
    );
    assert!(valid_timestamp("2024-02-29T12:20:30.123+08:00"));
    assert!(!valid_timestamp("2023-02-29T12:20:30Z"));
}
