use super::*;

#[derive(Clone, Copy)]
pub enum Request {
    Workbench(crate::workbench::Request),
    Account(crate::account::Request),
    AutoTitle(crate::auto_title::Request),
    Settings(crate::config::Request),
    Chat(crate::chat::Request),
    Probe,
    Models,
    Modes,
    Interaction(crate::requests::Request),
    Sidebar(crate::sidebar::Request),
    Composer(crate::composer::Request),
    Hub(crate::hub::Request),
    Git(crate::git::Request),
    Search(crate::search::Request),
}
impl Request {
    // Different callers share methods such as thread/start and turn/start.
    pub(super) fn origin(self) -> &'static str {
        match self {
            Self::Workbench(_) => "workbench",
            Self::Account(_) => "account",
            Self::AutoTitle(_) => "auto_title",
            Self::Settings(_) => "settings",
            Self::Chat(_) => "chat",
            Self::Probe => "health",
            Self::Models | Self::Modes => "models",
            Self::Interaction(_) => "interaction",
            Self::Sidebar(_) => "sidebar",
            Self::Composer(_) => "composer",
            Self::Hub(_) => "hub",
            Self::Git(_) => "git",
            Self::Search(_) => "search",
        }
    }

    pub(super) fn method(self) -> &'static str {
        match self {
            Self::Workbench(r) => r.method(),
            Self::Account(r) => r.method(),
            Self::AutoTitle(r) => r.method(),
            Self::Settings(r) => r.method(),
            Self::Chat(r) => r.method(),
            Self::Probe => "thread/loaded/list",
            Self::Models => "model/list",
            Self::Modes => "collaborationMode/list",
            Self::Interaction(r) => r.method(),
            Self::Sidebar(r) => r.method(),
            Self::Composer(r) => r.method(),
            Self::Hub(r) => r.method(),
            Self::Git(r) => r.method(),
            Self::Search(r) => r.method(),
        }
    }

    pub(super) fn background_ack(self) -> bool {
        matches!(
            self,
            Self::Probe
                | Self::Workbench(
                    crate::workbench::Request::Write(_) | crate::workbench::Request::Resize(_)
                )
        )
    }
}
impl State {
    pub fn request(&mut self, req: Request, params: Value) {
        match req {
            Request::Chat(ChatRequest::Name)
            | Request::Sidebar(crate::sidebar::Request::Name(_)) => {
                if crate::auto_title::manual(self, req, &params) {
                    return;
                }
            }
            Request::Chat(ChatRequest::Revert(id))
            | Request::Sidebar(crate::sidebar::Request::Lifecycle(id, _)) => {
                crate::auto_title::cancel(self, id, req.method());
            }
            _ => (),
        }
        if !self.rpc.ready {
            tracing::warn!(method = req.method(), "Codex 尚未连接，请求未发送");
            self.failed_request(req, &json!({"message":"Codex 尚未连接，请重新连接。"}));
            return;
        }
        self.rpc.serial += 1;
        let id = self.rpc.serial;
        if matches!(req, Request::AutoTitle(_))
            && let Some(expired) = self.auto_title.track_request(id)
            && let Some((request, _)) = self.rpc.pending.remove(&expired)
        {
            tracing::warn!(
                request_id = expired,
                method = request.method(),
                "清理未收到回复的标题请求"
            );
        }
        if !req.background_ack() {
            tracing::debug!(
                request_id = id,
                method = req.method(),
                origin = req.origin(),
                "发送 RPC 请求"
            );
        }
        self.rpc.pending.insert(id, (req, Instant::now()));
        if let Err(e) = self
            .rpc
            .server
            .as_mut()
            .unwrap()
            .send(json!({"id":id,"method":req.method(),"params":params}))
        {
            self.disconnect(e);
        }
    }
    pub(super) fn failed_request(&mut self, req: Request, error: &Value) {
        if let Request::Chat(ChatRequest::Send(id) | ChatRequest::Mode(id, _)) = req {
            crate::auto_title::send_failed(self, id);
        }
        self.nav.activity_changed();
        match req {
            Request::Workbench(r) => return crate::workbench::failed(self, r, error),
            Request::Probe => {
                self.rpc.probe = None;
                return;
            }
            Request::Chat(r) => return self.chat_failed(r, error),
            Request::AutoTitle(r) => return crate::auto_title::failed(self, r, error),
            Request::Account(r) => return crate::account::failed(self, r, error),
            Request::Settings(r) => return crate::config::failed(self, r, error),
            Request::Interaction(r) => return crate::requests::failed(self, r, error),
            Request::Sidebar(r) => return crate::sidebar::failed(self, r, error),
            Request::Composer(r) => return crate::composer::failed(self, r, error),
            Request::Hub(r) => return crate::hub::failed(self, r, error),
            Request::Git(r) => return crate::git::failed(self, r, error),
            Request::Search(r) => return crate::search::failed(self, r, error),
            Request::Models | Request::Modes => (),
        }
        let message = error["message"].as_str().unwrap_or("请求失败");
        self.notices.report_from(req.method(), message);
    }
    pub(super) fn response(&mut self, req: Request, r: &Value) -> io::Result<()> {
        match req {
            Request::Workbench(req) => crate::workbench::response(self, req, r),
            Request::Probe => self.rpc.probe = None,
            Request::Account(rpc) => crate::account::response(self, rpc, r),
            Request::AutoTitle(req) => crate::auto_title::response(self, req, r),
            Request::Settings(rpc) => crate::config::response(self, rpc, r),
            Request::Chat(req) => return self.chat_response(req, r),
            Request::Models => {
                self.config.models.extend(list(&r["data"]).cloned());
                if self.menu == Some(crate::Menu::Model) {
                    self.refresh_models();
                }
                if let Some(cursor) = r["nextCursor"].as_str() {
                    self.request(Request::Models, json!({"cursor":cursor}));
                }
            }
            Request::Modes => {
                self.config.collaboration = list(&r["data"]).any(|m| m["mode"] == "plan")
            }
            Request::Interaction(req) => crate::requests::response(self, req, r),
            Request::Sidebar(req) => crate::sidebar::response(self, req, r),
            Request::Composer(req) => crate::composer::response(self, req, r),
            Request::Hub(req) => crate::hub::response(self, req, r),
            Request::Git(req) => crate::git::response(self, req, r),
            Request::Search(req) => crate::search::response(self, req, r),
        }
        Ok(())
    }
}
