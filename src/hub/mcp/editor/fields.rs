use super::*;

#[derive(Clone, Copy)]
pub(super) struct Field {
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
pub(super) struct Fields(BTreeMap<&'static str, Vec<Pair>>);
impl Fields {
    pub fn parse(v: &Value) -> Result<Self, String> {
        let mut result = Self::default();
        for f in FIELDS {
            let Some(data) = v.get(f.key) else { continue };
            let invalid = || format!("{}格式无效", f.label);
            let rows = result.0.entry(f.key).or_default();
            if f.pair {
                for (name, value) in data.as_object().ok_or_else(invalid)? {
                    rows.push(f.row(name, value.as_str().ok_or_else(invalid)?));
                }
            } else {
                for value in data.as_array().ok_or_else(invalid)? {
                    rows.push(f.row("", value.as_str().ok_or_else(invalid)?));
                }
            }
        }
        Ok(result)
    }
    pub fn apply(&self, v: &mut Value, http: bool) -> Result<(), String> {
        for f in FIELDS.into_iter().filter(|f| f.applies(http)) {
            let Some(rows) = self.0.get(f.key) else {
                continue;
            };
            if rows.is_empty() && f.key != "args" {
                v.as_object_mut().unwrap().remove(f.key);
                continue;
            }
            if f.pair {
                let mut pairs = BTreeMap::new();
                for row in rows {
                    let key = row.name.text.trim();
                    if key.is_empty()
                        || key.contains(['=', '\0', '\n', '\r'])
                        || (http
                            && (key.contains([' ', ':']) || row.value.text.contains(['\r', '\n'])))
                    {
                        return Err(format!("请检查{}名称和值", f.label));
                    }
                    if pairs.insert(key, &row.value.text).is_some() {
                        return Err(format!("{}名称重复", f.label));
                    }
                }
                v[f.key] = json!(pairs);
            } else {
                let values = rows.iter().map(|r| &r.value.text).collect::<Vec<_>>();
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
                        let rows = s
                            .hub
                            .mcp
                            .editor
                            .as_mut()
                            .unwrap()
                            .fields
                            .0
                            .entry(key)
                            .or_default();
                        rows.push(f.row("", ""));
                    })
                    .key(format!("add-{key}")),
                ),
            );
            for (i, pair) in self.0.get(key).into_iter().flatten().enumerate() {
                let mut line = bar().key(format!("{key}-{i}"));
                if f.pair {
                    line = line.child(
                        ui::search(&pair.name, &format!("{key}-name-{i}"), "名称")
                            .w(145.)
                            .on_edit_opt(move |s: &mut State| {
                                Some(
                                    &mut s
                                        .hub
                                        .mcp
                                        .editor
                                        .as_mut()?
                                        .fields
                                        .0
                                        .get_mut(key)?
                                        .get_mut(i)?
                                        .name,
                                )
                            }),
                    );
                }
                line = line
                    .child(
                        ui::search(
                            &pair.value,
                            &format!("{key}-value-{i}"),
                            if key == "env_http_headers" {
                                "环境变量名"
                            } else {
                                f.label
                            },
                        )
                        .grow(1.)
                        .min_w(0.)
                        .shrink()
                        .on_edit_opt(move |s: &mut State| {
                            Some(
                                &mut s
                                    .hub
                                    .mcp
                                    .editor
                                    .as_mut()?
                                    .fields
                                    .0
                                    .get_mut(key)?
                                    .get_mut(i)?
                                    .value,
                            )
                        }),
                    )
                    .child(ghost_action("移除", false, move |s| {
                        s.hub
                            .mcp
                            .editor
                            .as_mut()
                            .unwrap()
                            .fields
                            .0
                            .get_mut(key)
                            .unwrap()
                            .remove(i);
                    }));
                group = group.child(line);
            }
            panel = panel.child(group);
        }
        panel
    }
}
