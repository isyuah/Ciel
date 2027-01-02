use super::*;
use crate::ChatId;
use crate::test_support::connected;
use rune::{Env, Runtime, col};
use std::sync::mpsc::Receiver;

fn runtime(state: State) -> Runtime<State> {
    Runtime::new(
        state,
        |s, _| col().w_full().h_full().child(view(s)),
        (840., 590.),
        Env::new(true, 1.),
    )
}
pub(super) fn pending(s: &State, op: Op) -> Request {
    Request {
        op,
        serial: s.hub.pending[&op],
    }
}
fn answer(s: &mut State, op: Op, r: Value) {
    response(s, pending(s, op), &r);
}
fn config(version: &str) -> Value {
    json!({"layers":[
        {"name":{"type":"user","profile":"test"},"version":"profile"},
        {"name":{"type":"user","profile":null},"version":version,"config":{"mcp_servers":{}}}
    ],"config":{"mcp_servers":{}}})
}
fn next(requests: &Receiver<Value>, method: &str) -> Value {
    let r = requests.try_recv().expect(method);
    assert_eq!(r["method"], method);
    r["params"].clone()
}

#[test]
fn server_failure_keeps_rpc_diagnostics_behind_details() {
    let (mut s, _requests) = connected();
    s.open_hub();
    let req = pending(&s, Op::Servers);
    failed(&mut s, req, &json!({"message":"connection refused"}));
    let mut rt = runtime(s);
    rt.frame(0.05);
    rt.settle_all();
    assert!(rt.find("hub-message-detail-0").is_none());
    rt.click("hub-message-toggle-0");
    rt.frame(0.05);
    assert!(rt.find("hub-message-detail-0").is_some());
    rt.click("hub-message-toggle-0");
    rt.frame(0.05);
    assert!(rt.find("hub-message-detail-0").is_none());
}

#[test]
fn version_conflict_preserves_the_server_form_and_reloads_the_user_layer() {
    let (mut s, requests) = connected();
    s.open_hub();
    assert_eq!(next(&requests, "config/read")["includeLayers"], true);
    assert_eq!(next(&requests, "mcpServerStatus/list")["detail"], "full");
    answer(&mut s, Op::Config, config("v1"));
    answer(&mut s, Op::Servers, json!({"data":[]}));
    let mut rt = runtime(s);
    rt.click("hub-add-server");
    rt.click("hub-service-name");
    rt.paste("local.server");
    rt.click("hub-endpoint");
    rt.paste("example");
    rt.click("hub-save-server");
    let first = next(&requests, "config/batchWrite");
    assert_eq!(first["expectedVersion"], "v1");
    assert_eq!(
        first["edits"],
        json!([{"keyPath":"mcp_servers.\"local.server\"","value":{"command":"example","enabled":true,"args":[]},"mergeStrategy":"replace"}])
    );
    let req = pending(&rt.state, Op::WriteServer);
    failed(
        &mut rt.state,
        req,
        &json!({"message":"configuration changed"}),
    );
    next(&requests, "config/read");
    answer(&mut rt.state, Op::Config, config("v2"));
    rt.click("hub-save-server");
    let retry = next(&requests, "config/batchWrite");
    assert_eq!(retry["expectedVersion"], "v2");
    assert_eq!(retry["edits"], first["edits"]);
    answer(&mut rt.state, Op::WriteServer, json!({"status":"ok"}));
    next(&requests, "config/mcpServer/reload");
}

#[test]
fn mcp_inventory_places_the_next_entry_below_the_full_tool_description() {
    let (mut s, _requests) = connected();
    s.open_hub();
    let description = "Search for a library by name, then choose its version. ".repeat(6);
    answer(
        &mut s,
        Op::Servers,
        json!({"data":[{
            "name":"docs", "tools":{"lookup":{"description":description}},
            "resources":[{"name":"reference","uri":"docs://index"}]
        }]}),
    );
    let mut rt = runtime(s);
    rt.frame(0.05);
    let elements = rt.elements();
    let bounds = |text: &str| {
        elements
            .iter()
            .find(|e| e.text.as_deref() == Some(text))
            .unwrap()
            .rect
    };
    let [_, top, _, height] = bounds(&description);
    assert!(bounds("reference")[1] >= top + height);
}

#[test]
fn scoped_mcp_pages_and_oauth_completion_use_the_selected_registration() {
    let (mut s, requests) = connected();
    s.sessions[ChatId(0)].meta.thread = Some("thread".into());
    s.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Subscribed;
    s.open_hub();
    next(&requests, "config/read");
    assert_eq!(
        next(&requests, "mcpServerStatus/list")["threadId"],
        "thread"
    );
    answer(
        &mut s,
        Op::Servers,
        json!({"data":[{"name":"test","environmentId":"one","authStatus":"notLoggedIn"}],"nextCursor":"next"}),
    );
    assert_eq!(next(&requests, "mcpServerStatus/list")["cursor"], "next");
    answer(
        &mut s,
        Op::Servers,
        json!({"data":[{"name":"test","environmentId":"two","authStatus":"oAuth"}]}),
    );
    let mut rt = runtime(s);
    rt.click("hub-server-1");
    rt.click("hub-login");
    assert_eq!(
        next(&requests, "mcpServer/oauth/login"),
        json!({"name":"test","threadId":"thread","environmentId":"two"})
    );
    answer(
        &mut rt.state,
        Op::Login,
        json!({"loginId":"new","authorizationUrl":"https://example.org"}),
    );
    let event = |id: &str| json!({"threadId":"thread","name":"test","loginId":id,"success":true});
    notify(
        &mut rt.state,
        "mcpServer/oauthLogin/completed",
        &event("old"),
    );
    assert!(requests.try_recv().is_err());
    notify(
        &mut rt.state,
        "mcpServer/oauthLogin/completed",
        &event("new"),
    );
    next(&requests, "config/mcpServer/reload");
}

#[test]
fn search_replaces_stale_details_and_toggle_only_writes_the_quoted_plugin_id() {
    let (mut s, requests) = connected();
    s.open_plugins();
    next(&requests, "config/read");
    next(&requests, "plugin/list");
    next(&requests, "plugin/installed");
    answer(&mut s, Op::Config, config("base"));
    let local = std::env::current_dir().unwrap().join("market.json");
    answer(
        &mut s,
        Op::Catalog,
        json!({"marketplaces":[{"name":"local","path":local,"plugins":[{"name":"old"}]}]}),
    );
    let mut rt = runtime(s);
    rt.click("hub-plugin-0");
    let old = pending(&rt.state, Op::Plugin);
    assert_eq!(
        next(&requests, "plugin/read"),
        json!({"marketplacePath":local,"pluginName":"old"})
    );
    rt.click("hub-plugin-query");
    rt.paste("tools");
    rt.frame(0.02);
    rt.key(rune::Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(next(&requests, "plugin/search")["searchTerm"], "tools");
    let plugin =
        json!({"id":"tools@market.example","name":"tools","installed":true,"enabled":true});
    answer(
        &mut rt.state,
        Op::Search,
        json!({"data":[{"marketplaceName":"remote","plugin":plugin}]}),
    );
    rt.click("hub-plugin-0");
    assert_eq!(
        next(&requests, "plugin/read"),
        json!({"remoteMarketplaceName":"remote","pluginName":"tools"})
    );
    answer(
        &mut rt.state,
        Op::Plugin,
        json!({"plugin":{"summary":plugin}}),
    );
    response(
        &mut rt.state,
        old,
        &json!({"plugin":{"summary":{"name":"old"}}}),
    );
    rt.click("hub-toggle-plugin");
    let write = next(&requests, "config/batchWrite");
    assert_eq!(write["expectedVersion"], "base");
    assert_eq!(
        write["edits"],
        json!([{"keyPath":"plugins.\"tools@market.example\".enabled","value":false,"mergeStrategy":"replace"}])
    );
}

#[test]
fn skills_use_paths_and_memory_reset_needs_explicit_confirmation() {
    let (mut s, requests) = connected();
    s.sessions[ChatId(0)].meta.thread = Some("saved".into());
    open(&mut s, Tab::Skills);
    let path = s.current().workspace.project.join("SKILL.md");
    next(&requests, "skills/list");
    answer(
        &mut s,
        Op::Skills,
        json!({"data":[{"skills":[{"name":"test","path":path,"enabled":true,"scope":"repo"}]}]}),
    );
    let mut rt = runtime(s);
    rt.click("hub-skill-0");
    assert_eq!(next(&requests, "fs/readFile")["path"], json!(path));
    answer(&mut rt.state, Op::File, json!({"dataBase64":"aGVsbG8="}));
    rt.click("hub-toggle-skill");
    assert_eq!(
        next(&requests, "skills/config/write"),
        json!({"path":path,"enabled":false})
    );
    rt.click("hub-memory");
    next(&requests, "memory/status");
    let resume = requests.try_recv().unwrap();
    assert_eq!(resume["method"], "thread/resume");
    assert_eq!(resume["params"]["threadId"], "saved");
    answer(
        &mut rt.state,
        Op::ToggleSkill,
        json!({"effectiveEnabled":false}),
    );
    rt.state
        .receive(json!({"id":resume["id"], "result":{"thread":{"id":"saved"}}}))
        .unwrap();
    assert_eq!(next(&requests, "thread/memory/read")["threadId"], "saved");
    rt.click("hub-memory-off");
    assert_eq!(
        next(&requests, "thread/memoryMode/set"),
        json!({"threadId":"saved","mode":"disabled"})
    );
    answer(&mut rt.state, Op::Mode(false), json!({}));
    next(&requests, "memory/status");
    next(&requests, "thread/memory/read");
    rt.click("hub-reset");
    rt.click("hub-cancel");
    assert!(requests.try_recv().is_err());
    rt.click("hub-reset");
    rt.click("hub-confirm");
    next(&requests, "memory/reset");
}

#[test]
fn memory_summary_populates_thread_mode_and_market_removal_confirms() {
    let (mut s, requests) = connected();
    s.sessions[ChatId(0)].meta.thread = Some("mem-thread".into());
    s.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Subscribed;
    open(&mut s, Tab::Memory);
    next(&requests, "memory/status");
    assert_eq!(next(&requests, "thread/memory/read")["threadId"], "mem-thread");
    answer(
        &mut s,
        Op::Summary,
        json!({"summary": "Remembered architecture details"}),
    );
    let mut rt = runtime(s);
    rt.frame(0.);
    // Active mode is enabled because a non-empty summary was returned.
    rt.click("hub-memory-on");
    assert!(requests.try_recv().is_err());

    // Explicit disabled mode from server overrides summary inference.
    open(&mut rt.state, Tab::Memory);
    next(&requests, "memory/status");
    next(&requests, "thread/memory/read");
    answer(
        &mut rt.state,
        Op::Summary,
        json!({"summary": null, "mode": "disabled"}),
    );
    rt.frame(0.);
    rt.click("hub-memory-off");
    assert!(requests.try_recv().is_err());

    // Marketplace removal requires confirmation.
    rt.click("hub-plugins");
    next(&requests, "config/read");
    next(&requests, "plugin/list");
    next(&requests, "plugin/installed");
    let local = std::env::current_dir().unwrap().join("local-market.json");
    answer(
        &mut rt.state,
        Op::Catalog,
        json!({"marketplaces": [{"name": "local", "path": local, "plugins": []}]}),
    );
    rt.click("hub-manage");
    rt.click("hub-remove-market-0");
    assert!(requests.try_recv().is_err());
    rt.click("hub-confirm");
    assert_eq!(
        next(&requests, "marketplace/remove"),
        json!({"marketplaceName": "local"})
    );
}
