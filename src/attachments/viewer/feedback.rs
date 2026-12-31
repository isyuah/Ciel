use super::*;
use crate::chat::{Draft, SendMode};
use rune::{ImageLimits, Latest, TextEdit};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Reference,
    Send,
}

pub(super) struct Pending {
    action: Action,
    chat: crate::ChatId,
    job: Job,
}

enum Job {
    Loading(Image),
    Rendering(Latest<Result<Attachment, String>>),
}

impl Viewer {
    fn source(&self) -> Option<&UserPart> {
        match &self.pictures {
            Pictures::Gallery(parts) => Some(&parts[self.index]),
            _ => None,
        }
    }
    fn original(&self) -> Option<Attachment> {
        match self.source()? {
            UserPart::Image(path) => Some(Attachment::Image(path.clone())),
            UserPart::ImageData(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
                Some(Attachment::Clipboard {
                    name: self.name.clone(),
                    bytes: bytes.clone(),
                })
            }
            _ => None,
        }
    }
    fn full_image(&self, cache: &ImageCache) -> Image {
        let limits = ImageLimits::new()
            .with_first_frame_only(true)
            .with_mips(false);
        match self.source() {
            Some(UserPart::Image(path)) => cache.file_with_limits(path, 4096., 1., limits),
            Some(UserPart::ImageData(bytes)) => cache.load_with_limits(bytes.clone(), limits),
            _ => self.export(cache),
        }
    }
}

pub(super) fn apply(s: &mut State, action: Action, tx: &mut Tx) {
    let v = s.viewer.as_mut().unwrap();
    if v.pending.is_some() || v.editor.composing() || v.editor.dragging() {
        return;
    }
    v.editor.commit_caption();
    v.message = None;
    if !v.editor.drawing.modified()
        && let Some(file) = v.original()
    {
        finish(s, action, file, tx);
        return;
    }
    v.pending = Some(Pending {
        chat: s.sessions.active,
        action,
        job: Job::Loading(v.full_image(s.cache.as_ref().unwrap())),
    });
    tx.focus("image-canvas", false);
    tx.request_poll();
}

impl State {
    pub(crate) fn poll_viewer(&mut self, tx: &mut Tx) -> bool {
        let Some(v) = self.viewer.as_mut() else {
            return false;
        };
        let changed = v.poll();
        let Some(pending) = &v.pending else {
            return changed;
        };
        if pending.chat != self.sessions.active {
            self.close_viewer(tx);
            return true;
        }
        let result = match &pending.job {
            Job::Loading(image) => {
                if let Some(error) = image.error() {
                    Err(format!("原图加载失败，{error}"))
                } else if image.is_ready() {
                    let render = Latest::new(self.waker.as_ref().unwrap().clone());
                    let original = match v.original() {
                        Some(Attachment::Clipboard { bytes, .. }) => Some(bytes),
                        _ => None,
                    };
                    let bounds = v.zoom.geom().content.map(|x| x.round() as u32);
                    let drawing = v.editor.drawing.clone();
                    let name = v.name.clone();
                    render.request(image.clone(), move |image| {
                        drawing.render(name, image, original, bounds)
                    });
                    v.pending.as_mut().unwrap().job = Job::Rendering(render);
                    return true;
                } else {
                    return changed;
                }
            }
            Job::Rendering(job) if job.is_pending() => return changed,
            Job::Rendering(job) => job.take().unwrap_or_else(|| Err("图片处理失败".into())),
        };
        let action = v.pending.take().unwrap().action;
        match result {
            Ok(file) => finish(self, action, file, tx),
            Err(error) => v.message = Some(error),
        }
        true
    }
}

fn finish(s: &mut State, action: Action, file: Attachment, tx: &mut Tx) {
    let viewer = s.viewer.as_ref().unwrap();
    let body = viewer.editor.prompt.text.trim().to_owned();
    match action {
        Action::Reference => {
            let draft = &mut s.sessions.current_mut().input.draft;
            if let Some(index) = viewer.draft_index {
                let Some(previous) = draft.files.get_mut(index) else {
                    s.viewer.as_mut().unwrap().message = Some("原附件已移除".into());
                    return;
                };
                *previous = file;
            } else {
                draft.files.push(file);
            }
            if !body.is_empty() {
                let edit = &mut draft.text;
                edit.set_caret(edit.text.len());
                if !edit.text.is_empty() && !edit.text.ends_with('\n') {
                    edit.insert("\n");
                }
                edit.insert(&body);
            }
            s.close_viewer(tx);
            s.reset_prompt_context(tx);
            crate::workbench::finish_reference(s, tx);
        }
        Action::Send => {
            let chat = s.current();
            if chat.meta.archived || chat.meta.deleted || s.nav.deleting(s.sessions.active) {
                s.viewer.as_mut().unwrap().message = Some("请先恢复会话再发送消息".into());
                return;
            }
            if file.warning(s.config.model(s.model_name())).is_some() {
                s.viewer.as_mut().unwrap().message =
                    Some("当前模型不支持图片输入，请引用后切换模型".into());
                return;
            }
            let draft = Draft {
                text: TextEdit::new(body),
                files: vec![file],
                ..Default::default()
            };
            s.close_viewer(tx);
            s.enqueue_draft(draft, SendMode::Queue, tx);
            crate::composer::focus_prompt(s, tx);
        }
    }
}
