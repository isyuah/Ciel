use super::*;
use rune::{Env, Key, Runtime};
use std::{
    thread,
    time::{Duration, Instant},
};

#[test]
fn mounted_page_keeps_last_good_frame_and_updates_in_place() {
    let mut page = Tab::default();
    let (wake, ready) = std::sync::mpsc::channel();
    page.decoding
        .set_waker(Arc::new(move || wake.send(()).unwrap()));
    let present = |page: &mut Tab, bytes| {
        page.next_frame = Some(bytes);
        page.decode();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        page.decode();
    };
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    present(&mut page, rune::encode_png_rgba8(1, 1, &red).unwrap());
    let mounted = page.frame.clone().unwrap();
    present(&mut page, vec![0xff, 0xd8]);
    assert_eq!(mounted.rgba(), red);
    present(&mut page, rune::encode_png_rgba8(1, 1, &blue).unwrap());
    assert_eq!(mounted.rgba(), blue);
}

#[test]
fn routes_local_development_urls() {
    assert_eq!(
        address::detected("Local: http://localhost:5173/").as_deref(),
        Some("http://localhost:5173/")
    );
    assert!(address::detected("https://localhost.example.org").is_none());
    assert!(address::detected("version 127.0.0.10").is_none());
    assert_eq!(
        address::detected("[::1]:8080").as_deref(),
        Some("http://[::1]:8080/")
    );
    assert_eq!(
        address::detected("http://[::1]").as_deref(),
        Some("http://[::1]/")
    );
    assert_eq!(
        address::detected("0.0.0.0:80").as_deref(),
        Some("http://127.0.0.1/")
    );
    assert_eq!(
        address::detected("Listening at 0.0.0.0:8080").as_deref(),
        Some("http://127.0.0.1:8080/")
    );
    let mut state = State::new();
    for url in [
        "https://dev.localhost:3000",
        "http://[::1]:1234/",
        "http://127.0.0.1:9999",
    ] {
        assert!(handles(&state, url));
    }
    assert!(!handles(&state, "https://example.com/"));
    state.prefs.browser.web = true;
    state.prefs.browser.local = false;
    assert!(!handles(&state, "http://localhost:3000"));
    assert!(handles(&state, "https://example.com/"));
    state.prefs.browser.enabled = false;
    assert!(!handles(&state, "https://example.com/"));
    assert!(address::parse("javascript:alert(1)").is_none());
    assert!(address::parse("file:///C:/example.txt").is_none());
    #[cfg(windows)]
    assert!(address::parse("C:/example.txt").is_none());
    assert_eq!(
        address::parse("localhost:4000").as_deref(),
        Some("http://localhost:4000/")
    );
}

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
}
#[track_caller]
fn wait(rt: &mut Runtime<State>, until: impl Fn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs(22);
    while !until(&rt.state) {
        rt.update_if(crate::workbench::poll);
        rt.frame(0.016);
        if let Some(error) = rt
            .state
            .workbench
            .browser
            .tabs
            .values()
            .find_map(|t| t.error.clone())
        {
            rt.state.workbench.browser.shutdown();
            panic!("{error}");
        }
        if Instant::now() > end {
            rt.state.workbench.browser.shutdown();
            panic!("browser timed out at {}", std::panic::Location::caller());
        }
        thread::sleep(Duration::from_millis(8));
    }
    settle(rt);
}
fn request(rt: &mut Runtime<State>, name: &str, args: &[&str]) -> Value {
    let name = name.to_owned();
    let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let client = thread::spawn(move || agent::request(&name, &args));
    wait(rt, |_| client.is_finished());
    serde_json::from_slice(&client.join().unwrap().unwrap()).unwrap()
}
fn command(rt: &mut Runtime<State>, name: &str, args: &[&str]) -> Value {
    let result = request(rt, name, args);
    if let Some(error) = result.get("error") {
        rt.state.workbench.browser.shutdown();
        panic!("{error}");
    }
    result
}
fn authorize(rt: &mut Runtime<State>) -> String {
    let s = &mut rt.state;
    let id = s.sessions.active;
    s.sessions[id].session.browser = Some(agent::Mode::Allow);
    s.bind_thread(id, "browser-test".into());
    let mut params = json!({});
    agent::configure(s, id, &mut params);
    s.sessions[id].turn_state.id = Some("test-turn".into());
    params["additionalContext"]["ciel.browser"]["value"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .find(|s| s.starts_with("ciel-web-"))
        .unwrap()
        .into()
}
#[test]
fn rpc_disconnect_keeps_browser_tabs_renderable_and_revokes_commands() {
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    let _transport = crate::test_support::connect(&mut rt.state);
    rt.frame(0.);
    authorize(&mut rt);
    rt.update(new_tab);
    let id = reader::active(&rt.state).unwrap();
    rt.update(|s, _| s.disconnect(std::io::Error::other("test disconnect")));
    settle(&mut rt);
    assert!(rt.state.workbench.browser.bridges.is_empty());
    assert_eq!(reader::active(&rt.state), Some(id));
    assert!(rt.find("web-address").is_some());
}

#[test]
fn browser_commands_require_consent_for_each_chat_and_clear_context_on_ack() {
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    rt.frame(0.);
    let id = rt.state.sessions.active;
    let mut params = json!({});
    agent::configure(&mut rt.state, id, &mut params);
    assert_eq!(params, json!({}));
    let name = authorize(&mut rt);
    assert!(rt.state.workbench.browser.bridges.contains_key(&id));
    rt.click("toggle-browser");
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("web-address"));
    let tab_id = reader::active(&rt.state).unwrap();
    tab(&mut rt.state, tab_id)
        .issues
        .push_back("only first".into());
    let other = rt.state.sessions.register("other");
    rt.state.sessions.active = other;
    assert_eq!(settings::mode(&rt.state, other), agent::Mode::Off);
    rt.update(new_tab);
    assert_eq!(command(&mut rt, &name, &["errors"]), json!(["only first"]));
    rt.state.sessions.active = id;
    rt.update(|_, _| {});
    settle(&mut rt);
    rt.click("browser-mode");
    settle(&mut rt);
    rt.click_by_role("button", "关闭");
    settle(&mut rt);
    assert!(rt.state.workbench.browser.bridges.is_empty());
    agent::accepted(&mut rt.state, id);
    agent::configure(&mut rt.state, id, &mut params);
    assert_eq!(params["additionalContext"], json!({}));
    agent::accepted(&mut rt.state, id);
    let mut next = json!({});
    agent::configure(&mut rt.state, id, &mut next);
    assert_eq!(next, json!({}));
    if let Ok(data) = agent::request(&name, &["read".into()]) {
        assert!(
            serde_json::from_slice::<Value>(&data)
                .unwrap()
                .get("error")
                .is_some()
        );
    }
}

#[test]
fn browser_mode_is_bound_on_send_and_revoked_when_the_turn_finishes() {
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    let transport = crate::test_support::connect(&mut rt.state);
    let id = rt.state.sessions.active;
    rt.frame(0.);
    rt.click("browser-mode");
    settle(&mut rt);
    rt.click_by_role("button", "操作并主动验证");
    settle(&mut rt);
    rt.click("browser-mode");
    settle(&mut rt);
    rt.click_by_role("button", "保存为项目默认设置");
    settle(&mut rt);
    assert_eq!(settings::mode(&rt.state, id), agent::Mode::Verify);
    let s = &mut rt.state;
    s.bind_thread(id, "mode-test".into());
    s.sessions[id].session.subscription = crate::chat::Subscription::Subscribed;
    s.sessions[id].session.generative = Some(s.prefs.generative);
    s.sessions[id].input.draft.text.insert("验证");
    s.submit(crate::chat::SendMode::Queue, &mut Tx::default());
    let request = transport
        .try_iter()
        .find(|r| r["method"] == "turn/start")
        .unwrap();
    let instruction = request["params"]["additionalContext"]["ciel.browser"]["value"]
        .as_str()
        .unwrap();
    assert!(instruction.contains("proactively verify"));
    assert!(s.workbench.browser.bridges.contains_key(&id));
    s.receive(json!({"id":request["id"],"result":{"turn":{"id":"mode"}}}))
        .unwrap();
    s.receive(json!({
        "method": "turn/completed",
        "params": {"threadId":"mode-test", "turn":{"id":"mode", "status":"completed"}}
    }))
    .unwrap();
    assert!(s.workbench.browser.bridges.is_empty());
    rt.update(|s, _| {
        s.settings = true;
        s.panel.tab = crate::config::Tab::Browser;
    });
    settle(&mut rt);
    rt.click("browser-enabled");
    settle(&mut rt);
    assert_eq!(settings::mode(&rt.state, id), agent::Mode::Off);
    assert!(!rt.state.prefs.browser.enabled);
}

#[test]
fn browser_errors_translate_cdp_codes_and_issues_panel_can_clear() {
    let (summary, raw) = view::friendly_error("页面加载失败，net::ERR_CONNECTION_REFUSED");
    assert!(summary.contains("无法连接到服务器"));
    assert!(raw.is_some());

    let (summary, raw) = view::friendly_error("页面加载失败，net::ERR_NAME_NOT_RESOLVED");
    assert!(summary.contains("域名"));
    assert!(raw.is_some());

    let (summary, raw) = view::friendly_error("请输入有效网址");
    assert_eq!(summary, "请输入有效网址");
    assert!(raw.is_none());

    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    rt.frame(0.);
    rt.update(new_tab);
    settle(&mut rt);
    let tab_id = reader::active(&rt.state).unwrap();
    let page = tab(&mut rt.state, tab_id);
    page.url = "http://localhost:5173/".into();
    page.issues.push_back("TypeError: boom".into());
    settle(&mut rt);

    rt.click("web-errors");
    settle(&mut rt);
    assert!(rt.find("web-issues").is_some());
    assert!(rt.find("web-issues-clear").is_some());
    rt.click("web-issues-clear");
    settle(&mut rt);
    assert!(rt.state.workbench.browser.tabs[&tab_id].issues.is_empty());
    assert!(rt.find("web-issues").is_none());

    tab(&mut rt.state, tab_id).error = Some("页面加载失败，net::ERR_TIMED_OUT".into());
    settle(&mut rt);
    assert!(rt.find("browser-error").is_some());
    assert!(rt.find("web-retry").is_some());
    assert!(rt.find("web-error-detail").is_none());
    rt.click("web-error-toggle");
    settle(&mut rt);
    assert!(rt.find("web-error-detail").is_some());
    rt.update(|s, tx| {
        receive(
            s,
            s.sessions.active,
            tab_id,
            Event::Error("Page.navigate 超时".into()),
            tx,
        )
    });
    settle(&mut rt);
    assert!(rt.find("web-error-detail").is_none());
    assert!(rt.find("web-error-toggle").is_some());
}

#[test]
#[ignore = "Requires Microsoft Edge or Chrome"]
fn restored_page_waits_until_revealed_and_uses_saved_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.html");
    std::fs::write(&path, "<title>saved</title><p>ok</p>").unwrap();
    let mut rt = crate::app().headless_runtime((1100., 740.), Env::new(true, 1.));
    let chat = rt.state.sessions.active;
    let url = rune_url::Url::from_file_path(&path).unwrap().into_string();
    rt.frame(0.);
    rt.update(|s, tx| open_html(s, &path, tx));
    let first = reader::active(&rt.state).unwrap();
    wait(&mut rt, |s| {
        s.workbench.browser.tabs[&first].title == "saved"
    });
    rt.click("web-device");
    rt.click("reader-hide");
    settle(&mut rt);
    let saved = rt.state.workbench.snapshot(chat).unwrap().unwrap();
    drop(rt);

    let mut rt = crate::app().headless_runtime((1100., 740.), Env::new(true, 1.));
    rt.state.workbench.restore(chat, &saved, true).unwrap();
    settle(&mut rt);
    assert!(rt.state.workbench.browser.engines.is_empty());
    rt.click("toggle-browser");
    let page = reader::active(&rt.state).unwrap();
    wait(&mut rt, |s| s.workbench.browser.tabs[&page].frame.is_some());
    let page = &rt.state.workbench.browser.tabs[&page];
    assert_eq!(page.url, url);
    assert_eq!(page.title, "saved");
    assert_eq!(page.viewport(), [390, 844]);
    assert!(rt.state.workbench.browser.bridges.is_empty());
}

#[test]
#[ignore = "Requires Microsoft Edge or Chrome"]
fn local_page_interaction_and_reference() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("预览.html");
    std::fs::write(
        &path,
        r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>本地预览</title>
        <h2>项目清单</h2><p>浏览器测试</p>
        <input placeholder="任务名称" oninput="document.querySelector('p').innerText=this.value">
        <button id="accept" onclick="document.querySelector('p').innerText='已保存'">保存</button>
        <script>console.error('test issue')</script>"#,
    )
    .unwrap();
    let mut rt = crate::app().headless_runtime((1340., 820.), Env::new(true, 1.));
    let _rpc = crate::test_support::connect(&mut rt.state);
    rt.frame(0.);
    rt.update(|s, tx| crate::links::open_local(s, path.clone(), None, tx));
    let id = reader::active(&rt.state).unwrap();
    wait(&mut rt, |s| {
        let t = &s.workbench.browser.tabs[&id];
        t.frame.is_some() && t.title == "本地预览" && !t.issues.is_empty()
    });
    let name = authorize(&mut rt);
    let doc = command(&mut rt, &name, &["read"]);
    assert!(doc["text"].as_str().unwrap().contains("项目清单"));
    let button = &doc["controls"][1];
    let x = button["x"].as_u64().unwrap() as f32;
    let y = button["y"].as_u64().unwrap() as f32;
    rt.click("web-pick");
    settle(&mut rt);
    let (cx, cy) = rt.find("web-page").unwrap();
    let [w, h] = rt.state.workbench.browser.tabs[&id].viewport();
    let scale = rt.state.workbench.browser.tabs[&id].scale();
    let (x, y) = (
        cx + (x - w as f32 / 2.) * scale,
        cy + (y - h as f32 / 2.) * scale,
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    wait(&mut rt, |s| {
        s.workbench.browser.tabs[&id].selection.is_some()
    });
    let selected = rt.state.workbench.browser.tabs[&id]
        .selection
        .as_ref()
        .unwrap();
    assert_eq!(selected.selector, "#accept");
    assert!(selected.png.starts_with(b"\x89PNG"));
    wait(&mut rt, |s| {
        s.workbench.browser.tabs[&id]
            .frame
            .as_ref()
            .is_some_and(|frame| frame.size() == (w, h))
    });
    rt.click("web-quote-element");
    settle(&mut rt);
    let draft = &rt.state.current().input.draft;
    assert!(draft.files.is_empty());
    assert!(
        matches!(draft.user_parts().as_slice(), [crate::items::UserPart::ImageData(bytes)] if bytes.starts_with(b"\x89PNG"))
    );
    assert!(draft.display_text().contains("#accept"));
    let field = &doc["controls"][0];
    let fx = cx + (field["x"].as_u64().unwrap() as f32 - w as f32 / 2.) * scale;
    let fy = cy + (field["y"].as_u64().unwrap() as f32 - h as f32 / 2.) * scale;
    rt.pointer_down(fx, fy);
    rt.pointer_up(fx, fy);
    settle(&mut rt);
    rt.key(Key::Text("新任务".into()).into());
    let typed = command(&mut rt, &name, &["read"]);
    assert!(typed["text"].as_str().unwrap().contains("新任务"));
    command(
        &mut rt,
        &name,
        &[
            "click",
            &typed["tab"].to_string(),
            &typed["version"].to_string(),
            &button["x"].to_string(),
            &button["y"].to_string(),
        ],
    );
    let doc = command(&mut rt, &name, &["read"]);
    assert!(doc["text"].as_str().unwrap().contains("已保存"));
    rt.click("web-screenshot");
    wait(&mut rt, |s| s.viewer.is_some());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    rt.update(|s, tx| reader::open(s, path.clone(), None, tx));
    settle(&mut rt);
    let source = reader::active(&rt.state).unwrap();
    rt.click("file-html");
    settle(&mut rt);
    assert_eq!(reader::active(&rt.state), Some(id));
    rt.click("web-device");
    settle(&mut rt);
    let mobile = command(&mut rt, &name, &["read"]);
    assert_eq!(mobile["viewport"], json!([390, 844]));
    let other = dir.path().join("另一个.html");
    std::fs::write(
        &other,
        "<meta charset=utf-8><title>详情</title><p>另一个页面</p>",
    )
    .unwrap();
    rt.click("web-address");
    rt.key(Key::Command('a').into());
    rt.paste(other.to_str().unwrap());
    rt.key(Key::Enter.into());
    wait(&mut rt, |s| s.workbench.browser.tabs[&id].title == "详情");
    let old = mobile["version"].to_string();
    let stale = request(&mut rt, &name, &["type", &id.to_string(), &old, "过期输入"]);
    assert!(stale["error"].as_str().unwrap().contains("read"));
    rt.click("web-back");
    wait(&mut rt, |s| {
        s.workbench.browser.tabs[&id].title == "本地预览"
    });
    rt.click("web-forward");
    wait(&mut rt, |s| s.workbench.browser.tabs[&id].title == "详情");
    rt.click("web-new");
    settle(&mut rt);
    let second = reader::active(&rt.state).unwrap();
    assert_ne!(id, second);
    rt.paste(path.to_str().unwrap());
    rt.key(Key::Enter.into());
    wait(&mut rt, |s| {
        let page = &s.workbench.browser.tabs[&second];
        page.frame.is_some() && page.title == "本地预览"
    });
    let doc = command(&mut rt, &name, &["read", &second.to_string()]);
    let button = &doc["controls"][1];
    let version = doc["version"].to_string();
    rt.update(|s, tx| reader::select(s, id, tx));
    settle(&mut rt);
    assert!(rt.state.workbench.browser.tabs[&second].frame.is_none());
    command(
        &mut rt,
        &name,
        &[
            "click",
            &second.to_string(),
            &version,
            &button["x"].to_string(),
            &button["y"].to_string(),
        ],
    );
    let saved = command(&mut rt, &name, &["read"]);
    assert!(saved["text"].as_str().unwrap().contains("已保存"));
    assert_eq!(reader::active(&rt.state), Some(id));
    rt.update(|s, tx| reader::select(s, second, tx));
    wait(&mut rt, |s| {
        s.workbench.browser.tabs[&second].frame.is_some()
    });
    rt.click(&format!("file-close-{second}"));
    settle(&mut rt);
    assert_eq!(reader::active(&rt.state), Some(source));
    assert!(request(&mut rt, &name, &["read"])["error"].is_string());
    rt.click(&format!("file-select-{id}"));
    settle(&mut rt);
    assert_eq!(reader::active(&rt.state), Some(id));
    rt.click(&format!("file-close-{id}"));
    settle(&mut rt);
    assert!(rt.state.workbench.browser.engines.is_empty());
    assert!(rt.state.workbench.browser.bridges.is_empty());
    rt.state.workbench.browser.shutdown();
}

#[test]
#[ignore = "Requires Microsoft Edge or Chrome"]
fn agent_opens_local_service_and_user_can_quote_http_errors() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let server = thread::spawn(move || {
        while matches!(
            stopped.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ) {
            let (mut client, _) = match listener.accept() {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                other => other.unwrap(),
            };
            client.set_nonblocking(false).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut headers = BufReader::new(&client).lines();
            let Some(Ok(request)) = headers.next() else {
                continue;
            };
            for line in headers {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let (status, body) = if request.starts_with("GET /broken ") {
                ("404 Not Found", "")
            } else if request.starts_with("GET /popup ") {
                ("200 OK", "<title>popup</title>")
            } else {
                (
                    "200 OK",
                    r#"<title>test</title><a href="/popup" target="_blank">open</a><script>console.warn('warning');console.info('info');fetch('/broken')</script><div style="height:1500px"></div>"#,
                )
            };
            let _ = write!(
                client,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    rt.frame(0.);
    let name = authorize(&mut rt);
    rt.update(|_, _| {});
    settle(&mut rt);
    rt.click("prompt");
    rt.paste("输入前");
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    assert_eq!(rt.state.current().input.draft.display_text(), "输入前");
    let response = command(&mut rt, &name, &["open", &url]);
    assert_eq!(response["ok"], true);
    assert_eq!(response["viewport"], json!([1440, 900]));
    let focus = rt.presented_focus_key().map(str::to_owned);
    rt.paste("继续输入");
    settle(&mut rt);
    let draft = rt.state.current().input.draft.display_text();
    let id = reader::active(&rt.state).unwrap();
    wait(&mut rt, |s| {
        let p = &s.workbench.browser.tabs[&id];
        p.frame.is_some() && p.issues.iter().any(|i| i.contains("HTTP 404"))
    });
    rt.click("web-errors");
    settle(&mut rt);
    rt.click_by_role("button", "引用");
    settle(&mut rt);
    assert!(
        rt.state
            .current()
            .input
            .draft
            .display_text()
            .contains("HTTP 404")
    );
    let tab = &rt.state.workbench.browser.tabs[&id];
    assert!(tab.network.iter().any(|line| line.contains("404")));
    assert!(tab.console.iter().any(|line| line.contains("warning")));
    assert!(tab.console.iter().any(|line| line.contains("info")));
    let before = command(&mut rt, &name, &["read"]);
    assert_eq!(before["viewport"], json!([1440, 900]));
    command(&mut rt, &name, &["viewport", &id.to_string(), "824", "500"]);
    let stale = request(
        &mut rt,
        &name,
        &[
            "click",
            &id.to_string(),
            &before["version"].to_string(),
            "2",
            "2",
        ],
    );
    assert!(stale["error"].is_string());
    for args in [vec!["screenshot"], vec!["screenshot", "--full-page"]] {
        let shot = command(&mut rt, &name, &args);
        assert_eq!(shot["width"], 824);
        if args.len() == 1 {
            assert_eq!(shot["height"], 500);
        } else {
            assert!(shot["height"].as_u64().unwrap() > 1500);
        }
        let path = Path::new(shot["path"].as_str().unwrap());
        assert!(std::fs::read(path).unwrap().starts_with(b"\x89PNG"));
        std::fs::remove_file(path).unwrap();
    }
    let page = command(&mut rt, &name, &["read"]);
    assert_eq!(page["viewport"], json!([824, 500]));
    let link = &page["controls"][0];
    command(
        &mut rt,
        &name,
        &[
            "click",
            &page["tab"].to_string(),
            &page["version"].to_string(),
            &link["x"].to_string(),
            &link["y"].to_string(),
        ],
    );
    wait(&mut rt, |s| {
        s.workbench
            .browser
            .tabs
            .values()
            .any(|p| p.title == "popup" && p.frame.is_some())
    });
    assert_eq!(rt.state.workbench.browser.tabs.len(), 2);
    let popup = reader::active(&rt.state).unwrap();
    assert_ne!(id, popup);
    assert_eq!(command(&mut rt, &name, &["read"])["tab"], id);
    let popup_doc = command(&mut rt, &name, &["read", &popup.to_string()]);
    assert_eq!(popup_doc["title"], "popup");
    assert_eq!(
        command(&mut rt, &name, &["tabs"]).as_array().unwrap().len(),
        2
    );
    rt.update(|s, _| s.disconnect(std::io::Error::other("test disconnect")));
    settle(&mut rt);
    assert!(rt.state.workbench.browser.bridges.is_empty());
    assert_eq!(rt.state.workbench.browser.tabs.len(), 2);
    rt.state.workbench.browser.shutdown();
    drop(stop);
    server.join().unwrap();
    assert_eq!(focus.as_deref(), Some("prompt"));
    assert_eq!(draft, "输入前继续输入");
}
