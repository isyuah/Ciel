use super::{Page, Request, RpcRequest};
use crate::{Menu, State};
use rune::TextEdit;
use serde_json::{Value, json};

pub(super) struct Pending {
    target: Value,
    pub loading: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Target {
    #[default]
    Uncommitted,
    Base,
    Commit,
    Custom,
}
#[derive(Default)]
pub(super) struct Draft {
    pub target: Target,
    pub separate: bool,
    pub base: TextEdit,
    pub commit: TextEdit,
    pub instructions: TextEdit,
}
impl Draft {
    fn value(&self) -> Result<Value, &'static str> {
        let base = self.base.text.trim();
        let sha = self.commit.text.trim();
        let instructions = self.instructions.text.trim();
        Ok(match self.target {
            Target::Uncommitted => json!({"type":"uncommittedChanges"}),
            Target::Base if !base.is_empty() && !base.starts_with('-') => {
                json!({"type":"baseBranch","branch":base})
            }
            Target::Base => return Err("请填写基准分支"),
            Target::Commit
                if (4..=64).contains(&sha.len()) && sha.bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                json!({"type":"commit","sha":sha,"title":null})
            }
            Target::Commit => return Err("请填写有效的提交 SHA"),
            Target::Custom if !instructions.is_empty() => {
                json!({"type":"custom","instructions":instructions})
            }
            Target::Custom => return Err("请填写审查规则"),
        })
    }
}
pub(super) fn start(s: &mut State) {
    let id = s.git.drawer.id;
    let draft = &s.git.drawer.review;
    let other_project = s.git.drawer.project != s.chats[id].project;
    let separate = draft.separate || other_project;
    let target = match draft.value() {
        Ok(v) => v,
        Err(e) => return s.toast(e),
    };
    let c = &s.chats[id];
    if s.git.reviews.contains_key(&id)
        || (!separate
            && (c.loading
                || c.busy()
                || c.waiting()
                || c.archived
                || c.deleted
                || !c.queue.is_empty()
                || c.status == "active"))
    {
        s.toast("请等当前任务结束，或选择独立审查会话");
        return;
    }
    let thread = c.thread.clone();
    let create = separate || thread.is_none();
    let resumed = c.resumed;
    let project = &s.git.drawer.project;
    let project_id = if other_project {
        crate::sidebar::project_id(s, project)
    } else {
        c.project_id.clone()
    };
    let params = json!({"cwd":project,"projectId":project_id,"model":c.options.model});
    s.git.reviews.insert(
        id,
        Pending {
            target,
            loading: !separate,
        },
    );
    if !separate {
        s.chats[id].loading = true;
    }
    if create {
        s.request(RpcRequest::Git(Request::Start(id, separate)), params);
    } else if !resumed {
        s.request(
            RpcRequest::Git(Request::Resume(id)),
            json!({"threadId":thread,"excludeTurns":true}),
        );
    } else {
        send(s, id);
    }
}
fn send(s: &mut State, id: usize) {
    // 0.180.0 accepts only inline delivery. An independent review already owns
    // a distinct running thread by this point.
    s.chats[id].loading = true;
    let pending = s.git.reviews.get_mut(&id).unwrap();
    pending.loading = true;
    let params = json!({"threadId":s.chats[id].thread,"target":pending.target,"delivery":"inline"});
    s.request(RpcRequest::Git(Request::Review(id)), params);
}
pub(super) fn fail(s: &mut State, req: Request, id: usize, message: String) {
    s.git.reviews.remove(&id);
    if !matches!(req, Request::Start(_, true)) {
        s.chats[id].loading = false;
        s.advance(id);
    }
    if s.menu == Some(Menu::Git) && s.git.drawer.page == Page::Review && s.git.drawer.id == id {
        s.git.drawer.error = Some(message);
    } else {
        s.error = Some(message);
    }
}
pub(super) fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Start(source, _) | Request::Resume(source) => {
            let Some(thread) = r["thread"]["id"].as_str().filter(|id| !id.is_empty()) else {
                return fail(s, req, source, "审查会话缺少 ID".into());
            };
            let id = if matches!(req, Request::Resume(_)) {
                if s.chats[source].thread.as_deref() != Some(thread) {
                    return fail(s, req, source, "恢复的审查会话不匹配".into());
                }
                source
            } else if matches!(req, Request::Start(_, false)) {
                if let Some(old) = s.rpc.threads.insert(thread.into(), source)
                    && old != source
                {
                    let old_chat = std::mem::take(&mut s.chats[old]);
                    s.chats[old].deleted = true;
                    s.chats[source].history = old_chat.history;
                    s.chats[source].approvals.extend(old_chat.approvals);
                    if s.active == old {
                        s.active = source;
                    }
                }
                s.assign_thread(source, thread.to_owned());
                if source == s.active {
                    s.prefs.last_thread = Some(thread.to_owned());
                }
                source
            } else {
                if s.rpc.threads.get(thread) == Some(&source)
                    || s.chats[source].thread.as_deref() == Some(thread)
                {
                    return fail(s, req, source, "未能创建独立审查会话".into());
                }
                s.register(&r["thread"]);
                let dest = s.rpc.threads[thread];
                let target = s.git.reviews.remove(&source).unwrap();
                s.git.reviews.insert(dest, target);
                s.chats[dest].options = s.chats[source].options.clone();
                s.rpc.select_branch = Some((source, dest));
                dest
            };
            let c = &mut s.chats[id];
            c.resumed = true;
            if matches!(req, Request::Start(..)) {
                c.read = true;
            }
            c.resolved_model = r["model"].as_str().map(str::to_owned);
            send(s, id);
        }
        Request::Review(id) => {
            let Some(turn) = r["turn"]["id"].as_str() else {
                return fail(s, req, id, "审查响应缺少轮次 ID".into());
            };
            if r["reviewThreadId"].as_str() != s.chats[id].thread.as_deref() {
                return fail(s, req, id, "审查响应的会话不匹配".into());
            }
            s.git.reviews.remove(&id);
            let c = &mut s.chats[id];
            c.loading = false;
            if c.completed_turn.as_deref() != Some(turn) && r["turn"]["status"] == "inProgress" {
                c.turn = Some(turn.into());
            }
            if s.menu == Some(Menu::Git)
                && s.git.drawer.id == id
                && s.git.drawer.page == Page::Review
            {
                s.menu = None;
            }
            s.advance(id);
            s.toast("已启动代码审查");
        }
        _ => unreachable!(),
    }
}
