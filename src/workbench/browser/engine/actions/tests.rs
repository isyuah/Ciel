use super::*;

#[test]
#[ignore = "Requires Microsoft Edge or Chrome"]
fn isolated_chats_share_a_host_and_frozen_pages_keep_form_state() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("preview.html");
    std::fs::write(
        &file,
        r#"<input id="field"><script>
        document.addEventListener('freeze', () => window.didFreeze = true);
    </script>"#,
    )?;
    let url = rune_url::Url::from_file_path(&file).unwrap().into_string();
    let pool = host::Pool::default();
    let stop = Arc::new(AtomicBool::new(false));
    let (events, _rx) = mpsc::sync_channel(EVENT_CAPACITY);
    let open = |id| -> Result<_> {
        let (host, socket) = pool.connect(&stop)?;
        let mut worker = Worker::new(
            socket,
            Frames::default(),
            events.clone(),
            Arc::new(|| {}),
            stop.clone(),
            Arc::default(),
        );
        worker.initialize()?;
        worker.open_for_agent(id, &url, [640, 480])?;
        Ok((host, worker))
    };
    let (host, mut a) = open(1)?;
    a.evaluate(1, "localStorage.setItem('test','one'); field.value='draft'")?;
    let (other, mut b) = open(2)?;
    assert!(Arc::ptr_eq(&host, &other));
    assert_ne!(a.context, b.context);
    assert_eq!(b.evaluate(2, "localStorage.getItem('test')")?, Value::Null);
    let later = Instant::now() + FREEZE_AFTER;
    a.agent_active.store(true, Ordering::Release);
    a.freeze_idle(later);
    assert!(matches!(a.pages[&1].visibility, Visibility::Hidden(_)));
    a.agent_active.store(false, Ordering::Release);
    a.freeze_idle(later);
    assert!(a.pages[&1].visibility == Visibility::Frozen);
    a.perform(1, Action::Show(true))?;
    a.sync(1)?;
    assert_eq!(
        a.evaluate(1, "[window.didFreeze, field.value]")?,
        json!([true, "draft"])
    );
    let context = b.context.clone();
    drop(b);
    drop(other);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let result = a.call(0, "Target.getBrowserContexts", json!({}))?;
        let contexts = result["browserContextIds"].as_array().unwrap();
        if !contexts.iter().any(|id| id == &context) {
            break;
        }
        assert!(Instant::now() < deadline, "closed chat still has a context");
        thread::yield_now();
    }
    assert_eq!(a.evaluate(1, "localStorage.getItem('test')")?, "one");
    Arc::into_inner(host).unwrap().close(&mut a.socket);
    Ok(())
}
