use super::*;
use crate::app;
use ed25519_dalek::{Signer, SigningKey, pkcs8::DecodePublicKey};
use serde_json::{Value, json};

fn manifest() -> Value {
    json!({"app":"CielApp", "platform":"win-x64", "channel":"stable", "version":"1.2.3",
        "expires":chrono::Utc::now().timestamp()+3600, "notes":"## 改进\n\n- 修复更新提示",
        "full":{"file":"CielApp-1.2.3-full.nupkg", "size":500, "sha256":"ab".repeat(32)}})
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
    let (x, y) = rt.find("update-title").unwrap();
    assert_eq!(
        rune::runtime::drag_hit_at(&rt.core().window_drag_hits(), x, y),
        rune::runtime::DragHitKind::Client
    );
    rt.click("update-title");
    assert!(rt.state.updater.open && rt.find("update-action").is_some());
    rt.update(|s, _| event(s, Event::Progress(Progress::Full(50))));
    rt.click("update-close");
    assert!(!rt.state.updater.open);
    assert!(matches!(
        rt.state.updater.phase,
        Phase::Update(_, Install::Downloading(Progress::Full(50)))
    ));
    rt.state.chats[0].turn = Some("active".into());
    assert!(blocked(&rt.state));
}
