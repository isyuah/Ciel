use super::*;
use crate::ChatId;

impl State {
    pub fn earlier(&mut self) {
        self.load_turns(self.sessions.active);
    }
    pub fn load_turns(&mut self, id: ChatId) {
        let c = &mut self.sessions[id];
        if c.history.loading {
            return;
        }
        c.history.loading = true;
        let params = json!({"threadId":c.meta.thread,"limit":24,"sortDirection":"desc","itemsView":"full","cursor":c.history.cursor});
        let generation = c.history.generation();
        self.chat_request(Request::Turns(id, generation), params);
    }
    pub fn submit(&mut self, mode: SendMode, tx: &mut Tx) {
        let id = self.sessions.active;
        if self.sessions[id].switching_directory() {
            self.toast("正在切换工作目录，请稍后发送");
            return;
        }
        if self.nav.deleting(id) {
            return;
        }
        let c = &mut self.sessions[id];
        if c.meta.archived || c.meta.deleted {
            self.notices.report("请先恢复会话再发送消息");
            return;
        }
        if c.input.draft.empty() || c.input.draft.text.is_composing() {
            return;
        }
        if c.input.history_edit.is_some() {
            self.submit_history_edit(tx);
            return;
        }
        if c.outbox.editing.is_some() {
            use crate::queue::EditAction;
            self.finish_edit(
                if mode == SendMode::Steer {
                    EditAction::Steer
                } else {
                    EditAction::Save
                },
                tx,
            );
            return;
        }
        c.input.prompt_height = None;
        let draft = std::mem::take(&mut c.input.draft);
        c.input.draft.text.focused = draft.text.focused;
        tx.focus("prompt", false);
        self.enqueue_draft(draft, mode, tx);
    }
    pub(crate) fn enqueue_draft(&mut self, draft: Draft, mode: SendMode, tx: &mut Tx) {
        let id = self.sessions.active;
        let c = &mut self.sessions[id];
        let mode = if c.busy() && !c.outbox.state.stopping() {
            mode
        } else {
            SendMode::Queue
        };
        c.outbox.delivery.clear_failed();
        c.outbox.next_message += 1;
        let message = Outgoing {
            id: c.outbox.next_message,
            draft,
            options: c.input.options.clone(),
            mode,
        };
        if mode == SendMode::Steer {
            let pos = c
                .outbox
                .queue
                .partition_point(|m| m.mode == SendMode::Steer);
            c.outbox.queue.insert(pos, message);
        } else {
            c.outbox.queue.push_back(message);
        }
        c.outbox.state.resume();
        self.menu = None;
        self.notices.clear_error();
        if c.meta.unread && c.meta.thread.is_some() {
            crate::sidebar::mark_read(self, id);
        }
        self.save_submission(id);
        tx.follow_edge();
        tx.scroll_to_bottom_instant("timeline");
        self.advance(id);
    }
    pub fn advance(&mut self, id: ChatId) {
        let c = &self.sessions[id];
        if c.switching_directory()
            || c.outbox.state != QueueState::Running
            || c.session.subscription.changing()
            || c.outbox.delivery.sending().is_some()
            || c.outbox.queue.is_empty()
            || c.history.loading
        {
            return;
        }
        if c.outbox
            .editing
            .as_ref()
            .is_some_and(|edit| edit.id == c.outbox.queue[0].id)
            || c.turn_state.id.is_some() && c.outbox.queue[0].mode != SendMode::Steer
        {
            return;
        }
        let config = self.next_thread_config(id);
        // Codex ignores MCP overrides on a subscribed thread. Release it between
        // turns and let the normal restore path pick up the queued model.
        if c.turn_state.id.is_none()
            && self.can_release_subscription(id)
            && config[crate::audio_tool::SERVER] != c.session.config[crate::audio_tool::SERVER]
        {
            self.release_subscription(id);
            return;
        }
        let c = &mut self.sessions[id];
        let mut msg = c.outbox.queue.pop_front().unwrap();
        if c.turn_state.id.is_none() {
            msg.mode = SendMode::Queue;
        }
        if msg.mode != SendMode::Steer {
            c.turn_state.issue = None;
            c.turn_state.retry = None;
        }
        self.nav.activity_changed();
        c.outbox.delivery.begin(msg);
        c.turn_state.failed = false;

        let reconfigure = c.turn_state.id.is_none()
            && config != c.session.config
            && (c.session.config.is_object() || config != json!({}));
        if (!c.session.subscribed() || reconfigure) && c.meta.thread.is_some() {
            let params = c.resume_params(config);
            self.chat_request(Request::Resume(id), params);
        } else if !c.session.subscribed() {
            self.chat_request(
                Request::Project(id),
                json!({"cwd":self.sessions[id].workspace.project,"excludeOrigins":true}),
            );
        } else {
            self.dispatch(id);
        }
    }
    pub fn dispatch(&mut self, id: ChatId) {
        let c = &mut self.sessions[id];
        if c.outbox.state.stopping() && c.turn_state.id.is_none() {
            c.restore();
            c.turn_state.failed = false;
            self.save_draft(id);
            return;
        }
        if c.turn_state.id.is_none() && c.session.generative != Some(self.prefs.generative) {
            let mode = self.prefs.generative;
            let instructions = crate::parts::instructions("", mode);
            let params = json!({"threadId":c.meta.thread,"items":[{"type":"message","role":"developer","content":[{"type":"input_text","text":instructions}]}]});
            self.chat_request(Request::Mode(id, mode), params);
            return;
        }
        if c.workspace.switched && !c.workspace.project.is_dir() {
            c.fail_send("工作目录已失效，请重新选择目录");
            self.save_draft(id);
            return;
        }
        let message = c.outbox.delivery.sending().unwrap();
        let mut params = message.params(c, &self.config);
        let request = if message.mode == SendMode::Steer {
            Request::Steer(id)
        } else {
            c.turn_state.model = Some(
                message
                    .options
                    .model
                    .clone()
                    .or_else(|| c.runtime.resolved_model.clone())
                    .unwrap_or_else(|| self.config.default_model().into()),
            );
            crate::workbench::browser::agent::configure(self, id, &mut params);
            Request::Send(id)
        };
        self.chat_request(request, params);
    }
    pub fn retry_failed_send(&mut self, tx: &mut Tx) {
        let id = self.sessions.active;
        let c = &mut self.sessions[id];
        if c.busy()
            || c.history.loading
            || c.meta.archived
            || c.meta.deleted
            || self.nav.deleting(id)
        {
            return;
        }
        let Some(failed) = c.outbox.delivery.take_failed() else {
            return;
        };
        c.outbox.state.resume();
        c.turn_state.failed = false;
        c.turn_state.issue = None;
        c.outbox.queue.push_front(failed.message);
        self.notices.clear_error();
        self.save_draft(id);
        tx.scroll_to_bottom_instant("timeline");
        self.advance(id);
    }
    pub fn edit_failed_send(&mut self, tx: &mut Tx) {
        let id = self.sessions.active;
        if self.nav.deleting(id) {
            return;
        }
        let c = &mut self.sessions[id];
        if !matches!(c.outbox.delivery, Delivery::Failed(_)) {
            return;
        }
        if c.input.history_edit.is_some() || c.outbox.editing.is_some() {
            self.toast("请先完成或取消当前编辑，再放回失败消息");
            return;
        }
        if !c.input.draft.empty() {
            self.toast("输入框已有草稿，请先清空或发送后再放回编辑");
            return;
        }
        let Some(failed) = c.outbox.delivery.take_failed() else {
            return;
        };
        let mut draft = failed.message.draft;
        let end = draft.text.text.len();
        draft.text.set_caret(end);
        draft.text.focused = true;
        c.input.draft = draft;
        c.input.options = failed.message.options;
        c.input.prompt_height = None;
        if c.outbox.queue.is_empty() {
            c.outbox.state.resume();
        }
        c.turn_state.failed = false;
        c.turn_state.issue = None;
        self.notices.clear_error();
        self.save_draft(id);
        self.reset_prompt_context(tx);
        tx.follow_edge();
    }
    pub fn discard_failed_send(&mut self) {
        let id = self.sessions.active;
        if self.nav.deleting(id) {
            return;
        }
        let c = &mut self.sessions[id];
        if c.outbox.delivery.take_failed().is_none() {
            return;
        }
        if c.outbox.queue.is_empty() {
            c.outbox.state.resume();
        }
        c.turn_state.failed = false;
        c.turn_state.issue = None;
        self.notices.clear_error();
        self.save_draft(id);
    }
    pub fn stop(&mut self) {
        self.stop_chat(self.sessions.active);
    }
    pub fn stop_chat(&mut self, id: ChatId) {
        if self.sessions[id].outbox.state.stopping() {
            return;
        }
        self.sessions[id].outbox.state.stop();
        self.workbench.revoke_browser(id);
        self.save_draft(id);
        if self.sessions[id].turn_state.id.is_some() {
            self.interrupt(id);
        }
    }
    pub fn interrupt(&mut self, id: ChatId) {
        let c = &self.sessions[id];
        self.chat_request(
            Request::Stop(id),
            json!({"threadId":c.meta.thread,"turnId":c.turn_state.id}),
        );
    }
}
