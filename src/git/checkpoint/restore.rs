use super::*;

use super::preflight::{capture, current};
pub fn reverted(s: &mut State, id: ChatId, success: bool) {
    if success {
        clear(s, id);
        s.git.refresh = true;
    }
    let h = &mut s.git.history;
    if h.pending.as_ref().is_some_and(|(chat, _)| *chat == id) {
        let plan = h.pending.take();
        if success {
            h.restore = plan;
            poll(s);
        }
    }
}
pub(in crate::git) fn restored(s: &mut State, _id: ChatId) {
    s.git.history.retry = None;
    s.toast("对话和文件已回退");
}
pub(in crate::git) fn restore_failed(s: &mut State, id: ChatId, error: String) {
    s.notices.report(format!(
        "对话已回退，恢复文件遇到冲突。请在 Git 面板重试或复制补丁。{error}"
    ));
    if s.sessions.active == id && !crate::git::visible(s) {
        s.open_git(id);
    }
}
pub(in crate::git) fn recovery(s: &State) -> Option<El> {
    let (id, plan) = s.git.history.retry.as_ref()?;
    if *id != s.git.drawer.id
        || matches!(s.git.job.as_ref().map(|j| &j.kind), Some(Kind::Restore(_)))
    {
        return None;
    }
    let project = plan
        .roots
        .iter()
        .map(|part| part.root.display().to_string())
        .collect::<Vec<_>>()
        .join("、");
    Some(
        col()
            .gap(6.)
            .child(
                rune::row()
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .child(badge("待恢复文件", Tone::Warning).h(20.).px(7.))
                    .child(label(project, 12., 520.).grow(1.).shrink().truncate()),
            )
            .child(
                rune::row()
                    .gap(4.)
                    .child(secondary("重试恢复文件").on_press(|s: &mut State| {
                        s.git.history.restore = s.git.history.retry.take();
                        poll(s);
                    }))
                    .child(
                        secondary("复制恢复补丁")
                            .disabled(plan.roots.len() > 1)
                            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                let (_, plan) = s.git.history.retry.as_ref().unwrap();
                                match String::from_utf8(plan.roots[0].patch.clone()) {
                                    Ok(patch) => crate::git::view::copy(tx, patch),
                                    Err(_) => s.toast("文件补丁含非 UTF-8 字节，请使用重试恢复"),
                                }
                            }),
                    )
                    .child(
                        secondary("保留现有文件")
                            .on_press(|s: &mut State| s.git.history.retry = None),
                    ),
            ),
    )
}

impl Plan {
    pub(super) fn busy(&self, s: &State) -> bool {
        self.roots
            .iter()
            .any(|part| super::super::busy(s, &part.root))
    }

    pub(super) fn restore(&self) -> Result<()> {
        // Validate all worktrees before the first write. On a retry, an already
        // restored tree matches its before image and must not be applied twice.
        if self.roots.len() > 1 {
            for plan in &self.roots {
                plan.needs_restore()?;
            }
        }
        for plan in &self.roots {
            if plan.needs_restore()? {
                plan.apply()?;
            }
        }
        Ok(())
    }
}

impl RootPlan {
    fn needs_restore(&self) -> Result<bool> {
        let tmp = Scratch::new(&self.root)?;
        let tree = capture(&tmp, &self.root, &self.paths)?;
        if current(&self.root)? != self.location || tree != self.after && tree != self.before {
            return Err(format!(
                "分支或文件在回退期间发生变化，{}",
                self.root.display()
            ));
        }
        Ok(tree != self.before)
    }

    fn apply(&self) -> Result<()> {
        if !self.patch.is_empty() {
            repo::apply(&self.root, &self.patch, &[], false)?;
        }
        Ok(())
    }
}
