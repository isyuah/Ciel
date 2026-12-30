use super::*;

pub(super) struct Decision {
    label: String,
    result: Value,
    shortcut: Option<char>,
}

fn argv(args: &Value) -> String {
    list(args)
        .filter_map(Value::as_str)
        .map(|arg| {
            if arg.is_empty() || arg.contains(char::is_whitespace) || arg.contains(['"', '\'']) {
                json!(arg).to_string()
            } else {
                arg.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn decision(d: &Value, legacy: bool) -> Option<Decision> {
    let (label, shortcut) = match d.as_str() {
        Some("accept") => ("允许本次".into(), Some('y')),
        Some("acceptForSession") => ("本会话允许".into(), None),
        Some("decline") => ("拒绝并调整".into(), Some('n')),
        Some("cancel") => ("拒绝并中断".into(), None),
        _ if let Some(rule) = d["acceptWithExecpolicyAmendment"].get("execpolicy_amendment")
            && rule
                .as_array()
                .is_some_and(|args| !args.is_empty() && args.iter().all(Value::is_string)) =>
        {
            (format!("永久允许  {} *", argv(rule)), None)
        }
        _ if let Some(rule) = d["applyNetworkPolicyAmendment"].get("network_policy_amendment") => {
            let host = rule["host"].as_str()?;
            let kind = match rule["action"].as_str()? {
                "allow" => "允许",
                "deny" => "拒绝",
                _ => return None,
            };
            (format!("始终{kind}访问  {host}"), None)
        }
        _ => return None,
    };
    let result = if legacy {
        match d.as_str()? {
            "accept" => json!("approved"),
            "acceptForSession" => json!("approved_for_session"),
            "decline" => json!({"denied":{"rejection":"用户拒绝了此操作"}}),
            "cancel" => json!("abort"),
            _ => return None,
        }
    } else {
        d.clone()
    };
    Some(Decision {
        label,
        shortcut,
        result: json!({"decision":result}),
    })
}

// Mirror ExecApprovalRequestEvent::default_available_decisions only when
// no ordered decision set was supplied by the server.
fn defaults(p: &Value) -> Vec<Value> {
    let mut choices = vec![json!("accept")];
    if p["networkApprovalContext"].is_object() {
        choices.push(json!("acceptForSession"));
        if let Some(rule) =
            list(&p["proposedNetworkPolicyAmendments"]).find(|v| v["action"] == "allow")
        {
            choices.push(json!({"applyNetworkPolicyAmendment":{"network_policy_amendment":rule}}));
        }
    } else if p["additionalPermissions"].is_null() && p["proposedExecpolicyAmendment"].is_array() {
        choices.push(json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":p["proposedExecpolicyAmendment"]}}));
    }
    choices.push(json!("cancel"));
    choices
}
pub(super) fn decisions(method: &str, p: &Value) -> Vec<Decision> {
    let legacy = matches!(method, "applyPatchApproval" | "execCommandApproval");
    let choices = if let Some(values) = p["availableDecisions"].as_array() {
        values.clone()
    } else if method == "item/commandExecution/requestApproval" {
        defaults(p)
    } else {
        vec![
            json!("accept"),
            json!("acceptForSession"),
            json!("decline"),
            json!("cancel"),
        ]
    };
    let mut decisions: Vec<_> = choices.iter().filter_map(|d| decision(d, legacy)).collect();
    if !decisions.iter().any(|d| d.shortcut == Some('n'))
        && let Some(cancel) = decisions
            .iter_mut()
            .find(|d| d.result["decision"] == "cancel")
    {
        cancel.shortcut = Some('n');
    }
    decisions
}

#[derive(Default)]
pub(super) struct Grant {
    session: bool,
    strict: bool,
}
impl Grant {
    fn result(&self, profile: &Value, allow: bool) -> Value {
        let mut granted = json!({});
        if allow {
            for field in ["network", "fileSystem"] {
                if profile[field].is_object() {
                    granted[field] = profile[field].clone();
                }
            }
        }
        json!({"permissions":granted,"scope":if allow && self.session {"session"}else{"turn"},"strictAutoReview":allow && self.strict})
    }
    fn view(&self, entry: &Pending, body: El) -> El {
        let token = entry.token;
        let mut scope = row().w_full().center_y().gap(5.).child(detail("授权范围"));
        for (value, label) in [(false, "仅本轮"), (true, "本会话")] {
            let selected = self.session == value;
            scope = scope.child(
                button(label)
                    .fill(Color::WHITE.alpha(if selected { 0.16 } else { 0. }))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if let Some(Pending {
                            kind: Kind::Permissions(g),
                            ..
                        }) = pending(s, token)
                        {
                            g.session = value;
                        }
                        tx.focus("prompt", false);
                    }),
            );
        }
        let toggle = choice("本轮后续命令均需严格审查", self.strict)
            .key("approval-strict")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(Pending {
                    kind: Kind::Permissions(g),
                    ..
                }) = pending(s, token)
                {
                    g.strict = !g.strict;
                }
                tx.focus("prompt", false);
            });
        let mut actions = row().gap(6.);
        for (allow, label) in [(true, "允许"), (false, "拒绝")] {
            actions = actions.child(
                (if allow {
                    ui::primary(label)
                } else {
                    ui::danger(label)
                })
                .child(ui::keycap(if allow { "Y" } else { "N" }))
                .on_press(move |s: &mut State, tx: &mut Tx| grant(s, token, allow, tx)),
            );
        }
        layout(
            body.child(permissions(&entry.params["permissions"]))
                .child(scope)
                .child(toggle),
            actions,
        )
    }
}
fn grant(s: &mut State, token: u64, allow: bool, tx: &mut Tx) {
    if let Some(Pending {
        kind: Kind::Permissions(g),
        params,
        ..
    }) = pending(s, token)
    {
        let result = g.result(&params["permissions"], allow);
        finish(s, token, result, tx);
    }
}

fn path_label(path: &Value) -> String {
    match path["type"].as_str() {
        Some("path") => path["path"].as_str().unwrap_or_default().to_owned(),
        Some("glob_pattern") => path["pattern"].as_str().unwrap_or_default().to_owned(),
        Some("special") => {
            let value = &path["value"];
            let base = match value["kind"].as_str() {
                Some("root") => "文件系统根目录",
                Some("minimal") => "基础系统路径",
                Some("project_roots") => "项目根目录",
                Some("tmpdir") => "临时目录",
                Some("slash_tmp") => "/tmp",
                _ => value["path"].as_str().unwrap_or_default(),
            };
            match value["subpath"].as_str() {
                Some(sub) => format!("{base}/{sub}"),
                None => base.to_owned(),
            }
        }
        _ => path.to_string(),
    }
}
pub(super) fn permissions(p: &Value) -> El {
    let mut rows: Vec<(String, ui::Tone, String)> = vec![];
    if let Some(network) = p["network"]["enabled"].as_bool() {
        rows.push((
            "网络".into(),
            if network {
                ui::Tone::Success
            } else {
                ui::Tone::Danger
            },
            if network {
                "允许访问"
            } else {
                "禁止访问"
            }
            .into(),
        ));
    }
    let fs = &p["fileSystem"];
    for (k, label, tone) in [
        ("read", "读取", ui::Tone::Neutral),
        ("write", "写入", ui::Tone::Warning),
    ] {
        for path in list(&fs[k]).filter_map(Value::as_str) {
            rows.push((label.into(), tone, path.to_owned()));
        }
    }
    for entry in list(&fs["entries"]) {
        let (label, tone) = match entry["access"].as_str() {
            Some("read") => ("读取", ui::Tone::Neutral),
            Some("write") => ("写入", ui::Tone::Warning),
            Some("deny") => ("禁止", ui::Tone::Danger),
            _ => ("权限", ui::Tone::Neutral),
        };
        rows.push((label.into(), tone, path_label(&entry["path"])));
    }
    if let Some(depth) = fs["globScanMaxDepth"].as_u64() {
        rows.push(("路径深度".into(), ui::Tone::Neutral, depth.to_string()));
    }
    rows.dedup();
    if rows.is_empty() {
        return detail("未指定额外权限范围");
    }
    let mut box_el = ui::inset(col()).w_full().padding(8.).gap(5.);
    for (tag, tone, value) in rows {
        box_el = box_el.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(ui::badge(tag, tone).h(20.).px(7.))
                .child(
                    ui::label(value, 12.5, 480.)
                        .font(TextStyle::new(12.5, 480.).mono())
                        .color(Color::WHITE.alpha(0.86))
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    box_el
}
fn command(p: &Value) -> El {
    let mut body = col().w_full().gap(5.);
    let cmd = &p["command"];
    if !cmd.is_null() {
        let cmd = cmd.as_str().map(str::to_owned).unwrap_or_else(|| argv(cmd));
        let code = rune::text(cmd.clone())
            .font(TextStyle::new(13.5, 530.).mono().lh(21.))
            .color(Color::srgba(0xbde9ffff))
            .grow(1.)
            .shrink()
            .wrap_anywhere()
            .selectable(true);
        body = body.child(
            ui::inset(row())
                .w_full()
                .px(9.)
                .py(6.)
                .gap(5.)
                .child(code)
                .child(
                    ui::icon_button(&rune_theme_opencode::icons::COPY, "复制命令")
                        .size(25., 25.)
                        .key("approval-copy")
                        .on_press(move |_: &mut State, tx: &mut Tx| {
                            tx.copy_then(cmd.clone(), |s: &mut State, result, _| {
                                s.toast(if result.is_ok() {
                                    "命令已复制"
                                } else {
                                    "复制失败"
                                })
                            });
                            tx.focus("prompt", false);
                        }),
                ),
        );
    }
    if let Some(host) = p["networkApprovalContext"]["host"].as_str() {
        let protocol = p["networkApprovalContext"]["protocol"]
            .as_str()
            .unwrap_or_default();
        body = body.child(ui::kv_row(
            "网络目标",
            row()
                .center_y()
                .gap(6.)
                .children((!protocol.is_empty()).then(|| ui::badge(protocol, ui::Tone::Accent)))
                .child(
                    ui::label(host, 12.5, 520.)
                        .font(TextStyle::new(12.5, 520.).mono())
                        .color(Color::WHITE.alpha(0.9))
                        .shrink()
                        .wrap_anywhere()
                        .selectable(true),
                ),
        ));
    }
    for action in list(&p["commandActions"]).chain(list(&p["parsedCmd"])) {
        let kind = match action["type"].as_str() {
            Some("read") => "读取",
            Some("listFiles" | "list_files") => "列出文件",
            Some("search") => "搜索",
            _ => "执行",
        };
        let context = ["query", "path"]
            .iter()
            .filter_map(|&k| action[k].as_str())
            .collect::<Vec<_>>()
            .join("  ");
        if context.is_empty() {
            continue;
        }
        body = body.child(
            ui::inset(row())
                .w_full()
                .center_y()
                .px(8.)
                .py(5.)
                .gap(7.)
                .child(ui::badge(kind, ui::Tone::Neutral).h(19.).px(6.))
                .child(
                    ui::label(context, 12., 480.)
                        .color(ui::muted())
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere(),
                ),
        );
    }
    if let Some(profile) = p["additionalPermissions"].as_object()
        && !profile.is_empty()
    {
        body = body.child(permissions(&p["additionalPermissions"]));
    }
    body
}

pub(super) fn key(s: &mut State, token: u64, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Key::Text(t) = &event.key else {
        return false;
    };
    let letter = match t.as_str() {
        "Y" | "y" => 'y',
        "N" | "n" => 'n',
        _ => return false,
    };
    if tx.key_repeat() {
        return true;
    }
    match &pending(s, token).unwrap().kind {
        Kind::Command(ds) | Kind::Files(ds, _) => {
            let Some(d) = ds.iter().find(|d| d.shortcut == Some(letter)) else {
                return false;
            };
            let result = d.result.clone();
            finish(s, token, result, tx);
        }
        Kind::Permissions(_) => grant(s, token, letter == 'y', tx),
        _ => return false,
    }
    true
}
pub(super) fn view(s: &State, entry: &Pending) -> El {
    let p = &entry.params;
    let mut body = col().w_full().gap(5.);
    for (field, name) in [
        ("reason", "原因"),
        ("environmentId", "执行环境"),
        ("grantRoot", "请求写入的根目录"),
    ] {
        if let Some(text) = p[field].as_str().filter(|t| !t.is_empty()) {
            body = body.child(ui::kv_text(name, text));
        }
    }
    let decisions = match &entry.kind {
        Kind::Command(ds) => {
            body = body.child(command(p));
            ds
        }
        Kind::Files(ds, preview) => {
            body = body.child(preview.view(s, entry));
            ds
        }
        Kind::Permissions(g) => return g.view(entry, body),
        _ => unreachable!(),
    };
    if decisions.is_empty() {
        return body.child(detail("服务端未提供可用决策，可在输入区中断本轮。"));
    }
    let mut actions = row().w_full().flex_wrap().gap(6.).center_y();
    for (i, decision) in decisions.iter().enumerate() {
        let result = decision.result.clone();
        let token = entry.token;
        let title = if decision.label.chars().count() > 22 {
            format!("{}…", decision.label.chars().take(20).collect::<String>())
        } else {
            decision.label.clone()
        };
        let mut action = match result["decision"].as_str() {
            Some("accept" | "approved") => ui::primary(&title),
            Some("cancel" | "abort") => ui::danger(&title),
            _ => ui::secondary(&title),
        }
        .px(10.)
        .max_w(235.)
        .help(decision.label.clone());
        if let Some(letter) = decision.shortcut {
            let cap = ui::keycap(if letter == 'y' { "Y" } else { "N" });
            action = action.child(if letter == 'y' {
                cap.fill(Color::srgba(0x181818cc))
            } else {
                cap
            });
        }
        actions = actions.child(
            action
                .key(format!("decision-{i}"))
                .on_press(move |s: &mut State, tx: &mut Tx| finish(s, token, result.clone(), tx)),
        );
    }
    layout(body, actions)
}
fn layout(body: El, actions: El) -> El {
    col()
        .w_full()
        .gap(10.)
        .child(ui::divider())
        .child(
            body.key("approval-detail")
                .max_h(168.)
                .scroll(ScrollSpec::default()),
        )
        .child(ui::divider())
        .child(actions.key("approval-actions"))
}
