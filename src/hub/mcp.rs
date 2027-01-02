mod editor;

use super::*;
use rune::{Color, col, el, row};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Id {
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
    // The effective configuration can fill in "local" for an omitted environment.
    // Match these scopes only when binding config, never between registrations.
    fn alternate_default(&self) -> Option<Self> {
        let environment = match self.environment.as_deref() {
            None => Some("local".into()),
            Some("local") => None,
            Some(_) => return None,
        };
        Some(Self {
            name: self.name.clone(),
            environment,
        })
    }
}
#[derive(Clone, Copy)]
struct Config {
    user: bool,
    disabled: bool,
}
#[derive(Default)]
struct Server {
    status: Value,
    startup: Value,
    live: bool,
    config: Option<Config>,
}
impl Server {
    fn cached(id: &Id, scope: Option<&str>, events: &VecDeque<Value>) -> Self {
        let cached = events.iter().find(|event| {
            event["threadId"].as_str() == scope
                && event["name"] == id.name
                && event["environmentId"].as_str() == id.environment.as_deref()
        });
        Self {
            startup: cached.cloned().unwrap_or_default(),
            ..Default::default()
        }
    }
    fn state(&self) -> &str {
        if self.config.is_some_and(|c| c.disabled) {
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
    configs: BTreeMap<Id, Config>,
    ids: Vec<Id>,
    selected: Option<Id>,
    pub(super) discover: Option<(Id, bool)>,
    logs: Option<Id>,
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
    fn update(&mut self) {
        // Status pages and startup events carry exact registration scopes. Rebind
        // configuration when they arrive, regardless of which request finished first.
        self.records.retain(|_, server| {
            server.config = None;
            server.live || server.status.is_object()
        });
        for (id, config) in &self.configs {
            if !self.records.contains_key(id)
                && let Some(other) = id.alternate_default()
                && let Some(server) = self.records.get_mut(&other)
            {
                server.config = Some(*config);
                if self.selected.as_ref() == Some(id) {
                    self.selected = Some(other);
                }
                continue;
            }
            let server = self
                .records
                .entry(id.clone())
                .or_insert_with_key(|id| Server::cached(id, self.scope.as_deref(), &self.events));
            server.config = Some(*config);
        }
        self.ids = self.records.keys().cloned().collect();
        if self
            .selected
            .as_ref()
            .is_none_or(|key| !self.records.contains_key(key))
        {
            self.selected = self.ids.first().cloned();
        }
        self.update_inventory();
    }
    fn update_inventory(&mut self) {
        self.inventory.clear();
        let Some(key) = &self.selected else {
            return;
        };
        let status = &self.records[key].status;
        if let Some(tools) = status["tools"].as_object() {
            for (name, tool) in tools {
                self.inventory
                    .push(("工具", name.clone(), string(&tool["description"]).into()));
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
        self.user = user.cloned().unwrap_or_default();
        self.configs.clear();
        for (user_layer, layer) in [(true, user), (false, Some(effective))] {
            let Some(servers) = layer.and_then(Value::as_object) else {
                continue;
            };
            for (name, v) in servers {
                let mut id = Id {
                    name: name.clone(),
                    environment: v["environment_id"].as_str().map(str::to_owned),
                };
                if !user_layer
                    && let Some(other) = id.alternate_default()
                    && self.configs.contains_key(&other)
                {
                    id = other;
                }
                let config = self.configs.entry(id).or_insert(Config {
                    user: user_layer,
                    disabled: false,
                });
                config.disabled = v["enabled"] == false;
            }
        }
        self.update();
    }
}

pub(super) fn load(s: &mut State) {
    let thread = loaded(s).map(str::to_owned);
    let m = &mut s.hub.mcp;
    m.scope = thread;
    m.records.clear();
    m.configs.clear();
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
            format!("{} 授权失败：{}", string(&p["name"]), string(&p["error"])),
        );
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(url) = s.hub.mcp.login.as_mut().and_then(|login| login.url.take()) else {
        return false;
    };
    if let Err(e) = tx.open_url(&url) {
        s.hub.mcp.login = None;
        report(s, format!("无法打开授权页面：{e}"));
    }
    true
}
fn discover(s: &mut State, test: bool) {
    let m = &mut s.hub.mcp;
    let id = m.selected.clone().unwrap();
    let mut params = json!({"serverName":id.name,"detail":"full"});
    if let Some(thread) = &m.scope
        && (test || id.environment.as_deref().is_some_and(|env| env != "local"))
    {
        params["threadId"] = json!(thread);
        params["environmentId"] = json!(id.environment);
    }
    m.discover = Some((id, test));
    send(s, Op::Discover, params);
}

pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    let m = &mut s.hub.mcp;
    match op {
        Op::Discover => {
            let (id, test) = m.discover.take().unwrap();
            let Some(status) = list(&r["data"]).iter().find(|v| {
                let target = Id::parse(v);
                target == id || target.alternate_default().as_ref() == Some(&id)
            }) else {
                s.hub.warn(format!("未发现服务 {}", id.name));
                return;
            };
            let Some(server) = m.records.get_mut(&id) else {
                return;
            };
            server.status = status.clone();
            server.startup = Value::Null;
            let state = server.state().to_string();
            m.update_inventory();
            let action = if test { "连接测试" } else { "清单重载" };
            s.toast(format!("{} {action}，{state}", id.name));
        }
        Op::Servers => {
            for status in list(&r["data"]) {
                let server = m
                    .records
                    .entry(Id::parse(status))
                    .or_insert_with_key(|id| Server::cached(id, m.scope.as_deref(), &m.events));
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
    m.update_inventory();
    s.hub.revision += 1;
}

#[test]
fn default_environment_config_follows_the_registration_in_either_response_order() {
    let user = json!({"docs":{"command":"docs"}});
    let effective = json!({
        "docs":{"environment_id":"local"},
        "offline":{"environment_id":"local","enabled":false}
    });
    for environment in [None, Some("local")] {
        let snapshot = json!({"data":[{
            "name":"docs","environmentId":environment,"runtimeStatus":"connected",
            "tools":{"query":{"description":"Search"}}
        }]});
        for config_first in [true, false] {
            let mut s = State::new();
            if config_first {
                s.hub.mcp.config(Some(&user), &effective);
            }
            response(&mut s, Op::Servers, &snapshot);
            if !config_first {
                s.hub.mcp.config(Some(&user), &effective);
            }
            let m = &s.hub.mcp;
            assert_eq!(m.ids.len(), 2);
            let selected = m.selected.as_ref().unwrap();
            assert_eq!(selected.environment.as_deref(), environment);
            assert_eq!(m.records[selected].state(), "已连接");
            assert!(m.records[selected].config.unwrap().user);
            assert_eq!(m.inventory[0].1, "query");
            assert_eq!(m.records[&m.ids[1]].state(), "已停用");
        }
    }
}

#[test]
fn startup_and_snapshot_keep_distinct_registrations_of_the_same_name() {
    let (mut s, _requests) = crate::test_support::connected();
    s.open_hub();
    s.hub.mcp.config(
        Some(&json!({"docs":{"command":"docs"}})),
        &json!({"docs":{"environment_id":"local"}}),
    );
    status(
        &mut s,
        &json!({"name":"docs","environmentId":"local","status":"failed"}),
    );
    assert_eq!(s.hub.mcp.ids.len(), 1);
    response(
        &mut s,
        Op::Servers,
        &json!({"data":[
            {"name":"docs","environmentId":null,"runtimeStatus":"connected"},
            {"name":"docs","environmentId":"local","runtimeStatus":"starting"}
        ]}),
    );
    let m = &s.hub.mcp;
    assert_eq!(m.ids.len(), 2);
    assert_eq!(m.records[&m.ids[0]].state(), "已连接");
    assert_eq!(m.records[&m.ids[1]].state(), "连接失败");
    assert!(m.records[&m.ids[0]].config.unwrap().user);
    assert!(m.records[&m.ids[1]].config.is_none());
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
    let subtitle = match id.environment.as_deref() {
        Some("local") => "本地环境",
        Some(env) => env,
        None => "会话内共享",
    };
    let entry = item_with_badge(
        &id.name,
        subtitle,
        Some((state, tone)),
        m.selected.as_ref() == Some(id),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        select(s, i);
        tx.scroll_to_y("hub-server-detail", 0.);
    });
    if !m.records[id].config.is_some_and(|c| c.user) || m.records[id].status["pluginId"].is_string()
    {
        return entry;
    }
    let name = id.name.clone();
    let enabled = m.user[&name]["enabled"] != false;
    let locked = s.hub.busy() || s.hub.version.is_none();
    bar().child(entry.shrink().min_w(0.)).child(
        ui::toggle(enabled, locked)
            .key(format!("hub-toggle-mcp-{i}"))
            .label(format!("启用 {name}"))
            .on_press(move |s: &mut State| {
                let mut value = s.hub.mcp.user[&name].clone();
                value["enabled"] = json!(!enabled);
                write(s, Op::WriteServer, vec![edit(editor::path(&name), value)]);
            }),
    )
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
    col().w_full().pb(6.).child(
        col()
            .w_full()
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
    let mut header = card().child(
        bar()
            .flex_wrap()
            .gap(7.)
            .child(heading(&id.name))
            .child(ui::badge(state, state_tone(state)))
            .child(ui::badge(auth, auth_tone)),
    );
    for (field_label, value) in [("插件", &v["pluginId"]), ("服务地址", &v["httpOrigin"])] {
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
    let pending =
        h.busy() || h.pending.contains_key(&Op::Discover) || h.pending.contains_key(&Op::Servers);
    let mut buttons = bar()
        .flex_wrap()
        .child(action("测试连接", pending, |s| discover(s, true)).key("hub-test-server"))
        .child(
            action("重载此服务清单", pending, |s| discover(s, false))
                .key("hub-refresh-server")
                .help("仅重新发现该服务的工具和资源。应用配置到已连接会话请用重载全部"),
        )
        .child(ghost_action("stderr 日志", false, |s| {
            let m = &mut s.hub.mcp;
            m.logs = if m.logs == m.selected {
                None
            } else {
                m.selected.clone()
            };
        }));
    if m.logs.as_ref() == Some(id) {
        let logs = s.rpc.diagnostics.text();
        let lines = logs
            .lines()
            .filter(|line| {
                line.to_ascii_lowercase().contains("mcp")
                    && line
                        .split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '-' | '_' | '.'))
                        .any(|part| part == id.name)
            })
            .collect::<Vec<_>>();
        header = header
            .child(heading("Codex stderr"))
            .child(note(if lines.is_empty() {
                "近期没有该服务的日志".to_owned()
            } else {
                lines.join("\n")
            }));
    }
    if v["authStatus"] == "notLoggedIn"
        || v["authStatus"] == "oAuth"
        || v["runtimeStatus"] == "authenticationRequired"
        || (v["authStatus"] != "unsupported" && v["httpOrigin"].is_string())
    {
        buttons = buttons.child(
            primary_action("OAuth 登录", h.busy() || m.login.is_some(), login).key("hub-login"),
        );
    }
    if server.config.is_some_and(|c| c.user) && v["pluginId"].is_null() {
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
    } else if server.config.is_some() {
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
    body.child(rows(s, "hub-resource", m.inventory.len(), 72., resource))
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
    let mut left = col().w(282.).h_full().gap(8.).child(
        bar()
            .child(
                primary_action("添加服务", h.busy() || h.version.is_none(), editor::new)
                    .key("hub-add-server"),
            )
            .child(
                ui::ghost("粘贴 JSON")
                    .h(30.)
                    .px(5.)
                    .key("hub-import")
                    .disabled(h.busy() || h.version.is_none())
                    .on_press(editor::paste),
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
