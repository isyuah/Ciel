mod editor;

use super::*;
use rune::{Color, col, el, row};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Id {
    name: String,
    environment: Option<String>,
}
impl Id {
    fn parse(v: &Value) -> Self {
        Self {
            name: string(&v["name"]).into(),
            environment: v["environmentId"].as_str().map(str::to_owned),
        }
    }
}
#[derive(Default)]
struct Server {
    status: Value,
    startup: Value,
    live: bool,
    configured: bool,
    disabled: bool,
}
impl Server {
    fn state(&self) -> &str {
        if self.disabled {
            return "已停用";
        }
        let runtime = self.status["runtimeStatus"].as_str();
        let event = self.startup["status"].as_str();
        match event.or(runtime) {
            Some("ready" | "connected") => "已连接",
            Some("starting") => "启动中",
            Some("failed") => "连接失败",
            Some("authenticationRequired") => "需要认证",
            Some("disabled") => "已停用",
            Some("cancelled") => "已取消",
            Some("notStarted") => "未启动",
            _ if self.status["toolsError"].is_string() => "工具发现失败",
            _ if self.status["serverInfo"].is_object() => "已连接",
            _ => "暂无连接状态",
        }
    }
}
#[derive(Default)]
pub(super) struct Servers {
    records: BTreeMap<Id, Server>,
    ids: Vec<Id>,
    selected: Option<Id>,
    user: Value,
    scope: Option<String>,
    events: VecDeque<Value>,
    next: Option<String>,
    inventory: Vec<(&'static str, String, String)>,
    pub(super) editor: Option<editor::Form>,
    pub(super) login: Option<Login>,
}
pub(super) struct Login {
    server: Id,
    thread: Option<String>,
    id: Option<String>,
    url: Option<String>,
    early: Option<Value>,
}
impl Servers {
    pub(super) fn closed(&mut self, thread: Option<&str>) {
        self.events.retain(|e| e["threadId"].as_str() != thread);
    }
    fn registration(&mut self, id: Id) -> &mut Server {
        self.records.entry(id).or_insert_with_key(|id| {
            let cached = self.events.iter().find(|event| {
                event["threadId"].as_str() == self.scope.as_deref()
                    && event["name"] == id.name
                    && event["environmentId"].as_str() == id.environment.as_deref()
            });
            Server {
                startup: cached.cloned().unwrap_or_default(),
                ..Default::default()
            }
        })
    }
    fn update(&mut self) {
        self.ids = self.records.keys().cloned().collect();
        if self
            .selected
            .as_ref()
            .is_none_or(|key| !self.records.contains_key(key))
        {
            self.selected = self.ids.first().cloned();
        }
        self.inventory.clear();
        let Some(key) = &self.selected else {
            return;
        };
        let status = &self.records[key].status;
        if let Some(tools) = status["tools"].as_object() {
            for (name, tool) in tools {
                self.inventory.push((
                    "工具",
                    name.clone(),
                    string(&tool["description"]).into(),
                ));
            }
        }
        for (field, kind, uri) in [
            ("resources", "资源", "uri"),
            ("resourceTemplates", "模板", "uriTemplate"),
        ] {
            for entry in list(&status[field]) {
                self.inventory.push((
                    kind,
                    string(&entry["name"]).into(),
                    format!("{}\n{}", string(&entry[uri]), string(&entry["description"]))
                        .trim()
                        .into(),
                ));
            }
        }
    }
    pub(super) fn config(&mut self, user: Option<&Value>, effective: &Value) {
        for config in user.into_iter().chain([effective]) {
            if let Some(servers) = config.as_object() {
                for (name, v) in servers {
                    let key = Id {
                        name: name.clone(),
                        environment: v["environment_id"].as_str().map(str::to_owned),
                    };
                    let server = self.registration(key);
                    server.configured = true;
                    server.disabled = v["enabled"] == false;
                }
            }
        }
        self.user = user.cloned().unwrap_or_default();
        self.update();
    }
}

pub(super) fn load(s: &mut State) {
    let thread = loaded(s).map(str::to_owned);
    let m = &mut s.hub.mcp;
    m.scope = thread;
    m.records.clear();
    m.user = Value::Null;
    m.next = None;
    m.update();
    page(s);
}
fn page(s: &mut State) {
    let m = &s.hub.mcp;
    send(
        s,
        Op::Servers,
        json!({"threadId":m.scope,"cursor":m.next,"detail":"full","limit":64}),
    );
}
pub(super) fn status(s: &mut State, p: &Value) {
    let active = visible(s, Tab::Mcp);
    let m = &mut s.hub.mcp;
    m.events.retain(|e| {
        e["threadId"] != p["threadId"]
            || e["name"] != p["name"]
            || e["environmentId"] != p["environmentId"]
    });
    if m.events.len() == 512 {
        m.events.pop_front();
    }
    m.events.push_back(p.clone());
    if active && m.scope.as_deref() == p["threadId"].as_str() {
        let server = m.records.entry(Id::parse(p)).or_default();
        server.startup = p.clone();
        server.live = true;
        m.update();
        s.hub.revision += 1;
        if p["status"] == "ready" && !s.hub.pending.contains_key(&Op::Servers) && m.scope.is_some()
        {
            m.next = None;
            page(s);
        }
    }
}
fn login(s: &mut State) {
    let m = &mut s.hub.mcp;
    let server = m.selected.clone().unwrap();
    let params = json!({"name":server.name, "environmentId":server.environment,"threadId":m.scope});
    m.login = Some(Login {
        server,
        thread: m.scope.clone(),
        id: None,
        url: None,
        early: None,
    });
    send(s, Op::Login, params);
}
pub(super) fn completed(s: &mut State, p: &Value) {
    let Some(login) = s.hub.mcp.login.as_mut() else {
        return;
    };
    if p["name"] != login.server.name || p["threadId"].as_str() != login.thread.as_deref() {
        return;
    }
    if s.hub.pending.contains_key(&Op::Login) {
        login.early = Some(p.clone());
        return;
    }
    if login.id.as_deref() != p["loginId"].as_str() {
        return;
    }
    s.hub.mcp.login = None;
    if p["success"] == true {
        s.toast(format!("{} 已完成授权", string(&p["name"])));
        send(s, Op::Reload, Value::Null);
    } else {
        report(
            s,
            format!("{} 授权失败 · {}", string(&p["name"]), string(&p["error"])),
        );
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(url) = s.hub.mcp.login.as_mut().and_then(|login| login.url.take()) else {
        return false;
    };
    if let Err(e) = tx.open_url(&url) {
        s.hub.mcp.login = None;
        report(s, format!("无法打开授权页面 · {e}"));
    }
    true
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    let m = &mut s.hub.mcp;
    match op {
        Op::Servers => {
            for status in list(&r["data"]) {
                let server = m.registration(Id::parse(status));
                // An event arriving during pagination is newer than the list snapshot.
                if !server.live
                    && status["runtimeStatus"].is_string()
                    && !(status["runtimeStatus"] == "failed"
                        && server.startup["status"] == "failed")
                {
                    server.startup = Value::Null;
                }
                server.status = status.clone();
            }
            m.next = r["nextCursor"].as_str().map(str::to_owned);
            m.update();
            if m.next.is_some() && visible(s, Tab::Mcp) {
                page(s);
            }
        }
        Op::Login => {
            let url = string(&r["authorizationUrl"]);
            if !rune_url::Url::parse(url)
                .is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host_str().is_some())
            {
                m.login = None;
                report(s, "授权地址无效");
                return;
            }
            let login = m.login.as_mut().unwrap();
            login.id = r["loginId"].as_str().map(str::to_owned);
            login.url = Some(url.into());
            if let Some(event) = login.early.take() {
                completed(s, &event);
            }
        }
        Op::Reload => {
            s.toast("已重载 MCP 服务");
            if visible(s, Tab::Mcp) {
                refresh(s);
            }
        }
        _ => unreachable!(),
    }
}
fn select(s: &mut State, i: usize) {
    let m = &mut s.hub.mcp;
    m.selected = Some(m.ids[i].clone());
    m.update();
    s.hub.revision += 1;
}

#[test]
fn startup_error_wins_over_inflight_snapshot_but_removed_servers_stay_removed() {
    let (mut s, _requests) = crate::test_support::connected();
    s.open_hub();
    let req = super::tests::pending(&s, Op::Servers);
    status(
        &mut s,
        &json!({"name":"worker","status":"failed","error":"connection refused"}),
    );
    super::response(
        &mut s,
        req,
        &json!({"data":[{"name":"worker","runtimeStatus":"connected"}]}),
    );
    let m = &s.hub.mcp;
    let server = &m.records[&m.ids[0]];
    assert_eq!(server.startup["error"], "connection refused");
    assert_eq!(server.state(), "连接失败");
    load(&mut s);
    let req = super::tests::pending(&s, Op::Servers);
    super::response(&mut s, req, &json!({"data":[]}));
    assert!(s.hub.mcp.ids.is_empty());
}
fn server_row(s: &State, i: usize) -> El {
    let m = &s.hub.mcp;
    let id = &m.ids[i];
    let state = m.records[id].state();
    let tone = state_tone(state);
    let subtitle = id.environment.as_deref().unwrap_or("本地环境");
    item_with_badge(
        &id.name,
        subtitle,
        Some((state, tone)),
        m.selected.as_ref() == Some(id),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        select(s, i);
        tx.scroll_to_y("hub-server-detail", 0.);
    })
}
fn state_tone(state: &str) -> ui::Tone {
    if state.contains("已连接") || state.contains("运行") || state.contains("就绪") {
        ui::Tone::Success
    } else if state.contains("失败") || state.contains("错误") || state.contains("停用") {
        ui::Tone::Danger
    } else if state.contains("启动") || state.contains("登录") || state.contains("授权") {
        ui::Tone::Warning
    } else {
        ui::Tone::Neutral
    }
}
fn resource(s: &State, i: usize) -> El {
    let (kind, name, description) = &s.hub.mcp.inventory[i];
    let tone = match *kind {
        "工具" => ui::Tone::Accent,
        "资源" => ui::Tone::Success,
        _ => ui::Tone::Warning,
    };
    col().w_full().h(62.).pb(6.).child(
        col()
            .w_full()
            .grow(1.)
            .justify_center()
            .px(12.)
            .py(8.)
            .gap(4.)
            .radius(10.)
            .fill(Color::WHITE.alpha(0.035))
            .border(0.7, Color::WHITE.alpha(0.08))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(ui::badge(*kind, tone).h(20.).px(7.))
                    .child(
                        ui::label(name, 13., 560.)
                            .font(rune::TextStyle::new(13., 560.).mono())
                            .grow(1.)
                            .shrink()
                            .truncate()
                            .selectable(true),
                    ),
            )
            .child(note(description)),
    )
}
fn detail(s: &State, id: &Id) -> El {
    let h = &s.hub;
    let m = &h.mcp;
    let server = &m.records[id];
    let v = &server.status;
    let (auth, auth_tone) = match string(&v["authStatus"]) {
        "oAuth" => ("OAuth 已授权", ui::Tone::Success),
        "notLoggedIn" => ("未登录", ui::Tone::Warning),
        "bearerToken" => ("令牌认证", ui::Tone::Accent),
        "unsupported" => ("无需 OAuth", ui::Tone::Neutral),
        _ => ("认证状态未知", ui::Tone::Neutral),
    };
    let state = server.state();
    let mut header = card()
        .child(
            bar()
                .flex_wrap()
                .gap(7.)
                .child(heading(&id.name))
                .child(ui::badge(state, state_tone(state)))
                .child(ui::badge(auth, auth_tone)),
        );
    for (field_label, value) in [
        ("插件", &v["pluginId"]),
        ("服务地址", &v["httpOrigin"]),
    ] {
        if let Some(text) = value.as_str() {
            header = header.child(ui::kv_text(field_label, text));
        }
    }
    if let Some(desc) = v["serverInfo"]["description"].as_str() {
        header = header.child(note(desc));
    }
    for error in [
        &server.startup["error"],
        &server.startup["failureReason"],
        &v["toolsError"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    {
        header = header.child(warning(error));
    }
    let mut buttons = bar();
    if v["authStatus"] == "notLoggedIn"
        || v["authStatus"] == "oAuth"
        || v["runtimeStatus"] == "authenticationRequired"
        || (v["authStatus"] != "unsupported" && v["httpOrigin"].is_string())
    {
        buttons = buttons.child(
            primary_action("OAuth 登录", h.busy() || m.login.is_some(), login).key("hub-login"),
        );
    }
    if m.user[&id.name].is_object()
        && v["pluginId"].is_null()
        && m.user[&id.name]["environment_id"].as_str() == id.environment.as_deref()
    {
        let locked = h.busy() || h.version.is_none();
        let name = id.name.clone();
        buttons = buttons
            .child(action("编辑", locked, editor::edit_current))
            .child(danger_action("删除", locked, move |s| {
                let params = json!({"expectedVersion":s.hub.version, "reloadUserConfig":true,
                "edits":[edit(editor::path(&name),Value::Null)]});
                confirm(
                    s,
                    format!("从用户配置删除 MCP 服务「{name}」？"),
                    Op::WriteServer,
                    params,
                );
            }));
    } else if server.configured {
        header = header.child(ui::badge("由项目或其他配置层管理", ui::Tone::Neutral));
    }
    let mut body = scroll("hub-server-detail").child(header.child(buttons));
    let tool_count = v["tools"].as_object().map_or(0, |o| o.len());
    let resource_count = list(&v["resources"]).len();
    let template_count = list(&v["resourceTemplates"]).len();
    if m.inventory.is_empty() {
        return body.child(note("暂无工具或资源"));
    }
    body = body.child(
        row()
            .w_full()
            .gap(8.)
            .child(ui::stat_card("工具", tool_count.to_string(), None))
            .child(ui::stat_card("资源", resource_count.to_string(), None))
            .child(ui::stat_card("模板", template_count.to_string(), None)),
    );
    body.child(rows(s, "hub-resource", m.inventory.len(), resource))
}
pub(super) fn view(s: &State) -> El {
    let h = &s.hub;
    let m = &h.mcp;
    if let Some(form) = &m.editor {
        return editor::view(s, form);
    }
    let selected = m
        .selected
        .as_ref()
        .and_then(|id| m.ids.binary_search(id).ok());
    let mut left = col().w(264.).h_full().gap(8.).child(
        bar()
            .child(
                action("添加服务", h.busy() || h.version.is_none(), editor::new)
                    .key("hub-add-server"),
            )
            .child(action("重载全部", h.busy(), |s| {
                send(s, Op::Reload, Value::Null)
            })),
    );
    if let Some(login) = &m.login {
        left = left.child(note(format!("等待 {} 完成授权", login.server.name)));
        if !h.pending.contains_key(&Op::Login) {
            left = left.child(button("取消等待").on_press(|s: &mut State| s.hub.mcp.login = None));
        }
    }
    left = left.child(index(
        s,
        "hub-server",
        m.ids.len(),
        selected,
        server_row,
        select,
        "暂无 MCP 服务",
    ));
    let right = match &m.selected {
        Some(id) => detail(s, id),
        None => el()
            .center()
            .grow(1.)
            .child(note("添加或选择一个服务以查看详情")),
    };
    row()
        .w_full()
        .h_full()
        .gap(14.)
        .child(left)
        .child(column().child(right))
}
