use super::*;

#[derive(Clone, Copy)]
pub struct Request(u64);
impl Request {
    pub fn method(self) -> &'static str {
        "thread/approveGuardianDeniedAction"
    }
}

#[derive(Default)]
pub(super) struct Reviews {
    threads: HashMap<String, Vec<Review>>,
    serial: u64,
}
struct Review {
    token: u64,
    data: Value,
    state: Status,
    error: Option<String>,
    raw_open: bool,
}
#[derive(PartialEq, Eq, Clone, Copy)]
enum Status {
    Checking,
    Approved,
    Denied,
    Confirm,
    Sending,
    Granted,
    TimedOut,
    Aborted,
    Strict,
    Warning,
}
impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Checking => "审查中…",
            Self::Approved => "已通过",
            Self::Denied | Self::Confirm => "已拒绝",
            Self::Sending => "正在提交人工复核…",
            Self::Granted => "已允许重试一次",
            Self::TimedOut => "审查超时",
            Self::Aborted => "审查中断",
            Self::Strict => "本轮需严格审查",
            Self::Warning => "风险提示",
        }
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    let Some(thread) = p["threadId"].as_str() else {
        return;
    };
    if matches!(method, "turn/completed" | "turn/started") {
        if let Some(entries) = s.requests.reviews.threads.get_mut(thread) {
            entries.retain(|r| {
                let current = r.data["turnId"] == p["turn"]["id"];
                let finished = if method == "turn/completed" {
                    current
                } else {
                    !current
                };
                !finished
                    || matches!(
                        r.state,
                        Status::Denied | Status::Confirm | Status::Sending | Status::Warning
                    )
            });
        }
        return;
    }
    let state = match method {
        "item/autoApprovalReview/started" => Status::Checking,
        "item/autoApprovalReview/completed" => match p["review"]["status"].as_str() {
            Some("approved") => Status::Approved,
            Some("denied") => Status::Denied,
            Some("timedOut") => Status::TimedOut,
            Some("aborted") => Status::Aborted,
            _ => return,
        },
        "autoApprovalReview/strictReviewRequired" => Status::Strict,
        "guardianWarning" => Status::Warning,
        _ => return,
    };
    let reviews = &mut s.requests.reviews;
    let entries = reviews.threads.entry(thread.to_owned()).or_default();
    if let Some(id) = p["reviewId"].as_str() {
        if let Some(entry) = entries.iter_mut().find(|r| r.data["reviewId"] == id) {
            if entry.state == Status::Checking {
                entry.data = p.clone();
                entry.state = state;
                entry.raw_open = false;
            }
            return;
        }
    } else if !matches!(state, Status::Strict | Status::Warning)
        || entries.iter().any(|r| r.data == *p)
    {
        return;
    }
    if state == Status::Approved {
        entries.retain(|r| r.state != Status::Approved);
    }
    reviews.serial += 1;
    entries.push(Review {
        token: reviews.serial,
        data: p.clone(),
        state,
        error: None,
        raw_open: false,
    });
}

// v2 exposes a camelCase notification, but this RPC takes the serialized
// codex_protocol::approvals::GuardianAssessmentEvent, including its action.
fn event(p: &Value) -> Result<Value, &'static str> {
    let review = &p["review"];
    let action = &p["action"];
    let kind = action["type"].as_str().ok_or("缺少待复核的操作")?;
    let mut canonical = action.clone();
    let map = canonical.as_object_mut().unwrap();
    for (from, to) in [
        ("approvalId", "approval_id"),
        ("processId", "process_id"),
        ("toolName", "tool_name"),
        ("connectorId", "connector_id"),
        ("connectorName", "connector_name"),
        ("toolTitle", "tool_title"),
    ] {
        if let Some(value) = map.remove(from) {
            map.insert(to.into(), value);
        }
    }
    if action["source"] == "unifiedExec" {
        canonical["source"] = json!("unified_exec");
    }
    canonical["type"] = json!(match kind {
        "command" | "execve" => kind,
        "writeStdin" => {
            let cwd = action["cwd"].as_str().ok_or("未收到终端目录")?;
            if std::path::Path::new(cwd).is_absolute() {
                let uri = rune_url::Url::from_file_path(cwd).map_err(|_| "无法转换终端目录")?;
                canonical["cwd"] = json!(uri.as_str());
            }
            "write_stdin"
        }
        "networkAccess" => {
            match action["protocol"].as_str() {
                Some("socks5Tcp") => canonical["protocol"] = json!("socks5_tcp"),
                Some("socks5Udp") => canonical["protocol"] = json!("socks5_udp"),
                _ => (),
            }
            "network_access"
        }
        "applyPatch" => "apply_patch",
        "mcpToolCall" => "mcp_tool_call",
        "requestPermissions" => {
            let profile = &action["permissions"];
            let fs = &profile["fileSystem"];
            let files = if fs["entries"].is_array() {
                let mut files = json!({"entries":fs["entries"]});
                if fs["globScanMaxDepth"].is_number() {
                    files["glob_scan_max_depth"] = fs["globScanMaxDepth"].clone();
                }
                files
            } else {
                fs.clone()
            };
            canonical["permissions"] = json!({"file_system":files,"network":profile["network"]});
            "request_permissions"
        }
        _ => return Err("无法识别待复核的操作"),
    });
    Ok(
        json!({"id":p["reviewId"],"target_item_id":p["targetItemId"],"turn_id":p["turnId"],
        "started_at_ms":p["startedAtMs"],"completed_at_ms":p["completedAtMs"],"status":review["status"],
        "risk_level":review["riskLevel"],"user_authorization":review["userAuthorization"],
        "rationale":review["rationale"],"decision_source":p["decisionSource"],"action":canonical}),
    )
}
fn lookup(s: &mut State, token: u64) -> Option<&mut Review> {
    s.requests
        .reviews
        .threads
        .values_mut()
        .flatten()
        .find(|r| r.token == token)
}
fn approve(s: &mut State, token: u64) {
    let Some(review) = lookup(s, token) else {
        return;
    };
    if review.state != Status::Confirm {
        return;
    }
    match event(&review.data) {
        Ok(event) => {
            let params = json!({"threadId":review.data["threadId"],"event":event});
            review.state = Status::Sending;
            review.error = None;
            s.request(crate::rpc::Request::Interaction(Request(token)), params);
        }
        Err(e) => review.error = Some(e.into()),
    }
}

pub fn response(s: &mut State, req: Request, _: &Value) {
    if let Some(review) = lookup(s, req.0) {
        review.state = Status::Granted;
        s.toast("已允许重试此操作一次");
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    if let Some(review) = lookup(s, req.0) {
        review.state = Status::Confirm;
        review.error = Some(
            error["message"]
                .as_str()
                .unwrap_or("人工放行失败，请重试")
                .into(),
        );
    }
}
fn reviews(s: &State) -> &[Review] {
    s.current()
        .meta
        .thread
        .as_ref()
        .and_then(|id| s.requests.reviews.threads.get(id))
        .map(Vec::as_slice)
        .unwrap_or_default()
}
pub(super) fn visible(s: &State) -> bool {
    !reviews(s).is_empty()
}
#[derive(Debug, PartialEq, Eq)]
struct ActionField {
    key: &'static str,
    value: String,
    mono: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct ActionSummary {
    kind_label: String,
    kind_tone: ui::Tone,
    command: Option<String>,
    fields: Vec<ActionField>,
    files: Vec<String>,
    has_permissions: bool,
}

fn format_argv(args: &Value) -> Option<String> {
    let parts: Vec<String> = list(args)
        .filter_map(Value::as_str)
        .map(|arg| {
            if arg.is_empty() || arg.contains(char::is_whitespace) || arg.contains(['"', '\'']) {
                json!(arg).to_string()
            } else {
                arg.to_owned()
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn format_source(raw: &str) -> &str {
    match raw {
        "unifiedExec" | "unified_exec" => "统一终端",
        "shell" => "Shell",
        "mcp" => "MCP",
        other => other,
    }
}

fn format_protocol(raw: &str) -> String {
    match raw {
        "socks5Tcp" | "socks5_tcp" => "SOCKS5 TCP".into(),
        "socks5Udp" | "socks5_udp" => "SOCKS5 UDP".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn structured_action(action: &Value) -> ActionSummary {
    let str_field = |key: &str| {
        action[key]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let kind = str_field("type").unwrap_or_default();
    let (kind_label, kind_tone) = match kind {
        "command" => ("执行命令".to_owned(), ui::Tone::Warning),
        "execve" => ("执行程序".to_owned(), ui::Tone::Warning),
        "writeStdin" | "write_stdin" => ("向终端输入".to_owned(), ui::Tone::Warning),
        "networkAccess" | "network_access" => ("网络访问".to_owned(), ui::Tone::Accent),
        "applyPatch" | "apply_patch" => ("应用文件补丁".to_owned(), ui::Tone::Warning),
        "mcpToolCall" | "mcp_tool_call" => ("MCP 工具调用".to_owned(), ui::Tone::Accent),
        "requestPermissions" | "request_permissions" => ("申请扩展权限".to_owned(), ui::Tone::Warning),
        other if !other.is_empty() => (other.to_owned(), ui::Tone::Neutral),
        _ => ("待复核操作".to_owned(), ui::Tone::Neutral),
    };

    let mut command = None;
    let mut fields = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut push_field = |key: &'static str, value: String, mono: bool| {
        if !value.is_empty() {
            fields.push(ActionField { key, value, mono });
        }
    };

    match kind {
        "command" => {
            command = str_field("command")
                .map(str::to_owned)
                .or_else(|| format_argv(&action["command"]))
                .or_else(|| format_argv(&action["argv"]));
        }
        "execve" => {
            let argv_line = format_argv(&action["argv"]);
            let program = str_field("program");
            if let Some(line) = argv_line {
                if let Some(prog) = program
                    && action["argv"][0].as_str() != Some(prog)
                {
                    push_field("程序路径", prog.to_owned(), true);
                }
                command = Some(line);
            } else if let Some(prog) = program {
                command = Some(prog.to_owned());
            }
        }
        "writeStdin" | "write_stdin" => {
            if let Some(pid) = str_field("processId").or_else(|| str_field("process_id")) {
                push_field("终端进程", format!("#{pid}"), true);
            }
            if let Some(input) = str_field("chars")
                .or_else(|| str_field("input"))
                .or_else(|| str_field("data"))
            {
                command = Some(input.to_owned());
            }
        }
        "networkAccess" | "network_access" => {
            if let Some(protocol) = str_field("protocol") {
                push_field("协议", format_protocol(protocol), false);
            }
            if let Some(method) = str_field("method") {
                push_field("请求方法", method.to_ascii_uppercase(), true);
            }
            let target = str_field("url")
                .map(str::to_owned)
                .or_else(|| str_field("target").map(str::to_owned))
                .or_else(|| {
                    let host = str_field("host")?;
                    if let Some(port) = action["port"].as_u64() {
                        Some(format!("{host}:{port}"))
                    } else {
                        Some(host.to_owned())
                    }
                });
            if let Some(target) = target {
                push_field("目标地址", target.clone(), true);
                if let Some(host) = str_field("host")
                    && host != target
                    && !target.starts_with(&format!("{host}:"))
                {
                    push_field("主机", host.to_owned(), true);
                }
            }
        }
        "mcpToolCall" | "mcp_tool_call" => {
            if let Some(server) = str_field("server") {
                push_field("MCP 服务", server.to_owned(), true);
            }
            if let Some(connector) = str_field("connectorName")
                .or_else(|| str_field("connector_name"))
                .or_else(|| str_field("connectorId"))
                .or_else(|| str_field("connector_id"))
            {
                push_field("连接器", connector.to_owned(), false);
            }
            let tool_name = str_field("toolName").or_else(|| str_field("tool_name"));
            let tool_title = str_field("toolTitle").or_else(|| str_field("tool_title"));
            match (tool_title, tool_name) {
                (Some(title), Some(name)) if title != name => {
                    push_field("工具名称", title.to_owned(), false);
                    push_field("工具标识", name.to_owned(), true);
                }
                (Some(title), _) => push_field("工具名称", title.to_owned(), false),
                (None, Some(name)) => push_field("工具名称", name.to_owned(), true),
                (None, None) => (),
            }
        }
        "applyPatch" | "apply_patch" => {}
        "requestPermissions" | "request_permissions" => {}
        _ => {
            command = str_field("command")
                .map(str::to_owned)
                .or_else(|| format_argv(&action["argv"]))
                .or_else(|| str_field("program").map(str::to_owned));
            if let Some(url) = str_field("url")
                .or_else(|| str_field("target"))
                .or_else(|| str_field("host"))
            {
                push_field("目标地址", url.to_owned(), true);
            }
            if let Some(server) = str_field("server") {
                push_field("MCP 服务", server.to_owned(), true);
            }
            if let Some(tool) = str_field("toolName").or_else(|| str_field("tool_name")) {
                push_field("工具名称", tool.to_owned(), true);
            }
        }
    }

    if let Some(cwd) = str_field("cwd") {
        push_field("工作目录", cwd.to_owned(), true);
    }
    for path in list(&action["files"])
        .chain(list(&action["paths"]))
        .filter_map(Value::as_str)
        .filter(|p| !p.is_empty())
    {
        if !files.iter().any(|existing| existing == path) {
            files.push(path.to_owned());
        }
    }
    if let Some(path) = str_field("path")
        && !files.iter().any(|existing| existing == path)
    {
        files.push(path.to_owned());
    }
    if let Some(source) = str_field("source") {
        push_field("来源", format_source(source).to_owned(), false);
    }
    if let Some(reason) = str_field("reason").or_else(|| str_field("summary")) {
        push_field("操作说明", reason.to_owned(), false);
    }
    let has_permissions = action["permissions"]
        .as_object()
        .is_some_and(|map| !map.is_empty());

    ActionSummary {
        kind_label,
        kind_tone,
        command,
        fields,
        files,
        has_permissions,
    }
}

fn confirm_action_view(token: u64, action: &Value, raw_open: bool) -> El {
    let parsed = structured_action(action);
    let mut card = ui::inset(col())
        .key(format!("guardian-summary-{token}"))
        .w_full()
        .padding(9.)
        .gap(5.)
        .child(ui::kv_row(
            "操作类型",
            ui::badge(&parsed.kind_label, parsed.kind_tone).h(20.).px(7.),
        ));
    if let Some(cmd) = &parsed.command {
        card = card.child(
            ui::inset(col())
                .key(format!("guardian-command-{token}"))
                .w_full()
                .px(8.)
                .py(6.)
                .child(
                    ui::label(cmd, 12.5, 500.)
                        .font(TextStyle::new(12.5, 500.).mono().lh(19.))
                        .color(Color::srgba(0xbde9ffff))
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    for (idx, field) in parsed.fields.iter().enumerate() {
        let row_el = if field.mono {
            ui::kv_row(
                field.key,
                ui::label(&field.value, 12.5, 500.)
                    .font(TextStyle::new(12.5, 500.).mono())
                    .color(Color::WHITE.alpha(0.92))
                    .shrink()
                    .wrap_anywhere()
                    .selectable(true),
            )
        } else {
            ui::kv_text(field.key, &field.value)
        };
        card = card.child(row_el.key(format!("guardian-field-{token}-{idx}")));
    }
    if !parsed.files.is_empty() {
        card = card.child(
            ui::kv_row(
                "涉及文件",
                ui::badge(format!("{} 个文件", parsed.files.len()), ui::Tone::Neutral)
                    .h(20.)
                    .px(7.),
            )
            .key(format!("guardian-files-header-{token}")),
        );
        let mut list_box = col()
            .key(format!("guardian-files-{token}"))
            .w_full()
            .gap(3.)
            .max_h(110.)
            .scroll(ScrollSpec::default());
        for (idx, path) in parsed.files.iter().enumerate() {
            list_box = list_box.child(
                ui::label(path, 12., 480.)
                    .key(format!("guardian-file-{token}-{idx}"))
                    .font(TextStyle::new(12., 480.).mono())
                    .color(Color::WHITE.alpha(0.88))
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        card = card.child(list_box);
    }
    if parsed.has_permissions {
        card = card.child(
            approval::permissions(&action["permissions"]).key(format!("guardian-perms-{token}")),
        );
    }
    if parsed.command.is_none()
        && parsed.fields.is_empty()
        && parsed.files.is_empty()
        && !parsed.has_permissions
    {
        let fallback = summary(action);
        card = card.child(
            detail(if fallback.is_empty() {
                "无结构化摘要，可展开原始数据查看".into()
            } else {
                fallback
            })
            .key(format!("guardian-fallback-{token}")),
        );
    }

    let mut container = col().key(format!("guardian-confirm-{token}")).w_full().gap(6.);
    container = container.child(card).child(
        row()
            .key(format!("guardian-raw-bar-{token}"))
            .w_full()
            .center_y()
            .child(
                ui::ghost(if raw_open {
                    "收起原始数据"
                } else {
                    "查看原始数据"
                })
                .h(26.)
                .px(8.)
                .key(format!("guardian-raw-toggle-{token}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(review) = lookup(s, token) {
                        review.raw_open = !review.raw_open;
                    }
                    tx.focus("prompt", false);
                }),
            ),
    );
    if raw_open {
        container = container.child(
            ui::inset(col())
                .key(format!("guardian-raw-json-{token}"))
                .w_full()
                .max_h(160.)
                .padding(9.)
                .scroll(ScrollSpec::default())
                .child(
                    ui::label(format!("{action:#}"), 12., 460.)
                        .font(TextStyle::new(12., 460.).mono())
                        .color(Color::srgba(0xbde9ffff))
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    container
}

fn summary(action: &Value) -> String {
    let text = |key: &str| action[key].as_str().unwrap_or_default();
    match text("type") {
        "command" => text("command").into(),
        "execve" => text("program").into(),
        "writeStdin" => format!("终端进程 #{}", text("processId")),
        "networkAccess" => {
            let protocol = text("protocol");
            let target = text("target");
            if protocol.is_empty() {
                target.into()
            } else {
                format!("{protocol}://{target}")
            }
        }
        "applyPatch" => list(&action["files"])
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("、"),
        "mcpToolCall" => format!("{} / {}", text("server"), text("toolName")),
        "requestPermissions" => text("reason").into(),
        _ => String::new(),
    }
}
impl Review {
    fn view(&self) -> El {
        let token = self.token;
        let review = &self.data["review"];
        let action = &self.data["action"];
        let risk = match review["riskLevel"].as_str() {
            Some("critical") => Some(("极高风险", ui::Tone::Danger)),
            Some("high") => Some(("高风险", ui::Tone::Danger)),
            Some("medium") => Some(("中风险", ui::Tone::Warning)),
            Some("low") => Some(("低风险", ui::Tone::Accent)),
            _ => None,
        };
        let state_tone = match self.state {
            Status::Denied | Status::Confirm | Status::Strict => ui::Tone::Danger,
            Status::Warning | Status::TimedOut | Status::Aborted => ui::Tone::Warning,
            Status::Approved | Status::Granted => ui::Tone::Success,
            Status::Checking | Status::Sending => ui::Tone::Accent,
        };
        let mut title = row()
            .w_full()
            .center_y()
            .flex_wrap()
            .gap(6.)
            .child(ui::label("Guardian", 13.5, 610.))
            .child(ui::badge(self.state.label(), state_tone))
            .children(risk.map(|(text, tone)| ui::badge(text, tone)));
        title = title.child(el().grow(1.));
        if self.state == Status::Denied {
            title = title.child(
                ui::secondary("人工复核")
                    .h(28.)
                    .px(10.)
                    .key(format!("review-{token}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if let Some(review) = lookup(s, token) {
                            review.state = Status::Confirm;
                        }
                        tx.focus("prompt", false);
                    }),
            );
        }
        if !matches!(
            self.state,
            Status::Checking | Status::Sending | Status::Confirm | Status::Strict
        ) {
            title = title.child(ui::ghost("关闭").h(28.).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    if let Some(thread) = &s.sessions[s.sessions.active].meta.thread
                        && let Some(list) = s.requests.reviews.threads.get_mut(thread)
                    {
                        list.retain(|r| r.token != token);
                    }
                    tx.focus("prompt", false);
                },
            ));
        }
        let mut body = col().w_full().gap(6.).child(title.key(format!("guardian-title-{token}")));
        if self.state == Status::Confirm {
            body = body.child(confirm_action_view(token, action, self.raw_open));
        } else if !action.is_null() {
            body = body.child(detail(summary(action)).key(format!("guardian-brief-{token}")));
        }
        if let Some(reason) = review["rationale"]
            .as_str()
            .or_else(|| self.data["message"].as_str())
        {
            body = body.child(detail(reason).key(format!("guardian-rationale-{token}")));
        }
        if let Some(error) = &self.error {
            body = body.child(
                detail(error)
                    .key(format!("guardian-error-{token}"))
                    .color(Color::srgba(0xffb0aaff)),
            );
        }
        if self.state == Status::Confirm {
            body = body.child(
                row()
                    .key(format!("guardian-actions-{token}"))
                    .gap(6.)
                    .child(
                        ui::danger("允许重试一次")
                            .h(30.)
                            .px(11.)
                            .key(format!("approve-{token}"))
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                approve(s, token);
                                tx.focus("prompt", false);
                            }),
                    )
                    .child(
                        ui::secondary("保留拒绝")
                            .h(30.)
                            .px(11.)
                            .key(format!("keep-denied-{token}"))
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                if let Some(r) = lookup(s, token) {
                                    r.error = None;
                                    r.raw_open = false;
                                    r.state = Status::Denied;
                                }
                                tx.focus("prompt", false);
                            }),
                    ),
            );
        }
        body
    }
}
pub(super) fn view(s: &State) -> El {
    let entries = reviews(s);
    let confirming = entries.iter().any(|r| r.state == Status::Confirm);
    let max_h = if current(s).is_some() {
        if confirming { 220. } else { 100. }
    } else if confirming {
        360.
    } else {
        210.
    };
    let mut body = col()
        .w_full()
        .gap(7.)
        .max_h(max_h)
        .scroll(ScrollSpec::default());
    for entry in entries.iter().rev() {
        body = body.child(entry.view().key(format!("guardian-review-{}", entry.token)));
    }
    body
}

#[test]
fn denied_network_event_uses_canonical_fields() {
    let p = json!({"reviewId":"r","turnId":"t","startedAtMs":1,"completedAtMs":2,"decisionSource":"agent",
        "review":{"status":"denied","riskLevel":"high","rationale":"risk"},
        "action":{"type":"networkAccess","target":"example.com:80","host":"example.com","port":80,"protocol":"socks5Tcp"}});
    let event = event(&p).unwrap();
    assert_eq!(event["id"], "r");
    assert_eq!(event["turn_id"], "t");
    assert_eq!(event["risk_level"], "high");
    assert_eq!(event["action"]["type"], "network_access");
    assert_eq!(event["action"]["protocol"], "socks5_tcp");
}

#[test]
fn structured_action_extracts_fields_for_common_action_types() {
    let net = structured_action(&json!({
        "type": "networkAccess",
        "protocol": "socks5Tcp",
        "target": "api.example.com:443",
        "host": "api.example.com",
        "port": 443
    }));
    assert_eq!(net.kind_label, "网络访问");
    assert!(net.fields.iter().any(|f| f.key == "协议" && f.value == "SOCKS5 TCP"));
    assert!(net.fields.iter().any(|f| f.key == "目标地址" && f.value == "api.example.com:443"));

    let mcp = structured_action(&json!({
        "type": "mcpToolCall",
        "server": "github",
        "toolName": "delete_branch",
        "toolTitle": "Delete Branch",
        "connectorName": "GitHub"
    }));
    assert_eq!(mcp.kind_label, "MCP 工具调用");
    assert!(mcp.fields.iter().any(|f| f.key == "MCP 服务" && f.value == "github"));
    assert!(mcp.fields.iter().any(|f| f.key == "连接器" && f.value == "GitHub"));
    assert!(mcp.fields.iter().any(|f| f.key == "工具名称" && f.value == "Delete Branch"));
    assert!(mcp.fields.iter().any(|f| f.key == "工具标识" && f.value == "delete_branch"));

    let patch = structured_action(&json!({
        "type": "applyPatch",
        "files": ["src/main.rs", "Cargo.toml"],
        "cwd": "/repo"
    }));
    assert_eq!(patch.kind_label, "应用文件补丁");
    assert_eq!(patch.files, vec!["src/main.rs", "Cargo.toml"]);
    assert!(patch.fields.iter().any(|f| f.key == "工作目录" && f.value == "/repo"));
}
