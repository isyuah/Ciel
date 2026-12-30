use super::{Choice, Request, Rpc};
use crate::ChatId;
use crate::{State, references::Inline};
use rune::Tx;
use serde_json::{Value, json};
use std::{
    ops::Range,
    path::Path,
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

pub(super) struct Pending {
    id: u64,
    chat: ChatId,
    edit: Option<u64>,
    range: Range<usize>,
    token: String,
    pub title: String,
    diff: Option<Receiver<Result<String, String>>>,
    deadline: f64,
}
impl Pending {
    fn current(&self, s: &State) -> bool {
        let c = s.current();
        s.sessions.active == self.chat
            && !c.meta.deleted
            && c.outbox.editing.as_ref().map(|e| e.id) == self.edit
            && c.input.draft.text.text.get(self.range.clone()) == Some(&self.token)
    }
}

pub(super) fn begin(s: &mut State, choice: Choice, range: Range<usize>, tx: &mut Tx) {
    let id = s.suggest.next_id();
    let c = s.current();
    let title = match choice {
        Choice::Thread(i) => format!("会话 · {}", s.sessions[i].title()),
        Choice::Clipboard => "剪贴板".to_owned(),
        Choice::Diff => "Git 变更".to_owned(),
        _ => unreachable!(),
    };
    let mut pending = Pending {
        id,
        chat: s.sessions.active,
        edit: c.outbox.editing.as_ref().map(|e| e.id),
        token: c.input.draft.text.text[range.clone()].to_owned(),
        range,
        title,
        diff: None,
        deadline: tx.clock() + 30.,
    };
    tx.wake_after(Duration::from_secs(30));
    match choice {
        Choice::Clipboard => {
            s.suggest.pending = Some(pending);
            tx.read_clipboard(move |s: &mut State, content, tx| {
                finish(s, id, Ok(content.text().to_owned()));
                tx.follow_edge();
            });
        }
        Choice::Thread(i) => {
            s.suggest.pending = Some(pending);
            s.request(Rpc::Composer(Request::Thread(id)),json!({
                "threadId":s.sessions[i].meta.thread,"limit":8,"sortDirection":"desc","itemsView":"full","deferImages":true
            }));
        }
        Choice::Diff => {
            let dir = c.workspace.project.clone();
            let wake = s.waker.clone().unwrap();
            let (send, receive) = mpsc::channel();
            pending.diff = Some(receive);
            s.suggest.pending = Some(pending);
            if let Err(e) = std::thread::Builder::new()
                .name("composer-diff".into())
                .spawn(move || {
                    crate::crash::register_thread();
                    if send.send(diff(&dir)).is_ok() {
                        wake();
                    }
                })
            {
                finish(s, id, Err(e.to_string()));
            }
        }
        _ => unreachable!(),
    }
}

pub(super) fn finish(s: &mut State, id: u64, result: Result<String, String>) {
    if s.suggest.pending.as_ref().is_none_or(|p| p.id != id) {
        return;
    }
    let pending = s.suggest.pending.take().unwrap();
    if !pending.current(s) {
        return;
    }
    let text = match result {
        Ok(text) if !text.trim().is_empty() => text,
        Ok(_) => {
            s.toast(format!("{}中没有可引用的内容", pending.title));
            return;
        }
        Err(e) => {
            s.toast(format!("引用{}失败 · {e}", pending.title));
            return;
        }
    };
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let (a, b) = edit.range();
    let label = format!("@{}", pending.title);
    let end = pending.range.end;
    Inline::Text(&text).insert(edit, pending.range, &label);
    // Typing after the selected token while waiting should leave the caret after the new text.
    if a >= end {
        let after = edit.focus;
        edit.set_selection(after + (a - end), after + (b - end));
    }
    s.suggest.recall = None;
    s.menu = None;
    s.save_draft(s.sessions.active);
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(p) = &s.suggest.pending else {
        return false;
    };
    if !p.current(s) {
        s.suggest.pending = None;
        return true;
    }
    let result = if tx.clock() >= p.deadline {
        Err("读取超时".to_owned())
    } else {
        match p.diff.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Disconnected)) => Err("Git 读取中断".to_owned()),
            _ => return false,
        }
    };
    finish(s, p.id, result);
    tx.follow_edge();
    true
}

pub(super) fn response(s: &mut State, id: u64, r: &Value) {
    let Some(pending) = s.suggest.pending.as_ref().filter(|p| p.id == id) else {
        return;
    };
    let mut entries = vec![];
    let Some(turns) = r["data"].as_array() else {
        finish(s, id, Err("会话数据格式错误".into()));
        return;
    };
    for turn in turns.iter().rev() {
        for item in turn["items"].as_array().into_iter().flatten() {
            match item["type"].as_str() {
                Some("userMessage") => {
                    let text = item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|part| part["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.is_empty() {
                        entries.push(format!("用户：{text}"));
                    }
                }
                Some("agentMessage" | "plan") => {
                    if let Some(text) = item["text"].as_str().filter(|v| !v.is_empty()) {
                        entries.push(format!("助手：{text}"));
                    }
                }
                _ => (),
            }
        }
    }
    let body = if entries.is_empty() {
        String::new()
    } else {
        format!(
            "\n[{}，最近 {} 轮]\n{}\n[/会话]\n",
            pending.title,
            turns.len(),
            entries.join("\n\n")
        )
    };
    finish(s, id, Ok(body));
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command
        .current_dir(dir)
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
fn diff(dir: &Path) -> Result<String, String> {
    let status = git(dir, &["status", "--short", "--untracked-files=normal"])?;
    if status.is_empty() {
        return Ok(String::new());
    }
    let staged = git(
        dir,
        &["diff", "--no-ext-diff", "--no-textconv", "--cached", "--"],
    )?;
    let working = git(dir, &["diff", "--no-ext-diff", "--no-textconv", "--"])?;
    Ok(format!(
        "\n[Git 变更]\n{status}\n[已暂存]\n{staged}\n[未暂存]\n{working}\n[/Git 变更]\n"
    ))
}
