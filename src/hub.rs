mod controls;
mod hooks;
pub mod integrations;
mod mcp;
mod memory;
mod plugins;
mod skills;

#[cfg(test)]
mod tests;

use crate::ChatId;
use crate::{Menu, State, rpc, ui};
use controls::*;
use rune::{El, Tx};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Tab {
    #[default]
    Mcp,
    Plugins,
    Skills,
    Hooks,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Op {
    Apps,
    Connectors,
    Brands,
    Config,
    Servers,
    Discover,
    Login,
    Reload,
    WriteServer,
    Catalog,
    Installed,
    Search,
    Plugin,
    PluginSkill,
    PluginSkillFile,
    Install,
    Uninstall,
    TogglePlugin,
    AddMarket,
    RemoveMarket,
    Upgrade,
    Skills,
    File,
    ToggleSkill,
    Roots,
    Hooks,
    Memory,
    Summary,
    Mode(bool),
    Reset,
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    op: Op,
    serial: u64,
}
impl Request {
    pub fn method(self) -> &'static str {
        match self.op {
            Op::Config => "config/read",
            Op::Apps => "app/list",
            Op::Connectors => "app/installed",
            Op::Brands | Op::Servers | Op::Discover => "mcpServerStatus/list",
            Op::Login => "mcpServer/oauth/login",
            Op::Reload => "config/mcpServer/reload",
            Op::WriteServer | Op::TogglePlugin => "config/batchWrite",
            Op::Catalog => "plugin/list",
            Op::Installed => "plugin/installed",
            Op::Search => "plugin/search",
            Op::Plugin => "plugin/read",
            Op::PluginSkill => "plugin/skill/read",
            Op::Install => "plugin/install",
            Op::Uninstall => "plugin/uninstall",
            Op::AddMarket => "marketplace/add",
            Op::RemoveMarket => "marketplace/remove",
            Op::Upgrade => "marketplace/upgrade",
            Op::Skills => "skills/list",
            Op::File | Op::PluginSkillFile => "fs/readFile",
            Op::ToggleSkill => "skills/config/write",
            Op::Roots => "skills/extraRoots/set",
            Op::Hooks => "hooks/list",
            Op::Memory => "memory/status",
            Op::Summary => "thread/memory/read",
            Op::Mode(_) => "thread/memoryMode/set",
            Op::Reset => "memory/reset",
        }
    }
}
impl Op {
    fn writes(self) -> bool {
        matches!(
            self,
            Self::Reload
                | Self::WriteServer
                | Self::Install
                | Self::Uninstall
                | Self::TogglePlugin
                | Self::AddMarket
                | Self::RemoveMarket
                | Self::Upgrade
                | Self::ToggleSkill
                | Self::Roots
                | Self::Mode(_)
                | Self::Reset
        )
    }
}

struct Notice {
    summary: String,
    detail: Option<String>,
    expanded: bool,
}

#[derive(Default)]
pub struct Panel {
    tab: Tab,
    chat: ChatId,
    thread: Option<String>,
    serial: u64,
    revision: u64,
    pending: HashMap<Op, u64>,
    messages: Vec<Notice>,
    confirm: Option<Confirm>,
    version: Option<String>,
    mcp: mcp::Servers,
    integrations: integrations::Catalog,
    plugins: plugins::Catalog,
    skills: skills::Skills,
    hooks: hooks::Hooks,
    memory: memory::Memory,
}
impl Panel {
    pub(crate) fn using_thread(&self, thread: &str) -> bool {
        self.memory.changing.as_deref() == Some(thread)
            || (self.thread.as_deref() == Some(thread) && self.pending.contains_key(&Op::Summary))
    }

    fn busy(&self) -> bool {
        self.pending.keys().any(|op| op.writes())
    }
    fn accept(&mut self, req: Request) -> bool {
        if self.pending.get(&req.op) != Some(&req.serial) {
            return false;
        }
        self.pending.remove(&req.op);
        self.revision += 1;
        true
    }
    fn warn(&mut self, message: impl Into<String>) {
        self.notice(message.into(), None);
    }
    fn notice(&mut self, summary: String, detail: Option<String>) {
        if !self
            .messages
            .iter()
            .any(|m| m.summary == summary && m.detail == detail)
        {
            self.messages.push(Notice {
                summary,
                detail,
                expanded: false,
            });
        }
    }
    fn same_chat(&self, s: &State) -> bool {
        self.chat == s.sessions.active && self.thread == s.current().meta.thread
    }
}

impl State {
    pub fn open_hub(&mut self) {
        open(self, Tab::Mcp);
    }
    pub fn open_plugins(&mut self) {
        open(self, Tab::Plugins);
    }
}
pub(crate) fn open(s: &mut State, tab: Tab) {
    s.menu = Some(Menu::Hub);
    s.link_menu = None;
    s.tip = None;
    s.hub.chat = s.sessions.active;
    s.hub.thread = s.current().meta.thread.clone();
    s.hub.tab = tab;
    s.hub.confirm = None;
    s.hub.messages.clear();
    s.hub.mcp.editor = None;
    s.hub.plugins.reset();
    s.hub.skills.reset();
    s.hub.hooks.reset();
    refresh(s);
}
fn send(s: &mut State, op: Op, params: Value) {
    let panel = &mut s.hub;
    panel.serial += 1;
    let req = Request {
        op,
        serial: panel.serial,
    };
    panel.pending.insert(op, req.serial);
    s.request(rpc::Request::Hub(req), params);
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn cwds(s: &State) -> Value {
    let path = &s.current().workspace.project;
    if path.is_absolute() {
        json!([path])
    } else {
        json!([])
    }
}
fn loaded(s: &State) -> Option<&str> {
    let thread = s.current().meta.thread.as_deref()?;
    s.current().session.subscribed().then_some(thread)
}

pub(crate) fn subscription_ready(s: &mut State, id: ChatId) {
    if s.hub.chat == id && visible(s, Tab::Memory) {
        send(s, Op::Summary, json!({"threadId":s.hub.thread}));
    }
}
fn read_config(s: &mut State) {
    s.hub.version = None;
    let mut params = json!({"includeLayers":true, "excludeOrigins":true});
    if s.current().workspace.project.is_absolute() {
        params["cwd"] = json!(s.current().workspace.project);
    }
    send(s, Op::Config, params);
}
fn edit(path: String, value: Value) -> Value {
    json!({"keyPath":path,"value":value,"mergeStrategy":"replace"})
}
fn write(s: &mut State, op: Op, edits: Vec<Value>) {
    let Some(version) = &s.hub.version else {
        s.hub.warn("请刷新后再修改用户配置");
        return;
    };
    send(
        s,
        op,
        json!({"edits":edits,"expectedVersion":version,"reloadUserConfig":true}),
    );
}
fn refresh(s: &mut State) {
    s.hub.revision += 1;
    // Reads belong to a page. Writes and OAuth must settle even after closing it.
    s.hub.pending.retain(|op, _| {
        op.writes() || matches!(op, Op::Login | Op::Apps | Op::Brands | Op::Connectors)
    });
    if !s.rpc.ready {
        return;
    }
    match s.hub.tab {
        Tab::Mcp => {
            read_config(s);
            mcp::load(s);
        }
        Tab::Plugins => {
            read_config(s);
            plugins::load(s);
        }
        Tab::Skills => skills::load(s),
        Tab::Hooks => hooks::load(s),
        Tab::Memory => memory::load(s),
    }
}
fn visible(s: &State, tab: Tab) -> bool {
    s.menu == Some(Menu::Hub) && s.hub.tab == tab && s.hub.same_chat(s)
}
fn report(s: &mut State, message: impl Into<String>) {
    let message = message.into();
    if s.menu == Some(Menu::Hub) {
        s.hub.warn(message);
    } else {
        s.toast(message);
    }
}

pub fn response(s: &mut State, req: Request, r: &Value) {
    if !s.hub.accept(req) {
        return;
    }
    match req.op {
        Op::Config => {
            let user = list(&r["layers"])
                .iter()
                .find(|l| l["name"]["type"] == "user" && l["name"]["profile"].is_null());
            s.hub.version = user.and_then(|l| l["version"].as_str()).map(str::to_owned);
            if s.hub.version.is_none() {
                s.hub.warn("未取得用户配置版本，暂时只能查看配置");
            }
            if s.hub.tab == Tab::Mcp {
                s.hub.mcp.config(
                    user.map(|l| &l["config"]["mcp_servers"]),
                    &r["config"]["mcp_servers"],
                );
            }
        }
        Op::WriteServer | Op::TogglePlugin => {
            if r["status"] == "okOverridden" {
                report(
                    s,
                    format!(
                        "配置已保存，当前值由其他层覆盖。{}",
                        string(&r["overriddenMetadata"]["message"])
                    ),
                );
            }
            if req.op == Op::WriteServer {
                s.hub.mcp.editor = None;
                send(s, Op::Reload, Value::Null);
            } else {
                s.toast("已更新插件配置");
                if visible(s, Tab::Plugins) {
                    refresh(s);
                }
            }
        }
        Op::Servers | Op::Discover | Op::Login | Op::Reload => {
            if req.op == Op::Servers {
                s.hub.integrations.update(req.op, r);
            }
            mcp::response(s, req.op, r)
        }
        Op::Apps | Op::Connectors | Op::Brands => integrations::response(s, req.op, r),
        Op::Skills | Op::File | Op::ToggleSkill | Op::Roots => skills::response(s, req.op, r),
        Op::Hooks => hooks::response(s, r),
        Op::Memory | Op::Summary | Op::Mode(_) | Op::Reset => memory::response(s, req.op, r),
        Op::Catalog
        | Op::Search
        | Op::Installed
        | Op::Plugin
        | Op::PluginSkill
        | Op::PluginSkillFile
        | Op::Install
        | Op::Uninstall
        | Op::AddMarket
        | Op::RemoveMarket
        | Op::Upgrade => plugins::response(s, req.op, r),
    }
}

fn op_label(op: Op) -> &'static str {
    match op {
        Op::Config => "读取配置",
        Op::Apps | Op::Connectors => "加载集成应用",
        Op::Brands | Op::Servers | Op::Discover => "加载 MCP 服务",
        Op::Login => "MCP 授权登录",
        Op::Reload => "重载 MCP 服务",
        Op::WriteServer => "保存 MCP 配置",
        Op::TogglePlugin => "切换插件状态",
        Op::Catalog => "加载插件市场",
        Op::Installed => "读取已安装插件",
        Op::Search => "搜索插件",
        Op::Plugin => "读取插件详情",
        Op::PluginSkill | Op::PluginSkillFile | Op::File => "读取 Skill 内容",
        Op::Install => "安装插件",
        Op::Uninstall => "卸载插件",
        Op::AddMarket => "添加插件市场",
        Op::RemoveMarket => "移除插件市场",
        Op::Upgrade => "更新插件市场",
        Op::Skills => "加载 Skills",
        Op::ToggleSkill => "切换 Skill 状态",
        Op::Roots => "更新 Skill 根目录",
        Op::Hooks => "加载 Hooks",
        Op::Memory => "读取记忆状态",
        Op::Summary => "读取会话记忆",
        Op::Mode(_) => "切换记忆模式",
        Op::Reset => "清空记忆",
    }
}

pub fn failed(s: &mut State, req: Request, error: &Value) {
    if !s.hub.accept(req) {
        return;
    }
    let summary = format!("{}失败", op_label(req.op));
    let background = matches!(req.op, Op::Apps | Op::Connectors | Op::Brands);
    if background || s.menu == Some(Menu::Hub) {
        let message = error["message"].as_str().unwrap_or("请求失败");
        let detail = format!("{}\n{message}", req.method());
        s.hub.notice(summary, Some(detail));
    } else {
        s.toast(summary);
    }
    match req.op {
        Op::Discover => s.hub.mcp.discover = None,
        Op::Login => s.hub.mcp.login = None,
        Op::Roots => s.hub.skills.pending_roots = None,
        Op::Mode(_) => s.hub.memory.changing = None,
        Op::WriteServer | Op::TogglePlugin | Op::Reload if s.rpc.ready => {
            if matches!(s.hub.tab, Tab::Mcp | Tab::Plugins) {
                read_config(s);
            }
            if req.op == Op::Reload && visible(s, Tab::Mcp) {
                mcp::load(s);
            }
        }
        _ => (),
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    match method {
        "app/list/updated" => {
            s.hub.pending.remove(&Op::Apps);
            s.hub.integrations.update(Op::Apps, p);
        }
        "mcpServer/startupStatus/updated" => mcp::status(s, p),
        "mcpServer/oauthLogin/completed" => mcp::completed(s, p),
        "skills/changed" if visible(s, Tab::Skills) => skills::load(s),
        "hook/started" | "hook/completed" => hooks::notify(s, p),
        "thread/closed" => {
            let thread = p["threadId"].as_str();
            s.hub.mcp.closed(thread);
        }
        _ => (),
    }
}
pub fn ready(s: &mut State) {
    skills::restore(s);
    integrations::load(s);
    if s.menu == Some(Menu::Hub) {
        open(s, s.hub.tab);
    }
}
pub fn disconnect(s: &mut State) {
    let tab = s.hub.tab;
    let serial = s.hub.serial;
    let revision = s.hub.revision + 1;
    s.hub = Panel {
        tab,
        serial,
        revision,
        ..Default::default()
    };
}
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.menu == Some(Menu::Hub) && !s.hub.same_chat(s) {
        open(s, s.hub.tab);
        return true;
    }
    integrations::poll(s) | mcp::poll(s, tx) | memory::poll(s)
}
pub fn view(s: &State) -> El {
    controls::panel(s)
}
