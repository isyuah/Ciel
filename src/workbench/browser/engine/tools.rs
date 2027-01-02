use super::*;
use rune::Cursor;

impl Worker {
    pub(super) fn update_cursor(&mut self, id: u64, x: f32, y: f32) -> Result<()> {
        let expr = format!(
            r#"(() => {{
                const el = document.elementFromPoint({x}, {y});
                if (!el) return 'default';
                const style = getComputedStyle(el);
                if (style.cursor !== 'auto') return style.cursor;
                if (el.closest(':any-link')) return 'pointer';
                if (el.isContentEditable || el.matches('input,textarea')) return 'text';
                const caret = document.caretRangeFromPoint({x},{y});
                return style.userSelect !== 'none' && caret?.startContainer.nodeType === Node.TEXT_NODE ? 'text' : 'default';
            }})()"#
        );
        let Ok(value) = self.evaluate(id, &expr) else {
            tracing::debug!(stage = "cursor", tab = id, "页面不可用，跳过光标更新");
            return Ok(());
        };
        let cursor = match value.as_str().unwrap_or_default() {
            "pointer" => Cursor::Pointer,
            "text" | "vertical-text" => Cursor::Text,
            "grab" => Cursor::Grab,
            "grabbing" => Cursor::Grabbing,
            "move" => Cursor::Move,
            "crosshair" => Cursor::Crosshair,
            "not-allowed" | "no-drop" => Cursor::NotAllowed,
            "col-resize" | "ew-resize" | "e-resize" | "w-resize" => Cursor::ResizeEw,
            "row-resize" | "ns-resize" | "n-resize" | "s-resize" => Cursor::ResizeNs,
            "ne-resize" | "sw-resize" | "nesw-resize" => Cursor::ResizeNesw,
            "se-resize" | "nw-resize" | "nwse-resize" => Cursor::ResizeNwse,
            _ => Cursor::Default,
        };
        let page = self.pages.get_mut(&id).unwrap();
        if page.cursor != cursor {
            page.cursor = cursor;
            self.emit(id, Event::Cursor(cursor));
        }
        Ok(())
    }
    pub(super) fn console(&self, id: u64, p: &Value) {
        let level = p["type"].as_str().unwrap_or("log");
        let text = crate::rpc::list(&p["args"])
            .take(32)
            .map(|arg| {
                let value = &arg["value"];
                value
                    .as_str()
                    .or(arg["description"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string())
            })
            .collect::<Vec<_>>()
            .join(" ");
        if level == "error" || level == "assert" {
            self.issue(id, &text)
        } else {
            self.try_emit(
                id,
                Event::Console(format!(
                    "{level}  {}",
                    text.chars().take(1200).collect::<String>()
                )),
            );
        }
    }
    pub(super) fn network(&mut self, id: u64, method: &str, p: &Value) {
        let Some(key) = p["requestId"].as_str() else {
            return;
        };
        let page = self.pages.get_mut(&id).unwrap();
        match method {
            "Network.requestWillBeSent" => {
                let request = &p["request"];
                if let Some(url) = request["url"].as_str()
                    && page.requests.len() < 1024
                {
                    let verb = request["method"].as_str().unwrap_or("GET");
                    page.requests.insert(
                        key.into(),
                        (
                            format!("{verb} {}", address::public_label(url)),
                            Instant::now(),
                        ),
                    );
                }
            }
            "Network.responseReceived" => {
                let response = &p["response"];
                let Some(status) = response["status"].as_u64() else {
                    return;
                };
                let record = page.requests.get(key).map(|(request, start)| {
                    format!("{status}  {request}  {} ms", start.elapsed().as_millis())
                });
                if let Some(record) = record {
                    self.try_emit(id, Event::Network(record));
                }
                if status >= 400 {
                    self.issue(
                        id,
                        &format!(
                            "HTTP {status} {}",
                            address::public_label(response["url"].as_str().unwrap_or_default())
                        ),
                    );
                }
            }
            _ => {
                let request = page.requests.remove(key);
                page.completed += 1;
                let progress = 0.15
                    + 0.6 * page.completed as f32 / (page.completed + page.requests.len()) as f32;
                if page.navigating {
                    self.try_emit(id, Event::Progress(progress));
                }
                if method == "Network.loadingFailed"
                    && p["canceled"] != true
                    && let Some((request, _)) = request
                {
                    let error = format!(
                        "{} {request}",
                        p["errorText"].as_str().unwrap_or("网络异常")
                    );
                    self.issue(id, &error);
                    self.try_emit(id, Event::Network(error));
                }
            }
        }
    }
    pub(super) fn download(&mut self, method: &str, p: &Value) {
        let Some(guid) = p["guid"].as_str() else {
            return;
        };
        if method == "Browser.downloadWillBegin"
            && let Some((&id, _)) = self
                .pages
                .iter()
                .find(|(_, page)| p["frameId"] == page.target)
        {
            let name = p["suggestedFilename"]
                .as_str()
                .and_then(|v| Path::new(v).file_name())
                .and_then(|v| v.to_str())
                .unwrap_or("download");
            self.pending_downloads
                .insert(guid.into(), (id, name.into()));
        }
        if method == "Browser.downloadProgress"
            && p["state"] != "inProgress"
            && let Some((id, name)) = self.pending_downloads.remove(guid)
        {
            if p["state"] == "completed" {
                let dir = self.downloads.as_ref().unwrap().clone();
                self.emit(
                    id,
                    Event::Download(tools_ui::Download {
                        dir,
                        guid: guid.into(),
                        name,
                    }),
                );
            } else {
                self.issue(id, "下载已取消");
            }
        }
    }
}
