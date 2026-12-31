use super::*;

impl State {
    pub fn reconnect(&mut self) {
        self.menu = None;
        if self.rpc.server.is_some() {
            self.disconnect(io::Error::other("正在重新连接"));
        }
        self.notices.clear_error();
        self.connect();
    }
    pub fn connect(&mut self) {
        if self.rpc.server.is_some() {
            return;
        }
        match Server::start(
            self.waker.as_ref().unwrap().clone(),
            &self.prefs,
            self.rpc.diagnostics.clone(),
        ) {
            Ok(server) => {
                self.rpc.server = Some(server);
                self.rpc.handshake = Some(SystemTime::now() + Duration::from_secs(25));
            }
            Err(e) => self.notices.report(format!("无法启动 Codex，{e}")),
        }
    }
    pub fn disconnect(&mut self, error: io::Error) {
        tracing::warn!(%error, pending = self.rpc.pending.len(), "Codex 连接断开");
        crate::workbench::shutdown_terminals(self);
        self.workbench.disconnect();
        self.nav.invalidate();
        self.rpc.ready = false;
        self.rpc.probe = None;
        self.rpc.next_check = None;
        self.rpc.handshake = None;
        self.rpc.server = None;
        self.rpc.pending.clear();
        self.auto_title.disconnect();
        self.sessions.reading.clear();
        self.sessions.open = None;
        self.sessions.open_restoring = false;
        self.sessions.restoring_select = false;
        self.sessions.select_branch = None;
        self.sessions.usage_probe = None;
        self.magpie.reset();
        crate::requests::disconnect(self);
        crate::composer::disconnect(self);
        crate::sidebar::disconnect(self);
        crate::hub::disconnect(self);
        crate::git::disconnect(self);
        crate::account::disconnect(self);
        crate::config::disconnect(self);
        self.config.collaboration = false;
        self.search = Default::default();
        self.config.writing = false;
        self.sessions.loading = false;
        self.disconnect_chats(&error);
    }
    pub(super) fn initialized(&mut self, event: &Value) -> io::Result<bool> {
        if event["error"].is_object() {
            tracing::error!(
                code = event["error"]["code"].as_i64(),
                "Codex 初始化请求失败"
            );
            return Err(io::Error::other("初始化失败"));
        }
        self.rpc
            .server
            .as_mut()
            .unwrap()
            .send(json!({"method":"initialized"}))?;
        self.config.models.clear();
        self.sessions.cursor = None;
        self.rpc.ready = true;
        self.rpc.handshake = None;
        self.rpc.version = string(&event["result"]["userAgent"]).unwrap_or_default();
        tracing::info!(version = self.rpc.version.as_str(), "Codex 服务已连接");
        self.config.home = event["result"]["codexHome"].as_str().map(PathBuf::from);
        self.toast("Codex 已连接");
        self.request(Request::Models, json!({}));
        self.threads();
        self.request(Request::Modes, json!({}));
        crate::account::ready(self);
        crate::config::ready(self);
        crate::hub::ready(self);
        crate::sidebar::ready(self);
        crate::composer::ready(self);
        if self.rpc.restore_done {
            if let Some(thread) = self.current().meta.thread.clone() {
                self.chat_request(
                    ChatRequest::Read(0),
                    json!({"threadId":thread,"includeTurns":false}),
                );
                if !self.current().history.loaded && !self.current().history.loading {
                    self.earlier();
                }
            }
        } else {
            self.rpc.restore_done = true;
            if let Some(t) = self.prefs.last_thread.clone() {
                self.open_thread(&t);
                self.sessions.open_restoring = true;
            }
        }
        Ok(true)
    }
}
