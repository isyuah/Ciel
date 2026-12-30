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
        let mut body = col().w_full().gap(6.).child(title);
        if self.state == Status::Confirm {
            body = body.child(
                ui::inset(col())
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
        } else if !action.is_null() {
            body = body.child(detail(summary(action)));
        }
        if let Some(reason) = review["rationale"]
            .as_str()
            .or_else(|| self.data["message"].as_str())
        {
            body = body.child(detail(reason));
        }
        if let Some(error) = &self.error {
            body = body.child(detail(error).color(Color::srgba(0xffb0aaff)));
        }
        if self.state == Status::Confirm {
            body = body.child(
                row()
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
                    .child(ui::secondary("保留拒绝").h(30.).px(11.).on_press(
                        move |s: &mut State, tx: &mut Tx| {
                            if let Some(r) = lookup(s, token) {
                                r.error = None;
                                r.state = Status::Denied;
                            }
                            tx.focus("prompt", false);
                        },
                    )),
            );
        }
        body
    }
}
pub(super) fn view(s: &State) -> El {
    let mut body = col()
        .w_full()
        .gap(7.)
        .max_h(if current(s).is_some() { 100. } else { 210. })
        .scroll(ScrollSpec::default());
    for entry in reviews(s).iter().rev() {
        body = body.child(entry.view());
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
