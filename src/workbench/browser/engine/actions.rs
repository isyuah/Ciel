use super::*;
use agent::{Input, Operation};
use std::sync::atomic::AtomicU64;

#[cfg(test)]
mod tests;

impl Worker {
    pub(super) fn freeze_idle(&mut self, now: Instant) {
        if self.agent_active.load(Ordering::Acquire) {
            return;
        }
        // Do one page per check so an idle chat cannot delay a foreground
        // command behind a long batch of CDP calls.
        let Some(id) = self.pages.iter().find_map(|(&id, page)| {
            let Visibility::Hidden(since) = page.visibility else {
                return None;
            };
            (!page.detached && !page.navigating && now.duration_since(since) >= FREEZE_AFTER)
                .then_some(id)
        }) else {
            return;
        };
        let result = self.call(id, "Page.setWebLifecycleState", json!({"state":"frozen"}));
        let page = self.pages.get_mut(&id).unwrap();
        match result {
            Ok(_) => {
                page.visibility = Visibility::Frozen;
                page.snapshot = None;
                page.requests.clear();
            }
            Err(_) => {
                tracing::warn!(stage = "freeze", tab = id, "暂停后台网页失败");
                page.visibility = Visibility::Hidden(now);
            }
        }
    }
    fn resume(&mut self, id: u64) -> Result<()> {
        let Some(page) = self.pages.get(&id) else {
            return Ok(());
        };
        if page.detached || page.visibility == Visibility::Visible {
            return Ok(());
        }
        if page.visibility == Visibility::Frozen {
            self.call(id, "Page.setWebLifecycleState", json!({"state":"active"}))?;
        }
        self.pages.get_mut(&id).unwrap().visibility = Visibility::Hidden(Instant::now());
        Ok(())
    }
    // Chromium may still be swapping renderers at frameNavigated. Wait for DOM
    // readiness or load completion before querying history or starting a stream.
    pub(super) fn sync(&mut self, id: u64) -> Result<()> {
        let page = &self.pages[&id];
        if page.visibility == Visibility::Visible && !page.streaming {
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
                snapshot: None,
                metrics: None,
                detached: false,
                visibility: Visibility::Hidden(Instant::now()),
                navigating: false,
                dialog: false,
                cursor: rune::Cursor::Default,
                completed: 0,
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
        self.call(
            id,
            "Page.setInterceptFileChooserDialog",
            json!({"enabled":true}),
        )?;
        Ok(())
    }
    fn open(&mut self, id: u64, url: &str, size: Metrics) -> Result<()> {
        if self.pages.get(&id).is_none_or(|p| p.detached) {
            let visible = self
                .pages
                .get(&id)
                .is_some_and(|p| p.visibility == Visibility::Visible);
            if let Some(page) = self.pages.remove(&id) {
                self.send(0, "Target.closeTarget", json!({"targetId":page.target}))?;
            }
            let mut params = json!({"url":"about:blank"});
            if !self.persistent {
                params["browserContextId"] = json!(self.context);
            }
            let result = self.call(0, "Target.createTarget", params)?;
            let target = result["targetId"]
                .as_str()
                .context("无法新建网页")?
                .to_owned();
            self.attach(id, target)?;
            if visible {
                self.pages.get_mut(&id).unwrap().visibility = Visibility::Visible;
            }
        } else {
            self.resume(id)?;
        }
        self.resize(id, size)?;
        self.pages.get_mut(&id).unwrap().navigating = true;
        let r = self.call(id, "Page.navigate", json!({"url":url}))?;
        if let Some(error) = r["errorText"].as_str() {
            self.pages.get_mut(&id).unwrap().navigating = false;
            bail!("页面加载失败，{error}")
        }
        Ok(())
    }
    fn resize(&mut self, id: u64, metrics: Metrics) -> Result<()> {
        let page = self.pages.get_mut(&id).context("标签页已关闭")?;
        if page.metrics == Some(metrics) {
            return Ok(());
        }
        page.snapshot = None;
        let Metrics {
            size: [width, height],
            dpi,
            mobile,
        } = metrics;
        self.call(
            id,
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width":width,"height":height,"screenWidth":width,"screenHeight":height,
                "deviceScaleFactor":dpi,"mobile":mobile
            }),
        )?;
        self.call(
            id,
            "Emulation.setTouchEmulationEnabled",
            json!({"enabled":mobile}),
        )?;
        self.pages.get_mut(&id).unwrap().metrics = Some(metrics);
        Ok(())
    }
    pub(super) fn evaluate(&mut self, id: u64, expr: &str) -> Result<Value> {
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
    fn screenshot(&mut self, id: u64, clip: Option<Value>, full: bool) -> Result<Arc<[u8]>> {
        let mut params = json!({"format":"png","fromSurface":true,"captureBeyondViewport":full});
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
    fn capture_png(
        &mut self,
        id: u64,
        metrics: Metrics,
        full: bool,
        reply: &agent::Reply,
    ) -> Result<Value> {
        use std::io::Write;
        let page = &self.pages[&id];
        if page.navigating || page.detached {
            bail!("请等待网页加载完成再截图")
        }
        let clip = if full {
            let layout = self.call(id, "Page.getLayoutMetrics", json!({}))?;
            let content = &layout["cssContentSize"];
            let dimension = |key: &str| {
                content[key]
                    .as_f64()
                    .map(f64::ceil)
                    .context("无法读取页面尺寸")
            };
            // CSS content excludes the space taken up by non-overlay scrollbars.
            let w = dimension("width")?.max(f64::from(metrics.size[0]));
            let h = dimension("height")?.max(f64::from(metrics.size[1]));
            let dpi = f64::from(metrics.dpi);
            if w.max(h) * dpi > 32768. || w * h * dpi * dpi > 64_000_000. {
                bail!("整页过大，请按视口截图")
            }
            Some(json!({"x":0,"y":0,"width":w,"height":h,"scale":1}))
        } else {
            None
        };
        let png = self.screenshot(id, clip, full)?;
        if !reply.active() {
            bail!("浏览器权限已关闭")
        }
        let header = png.get(16..24).context("截图数据不完整")?;
        let width = u32::from_be_bytes(header[..4].try_into().unwrap());
        let height = u32::from_be_bytes(header[4..].try_into().unwrap());
        let mut file = tempfile::Builder::new()
            .prefix("ciel-page-")
            .suffix(".png")
            .tempfile()?;
        file.write_all(&png)?;
        let (_, path) = file.keep()?;
        Ok(
            json!({"tab":id,"path":path,"width":width,"height":height,"viewport":metrics.size,"deviceScaleFactor":metrics.dpi,"fullPage":full}),
        )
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
        element.png = self.screenshot(id, Some(clip), false)?;
        Ok(element)
    }
    pub(super) fn perform(&mut self, id: u64, action: Action) -> Result<()> {
        let user_input = matches!(
            &action,
            Action::Mouse(_)
                | Action::Scroll { .. }
                | Action::Go(_)
                | Action::Reload
                | Action::Key(_)
                | Action::Text(_)
        );
        if user_input && let Some(page) = self.pages.get_mut(&id) {
            page.snapshot = None;
        }
        match action {
            Action::Open(url, size, None) => self.open(id, &url, size)?,
            Action::Open(url, size, Some(reply)) => {
                if reply.active() {
                    let result = self.open_for_agent(id, &url, size);
                    if let Err(err) = &result {
                        self.emit(id, Event::Error(err.to_string()));
                    }
                    reply.finish(result);
                }
            }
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
                if visible {
                    self.resume(id)?;
                }
                let Some(page) = self.pages.get_mut(&id) else {
                    return Ok(());
                };
                if visible {
                    page.visibility = Visibility::Visible;
                    page.refresh = true;
                } else {
                    page.visibility = Visibility::Hidden(Instant::now());
                    self.frames.lock().unwrap().remove(&id);
                    if page.streaming {
                        page.streaming = false;
                        self.send(id, "Page.stopScreencast", json!({}))?;
                    }
                }
            }
            Action::Resize(size) => self.resize(id, size)?,
            Action::Stop => {
                self.send(id, "Page.stopLoading", json!({}))?;
                self.pages.get_mut(&id).unwrap().navigating = false;
                self.emit(id, Event::Loading(false));
            }
            Action::Dialog(accept, text) => {
                self.send(
                    id,
                    "Page.handleJavaScriptDialog",
                    json!({"accept":accept,"promptText":text}),
                )?;
            }
            Action::Upload(node, files) => {
                self.call(
                    id,
                    "DOM.setFileInputFiles",
                    json!({"backendNodeId":node,"files":files}),
                )?;
            }
            Action::Find(text, back) => {
                let expr = format!(
                    "window.find({},false,{back},true,false,true,false)",
                    json!(text)
                );
                let found = self.evaluate(id, &expr)?;
                self.emit(id, Event::Found(found == true));
            }
            Action::Go(delta) => self.history(id, delta)?,
            Action::Reload => {
                self.send(id, "Page.reload", json!({}))?;
            }
            Action::Move {
                point: [x, y],
                drag,
            } => {
                let params = if let Some(clicks) = drag {
                    json!({"type":"mouseMoved", "x":x, "y":y, "button":"left", "buttons":1, "clickCount":clicks})
                } else {
                    json!({"type":"mouseMoved", "x":x, "y":y})
                };
                self.send(id, "Input.dispatchMouseEvent", params)?;
                if drag.is_none() && !self.pages[&id].dialog {
                    self.update_cursor(id, x, y)?;
                }
            }
            Action::Mouse(params) => {
                self.send(id, "Input.dispatchMouseEvent", params)?;
            }
            Action::Scroll {
                point: [x, y],
                delta: [dx, dy],
            } => {
                self.call(
                    id,
                    "Input.dispatchMouseEvent",
                    json!({
                        "type": "mouseWheel", "deltaX": dx, "deltaY": dy, "x": x, "y": y,
                    }),
                )?;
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
                let png = self.screenshot(id, None, false)?;
                self.emit(id, Event::Screenshot(png));
            }
            Action::Inspect(x, y) => {
                let element = self.inspect(id, x, y)?;
                self.emit(id, Event::Element(element));
            }
            Action::Agent(op, metrics, reply) => {
                if reply.active() {
                    let result = self.automate(id, op, metrics, &reply);
                    reply.finish(result);
                }
            }
        }
        Ok(())
    }
    fn open_for_agent(&mut self, id: u64, url: &str, size: Metrics) -> Result<Value> {
        self.open(id, url, size)?;
        let until = Instant::now() + Duration::from_secs(5);
        while !self.pages[&id].dialog
            && self.pages[&id].navigating
            && Instant::now() < until
            && !self.cancelled.load(Ordering::Acquire)
        {
            self.receive()?;
        }
        Ok(json!({"ok":true,"tab":id,"viewport":size.size,"loading":self.pages[&id].navigating}))
    }
    fn automate(
        &mut self,
        id: u64,
        op: Operation,
        metrics: Metrics,
        reply: &agent::Reply,
    ) -> Result<Value> {
        const STALE: &str = "页面已变化，请重新 read 当前标签页";
        self.resume(id)?;
        if self.pages.get(&id).context(STALE)?.dialog {
            bail!("请在浏览器中处理网页弹窗")
        }
        self.resize(id, metrics)?;
        if let Operation::Viewport(..) = op {
            return Ok(
                json!({"ok":true,"tab":id,"viewport":metrics.size,"deviceScaleFactor":metrics.dpi}),
            );
        }
        if let Operation::Screenshot(_, full) = op {
            return self.capture_png(id, metrics, full, reply);
        }
        if matches!(op, Operation::Read(_)) {
            static VERSION: AtomicU64 = AtomicU64::new(1);
            let version = VERSION.fetch_add(1, Ordering::Relaxed);
            let page = self.pages.get_mut(&id).context(STALE)?;
            if page.navigating || page.detached {
                bail!(STALE);
            }
            page.snapshot = Some(reply.snapshot(version));
            let mut snapshot = self.evaluate(id, include_str!("../snapshot.js"))?;
            if self.pages[&id].snapshot.is_none() {
                bail!(STALE);
            }
            snapshot["tab"] = json!(id);
            snapshot["version"] = json!(version);
            return Ok(snapshot);
        }
        let Operation::Input {
            action, version, ..
        } = op
        else {
            unreachable!()
        };
        // Process navigation events already in the socket before dispatching any input.
        self.call(id, "Page.getFrameTree", json!({}))?;
        let page = self.pages.get_mut(&id).unwrap();
        if !reply.active()
            || !page
                .snapshot
                .as_ref()
                .is_some_and(|v| v.matches(version, reply))
        {
            bail!(STALE);
        }
        match action {
            Input::Click(x, y) => {
                for kind in ["mousePressed", "mouseReleased"] {
                    self.send(
                        id,
                        "Input.dispatchMouseEvent",
                        json!({"type":kind,"x":x,"y":y,"button":"left","clickCount":1}),
                    )?;
                }
            }
            Input::Type(text) => {
                self.call(id, "Input.insertText", json!({"text":text}))?;
            }
            Input::Key(key) => {
                for kind in ["keyDown", "keyUp"] {
                    self.send(
                        id,
                        "Input.dispatchKeyEvent",
                        input::key_params(&key, kind, 0),
                    )?;
                }
            }
            Input::Scroll(delta) => {
                page.snapshot = None;
                self.call(
                    id,
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":20,"y":20,"deltaX":0,"deltaY":delta}),
                )?;
            }
        }
        Ok(json!({"ok":true}))
    }
}
