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
    let project = plan.root.display().to_string();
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
                    .child(secondary("复制恢复补丁").on_press(
                        |s: &mut State, tx: &mut rune::Tx| {
                            let (_, plan) = s.git.history.retry.as_ref().unwrap();
                            match String::from_utf8(plan.patch.clone()) {
                                Ok(patch) => crate::git::view::copy(tx, patch),
                                Err(_) => s.toast("文件补丁含非 UTF-8 字节，请使用重试恢复"),
                            }
                        },
                    ))
                    .child(
                        secondary("保留现有文件")
                            .on_press(|s: &mut State| s.git.history.retry = None),
                    ),
            ),
    )
}

impl Plan {
    pub(super) fn restore(&self) -> Result<()> {
        let tmp = Scratch::new(&self.root)?;
        if current(&self.root)? != self.location
            || capture(&tmp, &self.root, &self.paths)? != self.after
        {
            return Err("分支或文件在回退期间发生变化".into());
        }
        if !self.patch.is_empty() {
            repo::apply(&self.root, &self.patch, &[], false)?;
        }
        Ok(())
    }
}
