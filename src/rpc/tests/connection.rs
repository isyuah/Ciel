use super::*;

#[test]
fn metadata_refresh_keeps_local_draft_and_rejects_stale_pages() {
    let (mut s, _) = connected();
    s.sessions[ChatId(0)].input.draft.text.insert("editing");
    s.register(&json!({"id":"thread","updatedAt":9,"recencyAt":12,"projectId":"p","section":{"id":"x"},"name":"new","preview":"body","status":{"type":"active"},"gitInfo":{"branch":"main"},"parentThreadId":"parent"}));
    s.register(&json!({"id":"thread","updatedAt":8,"name":"old"}));
    let c = s.current();
    assert_eq!(
        (
            &*c.meta.name,
            &*c.meta.preview,
            &*c.workspace.branch,
            &*c.meta.status,
            c.meta.updated
        ),
        ("new", "body", "main", "active", 12)
    );
    assert_eq!(
        (
            &c.workspace.section["id"],
            c.workspace.project_id.as_deref(),
            c.meta.parent.as_deref()
        ),
        (&json!("x"), Some("p"), Some("parent"))
    );
    assert_eq!(c.input.draft.text.text, "editing");
}
#[test]
fn wake_probes_once_and_a_reply_cancels_restart() {
    let (mut s, requests) = connected();
    let now = SystemTime::now();
    let mut tx = Tx::default();
    s.health(now, &mut tx);
    let wake = now + Duration::from_secs(3600);
    s.health(wake, &mut tx);
    s.health(wake, &mut tx);
    let call = requests.try_recv().unwrap();
    assert_eq!(call["method"], "thread/loaded/list");
    assert!(requests.try_recv().is_err());
    s.receive(json!({"id":call["id"],"result":{"data":[]}}))
        .unwrap();
    assert!(!s.health(wake + Duration::from_secs(14), &mut tx));
    assert!(s.rpc.probe.is_none());
}
#[test]
fn subscription_timeout_unblocks_reopening_and_ignores_the_late_reply() {
    let (mut s, requests) = connected();
    let mut tx = Tx::default();
    let id = ChatId(0);
    s.register(&json!({"id":"other"}));
    let other = s.sessions.threads["other"];
    s.sessions[other].history.loaded = true;
    s.select(other, &mut tx);
    s.release_subscription(id);
    let release = requests.try_recv().unwrap();
    assert_eq!(release["method"], "thread/unsubscribe");
    s.select(id, &mut tx);
    let page = requests.try_recv().unwrap();
    s.receive(json!({"id":page["id"],"result":{"data":[]}}))
        .unwrap();
    send(&mut s, "waiting", SendMode::Queue);
    let now = SystemTime::now();
    s.rpc.next_check = Some(now);
    s.rpc
        .pending
        .get_mut(&release["id"].as_u64().unwrap())
        .unwrap()
        .1 -= Duration::from_secs(60);
    assert!(s.health(now, &mut tx));
    let resume = requests.try_recv().unwrap();
    assert_eq!(resume["method"], "thread/resume");
    assert_eq!(requests.try_recv().unwrap()["method"], "thread/loaded/list");
    s.receive(json!({"id":resume["id"],"result":{"thread":{"id":"thread"}}}))
        .unwrap();
    assert_eq!(requests.try_recv().unwrap()["method"], "turn/start");
    s.receive(json!({"id":release["id"],"result":{"status":"unsubscribed"}}))
        .unwrap();
    assert!(s.current().session.subscribed());
    assert!(requests.try_recv().is_err());
}

#[test]
fn rollout_usage_recovers_for_unloaded_thread_without_resuming_and_refreshes_on_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout.jsonl");
    let line = |total: u64, window: u64| {
        json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "last_token_usage": {
                        "input_tokens": total,
                        "cached_input_tokens": total / 2,
                        "output_tokens": 0,
                        "total_tokens": total
                    },
                    "model_context_window": window
                }
            }
        })
        .to_string()
    };
    std::fs::write(&path, format!("{}\n", line(42000, 272000))).unwrap();

    let (mut state, requests) = connected();
    let (wake, ready) = std::sync::mpsc::channel();
    state.waker = Some(std::sync::Arc::new(move || {
        let _ = wake.send(());
    }));
    state.register(&json!({
        "id": "history-thread",
        "cwd": ".",
        "path": path.to_string_lossy(),
        "updatedAt": 100
    }));
    let id = state.sessions.threads["history-thread"];
    let mut tx = Tx::default();
    state.select(id, &mut tx);
    // Should only request turns, never thread/resume.
    let req = requests.try_recv().unwrap();
    assert_eq!(req["method"], "thread/turns/list");
    assert!(requests.try_recv().is_err());

    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(state.poll_server(&mut tx));
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().last.total,
        Some(42000)
    );
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().context_window,
        Some(272000)
    );
    assert!(state.sessions[id].runtime.usage_loaded);

    // External client appends a newer turn and bumps updatedAt -> refreshes rollout usage.
    std::fs::write(&path, format!("{}\n", line(98000, 875900))).unwrap();
    state.register(&json!({
        "id": "history-thread",
        "cwd": ".",
        "path": path.to_string_lossy(),
        "updatedAt": 200
    }));
    assert!(!state.sessions[id].runtime.usage_loaded);
    state.ensure_usage();
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(state.poll_server(&mut tx));
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().last.total,
        Some(98000)
    );
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().context_window,
        Some(875900)
    );
}
