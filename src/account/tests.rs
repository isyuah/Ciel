use super::*;
use crate::test_support::take;
use std::sync::mpsc::Receiver;

fn connected() -> (State, Receiver<Value>) {
    let (mut state, requests) = crate::test_support::connected();
    state.account.now = 1_800_000_000;
    (state, requests)
}
fn request(state: &State, op: Op) -> Request {
    Request {
        op,
        serial: state.account.pending[&op].serial,
    }
}
fn reply(s: &mut State, op: Op, result: &Value) {
    let req = request(s, op);
    response(s, req, result);
}
fn profile() -> Value {
    json!({"account":{"type":"chatgpt","email":"safe@example.com","planType":"plus","workspaceName":"Studio"},"userId":"u1","requiresOpenaiAuth":false,"workspaceRouting":{"chatgptAccountId":"workspace-1","backendOrigin":"https://example.invalid","accountRoutingOverride":"NO_CONSTRAINT"}})
}
fn quota() -> Value {
    json!({"ordinaryUsageAllowed":true,"accountId":"workspace-1","rateLimits":{
        "limitId":"codex","limitName":"Codex","normalModelSlug":"gpt","primary":{"usedPercent":40,"windowDurationMins":300,"resetsAt":1800001200},
        "secondary":{"usedPercent":75,"windowDurationMins":10080,"resetsAt":1800500000},
        "credits":{"hasCredits":true,"unlimited":false,"balance":"12.50"},"individualLimit":null,
        "spendControlReached":false,"rateLimitReachedType":null,"planType":"plus"},
        "rateLimitsByLimitId":null,"rateLimitResetCredits":{"availableCount":1,"credits":null},"rateLimitUpsell":null})
}

#[test]
fn readiness_loads_profile_limits_usage_and_workspace_messages() {
    let (mut s, requests) = connected();
    ready(&mut s);
    let read = take(&requests, "account/read");
    assert_eq!(read["params"], json!({"refreshToken":false}));
    take(&requests, "accountSession/list");
    reply(&mut s, Op::Read, &profile());
    let limits = take(&requests, "account/rateLimits/read");
    assert_eq!(limits["params"], json!({}));
    take(&requests, "account/usage/read");
    take(&requests, "account/workspaceMessages/read");
    reply(&mut s, Op::Limits, &quota());
    assert_eq!(
        s.account.quota.as_ref().unwrap().buckets["codex"]
            .primary
            .as_ref()
            .unwrap()
            .remaining(),
        60.
    );
    reply(
        &mut s,
        Op::Usage,
        &json!({"summary":{"lifetimeTokens":12345,"peakDailyTokens":800,"currentStreakDays":4,"longestRunningTurnSec":61,"longestStreakDays":9},"dailyUsageBuckets":[{"startDate":"2026-12-28","tokens":425}]}),
    );
    reply(
        &mut s,
        Op::Messages,
        &json!({"featureEnabled":true,"gateway":null,"messages":[{"messageId":"old","messageType":"headline","messageBody":"archived","createdAt":7,"archivedAt":8},{"messageId":"new","messageType":"announcement","messageBody":"read only notice","createdAt":9,"archivedAt":null}]}),
    );
    assert_eq!(s.account.messages.as_ref().unwrap().messages.len(), 1);
    assert!(view::account_summary(&s).who.contains("safe@example.com"));
}

#[test]
fn sparse_quota_notification_preserves_windows_and_credits() {
    let (mut s, _) = connected();
    s.account.profile = Some(decode(&profile()).unwrap());
    s.account.replace_quota(&quota()).unwrap();
    let update = json!({"limitId":"codex","primary":{"usedPercent":97,"windowDurationMins":null,"resetsAt":null},"secondary":null,"credits":{"hasCredits":true,"unlimited":false,"balance":null},"individualLimit":null,"normalModelSlug":null,"planType":null,"rateLimitReachedType":null,"spendControlReached":null});
    notify(
        &mut s,
        "account/rateLimits/updated",
        &json!({"rateLimits": update}),
    );
    let bucket = &s.account.quota.as_ref().unwrap().buckets["codex"];
    assert_eq!(
        bucket.primary.as_ref().unwrap().window_duration_mins,
        Some(300)
    );
    assert_eq!(
        bucket.primary.as_ref().unwrap().resets_at,
        Some(1_800_001_200.)
    );
    assert_eq!(bucket.secondary.as_ref().unwrap().remaining(), 25.);
    assert_eq!(
        bucket.credits.as_ref().unwrap().balance.as_deref(),
        Some("12.50")
    );
    assert!(bucket.primary.as_ref().unwrap().remaining() < 10.);
}

#[test]
fn switching_workspaces_discards_old_account_data_and_late_responses() {
    let (mut s, requests) = connected();
    ready(&mut s);
    reply(&mut s, Op::Read, &profile());
    let previous_limits = request(&s, Op::Limits);
    let previous_messages = request(&s, Op::Messages);
    let previous_sessions = request(&s, Op::Sessions);
    requests.try_iter().for_each(drop);
    login::switch(&mut s, "saved", "workspace-2");
    let switch = take(&requests, "accountSession/switch");
    assert_eq!(
        switch["params"],
        json!({
            "sessionId": "saved", "accountId": "workspace-2", "allowBrowserLogin": true
        })
    );
    reply(
        &mut s,
        Op::Switch,
        &json!({
            "supportsChatgptAccountSwitching": true, "activeSessionId": "saved",
            "sessions": [{
                "sessionId": "saved", "isActive": true, "selectedWorkspaceAccountId": "workspace-2",
                "workspaces": [{"accountId": "workspace-2", "isDeactivated": false, "canAccessWithSession": true}]
            }]
        }),
    );
    let mut next = profile();
    next["workspaceRouting"] = Value::Null;
    reply(&mut s, Op::Read, &next);
    response(
        &mut s,
        previous_sessions,
        &json!({"supportsChatgptAccountSwitching": true, "sessions": []}),
    );
    response(&mut s, previous_limits, &quota());
    response(
        &mut s,
        previous_messages,
        &json!({"featureEnabled": true, "messages": []}),
    );
    assert_eq!(s.account.active_workspace(), Some("workspace-2"));
    assert!(s.account.messages.is_none() && s.account.quota.is_none());
    reply(&mut s, Op::Limits, &quota());
    assert!(s.account.quota.is_none());
    assert!(s.account.errors.contains_key(&Op::Limits));
}

#[test]
fn switching_with_sso_requires_matching_completion_and_reloads_account() {
    let (mut s, requests) = connected();
    login::switch(&mut s, "other", "workspace-2");
    take(&requests, "accountSession/switch");
    reply(
        &mut s,
        Op::Switch,
        &json!({"loginId":"sso", "authUrl":"https://auth.openai.com/authorize"}),
    );
    notify(
        &mut s,
        "account/login/completed",
        &json!({"loginId":"previous", "success":true}),
    );
    assert!(matches!(s.account.login, Login::Waiting { open: true, .. }));
    assert!(requests.try_recv().is_err());
    notify(
        &mut s,
        "account/login/completed",
        &json!({"loginId":"sso", "success":true}),
    );
    assert!(matches!(s.account.login, Login::Idle));
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
}

#[test]
fn cancel_before_device_login_starts_is_retryable_without_opening_a_browser() {
    let (mut s, requests) = connected();
    login::start(&mut s, Op::Start, json!({"type":"chatgptDeviceCode"}));
    take(&requests, "account/login/start");
    login::cancel(&mut s);
    reply(
        &mut s,
        Op::Start,
        &json!({
            "type":"chatgptDeviceCode", "loginId":"device", "userCode":"one-time",
            "verificationUrl":"https://auth.openai.com/codex/device"
        }),
    );
    assert_eq!(
        take(&requests, "account/login/cancel")["params"],
        json!({"loginId":"device"})
    );
    let cancel = request(&s, Op::Cancel);
    failed(&mut s, cancel, &json!({"message":"one-time"}));
    assert!(!s.notices.toast.as_ref().unwrap().0.contains("one-time"));
    assert!(matches!(
        s.account.login,
        Login::Waiting { open: false, .. }
    ));
    login::cancel(&mut s);
    assert_eq!(
        take(&requests, "account/login/cancel")["params"]["loginId"],
        "device"
    );
    reply(&mut s, Op::Cancel, &json!({"status":"canceled"}));
    assert!(matches!(s.account.login, Login::Idle));
}

#[test]
fn disconnect_invalidates_pending_login_and_drops_the_key_editor() {
    let (mut s, requests) = connected();
    login::start(&mut s, Op::Add, json!({"switchToAddedAccount":true}));
    take(&requests, "accountSession/add");
    let prior = request(&s, Op::Add);
    disconnect(&mut s);
    ready(&mut s);
    response(
        &mut s,
        prior,
        &json!({"loginId":"stale","authUrl":"https://auth.openai.com/"}),
    );
    assert!(matches!(s.account.login, Login::Idle));
    login::edit_key(&mut s, &mut Tx::default());
    assert!(matches!(&s.account.login, Login::Key(input) if input.is_secure()));
    disconnect(&mut s);
    assert!(matches!(s.account.login, Login::Idle));
}

#[test]
fn notifications_during_a_snapshot_cause_one_follow_up_read() {
    let (mut s, requests) = connected();
    ready(&mut s);
    reply(&mut s, Op::Read, &profile());
    requests.try_iter().for_each(drop);
    for _ in 0..3 {
        notify(
            &mut s,
            "account/rateLimits/updated",
            &json!({"rateLimits":quota()["rateLimits"]}),
        );
    }
    assert!(requests.try_recv().is_err());
    reply(&mut s, Op::Limits, &quota());
    assert!(poll(&mut s, &mut Tx::default()));
    take(&requests, "account/rateLimits/read");
    assert!(requests.try_recv().is_err());
}

#[test]
fn working_chats_refresh_only_limits_and_coalesce_parallel_completions() {
    let (mut s, requests) = connected();
    let mut tx = Tx::default();
    let start = Instant::now();
    s.account.profile = Some(decode(&profile()).unwrap());
    load_usage(&mut s, start);
    reply(&mut s, Op::Limits, &quota());
    requests.try_iter().for_each(drop);

    let other = s.sessions.register("background");
    s.sessions[other].turn_state.id = Some("running".into());
    notify(&mut s, "turn/started", &json!({"threadId":"background"}));
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(30), false);
    assert!(requests.try_recv().is_err());
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(60), false);
    take(&requests, "account/rateLimits/read");
    for thread in ["background", "another"] {
        notify(&mut s, "turn/completed", &json!({"threadId":thread}));
    }
    s.sessions[other].turn_state.id = None;
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(65), false);
    assert!(requests.try_recv().is_err());
    reply(&mut s, Op::Limits, &quota());
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(75), false);
    take(&requests, "account/rateLimits/read");
    let mut updated = quota();
    updated["rateLimits"]["primary"]["usedPercent"] = json!(81);
    reply(&mut s, Op::Limits, &updated);
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(150), false);
    assert!(requests.try_recv().is_err());
    let bucket = &s.account.quota.as_ref().unwrap().buckets["codex"];
    assert_eq!(bucket.primary.as_ref().unwrap().remaining(), 19.);
}

#[test]
fn opening_quota_refreshes_stale_data_and_rate_limiting_preserves_the_last_snapshot() {
    let (mut s, requests) = connected();
    let mut tx = Tx::default();
    s.account.profile = Some(decode(&profile()).unwrap());
    let start = Instant::now();
    load_limits(&mut s, start);
    take(&requests, "account/rateLimits/read");
    reply(&mut s, Op::Limits, &quota());
    s.menu = Some(crate::Menu::User);
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(20), false);
    take(&requests, "account/rateLimits/read");
    let req = request(&s, Op::Limits);
    failed(&mut s, req, &json!({"code":429}));
    assert!(s.account.quota.is_some());
    notify(&mut s, "turn/completed", &json!({}));
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(100), false);
    assert!(requests.try_recv().is_err());
    poll_usage(&mut s, &mut tx, start + Duration::from_secs(321), false);
    take(&requests, "account/rateLimits/read");
    assert!(requests.try_recv().is_err());
}

#[test]
fn timed_out_request_cannot_overwrite_a_later_retry() {
    let (mut s, _requests) = connected();
    ready(&mut s);
    let old = request(&s, Op::Read);
    s.account.pending.get_mut(&Op::Read).unwrap().since -= Duration::from_secs(46);
    assert!(poll(&mut s, &mut Tx::default()));
    assert!(s.account.errors.contains_key(&Op::Read));
    refresh(&mut s, true);
    reply(
        &mut s,
        Op::Read,
        &json!({"account":null,"requiresOpenaiAuth":true}),
    );
    response(&mut s, old, &profile());
    assert!(s.account.profile.as_ref().unwrap().account.is_none());
    assert!(!s.account.errors.contains_key(&Op::Read));
}

#[test]
fn expired_authorization_requests_cancellation_only_once() {
    let (mut s, requests) = connected();
    login::start(&mut s, Op::Add, json!({"switchToAddedAccount":true}));
    take(&requests, "accountSession/add");
    reply(
        &mut s,
        Op::Add,
        &json!({"loginId":"new", "authUrl":"https://auth.openai.com/authorize"}),
    );
    let Login::Waiting { since, .. } = &mut s.account.login else {
        panic!("missing authorization")
    };
    *since -= Duration::from_secs(901);
    let mut tx = Tx::default();
    assert!(poll(&mut s, &mut tx));
    poll(&mut s, &mut tx);
    assert_eq!(
        take(&requests, "account/login/cancel")["params"],
        json!({"loginId":"new"})
    );
    assert!(requests.try_recv().is_err());
    reply(&mut s, Op::Cancel, &json!({"status":"notFound"}));
    take(&requests, "account/read");
    assert!(matches!(s.account.login, Login::Idle));
}

#[test]
fn logout_and_account_updates_clear_cached_workspace_data() {
    let (mut s, requests) = connected();
    ready(&mut s);
    reply(&mut s, Op::Read, &profile());
    reply(&mut s, Op::Limits, &quota());
    reply(
        &mut s,
        Op::Messages,
        &json!({"featureEnabled":true,"gateway":{"scopeId":"w","dismissedMessageId":"old"},"messages":[
            {"messageId":"old","messageType":"headline","messageBody":"acknowledged"},
            {"messageId":"new","messageType":"announcement","messageBody":"active"}
        ]}),
    );
    let messages = &s.account.messages.as_ref().unwrap().messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].message_id, "new");
    requests.try_iter().for_each(drop);
    login::start(&mut s, Op::Logout, Value::Null);
    assert!(take(&requests, "account/logout")["params"].is_null());
    notify(
        &mut s,
        "account/updated",
        &json!({"authMode":null,"planType":null,"reason":null}),
    );
    assert!(s.account.messages.is_none() && s.account.quota.is_none());
    reply(&mut s, Op::Logout, &json!({}));
    reply(
        &mut s,
        Op::Read,
        &json!({"account":null,"requiresOpenaiAuth":true}),
    );
    assert!(!s.account.busy());
    assert!(!view::account_summary(&s).who.contains("safe@example.com"));
}

#[test]
fn key_is_discarded_on_submit_and_errors_are_redacted() {
    let (mut s, requests) = connected();
    let marker = format!("input-{}", s.account.now);
    s.account.login = Login::Key(Box::new(rune::TextEdit::new(marker.clone()).secure()));
    login::submit_key(&mut s);
    assert!(matches!(s.account.login, Login::Idle));
    let sent = take(&requests, "account/login/start");
    assert!(sent["params"]["type"] == "apiKey" && sent["params"]["apiKey"] == marker);
    let req = request(&s, Op::Start);
    failed(&mut s, req, &json!({"code":401,"message":marker}));
    assert!(s.account.errors.values().all(|e| !e.contains(&marker)));
    assert!(!s.notices.toast.as_ref().unwrap().0.contains(&marker));
    assert!(!s.rpc.logs().contains(&marker));
}

#[test]
fn browser_urls_are_restricted_to_official_https_hosts() {
    for url in [
        "https://auth.openai.com/authorize",
        "https://chatgpt.com/auth",
    ] {
        assert!(login::official(url), "{url}");
    }
    for url in [
        "http://auth.openai.com/authorize",
        "https://openai.com.evil.test/",
        "https://user@openai.com/",
        "https://openai.com@evil.test/",
    ] {
        assert!(!login::official(url), "{url}");
    }
}

#[test]
fn login_completion_can_arrive_before_the_browser_start_response() {
    let (mut s, requests) = connected();
    login::start(&mut s, Op::Start, json!({"type":"chatgpt"}));
    take(&requests, "account/login/start");
    notify(
        &mut s,
        "account/login/completed",
        &json!({"loginId":"login-1","success":true,"error":null,"onboardingEntrypoint":null}),
    );
    let req = request(&s, Op::Start);
    response(
        &mut s,
        req,
        &json!({"type":"chatgpt","loginId":"login-1","authUrl":"https://auth.openai.com/authorize"}),
    );
    assert!(matches!(s.account.login, Login::Idle));
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
}

#[test]
fn external_provider_with_active_local_session_loads_quota_and_usage() {
    let (mut s, requests) = connected();
    s.config.values = json!({"model_provider": "magpie"});
    ready(&mut s);
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
    reply(
        &mut s,
        Op::Read,
        &json!({"account": null, "requiresOpenaiAuth": false, "workspaceRouting": null}),
    );
    assert!(requests.try_recv().is_err());
    reply(
        &mut s,
        Op::Sessions,
        &json!({
            "supportsChatgptAccountSwitching": false,
            "activeSessionId": "s1",
            "sessions": [{
                "sessionId": "s1",
                "email": "isyuah@gmail.com",
                "isActive": true,
                "selectedWorkspaceAccountId": "workspace-1",
                "workspaces": [{"accountId": "workspace-1", "isDeactivated": false}]
            }]
        }),
    );
    take(&requests, "account/rateLimits/read");
    take(&requests, "account/usage/read");
    take(&requests, "account/workspaceMessages/read");
    reply(&mut s, Op::Limits, &quota());
    assert!(view::account_summary(&s).who.contains("isyuah@gmail.com"));
    assert!(view::account_summary(&s).plan.unwrap().0.contains("Plus"));
}

#[test]
fn logout_requires_inline_confirmation_before_sending_rpc() {
    let (mut s, requests) = connected();
    ready(&mut s);
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
    reply(&mut s, Op::Read, &profile());
    requests.try_iter().for_each(drop);

    let mut rt = rune::Runtime::new(
        s,
        |s, _| rune::col().w_full().h_full().child(view(s)),
        (760., 680.),
        rune::Env::new(true, 1.),
    );
    rt.frame(0.);
    assert!(rt.find("account-logout").is_some());
    assert!(rt.find("account-logout-confirm").is_none());

    rt.click("account-logout");
    assert!(rt.state.account.confirm_logout);
    assert!(requests.try_recv().is_err());
    assert!(rt.find("account-logout-confirm").is_some());

    rt.click("account-logout-cancel");
    assert!(!rt.state.account.confirm_logout);
    assert!(requests.try_recv().is_err());
    assert!(rt.find("account-logout").is_some());

    rt.click("account-logout");
    rt.click("account-logout-confirm");
    assert!(!rt.state.account.confirm_logout);
    assert!(take(&requests, "account/logout")["params"].is_null());
}

#[test]
fn needs_login_respects_loading_and_external_provider_state() {
    let (mut s, requests) = connected();
    assert!(!s.account.needs_login(&s.config));

    ready(&mut s);
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
    reply(
        &mut s,
        Op::Read,
        &json!({"account": null, "requiresOpenaiAuth": true}),
    );
    // Sessions still pending
    assert!(!s.account.needs_login(&s.config));

    reply(
        &mut s,
        Op::Sessions,
        &json!({"supportsChatgptAccountSwitching": false, "sessions": []}),
    );
    assert!(s.account.needs_login(&s.config));

    // External provider with requiresOpenaiAuth = false does not require login.
    s.config.values = json!({"model_provider": "magpie"});
    ready(&mut s);
    take(&requests, "account/read");
    take(&requests, "accountSession/list");
    reply(
        &mut s,
        Op::Read,
        &json!({"account": null, "requiresOpenaiAuth": false}),
    );
    reply(
        &mut s,
        Op::Sessions,
        &json!({"supportsChatgptAccountSwitching": false, "sessions": []}),
    );
    assert!(!s.account.needs_login(&s.config));
}
