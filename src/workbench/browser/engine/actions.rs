use super::*;
use agent::Operation;

impl Worker {
    // Chromium may still be swapping renderers at frameNavigated. Wait for DOM
    // readiness or load completion before querying history or starting a stream.
    pub(super) fn sync(&mut self, id: u64) -> Result<()> {
        let page = &self.pages[&id];
        if page.visible && !page.streaming {
            self.call(id, "Page.bringToFront", json!({}))?;
            self.pages.get_mut(&id).unwrap().streaming = true;
            if let Err(e) = self.call(
                id,
                "Page.startScreencast",
                json!({"format":"jpeg","quality":90}),
            ) {
                self.pages.get_mut(&id).unwrap().streaming = false;
                return Err(e);
            }
        }
        self.history(id, 0)
    }
    pub(super) fn history(&mut self, id: u64, delta: i32) -> Result<()> {
        let history = self.call(id, "Page.getNavigationHistory", json!({}))?;
        let index = history["currentIndex"]
            .as_i64()
            .context("无法获取导航记录")?
            + i64::from(delta);
        let entries = history["entries"].as_array().context("无法读取导航记录")?;
        let Some(entry) = entries.get(index as usize) else {
            return Ok(());
        };
        if delta != 0 {
            self.call(
                id,
                "Page.navigateToHistoryEntry",
                json!({"entryId":entry["id"]}),
            )?;
        } else if let Some(url) = entry["url"]
            .as_str()
            .filter(|&u| u != "about:blank" && !u.starts_with("chrome-error:"))
        {
            let title = entry["title"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(180)
                .collect();
            self.emit(
                id,
                Event::Page {
                    url: url.into(),
                    title,
                    back: index > 0,
                    forward: (index as usize) + 1 < entries.len(),
                },
            );
        }
        Ok(())
    }
    fn attach(&mut self, id: u64, target: String) -> Result<()> {
        let attach = self.call(
            0,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        )?;
        let session = attach["sessionId"]
            .as_str()
            .context("网页连接失败")?
            .to_owned();
        self.pages.insert(
            id,
            Page {
                target,
                session,
                visible: false,
                navigating: false,
                streaming: false,
                refresh: true,
                requests: HashMap::new(),
            },
        );
        for method in [
            "Page.enable",
            "Runtime.enable",
            "Network.enable",
            "Inspector.enable",
        ] {
            self.call(id, method, json!({}))?;
        }
        Ok(())
    }
    fn open(&mut self, id: u64, url: &str) -> Result<()> {
        if !self.pages.contains_key(&id) {
            let result = self.call(0, "Target.createTarget", json!({"url":"about:blank"}))?;
            let target = result["targetId"]
                .as_str()
                .context("无法新建网页")?
                .to_owned();
            self.attach(id, target)?;
        }
        self.pages.get_mut(&id).unwrap().navigating = true;
        let r = self.call(id, "Page.navigate", json!({"url":url}))?;
        if let Some(error) = r["errorText"].as_str() {
            self.pages.get_mut(&id).unwrap().navigating = false;
            bail!("页面加载失败，{error}")
        }
        Ok(())
    }
    fn evaluate(&mut self, id: u64, expr: &str) -> Result<Value> {
        let mut result = self.call(
            id,
            "Runtime.evaluate",
            json!({"expression":expr,"returnByValue":true,"timeout":2000}),
        )?;
        if result.get("exceptionDetails").is_some() {
            bail!("页面内容读取失败")
        }
        Ok(result["result"]["value"].take())
    }
    fn screenshot(&mut self, id: u64, clip: Option<Value>) -> Result<Arc<[u8]>> {
        let mut params = json!({"format":"png","fromSurface":true,"captureBeyondViewport":false});
        if let Some(clip) = clip {
            // Chromium temporarily resizes the surface to the clip. Keep that
            // frame out of the preview and resume on the next sync, even on error.
            if self.pages[&id].streaming {
                self.call(id, "Page.stopScreencast", json!({}))?;
                let page = self.pages.get_mut(&id).unwrap();
                page.streaming = false;
                page.refresh = true;
            }
            params["clip"] = clip;
        }
        let r = self.call(id, "Page.captureScreenshot", params)?;
        Ok(STANDARD
            .decode(r["data"].as_str().context("未能获取截图")?)?
            .into())
    }
    fn inspect(&mut self, id: u64, x: i32, y: i32) -> Result<Element> {
        let expr = format!("({})({x},{y})", include_str!("../inspect.js"));
        let mut value = self.evaluate(id, &expr)?;
        let [scroll_x, scroll_y]: [f64; 2] =
            serde_json::from_value(value["scroll"].take()).context("未找到元素，请重新选择")?;
        let mut element: Element =
            serde_json::from_value(value).context("未找到元素，请重新选择")?;
        let [left, top, width, height] = element.rect;
        if left < 0.
            || top < 0.
            || width < 1.
            || height < 1.
            || left + width > 4096.
            || top + height > 4096.
        {
            bail!("元素超出视口，请重新选择")
        }
        let clip = json!({
            "x": f64::from(left) + scroll_x, "y": f64::from(top) + scroll_y,
            "width": width, "height": height, "scale": 1,
        });
        element.png = self.screenshot(id, Some(clip))?;
        Ok(element)
    }
    pub(super) fn perform(&mut self, id: u64, action: Action) -> Result<()> {
        match action {
            Action::Open(url) => self.open(id, &url)?,
            Action::Attach(target) => self.attach(id, target)?,
            Action::Dismiss(target) => {
                self.send(0, "Target.closeTarget", json!({"targetId":target}))?;
            }
            Action::Close => {
                if let Some(page) = self.pages.remove(&id) {
                    self.send(0, "Target.closeTarget", json!({"targetId":page.target}))?;
                    self.frames.lock().unwrap().remove(&id);
                }
            }
            Action::Show(visible) => {
                let Some(page) = self.pages.get_mut(&id) else {
                    return Ok(());
                };
                page.visible = visible;
                page.refresh = visible;
                if !visible && page.streaming {
                    page.streaming = false;
                    self.send(id, "Page.stopScreencast", json!({}))?;
                }
            }
            Action::Resize([width, height]) => {
                self.send(
                    id,
                    "Emulation.setDeviceMetricsOverride",
                    json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
                )?;
            }
            Action::Go(delta) => self.history(id, delta)?,
            Action::Reload => {
                self.send(id, "Page.reload", json!({}))?;
            }
            Action::Mouse(params) => {
                self.send(id, "Input.dispatchMouseEvent", params)?;
            }
            Action::Key(params) => {
                self.send(id, "Input.dispatchKeyEvent", params)?;
            }
            Action::Text(text) => {
                self.send(id, "Input.insertText", json!({"text":text}))?;
            }
            Action::Copy => {
                let text = self.evaluate(
                    id,
                    "window.getSelection().toString() || (() => {
                    const e = document.activeElement;
                    return e.type !== 'password' && e.selectionStart != null
                        ? e.value.slice(e.selectionStart, e.selectionEnd) : '';
                })()",
                )?;
                if let Some(text) = text.as_str().filter(|s| !s.is_empty()) {
                    self.emit(id, Event::Clipboard(text.into()));
                }
            }
            Action::Screenshot => {
                let png = self.screenshot(id, None)?;
                self.emit(id, Event::Screenshot(png));
            }
            Action::Inspect(x, y) => {
                let element = self.inspect(id, x, y)?;
                self.emit(id, Event::Element(element));
            }
            Action::Agent(op, reply) => {
                if reply.active() {
                    let result = self.automate(id, op);
                    if let Err(err) = &result {
                        self.emit(id, Event::Error(err.to_string()));
                    }
                    reply.finish(result);
                }
            }
        }
        Ok(())
    }
    fn automate(&mut self, id: u64, op: Operation) -> Result<Value> {
        match op {
            Operation::Open(url) => {
                self.open(id, &url)?;
                let until = Instant::now() + Duration::from_secs(5);
                while self.pages[&id].navigating
                    && Instant::now() < until
                    && !self.cancelled.load(Ordering::Acquire)
                {
                    self.receive()?;
                }
                return Ok(json!({"ok":true,"loading":self.pages[&id].navigating}));
            }
            Operation::Read => return self.evaluate(id, include_str!("../snapshot.js")),
            Operation::Click(x, y) => {
                for kind in ["mousePressed", "mouseReleased"] {
                    self.call(
                        id,
                        "Input.dispatchMouseEvent",
                        json!({"type":kind,"x":x,"y":y,"button":"left","clickCount":1}),
                    )?;
                }
            }
            Operation::Type(text) => {
                self.call(id, "Input.insertText", json!({"text":text}))?;
            }
            Operation::Key(key) => {
                for kind in ["keyDown", "keyUp"] {
                    self.call(
                        id,
                        "Input.dispatchKeyEvent",
                        input::key_params(&key, kind, 0),
                    )?;
                }
            }
            Operation::Scroll(delta) => {
                self.call(
                    id,
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":20,"y":20,"deltaX":0,"deltaY":delta}),
                )?;
            }
            Operation::Errors => unreachable!(),
        }
        Ok(json!({"ok":true}))
    }
}
