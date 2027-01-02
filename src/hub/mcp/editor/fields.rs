use super::*;
use std::collections::HashSet;
use ureq::http::{HeaderName, HeaderValue};

#[derive(Clone, Copy)]
struct Field {
    key: &'static str,
    label: &'static str,
    pair: bool,
    secret: bool,
}
const FIELDS: [Field; 6] = [
    Field {
        key: "args",
        label: "启动参数",
        pair: false,
        secret: false,
    },
    Field {
        key: "env",
        label: "环境变量",
        pair: true,
        secret: true,
    },
    Field {
        key: "env_vars",
        label: "继承环境变量",
        pair: false,
        secret: false,
    },
    Field {
        key: "http_headers",
        label: "HTTP 请求头",
        pair: true,
        secret: true,
    },
    Field {
        key: "env_http_headers",
        label: "从环境变量读取请求头",
        pair: true,
        secret: false,
    },
    Field {
        key: "disabled_tools",
        label: "禁用工具",
        pair: false,
        secret: false,
    },
];
impl Field {
    fn applies(self, http: bool) -> bool {
        self.key == "disabled_tools"
            || http == matches!(self.key, "http_headers" | "env_http_headers")
    }
    fn validate_pair(
        self,
        name: &str,
        value: &str,
        headers: &mut HashSet<HeaderName>,
    ) -> Result<(), String> {
        if self.key == "env" {
            validate_env_name(name)?;
            if value.contains('\0') {
                return Err("环境变量值无效".into());
            }
            return Ok(());
        }
        let header = HeaderName::from_bytes(name.as_bytes()).map_err(|_| "HTTP 请求头名称无效")?;
        if !headers.insert(header) {
            return Err("HTTP 请求头名称重复".into());
        }
        if self.key == "env_http_headers" {
            return validate_env_name(value);
        }
        HeaderValue::from_bytes(value.as_bytes()).map_err(|_| "HTTP 请求头值无效")?;
        Ok(())
    }
    fn row(self, name: &str, value: &str) -> Pair {
        let mut input = TextEdit::new(value);
        input.set_secure(self.secret);
        Pair {
            name: TextEdit::new(name),
            value: input,
        }
    }
}

struct Pair {
    name: TextEdit,
    value: TextEdit,
}
#[derive(Default)]
pub(super) struct Fields {
    rows: BTreeMap<&'static str, BTreeMap<usize, Pair>>,
    next_id: usize,
}
impl Fields {
    fn push(&mut self, field: Field, name: &str, value: &str) {
        self.rows
            .entry(field.key)
            .or_default()
            .insert(self.next_id, field.row(name, value));
        self.next_id += 1;
    }
    pub fn parse(v: &Value, http: bool) -> Result<Self, String> {
        let mut result = Self::default();
        for f in FIELDS {
            let Some(data) = v.get(f.key) else { continue };
            let invalid = || format!("{}格式无效", f.label);
            if !f.applies(http) {
                return Err(format!("所选传输方式不支持{}", f.label));
            }
            if f.pair {
                for (name, value) in data.as_object().ok_or_else(invalid)? {
                    result.push(f, name, value.as_str().ok_or_else(invalid)?);
                }
            } else {
                for value in data.as_array().ok_or_else(invalid)? {
                    result.push(f, "", value.as_str().ok_or_else(invalid)?);
                }
            }
        }
        Ok(result)
    }
    pub fn apply(&self, v: &mut Value, http: bool) -> Result<(), String> {
        let mut headers = HashSet::new();
        for f in FIELDS.into_iter().filter(|f| f.applies(http)) {
            let Some(rows) = self.rows.get(f.key) else {
                continue;
            };
            if rows.is_empty() && f.key != "args" {
                v.as_object_mut().unwrap().remove(f.key);
                continue;
            }
            if f.pair {
                let mut pairs = BTreeMap::new();
                for row in rows.values() {
                    let key = row.name.text.trim();
                    let value = &row.value.text;
                    f.validate_pair(key, value, &mut headers)?;
                    if pairs.insert(key, value).is_some() {
                        return Err(format!("{}名称重复", f.label));
                    }
                }
                v[f.key] = json!(pairs);
            } else {
                let values = rows.values().map(|r| &r.value.text).collect::<Vec<_>>();
                if f.key == "env_vars" {
                    for name in &values {
                        validate_env_name(name)?;
                    }
                }
                if values.iter().any(|value| value.contains('\0')) {
                    return Err(format!("{}包含无效字符", f.label));
                }
                if f.key != "args" && values.iter().any(|text| text.trim().is_empty()) {
                    return Err(format!("请填写{}名称", f.label));
                }
                v[f.key] = json!(values);
            }
        }
        Ok(())
    }
    pub fn view(&self, mut panel: El, http: bool) -> El {
        for f in FIELDS.into_iter().filter(|f| f.applies(http)) {
            let key = f.key;
            let mut group = col().key(format!("mcp-{key}")).w_full().gap(5.).child(
                bar().child(note(f.label)).child(el().grow(1.)).child(
                    ghost_action("添加", false, move |s| {
                        s.hub.mcp.editor.as_mut().unwrap().fields.push(f, "", "");
                    })
                    .key(format!("add-{key}")),
                ),
            );
            for (&id, pair) in self.rows.get(key).into_iter().flatten() {
                let mut line = bar().key(format!("{key}-{id}"));
                if f.pair {
                    line = line.child(
                        ui::search(&pair.name, &format!("{key}-name-{id}"), "名称")
                            .w(145.)
                            .on_edit_opt(move |s: &mut State| Some(&mut row_mut(s, key, id)?.name)),
                    );
                }
                line = line
                    .child(
                        ui::search(
                            &pair.value,
                            &format!("{key}-value-{id}"),
                            if key == "env_http_headers" {
                                "环境变量名"
                            } else {
                                f.label
                            },
                        )
                        .grow(1.)
                        .min_w(0.)
                        .shrink()
                        .on_edit_opt(move |s: &mut State| Some(&mut row_mut(s, key, id)?.value)),
                    )
                    .child(ghost_action("移除", false, move |s| {
                        s.hub
                            .mcp
                            .editor
                            .as_mut()
                            .unwrap()
                            .fields
                            .rows
                            .get_mut(key)
                            .unwrap()
                            .remove(&id);
                    }));
                group = group.child(line);
            }
            panel = panel.child(group);
        }
        panel
    }
}

fn row_mut<'a>(s: &'a mut State, key: &str, id: usize) -> Option<&'a mut Pair> {
    s.hub
        .mcp
        .editor
        .as_mut()?
        .fields
        .rows
        .get_mut(key)?
        .get_mut(&id)
}

pub(super) fn validate_env_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.contains(['=', '\0', '\n', '\r']) {
        return Err("环境变量名称无效".into());
    }
    Ok(())
}
