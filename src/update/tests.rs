use super::*;
#[cfg(not(target_os = "linux"))]
use crate::ChatId;
use crate::app;
use ed25519_dalek::{Signer, SigningKey, pkcs8::DecodePublicKey};
use serde_json::{Value, json};

fn manifest() -> Value {
    let file = if cfg!(target_os = "linux") {
        "ciel_amd64.deb"
    } else {
        "CielApp-1.2.3-full.nupkg"
    };
    json!({"app":"CielApp", "platform":feed::PLATFORM, "channel":"stable", "version":"1.2.3",
        "expires":chrono::Utc::now().timestamp()+3600, "notes":"## 改进\n\n- 修复更新提示",
        "full":{"file":file, "size":500, "sha256":"ab".repeat(32)}})
}

#[test]
fn verifies_exact_bytes_and_rejects_incompatible_signed_metadata() {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).unwrap();
    let signer = SigningKey::from_bytes(&seed);
    let key = signer.verifying_key();
    let mut bytes = serde_json::to_vec(&manifest()).unwrap();
    let signature = signer.sign(&bytes).to_bytes();
    Release::verify(&bytes, &signature, &key, false).unwrap();
    assert!(Release::verify(&bytes, &signature, &key, true).is_err());
    let embedded = ed25519_dalek::VerifyingKey::from_public_key_pem(include_str!(
        "../../assets/update-public.pem"
    ))
    .unwrap();
    assert!(Release::verify(&bytes, &signature, &embedded, false).is_err());
    bytes.push(b' ');
    assert!(Release::verify(&bytes, &signature, &key, false).is_err());
    for (path, value) in [
        ("/app", json!("Another")),
        ("/platform", json!("win-arm64")),
        #[cfg(target_os = "linux")]
        ("/platform", json!("win-x64")),
        #[cfg(target_os = "linux")]
        ("/full/file", json!("ciel_arm64.deb")),
        ("/version", json!("1.2.3-alpha.1")),
        ("/channel", json!("preview")),
        ("/full/file", json!("../update.exe")),
        ("/full/sha256", json!("bad")),
        ("/full/size", json!(0)),
    ] {
        let mut source = manifest();
        *source.pointer_mut(path).unwrap() = value;
        let bytes = serde_json::to_vec(&source).unwrap();
        assert!(
            Release::verify(&bytes, &signer.sign(&bytes).to_bytes(), &key, false).is_err(),
            "{path}"
        );
    }
    let mut expired = manifest();
    expired["expires"] = json!(0);
    assert!(
        serde_json::from_value::<Release>(expired)
            .unwrap()
            .fresh()
            .is_err()
    );
}

#[test]
fn proxy_keeps_github_path_and_requires_one_https_template() {
    let prefs = Preferences::default();
    assert!(prefs.automatic && !prefs.download && !prefs.preview && !prefs.proxy);
    assert_eq!(
        feed::proxy_url(&prefs.template, feed::RELEASES).unwrap(),
        format!("https://gh-proxy.com/{}", feed::RELEASES)
    );
    for bad in [
        "http://example.org/{url}",
        "https://example.org/",
        "https://example.org/{url}/{url}",
        "https://user@example.org/{url}",
        "https://example.org{url}",
    ] {
        assert!(feed::proxy_url(bad, feed::RELEASES).is_err(), "{bad}");
    }
}

#[test]
fn title_opens_dismissible_update_and_preserves_download_state() {
    let mut rt = app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    rt.frame(0.);
    assert!(rt.find("update-title").is_none());
    rt.update(|s, _| {
        s.updater.installed = Some(Version::new(1, 2, 2));
        event(
            s,
            Event::Checked(Some(Box::new(serde_json::from_value(manifest()).unwrap()))),
        );
    });
    rt.frame(0.1);
    #[cfg(windows)]
    {
        let (x, y) = rt.find("update-title").unwrap();
        assert_eq!(
            rune::runtime::drag_hit_at(&rt.core().window_drag_hits(), x, y),
            rune::runtime::DragHitKind::Client
        );
    }
    rt.click("update-title");
    assert!(rt.state.updater.open && rt.find("update-action").is_some());
    rt.update(|s, _| event(s, Event::Progress(Progress::Full(50))));
    rt.click("update-close");
    assert!(!rt.state.updater.open);
    assert!(matches!(
        rt.state.updater.phase,
        Phase::Update(_, Install::Downloading(Progress::Full(50)))
    ));
    #[cfg(not(target_os = "linux"))]
    {
        rt.state.sessions[ChatId(0)].turn_state.id = Some("active".into());
        assert!(blocked(&rt.state));
    }
}

#[test]
fn long_notes_keep_the_update_action_reachable_at_maximum_zoom() {
    let mut rt = app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    let mut release: Release = serde_json::from_value(manifest()).unwrap();
    release.notes = "- 支持在工作区中预览网页和文件。\n".repeat(100);
    rt.state.prefs.ui_size = 160.;
    rt.state.updater.installed = Some(Version::new(1, 2, 2));
    rt.state.updater.phase = Phase::Update(Box::new(release), Install::Available);
    rt.frame(0.);
    rt.click("update-title");
    assert!(rt.state.updater.open);
    let action = rt.find("update-action").unwrap();
    let (x, y) = rt.find("update-details").unwrap();
    rt.wheel(x, y, -4000.);
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("update-details").unwrap().1 > 0.);
    assert_eq!(rt.find("update-action"), Some(action));
    #[cfg(not(target_os = "linux"))]
    {
        rt.update(|s, _| {
            event(s, Event::Prepared(Box::new(Prepared::dummy())));
            s.sessions[ChatId(0)].turn_state.id = Some("running".into());
        });
        rt.click("update-action");
        assert!(rt.state.updater.restart_when_idle);
    }
    #[cfg(target_os = "linux")]
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("removed.deb");
        rt.update(|s, _| event(s, Event::Prepared(Box::new(Prepared { path }))));
        rt.frame(0.1);
        rt.click("update-action");
        assert!(matches!(
            rt.state.updater.phase,
            Phase::Update(_, Install::Failed(_))
        ));
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn deferred_restart_waits_for_busy_and_queued_turns_then_triggers_after_idle_delay() {
    let mut rt = app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    let mut expired = manifest();
    expired["expires"] = json!(0);
    let release: Release = serde_json::from_value(expired).unwrap();

    rt.update(|s, _| {
        s.updater.installed = Some(Version::new(1, 2, 2));
        s.updater.phase = Phase::Update(
            Box::new(release),
            Install::Ready(Box::new(Prepared::dummy())),
        );
        s.sessions[ChatId(0)].turn_state.id = Some("running".into());
        s.updater.open = true;
    });
    rt.frame(0.1);
    // While busy, clicking the primary button arms auto-restart instead of restarting immediately.
    rt.click("update-action");
    rt.frame(0.1);
    assert!(rt.state.updater.restart_when_idle);
    assert!(matches!(
        rt.state.updater.phase,
        Phase::Update(_, Install::Ready(_))
    ));

    // Still busy -> poll must not start idle countdown.
    let mut tx = Tx::default();
    assert!(!poll(&mut rt.state, 10.0, &mut tx));
    assert!(rt.state.updater.idle_since.is_none());

    // Compacting or unpaused queue must also keep blocking.
    rt.state.sessions[ChatId(0)].turn_state.id = None;
    rt.state.sessions[ChatId(0)].turn_state.compacting = true;
    assert!(blocked(&rt.state));
    assert!(!poll(&mut rt.state, 11.0, &mut tx));
    assert!(rt.state.updater.idle_since.is_none());

    // All tasks finish -> starts idle debounce and schedules wake.
    rt.state.sessions[ChatId(0)].turn_state.compacting = false;
    assert!(!blocked(&rt.state));
    assert!(!poll(&mut rt.state, 12.0, &mut tx));
    assert_eq!(rt.state.updater.idle_since, Some(12.0));
    assert!(tx.wakes.iter().any(|d| d.as_secs_f64() > 0.));

    // New turn during debounce resets idle_since and prevents premature restart.
    rt.state.sessions[ChatId(0)].turn_state.id = Some("next".into());
    assert!(!poll(&mut rt.state, 13.0, &mut tx));
    assert!(rt.state.updater.idle_since.is_none());

    // Idle again and holds past IDLE_RESTART_DELAY -> invokes restart (expired release proves invocation without spawning).
    rt.state.sessions[ChatId(0)].turn_state.id = None;
    assert!(!poll(&mut rt.state, 20.0, &mut tx));
    assert_eq!(rt.state.updater.idle_since, Some(20.0));
    assert!(poll(&mut rt.state, 20.0 + IDLE_RESTART_DELAY, &mut tx));
    assert!(!rt.state.updater.restart_when_idle);
    assert!(matches!(rt.state.updater.phase, Phase::Failed(_)));
}

#[cfg(windows)]
#[test]
fn failed_updater_launch_reconnects_codex_and_shows_retry_after_deferred_restart() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.cmd");
    std::fs::write(
        &script,
        "@echo off\r\nset /p init=\r\necho true\r\nset /p next=\r\n",
    )
    .unwrap();
    let mut rt = app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    rt.frame(0.);
    let s = &mut rt.state;
    let old = crate::test_support::connect(s);
    s.prefs.codex = script.to_str().unwrap().to_owned();
    s.updater.installed = Some(Version::new(1, 2, 2));
    s.updater.phase = Phase::Update(
        Box::new(serde_json::from_value(manifest()).unwrap()),
        Install::Ready(Box::new(Prepared::dummy())),
    );
    s.updater.restart_when_idle = true;
    s.updater.idle_since = Some(0.);
    // The test binary runs outside a Velopack installation, so launching the updater fails.
    assert!(package::installation().is_err());
    rt.update(|s, tx| assert!(poll(s, IDLE_RESTART_DELAY, tx)));
    let s = &rt.state;
    assert!(matches!(
        s.updater.phase,
        Phase::Update(_, Install::Failed(_))
    ));
    assert!(s.updater.open && !s.updater.restart_when_idle);
    assert!(matches!(old.try_recv(), Err(TryRecvError::Disconnected)));
    let server = s.rpc.server.as_ref().unwrap();
    let reply = server
        .events
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert_eq!(reply, json!(true));
    rt.frame(0.1);
    assert!(rt.find("update-action").is_some());
}
