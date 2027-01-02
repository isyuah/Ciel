use super::*;
use rune::TextEdit;
mod fields;

#[derive(Default)]
pub(in crate::hub) struct Form {
    original: Option<(String, Value)>,
    name: TextEdit,
    http: bool,
    enabled: bool,
    endpoint: TextEdit,
    fields: fields::Fields,
    imported: Option<Value>,
    cwd: TextEdit,
    token_env: TextEdit,
    timeout: TextEdit,
}
fn field(v: &Value) -> TextEdit {
    TextEdit::new(string(v))
}
pub(super) fn new(s: &mut State) {
    s.hub.mcp.editor = Some(Form {
        enabled: true,
        ..Default::default()
    });
}
pub(super) fn edit_current(s: &mut State) {
    let m = &mut s.hub.mcp;
    let name = &m.selected.as_ref().unwrap().name;
    let v = &m.user[name];
    match form(name, v) {
        Ok(mut form) => {
            form.original = Some((name.clone(), v.clone()));
            m.editor = Some(form);
        }
        Err(error) => s.hub.warn(error),
    }
}
fn form(name: &str, v: &Value) -> Result<Form, String> {
    let http = v["url"].is_string();
    if http == v["command"].is_string() {
        return Err("每个服务需要指定一种传输方式".into());
    }
    Ok(Form {
        original: None,
        imported: None,
        name: TextEdit::new(name),
        http,
        enabled: v["enabled"] != false,
        endpoint: field(&v[if http { "url" } else { "command" }]),
        fields: fields::Fields::parse(v, http)?,
        cwd: field(&v["cwd"]),
        token_env: field(&v["bearer_token_env_var"]),
        timeout: TextEdit::new(
            v["tool_timeout_sec"]
                .as_number()
                .map(ToString::to_string)
                .unwrap_or_default(),
        ),
    })
}

enum Import {
    Single(Box<Form>),
    Batch {
        names: Vec<String>,
        edits: Vec<Value>,
    },
}
fn import(m: &Servers, text: &str) -> Result<Import, String> {
    let mut root: Value = serde_json::from_str(text).map_err(|_| "剪贴板中没有有效的 JSON")?;
    let servers = if root["mcpServers"].is_object() {
        root["mcpServers"].take()
    } else if root["mcp_servers"].is_object() {
        root["mcp_servers"].take()
    } else if root["command"].is_string() || root["url"].is_string() {
        let name = root
            .as_object_mut()
            .unwrap()
            .remove("name")
            .unwrap_or_default();
        json!({(string(&name)):root})
    } else {
        root
    };
    let entries = servers
        .as_object()
        .filter(|o| !o.is_empty())
        .ok_or("未找到 MCP 服务")?;
    let mut edits = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (name, v) in entries {
        let name = name.trim();
        if !names.insert(name.to_owned()) {
            return Err("导入的服务名重复".into());
        }
        let mut config = v.clone();
        let obj = config.as_object_mut().ok_or("无效的服务配置")?;
        obj.remove("type");
        if let Some(headers) = obj.remove("headers")
            && obj.insert("http_headers".into(), headers).is_some()
        {
            return Err("请只使用 headers 或 http_headers 中的一种".into());
        }
        if obj
            .get("enabled")
            .is_some_and(|enabled| !enabled.is_boolean())
        {
            return Err("enabled 必须是布尔值".into());
        }
        if obj
            .get("tool_timeout_sec")
            .is_some_and(|timeout| !timeout.is_number())
        {
            return Err("工具超时必须是数字".into());
        }
        let mut form = form(name, &config)?;
        form.imported = Some(config);
        if entries.len() == 1 {
            if !name.is_empty() {
                form.edits(m)?;
            }
            return Ok(Import::Single(Box::new(form)));
        }
        edits.extend(form.edits(m)?);
    }
    Ok(Import::Batch {
        names: names.into_iter().collect(),
        edits,
    })
}
pub(super) fn paste(s: &mut State, tx: &mut Tx) {
    let revision = s.hub.revision;
    tx.read_clipboard(move |s: &mut State, clipboard, _| {
        if !visible(s, Tab::Mcp) || revision != s.hub.revision {
            return;
        }
        match import(&s.hub.mcp, clipboard.text()) {
            Ok(Import::Single(form)) => s.hub.mcp.editor = Some(*form),
            Ok(Import::Batch { names, edits }) => {
                let names = names.join("、");
                confirm(
                    s,
                    format!("导入并重载以下 MCP 服务？{names}"),
                    Op::WriteServer,
                    json!({"edits":edits,"expectedVersion":s.hub.version,"reloadUserConfig":true}),
                );
            }
            Err(error) => s.hub.warn(error),
        }
    });
}
pub(super) fn path(name: &str) -> String {
    format!("mcp_servers.{}", json!(name))
}
fn optional(v: &mut Value, key: &str, field: &TextEdit) {
    let text = field.text.trim();
    if text.is_empty() {
        v.as_object_mut().unwrap().remove(key);
    } else {
        v[key] = json!(text);
    }
}
impl Form {
    fn edits(&self, m: &Servers) -> Result<Vec<Value>, String> {
        let name = self.name.text.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("请填写有效的服务名".into());
        }
        let mut edits = Vec::new();
        let mut value = self.imported.clone().unwrap_or_else(|| json!({}));
        let mut adding = true;
        if let Some((old, base)) = &self.original {
            if m.user[old] != *base {
                return Err("服务配置已被修改，请返回列表重新编辑".into());
            }
            value = base.clone();
            adding = old != name;
            if adding {
                edits.push(edit(path(old), Value::Null));
            }
        }
        if adding && (m.user.get(name).is_some() || m.ids.iter().any(|id| id.name == name)) {
            return Err("该服务名已存在".into());
        }
        let endpoint = self.endpoint.text.trim();
        if self.http {
            if !rune_url::Url::parse(endpoint).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
            }) {
                return Err("请填写有效的 HTTP 或 HTTPS 地址".into());
            }
            value["url"] = json!(endpoint);
            let token_env = self.token_env.text.trim();
            if !token_env.is_empty() {
                fields::validate_env_name(token_env)?;
            }
            optional(&mut value, "bearer_token_env_var", &self.token_env);
        } else {
            if endpoint.is_empty() {
                return Err("请填写启动命令".into());
            }
            value["command"] = json!(endpoint);
            value["args"] = json!([]);
            optional(&mut value, "cwd", &self.cwd);
        }
        self.fields.apply(&mut value, self.http)?;
        let timeout = self.timeout.text.trim();
        if timeout.is_empty() {
            value.as_object_mut().unwrap().remove("tool_timeout_sec");
        } else {
            let seconds = timeout
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.)
                .ok_or("超时秒数应为正数")?;
            value["tool_timeout_sec"] = json!(seconds);
        }
        value["enabled"] = json!(self.enabled);
        edits.push(edit(path(name), value));
        Ok(edits)
    }
}
fn save(s: &mut State) {
    let m = &s.hub.mcp;
    match m.editor.as_ref().unwrap().edits(m) {
        Ok(edits) => write(s, Op::WriteServer, edits),
        Err(error) => s.hub.warn(error),
    }
}

#[test]
fn imports_transport_lists_preserving_empty_arguments_and_rejects_malformed_pairs() {
    let m = Servers::default();
    let Import::Batch { edits, .. } = import(
        &m,
        r#"{
        "mcpServers": {
            "local":{"command":"example","args":["a b",""],"env":{"LANG":"en"}},
            "remote":{"url":"https://example.org","headers":{"Accept":"text/plain"}}
        }
    }"#,
    )
    .unwrap() else {
        panic!("expected a batch")
    };
    let values: Vec<_> = edits.iter().map(|edit| &edit["value"]).collect();
    assert_eq!(values[0]["args"], json!(["a b", ""]));
    assert_eq!(values[0]["env"]["LANG"], "en");
    assert_eq!(values[1]["http_headers"]["Accept"], "text/plain");
    for invalid in [
        r#"{"name":"bad","command":"example","env":{"X":42}}"#,
        r#"{"name":"bad","command":"example","enabled":"false"}"#,
        r#"{"local":{"command":"a"}," local ":{"command":"b"}}"#,
        r#"{"name":"bad","url":"https://example.org","headers":{"Accept":"a"},"env_http_headers":{"accept":"VAR"}}"#,
        r#"{"name":"bad","url":"https://example.org","headers":{"invalid?":"a"}}"#,
    ] {
        assert!(import(&m, invalid).is_err());
    }
}
#[test]
fn rename_is_atomic_and_preserves_transport_options_and_concurrent_changes() {
    let mut m = Servers::default();
    let existing = json!({"command":"app","env_vars":["SERVICE_URL"],"disabled_tools":["build"]});
    m.user = json!({"old":existing});
    let form = Form {
        original: Some(("old".into(), existing)),
        name: TextEdit::new("new.name"),
        endpoint: TextEdit::new("app2"),
        ..Default::default()
    };
    let edits = form.edits(&m).unwrap();
    assert_eq!(edits[0], edit(path("old"), Value::Null));
    assert_eq!(edits[1]["keyPath"], "mcp_servers.\"new.name\"");
    assert_eq!(edits[1]["value"]["env_vars"], json!(["SERVICE_URL"]));
    assert_eq!(edits[1]["value"]["disabled_tools"], json!(["build"]));
    m.user["old"]["command"] = json!("concurrent");
    assert!(form.edits(&m).is_err());
}
fn line(
    form: &Form,
    key: &'static str,
    label: &str,
    hint: &str,
    read: fn(&Form) -> &TextEdit,
    change: fn(&mut Form) -> &mut TextEdit,
) -> El {
    bar().child(note(label).w(146.)).child(
        col().grow(1.).shrink().min_w(0.).child(
            ui::search(read(form), key, hint)
                .label(label)
                .on_edit_opt(move |s: &mut State| s.hub.mcp.editor.as_mut().map(change)),
        ),
    )
}
pub(super) fn view(s: &State, form: &Form) -> El {
    let creating = form.original.is_none() && form.imported.is_none();
    let locked = s.hub.busy();
    let mut transport = bar().child(note("传输方式").w(146.));
    for (http, title) in [(false, "本地命令"), (true, "HTTP")] {
        if creating {
            transport = transport.child(choice(title, form.http == http).on_press(
                move |s: &mut State| {
                    let form = s.hub.mcp.editor.as_mut().unwrap();
                    if form.http != http {
                        form.http = http;
                        form.endpoint = TextEdit::default();
                    }
                },
            ));
        } else if form.http == http {
            transport = transport.child(note(title));
        }
    }
    let mut fields = card()
        .child(heading(if form.imported.is_some() {
            "导入 MCP 服务"
        } else if creating {
            "添加 MCP 服务"
        } else {
            "编辑 MCP 服务"
        }))
        .child(line(
            form,
            "hub-service-name",
            "服务名",
            "服务名",
            |f| &f.name,
            |f| &mut f.name,
        ))
        .child(transport)
        .child(line(
            form,
            "hub-endpoint",
            if form.http {
                "服务地址"
            } else {
                "启动命令"
            },
            if form.http {
                "https://…"
            } else {
                "可执行文件名或路径"
            },
            |f| &f.endpoint,
            |f| &mut f.endpoint,
        ));
    if form.http {
        fields = fields.child(line(
            form,
            "hub-token-env",
            "令牌环境变量",
            "可选，填环境变量名",
            |f| &f.token_env,
            |f| &mut f.token_env,
        ));
    } else {
        fields = fields.child(line(
            form,
            "hub-cwd",
            "工作目录",
            "可选",
            |f| &f.cwd,
            |f| &mut f.cwd,
        ));
    }
    fields = form
        .fields
        .view(fields, form.http)
        .child(line(
            form,
            "hub-timeout",
            "工具超时（秒）",
            "默认",
            |f| &f.timeout,
            |f| &mut f.timeout,
        ))
        .child(
            bar().child(note("服务状态").w(146.)).child(
                row()
                    .center_y()
                    .gap(8.)
                    .child(
                        ui::toggle(form.enabled, locked)
                            .key("hub-server-enabled")
                            .label("启用该 MCP 服务")
                            .on_press(|s: &mut State| {
                                let f = s.hub.mcp.editor.as_mut().unwrap();
                                f.enabled = !f.enabled;
                            }),
                    )
                    .child(note(if form.enabled {
                        "已启用"
                    } else {
                        "已停用"
                    })),
            ),
        );
    column().child(scroll("hub-editor").child(fields)).child(
        bar()
            .child(el().grow(1.))
            .child(ghost_action("取消", locked, |s| s.hub.mcp.editor = None))
            .child(
                primary_action("保存并重载", locked || s.hub.version.is_none(), save)
                    .key("hub-save-server"),
            ),
    )
}
