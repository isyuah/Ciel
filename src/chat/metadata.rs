use super::*;

impl State {
    pub fn open_thread(&mut self, thread: &str) {
        self.menu = None;
        self.rpc.open = Some((self.active, thread.into()));
        self.rpc.open_restoring = false;
        self.preview_thread(thread);
    }
    pub fn preview_thread(&mut self, thread: &str) {
        if !self.rpc.ready
            || self.rpc.threads.contains_key(thread)
            || self.rpc.reading.contains_key(thread)
        {
            return;
        }
        let serial = self.rpc.serial as usize + 1;
        self.rpc.reading.insert(thread.into(), serial);
        self.chat_request(
            Request::Read(serial),
            json!({"threadId":thread,"includeTurns":false}),
        );
    }
    pub fn threads(&mut self) {
        if self.rpc.loading {
            return;
        }
        self.nav.invalidate();
        self.rpc.loading = true;
        self.chat_request(
            Request::Threads,
            json!({
                "cursor":self.rpc.cursor, "limit":80, "sortKey":"recency_at", "modelProviders":[],
                "sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]
            }),
        );
    }
    pub fn register(&mut self, t: &Value) {
        let Some(thread) = string(&t["id"]) else {
            return;
        };
        let id = *self.rpc.threads.entry(thread.clone()).or_insert_with(|| {
            self.chats.push(Chat::default());
            self.chats.len() - 1
        });
        let c = &mut self.chats[id];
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
        if !fresh && !c.session.resumed && c.meta.metadata_updated > prev_updated {
            c.runtime.usage_loaded = false;
            c.runtime.route_fetched = false;
        }
        if let Some(provider) = string(&t["modelProvider"]).filter(|s| !s.is_empty()) {
            c.runtime.provider = Some(provider);
        }
        c.workspace.project = PathBuf::from(t["cwd"].as_str().unwrap_or_default());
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
        c.workspace.branch = string(&t["gitInfo"]["branch"]).unwrap_or_default();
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
        crate::sidebar::resolve_project(self, id, string(&t["projectId"]));
    }
}
