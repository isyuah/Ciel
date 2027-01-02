use super::*;

impl State {
    pub fn open_thread(&mut self, thread: &str) {
        self.menu = None;
        self.sessions.open = Some((self.sessions.active, thread.into()));
        self.sessions.open_restoring = false;
        self.preview_thread(thread);
    }
    pub fn preview_thread(&mut self, thread: &str) {
        if !self.rpc.ready
            || self.sessions.threads.contains_key(thread)
            || self.sessions.reading.contains_key(thread)
        {
            return;
        }
        let serial = self.rpc.serial as usize + 1;
        self.sessions.reading.insert(thread.into(), serial);
        self.chat_request(
            Request::Read(serial),
            json!({"threadId":thread,"includeTurns":false}),
        );
    }
    pub fn threads(&mut self) {
        if self.sessions.loading {
            return;
        }
        if self.sessions.retry {
            self.notices.clear_error_from(Request::Threads.method());
        }
        self.nav.invalidate();
        self.sessions.loading = true;
        self.sessions.retry = false;
        self.chat_request(
            Request::Threads,
            json!({
                "cursor":self.sessions.cursor, "limit":80, "sortKey":"recency_at", "modelProviders":[],
                "sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]
            }),
        );
    }
    pub fn register(&mut self, t: &Value) {
        let Some(thread) = string(&t["id"]) else {
            return;
        };
        let id = self.sessions.register(&thread);
        let c = &mut self.sessions[id];
        if c.meta.deleted {
            return;
        }
        let fresh = c.meta.thread.is_none();
        let prev_updated = c.meta.metadata_updated;
        if !fresh
            && t["updatedAt"]
                .as_i64()
                .is_some_and(|time| time < c.meta.metadata_updated)
        {
            return;
        }
        c.meta.metadata_updated = t["updatedAt"].as_i64().unwrap_or(c.meta.metadata_updated);
        if let Some(path) = t["path"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            && c.runtime.rollout_path.as_ref() != Some(&path)
        {
            c.runtime.rollout_path = Some(path);
            c.runtime.usage_loaded = false;
        }
        if !fresh && !c.session.subscribed() && c.meta.metadata_updated > prev_updated {
            c.runtime.usage_loaded = false;
            c.runtime.route_fetched = false;
        }
        if let Some(provider) = string(&t["modelProvider"]).filter(|s| !s.is_empty()) {
            c.runtime.provider = Some(provider);
        }
        // thread/list may report the creation cwd even after a successful cold resume.
        if fresh
            && let Some(saved) = self
                .drafts
                .as_ref()
                .and_then(|db| db.directories.get(&thread))
        {
            c.workspace.project = saved.clone();
            c.workspace.switched = true;
        } else if !c.workspace.switched
            && !c.switching_directory()
            && let Some(cwd) = t["cwd"].as_str()
        {
            c.workspace.project = PathBuf::from(cwd);
        }
        c.workspace.section = t["section"].clone();
        c.meta.thread = Some(thread.clone());
        c.meta.preview = string(&t["preview"]).unwrap_or_default();
        let source = &t["source"]["subAgent"];
        let spawn = &source["thread_spawn"];
        c.meta.parent = string(&t["parentThreadId"])
            .or_else(|| string(&spawn["parent_thread_id"]))
            .or_else(|| string(&t["attachedToThreadId"]));
        c.meta.subagent = !source.is_null() || c.meta.parent.is_some();
        c.meta.nickname = string(&t["agentNickname"])
            .or_else(|| string(&spawn["agent_nickname"]))
            .unwrap_or_default();
        c.meta.agent_role = string(&t["agentRole"])
            .or_else(|| string(&spawn["agent_role"]))
            .unwrap_or_default();
        c.meta.name = string(&t["name"]).unwrap_or_else(|| c.meta.nickname.clone());
        if fresh || !c.workspace.switched && !c.switching_directory() {
            c.workspace.branch = string(&t["gitInfo"]["branch"]).unwrap_or_default();
        }
        c.meta.updated = t["recencyAt"]
            .as_i64()
            .or_else(|| t["updatedAt"].as_i64())
            .unwrap_or_default();
        c.update_status(&t["status"]);
        c.runtime.resolved_model = string(&t["model"]);
        if fresh {
            c.input.options.model = string(&t["model"]);
            c.input.options.effort = string(&t["reasoningEffort"]);
            c.input.options.plan = self.prefs.plan_threads.contains(&thread);
        }
        if !c.switching_directory() {
            crate::sidebar::resolve_project(self, id, string(&t["projectId"]));
        }
    }
}
