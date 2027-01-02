use super::*;
use crate::{ChatId, sidebar};
use std::{collections::HashSet, path::Path};

pub(super) struct Change {
    target: PathBuf,
    project: Option<String>,
    branch: String,
    turns: Vec<String>,
    cursors: HashSet<String>,
    rollback: bool,
}

impl Chat {
    pub fn switching_directory(&self) -> bool {
        self.workspace.change.is_some()
    }

    pub fn turn_directory(&self, turn: &str) -> &Path {
        self.workspace
            .origins
            .as_ref()
            .and_then(|paths| paths.get(turn))
            .unwrap_or(&self.workspace.project)
    }

    pub fn item_directory(&self, index: usize) -> &Path {
        self.history
            .items
            .get(index)
            .map_or(&self.workspace.project, |item| {
                self.turn_directory(item.turn())
            })
    }

    pub(crate) fn resume_directory(&self) -> Option<&Path> {
        if let Some(change) = &self.workspace.change
            && !change.rollback
        {
            return Some(&change.target);
        }
        (self.workspace.switched || self.switching_directory()).then_some(&self.workspace.project)
    }

    pub(crate) fn matches_resume(&self, response: &Value) -> bool {
        self.resume_directory().is_none_or(|path| {
            response["thread"]["id"].as_str() == self.meta.thread.as_deref()
                && response["cwd"]
                    .as_str()
                    .is_some_and(|actual| sidebar::same_path(path, Path::new(actual)))
                && path.is_dir()
        })
    }
}

impl State {
    pub(crate) fn directory_blocker(&self, id: ChatId) -> Option<&'static str> {
        let chat = &self.sessions[id];
        let thread = chat.meta.thread.as_deref()?;
        if !self.rpc.ready {
            return Some("请先连接 Codex");
        }
        if self.drafts.is_none() {
            return Some("本地存储不可用，无法保存工作目录");
        }
        if chat.switching_directory() {
            return Some("正在切换工作目录");
        }
        if chat.meta.subagent || chat.meta.archived || chat.meta.deleted {
            return Some("仅可切换未归档的主会话");
        }
        if chat.waiting() {
            return Some("请先处理待审批或待回答的请求");
        }
        if chat.busy() || chat.meta.status == "active" {
            return Some("请等当前任务结束后再切换工作目录");
        }
        if chat.has_optimistic_message()
            || chat.outbox.editing.is_some()
            || self.pending_content(chat).queued > 0
        {
            return Some("请先处理待发送消息");
        }
        if !chat.can_change_history()
            || chat.turn_state.plan.creating()
            || self.nav.deleting(id)
            || self.hub.using_thread(thread)
            || self.directory_request_pending(id)
            || crate::git::directory_busy(self, id)
        {
            return Some("任务或会话操作尚未结束，请稍后切换工作目录");
        }
        if self.workbench.unsaved(id) {
            return Some("请先保存工作台中编辑的文件");
        }
        None
    }

    pub(crate) fn change_directory(
        &mut self,
        id: ChatId,
        target: PathBuf,
        project: Option<String>,
        branch: String,
    ) {
        if self.sessions[id].meta.thread.is_none() {
            return self.toast("会话已变更，请重新选择");
        }
        if let Some(reason) = self.directory_blocker(id) {
            return self.toast(reason);
        }
        let chat = &mut self.sessions[id];
        if sidebar::same_path(&target, &chat.workspace.project) {
            return;
        }
        if !target.is_absolute() || !target.is_dir() {
            return self.toast("目标工作目录已失效，请重新选择");
        }
        chat.workspace.change = Some(Box::new(Change {
            target,
            project,
            branch,
            turns: Vec::new(),
            cursors: HashSet::new(),
            rollback: false,
        }));
        self.directory_page(id, Value::Null);
    }

    fn directory_page(&mut self, id: ChatId, cursor: Value) {
        let params = json!({
            "threadId":self.sessions[id].meta.thread,
            "itemsView":"notLoaded",
            "limit":200,
            "sortDirection":"desc",
            "cursor":cursor,
        });
        self.chat_request(Request::DirectoryTurns(id), params);
    }

    pub(super) fn directory_turns(&mut self, id: ChatId, response: &Value) {
        let chat = &mut self.sessions[id];
        let Some(change) = &mut chat.workspace.change else {
            return;
        };
        let Some(turns) = response["data"].as_array() else {
            return self.cancel_directory(id);
        };
        let mut reached_previous = false;
        for turn in turns {
            let Some(key) = turn["id"].as_str() else {
                return self.cancel_directory(id);
            };
            if turn["status"] == "inProgress" {
                return self.cancel_directory(id);
            }
            if chat
                .workspace
                .origins
                .as_ref()
                .is_some_and(|map| map.contains_key(key))
            {
                reached_previous = true;
                break;
            }
            change.turns.push(key.into());
        }
        if !reached_previous && let Some(cursor) = response["nextCursor"].as_str() {
            if !change.cursors.insert(cursor.into()) {
                return self.cancel_directory(id);
            }
            return self.directory_page(id, json!(cursor));
        }
        if !change.target.is_dir()
            || chat.busy()
            || chat.waiting()
            || chat.meta.status == "active"
            || chat.meta.deleted
            || chat.meta.archived
        {
            return self.cancel_directory(id);
        }
        // Pin the last committed directory before the server can change it, including across a disconnect.
        let thread = chat.meta.thread.as_deref().unwrap();
        if !chat.workspace.switched
            && let Some(db) = &mut self.drafts
            && let Err(error) = db.save_directory(
                thread,
                &chat.workspace.project,
                &chat.workspace.project,
                &[],
            )
        {
            tracing::warn!(chat=id.0,code=?error.sqlite_error_code(),"保存原工作目录失败");
            return self.cancel_directory(id);
        }
        chat.workspace.switched = true;
        self.restart_directory(id);
    }

    fn restart_directory(&mut self, id: ChatId) {
        let chat = &mut self.sessions[id];
        chat.session.subscription = Subscription::Releasing;
        let params = json!({"threadId":chat.meta.thread});
        self.chat_request(Request::Unsubscribe(id), params);
    }

    pub(super) fn directory_resumed(&mut self, id: ChatId, response: &Value) {
        let chat = &mut self.sessions[id];
        if !chat.matches_resume(response)
            || chat.busy()
            || chat.waiting()
            || response["thread"]["status"]["type"] == "active"
        {
            return self.rollback_directory(id);
        }
        chat.session.access = None;
        chat.resumed_from(response);
        let change = chat.workspace.change.as_ref().unwrap();
        let (project, branch) = if change.rollback {
            (&chat.workspace.server_project, &chat.workspace.branch)
        } else {
            (&change.project, &change.branch)
        };
        let params = json!({
            "threadId":chat.meta.thread,
            "projectId":project.as_deref().unwrap_or_default(),
            "gitInfo":{"branch":(!branch.is_empty()).then_some(branch)},
        });
        self.chat_request(Request::DirectoryMetadata(id), params);
    }

    pub(super) fn directory_saved(&mut self, id: ChatId, response: &Value) {
        let chat = &mut self.sessions[id];
        let Some(change) = &chat.workspace.change else {
            return;
        };
        let thread = chat.meta.thread.as_deref().unwrap();
        let result = &response["thread"];
        let project = string(&result["projectId"]).filter(|p| !p.is_empty());
        let expected = if change.rollback {
            &chat.workspace.server_project
        } else {
            &change.project
        };
        if result["id"] != thread
            || chat.meta.deleted
            || chat.meta.archived
            || chat.busy()
            || chat.waiting()
            || !chat.session.subscribed()
            || &project != expected
            || !chat.resume_directory().unwrap().is_dir()
        {
            return self.rollback_directory(id);
        }
        if change.rollback {
            return self.cancel_directory(id);
        }
        if let Some(db) = &mut self.drafts
            && let Err(error) = db.save_directory(
                thread,
                &change.target,
                &chat.workspace.project,
                &change.turns,
            )
        {
            tracing::warn!(chat=id.0,code=?error.sqlite_error_code(),"提交工作目录失败");
            return self.rollback_directory(id);
        }
        let change = chat.workspace.change.take().unwrap();
        let origins = chat.workspace.origins.get_or_insert_default();
        for key in change.turns {
            origins
                .entry(key)
                .or_insert_with(|| chat.workspace.project.clone());
        }
        chat.workspace.project = change.target;
        chat.workspace.branch = change.branch;
        chat.turn_state.has_diff = false;
        chat.turn_state.retry = None;
        chat.turn_state.completed = None;
        chat.outbox.state.pause();
        sidebar::resolve_project(self, id, project);
        crate::hub::subscription_ready(self, id);
        crate::timeline::reindexed(self, id);
        crate::git::directory_changed(self, id);
        self.workbench
            .directory_changed(id, &self.sessions[id].workspace.project);
        self.save_workspace(id);
        if self.sessions.active == id {
            let path = self.current().workspace.project.clone();
            sidebar::reveal_project(self, &path);
            crate::composer::disconnect(self);
            crate::composer::ready(self);
            self.rpc.focus_prompt = true;
        }
        self.park_history(id);
        self.toast("已切换工作目录");
    }

    pub(super) fn rollback_directory(&mut self, id: ChatId) {
        let chat = &mut self.sessions[id];
        let occupied = chat.busy() || chat.waiting();
        let Some(change) = &mut chat.workspace.change else {
            return;
        };
        tracing::warn!(
            chat = id.0,
            rollback = change.rollback,
            "工作目录切换未能确认"
        );
        if change.rollback || occupied || chat.meta.deleted || chat.meta.archived {
            chat.session.subscription = Subscription::Inactive;
            chat.workspace.change = None;
            chat.outbox.state.pause();
            self.notices
                .report("无法确认原工作目录，已暂停发送。重新连接后将校验目录");
            return;
        }
        change.rollback = true;
        self.restart_directory(id);
    }

    pub(super) fn cancel_directory(&mut self, id: ChatId) {
        let chat = &mut self.sessions[id];
        chat.workspace.change = None;
        chat.session.pending_config = Value::Null;
        chat.outbox.state.pause();
        self.notices.report("工作目录切换失败，已保留原目录");
        self.park_history(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{connected, take};

    #[test]
    fn rejected_project_restores_the_original_thread_and_blocks_overlapping_switches() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (mut s, rx) = connected();
        s.open_store(&a.path().join("local.sqlite3"), std::sync::Arc::new(|| {}))
            .unwrap();
        let old = json!({"id":"t","cwd":a.path(),"projectId":"a"});
        s.register(&old);
        let id = s.sessions.threads["t"];
        s.sessions.active = id;
        let switch = |s: &mut State| {
            s.change_directory(id, b.path().into(), Some("b".into()), String::new())
        };
        s.sessions[id].meta.status = "waitingOnApproval".into();
        switch(&mut s);
        assert!(rx.try_recv().is_err());
        s.sessions[id].meta.status = "idle".into();
        switch(&mut s);
        switch(&mut s);
        let reply = |s: &mut State, method: &str, result: Value| {
            let req = take(&rx, method);
            s.receive(json!({"id":req["id"],"result":result})).unwrap();
            req["params"].clone()
        };
        reply(&mut s, "thread/turns/list", json!({"data":[]}));
        reply(&mut s, "thread/unsubscribe", json!({"status":"notLoaded"}));
        reply(
            &mut s,
            "thread/resume",
            json!({"cwd":b.path(),"thread":{"id":"t"}}),
        );
        let metadata = take(&rx, "thread/metadata/update");
        s.receive(json!({"id":metadata["id"],"error":{"code":-32600,"message":"project deleted"}}))
            .unwrap();
        reply(
            &mut s,
            "thread/unsubscribe",
            json!({"status":"unsubscribed"}),
        );
        let params = reply(
            &mut s,
            "thread/resume",
            json!({"cwd":a.path(),"thread":old}),
        );
        assert_eq!(params["cwd"], json!(a.path()));
        let params = reply(&mut s, "thread/metadata/update", json!({"thread":old}));
        assert_eq!(params["projectId"], "a");
        assert!(!s.current().switching_directory());
        assert_eq!(s.current().workspace.project, a.path());
        assert!(s.current().session.subscribed());
        let invalid = b.path().to_owned();
        b.close().unwrap();
        s.change_directory(id, invalid, None, String::new());
        assert!(!s.current().switching_directory());
        assert!(rx.try_recv().is_err());
    }
}
