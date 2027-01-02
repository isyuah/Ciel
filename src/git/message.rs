use super::{Changes, Kind, Outcome, repo, repository, run, visible};
use crate::{State, ui};
use rune::{El, TextEdit};

pub(super) struct Generation {
    token: u64,
    model: String,
    expected: Changes,
    subject: String,
    body: String,
    answer: Option<String>,
}

pub(crate) fn generating(s: &State, token: u64) -> bool {
    let d = &s.git.drawer;
    visible(s)
        && s.rpc.ready
        && s.sessions.active == d.id
        && s.git.epoch == token
        && d.generation.as_ref().is_some_and(|g| {
            g.token == token
                && g.subject == d.commit.text
                && g.body == d.body.text
                && !d.commit.is_composing()
                && !d.body.is_composing()
                && repository(s).is_some_and(|r| r.staged == g.expected)
        })
}

pub(super) fn button(s: &State) -> El {
    if s.git.drawer.generation.is_some() {
        return ui::secondary("取消生成")
            .key("git-cancel-generation")
            .on_press(|s: &mut State| s.git.drawer.generation = None);
    }
    let local = !s.rpc.ready || s.model_name().is_empty();
    let (label, help) = if local {
        ("生成文件摘要", "按暂存文件生成本地摘要".to_owned())
    } else {
        (
            "生成提交说明",
            format!("用 {} 根据暂存差异生成标题和正文", s.model_name()),
        )
    };
    ui::secondary(label)
        .key("git-generate")
        .help(help)
        .disabled(s.git.job.is_some() || s.git.refresh)
        .on_press(|s: &mut State| {
            if !s.rpc.ready || s.model_name().is_empty() {
                s.git.drawer.commit = TextEdit::new(repository(s).unwrap().staged.subject());
                return;
            }
            generate(s);
        })
}

fn generate(s: &mut State) {
    let repo = repository(s).unwrap();
    let expected = repo.staged.clone();
    let root = repo.location.current.path.clone();
    let model = s.model_name().to_owned();
    s.git.epoch += 1;
    let token = s.git.epoch;
    let d = &mut s.git.drawer;
    d.error = None;
    d.generation = Some(Generation {
        token,
        model,
        expected: expected.clone(),
        subject: d.commit.text.clone(),
        body: d.body.text.clone(),
        answer: None,
    });
    run(s, Kind::Read(token), move || {
        let patch = repo::text(repo::run(
            repo::command(&root)
                .args(repo::DIFF)
                .args(["--cached", "--unified=2", "--"]),
            None,
        )?)?;
        if patch.trim().is_empty()
            || Changes::stat(repo::command(&root).args(repo::DIFF).arg("--cached"))? != expected
        {
            return Err("暂存区已变化，请刷新后再生成".into());
        }
        let max = 64 * 1024;
        let prompt = if patch.len() > max {
            let files = expected
                .files
                .iter()
                .take(150)
                .map(|file| file.title())
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "共 {} 个暂存文件。文件和差异节选如下。\n{files}\n{}",
                expected.files.len(),
                &patch[..patch.floor_char_boundary(max)]
            )
        } else {
            patch
        };
        Ok(Outcome::Prompt(prompt))
    });
}

pub(super) fn send(s: &mut State, prompt: String) {
    if generating(s, s.git.epoch) {
        let g = s.git.drawer.generation.as_ref().unwrap();
        crate::auto_title::commit_message(s, g.token, g.model.clone(), prompt);
    }
}

pub(crate) fn generated(s: &mut State, token: u64, answer: Option<String>) {
    if !generating(s, token) {
        return;
    }
    if let Some(answer) = answer {
        s.git.drawer.generation.as_mut().unwrap().answer = Some(answer);
        // Rescan before installing a suggestion in case another Git client changed the index.
        s.git.refresh = true;
    } else {
        s.git.drawer.generation = None;
        s.git.drawer.error = Some("生成提交说明失败，请检查当前模型后重试".into());
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    if s.git.drawer.generation.is_some() && !generating(s, s.git.epoch) {
        s.git.drawer.generation = None;
        return true;
    }
    false
}

pub(super) fn accept(s: &mut State) {
    if poll(s) {
        s.toast("暂存区或草稿已变化，生成已取消");
        return;
    }
    let d = &mut s.git.drawer;
    if let Some(answer) = d.generation.as_mut().and_then(|g| g.answer.take()) {
        let (subject, body) = answer.split_once('\n').unwrap_or((&answer, ""));
        d.commit = TextEdit::new(subject.trim());
        d.body = TextEdit::new(body.trim());
        d.generation = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::{self, repo::Repo, tests::RepoTest},
        test_support,
    };
    use rune::Tx;
    use serde_json::json;
    use std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    };

    #[test]
    fn commit_suggestion_uses_only_staged_changes_and_preserves_new_edits() {
        let test = RepoTest::new();
        let root = &test.0;
        let path = root.join("主 文件.txt");
        fs::write(&path, "staged content\n").unwrap();
        repo::stage(root, &[]).unwrap();
        fs::write(&path, "unstaged content\n").unwrap();
        let (mut s, requests) = test_support::connected();
        let (wake, ready) = mpsc::channel();
        s.waker = Some(Arc::new(move || wake.send(()).unwrap()));
        let mut tx = Tx::default();
        s.sessions.current_mut().workspace.project = root.clone();
        s.sessions.current_mut().input.options.model = Some("example".into());
        s.open_git(s.sessions.active);
        s.git.repo = Some(Repo::read(root).unwrap());
        s.git.scanned = Some(root.clone());
        s.git.refresh = false;
        generate(&mut s);
        ready.recv_timeout(Duration::from_secs(20)).unwrap();
        git::poll(&mut s, &mut tx);
        crate::auto_title::poll(&mut s, 1., &mut tx);
        let start = requests.try_recv().unwrap();
        assert_eq!(start["params"]["ephemeral"], true);
        assert_eq!(start["params"]["sandbox"], "read-only");
        s.receive(json!({"id":start["id"],"result":{"model":"example","isolatedDynamicTools":true,"thread":{"id":"worker","ephemeral":true}}})).unwrap();
        let turn = requests.try_recv().unwrap();
        let prompt = turn["params"]["input"][0]["text"].as_str().unwrap();
        assert!(prompt.contains("+staged content") && !prompt.contains("unstaged content"));
        s.receive(json!({"id":turn["id"],"result":{"turn":{"id":"summary"}}}))
            .unwrap();
        s.receive(json!({"method":"turn/completed","params":{"threadId":"worker","turn":{"id":"summary","status":"completed","items":[{"type":"agentMessage","text":"更新示例内容\n\n记录已暂存的内容。"}]}}})).unwrap();
        assert!(s.git.refresh);
        let scan = Repo::read(root).unwrap();
        git::finish(
            &mut s,
            Kind::Scan(root.clone()),
            Ok(Outcome::Scan(Box::new(scan))),
            &mut tx,
        );
        assert_eq!(s.git.drawer.commit.text, "更新示例内容");
        assert_eq!(s.git.drawer.body.text, "记录已暂存的内容。");
        assert!(s.sessions.threads.is_empty());
        assert_eq!(requests.try_recv().unwrap()["method"], "thread/unsubscribe");
        let token = s.git.epoch;
        s.git.drawer.generation = Some(Generation {
            token,
            model: "example".into(),
            expected: s.git.repo.as_ref().unwrap().staged.clone(),
            subject: s.git.drawer.commit.text.clone(),
            body: s.git.drawer.body.text.clone(),
            answer: None,
        });
        s.git.drawer.commit = TextEdit::new("已手动修改");
        generated(&mut s, token, Some("迟到的响应".into()));
        assert!(poll(&mut s));
        assert_eq!(s.git.drawer.commit.text, "已手动修改");
    }
}
