use super::*;
use crate::references::{Inline, WebContent, WebReference};
use std::rc::Rc;

pub(super) struct Preview {
    id: Rc<str>,
    title: String,
    text: String,
    url: Option<String>,
    screenshot: Option<attachments::Attachment>,
}

pub(super) fn toggle(s: &mut State, id: &str, tx: &mut Tx) {
    if s.suggest.preview.take().is_some_and(|p| &*p.id == id) {
        return;
    }
    let preview = match Inline::decode(id).unwrap() {
        Inline::Web(body) => {
            let web = WebReference::decode(body).unwrap();
            let title = match &web.content {
                WebContent::Page => "网页",
                WebContent::Error(_) => "网页错误",
                WebContent::Element { .. } => "网页元素",
            };
            let screenshot = web
                .screenshot()
                .and_then(crate::items::image_part)
                .map(|part| {
                    let crate::items::UserPart::ImageData(bytes) = part else {
                        unreachable!()
                    };
                    attachments::Attachment::Clipboard {
                        name: "网页元素.png".into(),
                        bytes,
                    }
                });
            Preview {
                id: id.into(),
                title: title.into(),
                text: web.prompt(),
                url: Some(web.url),
                screenshot,
            }
        }
        Inline::Text(text) => {
            let lines = text.lines().count().max(usize::from(!text.is_empty()));
            let edit = &s.current().input.draft.text;
            let pill_label = edit
                .pills()
                .find_map(|(span, key)| (key == id).then(|| edit.text[span].trim()))
                .filter(|label| !label.is_empty());
            let title = match pill_label {
                Some(label) if label.contains("行）") => label.to_owned(),
                Some(label) => format!("{}（{} 行）", label.trim_start_matches('@'), lines),
                None => format!("文本引用（{lines} 行）"),
            };
            Preview {
                id: id.into(),
                title,
                text: text.into(),
                url: None,
                screenshot: None,
            }
        }
        Inline::Terminal(text) => Preview {
            id: id.into(),
            title: format!("终端输出（{} 行）", text.lines().count()),
            text: text.into(),
            url: None,
            screenshot: None,
        },
        _ => unreachable!(),
    };
    s.suggest.preview = Some(preview);
    s.menu = None;
    focus_prompt(s, tx);
}

impl Preview {
    #[cfg(test)]
    pub(super) fn title(&self) -> &str {
        &self.title
    }
    pub(super) fn present(&self, s: &State) -> bool {
        s.current()
            .input
            .draft
            .text
            .pills()
            .any(|(_, key)| key == &*self.id)
    }
    pub(super) fn view(&self, s: &State, limit: f32) -> El {
        let mut heading = row()
            .w_full()
            .center_y()
            .gap(5.)
            .child(label(&self.title, 12.5, 560.).grow(1.).shrink().truncate());
        if let Some(url) = &self.url {
            let url = url.clone();
            heading = heading.child(ghost("打开网页").h(24.).px(6.).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    crate::workbench::browser::revisit(s, &url, tx);
                },
            ));
        } else {
            let id = self.id.clone();
            heading = heading.child(
                ghost("转为文本")
                    .key("reference-expand")
                    .h(24.)
                    .px(6.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        editing::replace(s, &id, Inline::decode(&id).unwrap().body(), tx);
                    }),
            );
        }
        let id = self.id.clone();
        heading = heading
            .child(
                ghost("移除引用")
                    .key("reference-remove")
                    .h(24.)
                    .px(6.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        editing::replace(s, &id, "", tx);
                    }),
            )
            .child(
                icon_button(&ic::CLOSE, "收起引用详情")
                    .size(23., 23.)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.suggest.preview = None;
                        focus_prompt(s, tx);
                    }),
            );
        let height = (limit * 0.45).clamp(48., 128.);
        let mut detail = row().w_full().gap(8.);
        if let Some(file) = &self.screenshot {
            let file = file.clone();
            let image = file.preview(s.cache.as_ref().unwrap(), 240.).unwrap();
            detail = detail.child(
                el().key("reference-screenshot")
                    .size(98., height.min(76.))
                    .clip_rounded(6.)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                    .role("button")
                    .label("查看元素截图")
                    .focusable(true)
                    .on_press(move |s: &mut State| {
                        s.viewer = Some(attachments::Viewer::new(&file, None));
                    }),
            );
        }
        let details = col()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .max_h(height)
            .scroll(ScrollSpec::default())
            .child(
                label(&self.text, 12., 450.)
                    .font(TextStyle::new(12., 450.).mono())
                    .w_full()
                    .wrap_anywhere()
                    .selectable(true),
            );
        inset(col().key("reference-preview").w_full().padding(8.).gap(5.))
            .child(heading)
            .child(detail.child(details))
    }
}
