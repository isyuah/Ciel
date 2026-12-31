use super::*;

pub fn strip(s: &State, scale: f32) -> El {
    let side = (104. * scale).ceil().clamp(128., 256.);
    let mut list = row()
        .w_full()
        .gap(6.)
        .h(80.)
        .scroll_x()
        .scroll_x_wheel(true);
    let model = s.config.model(s.model_name());
    for (index, file) in s.current().input.draft.files.iter().enumerate() {
        let name = file.name();
        let mut tile = el()
            .size(104., 72.)
            .radius(12.)
            .clip_rounded(12.)
            .fill(Color::WHITE.alpha(0.09))
            .help(name.clone());
        if let Attachment::Audio(path) = file {
            tile = crate::audio::card(
                s,
                &path.to_string_lossy(),
                &format!("draft-audio-{index}"),
                true,
            );
        } else if let Some(image) = file.preview(s.cache.as_ref().unwrap(), side) {
            if let Attachment::Image(path) = file
                && image.error().is_some()
            {
                tile = crate::media::broken(path, image).size(154., 72.);
            } else {
                tile = tile.child(
                    el().key(format!("preview-{index}"))
                        .w_full()
                        .h_full()
                        .pixels_fit(image.pixels(), SurfaceFit::Fill)
                        .on_secondary_press(move |s: &mut State, p, tx| {
                            crate::links::LinkMenu::draft_image(s, index, p, tx);
                        })
                        .on_press(move |s: &mut State| s.open_image(index)),
                );
            }
        } else {
            if let Attachment::File(path) = file {
                let path = path.clone();
                tile = tile
                    .role("button")
                    .label(name.clone())
                    .focusable(true)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        crate::links::open_local(s, path.clone(), None, tx);
                    });
            }
            let symbol = &ic::FILE_DOCUMENT;
            tile = tile.child(
                col()
                    .w_full()
                    .h_full()
                    .px(8.)
                    .gap(6.)
                    .center()
                    .child(icon(symbol, 21.).color(accent()))
                    .child(label(name, 12., 510.).truncate().w_full()),
            );
        }
        if let Attachment::Annotated(image) = file {
            let kind = if image.drawing.with_original() {
                "选区 + 原图"
            } else if image.drawing.region().is_some() {
                "选区"
            } else {
                "批注"
            };
            tile = tile.child(
                badge(kind, Tone::Neutral)
                    .fill(Color::srgba(0x212121ff))
                    .pin(Some(4.), None, None, Some(4.)),
            );
        }
        if let Some(hint) = file.warning(model) {
            tile = tile.child(
                el().pin(Some(3.), Some(3.), None, None)
                    .center()
                    .size(20., 20.)
                    .radius(10.)
                    .fill(Color::srgba(0x513617ef))
                    .help(hint)
                    .label(hint)
                    .child(icon(&ic::WARNING, 14.).color(Color::srgba(0xffcb79ff))),
            );
        }
        let remove = icon_button(&ic::CLOSE_SMALL, "移除附件")
            .key(format!("remove-attachment-{index}"))
            .size(22., 22.)
            .radius(11.)
            .pin(None, Some(4.), Some(4.), None)
            .fill(Color::BLACK.alpha(0.68))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.sessions.current_mut().input.draft.files.remove(index);
                crate::composer::focus_prompt(s, tx);
                s.save_draft(s.sessions.active);
            });
        list = list.child(appear(
            tile.key(format!("attachment-{index}")).child(remove),
        ));
    }
    list
}
