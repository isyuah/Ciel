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
        let (host, socket) = pool.connect(&stop, None)?;
        let mut worker = Worker::new(
            socket,
            Frames::default(),
            events.clone(),
            Arc::new(|| {}),
            stop.clone(),
            Arc::default(),
        );
        worker.initialize()?;
        worker.open_for_agent(
            id,
            &url,
            Metrics {
                size: [640, 480],
                dpi: 1.,
                mobile: false,
            },
        )?;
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

#[test]
#[ignore = "Requires Microsoft Edge or Chrome"]
fn persistent_profile_reopens_and_processes_dialog_and_transfer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile");
    let path = dir.path().join("index.html");
    std::fs::write(
        &path,
        r#"<meta name="viewport" content="width=device-width"><input id="pick" type="file"><a id="save" download="ok.txt" href="data:text/plain,hello">save</a>"#,
    )?;
    let url = rune_url::Url::from_file_path(&path).unwrap().into_string();
    let pool = host::Pool::default();
    let stop = Arc::new(AtomicBool::new(false));
    let (events, rx) = mpsc::sync_channel(EVENT_CAPACITY);
    let start = || -> Result<_> {
        let (host, socket) = pool.connect(&stop, Some(profile.clone()))?;
        let mut worker = Worker::new(
            socket,
            Frames::default(),
            events.clone(),
            Arc::new(|| {}),
            stop.clone(),
            Arc::default(),
        );
        worker.persistent = true;
        worker.downloads = Some(host.downloads.clone());
        worker.initialize()?;
        worker.open_for_agent(
            1,
            &url,
            Metrics {
                size: [390, 844],
                dpi: 1.5,
                mobile: true,
            },
        )?;
        Ok((host, worker))
    };
    let (host, mut worker) = start()?;
    assert_eq!(
        worker.evaluate(1, "[devicePixelRatio,navigator.maxTouchPoints>0]")?,
        json!([1.5, true])
    );
    worker.evaluate(1, "localStorage.setItem('ciel-test','saved')")?;
    let wait = |worker: &mut Worker, check: fn(&Event) -> bool| -> Result<Event> {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if let Some((_, event)) = rx.try_iter().find(|(_, e)| check(e)) {
                return Ok(event);
            }
            worker.receive()?;
        }
        bail!("missing browser event")
    };
    worker.send(
        1,
        "Runtime.evaluate",
        json!({"expression":"window.reply=prompt('hello')"}),
    )?;
    wait(&mut worker, |e| matches!(e, Event::Dialog(Some(_))))?;
    worker.perform(1, Action::Dialog(true, "ok".into()))?;
    wait(&mut worker, |e| matches!(e, Event::Dialog(None)))?;
    assert_eq!(worker.evaluate(1, "window.reply")?, "ok");
    worker.send(
        1,
        "Runtime.evaluate",
        json!({"expression":"pick.click()","userGesture":true}),
    )?;
    if let Event::Upload(node, _) = wait(&mut worker, |e| matches!(e, Event::Upload(..)))? {
        worker.perform(1, Action::Upload(node, vec![path.clone()]))?;
        assert_eq!(worker.evaluate(1, "pick.files[0].name")?, "index.html");
    }
    worker.send(
        1,
        "Runtime.evaluate",
        json!({"expression":"save.click()","userGesture":true}),
    )?;
    if let Event::Download(file) = wait(&mut worker, |e| matches!(e, Event::Download(_)))? {
        assert_eq!(
            std::fs::read_to_string(file.dir.path().join(&file.guid))?,
            "hello"
        );
    }
    Arc::into_inner(host).unwrap().close(&mut worker.socket);
    let (host, mut worker) = start()?;
    assert_eq!(
        worker.evaluate(1, "localStorage.getItem('ciel-test')")?,
        "saved"
    );
    Arc::into_inner(host).unwrap().close(&mut worker.socket);
    Ok(())
}
