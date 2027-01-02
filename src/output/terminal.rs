use super::*;

impl Command {
    pub(crate) fn decode(body: &str, live: bool) -> AnsiLog {
        let mut log = AnsiLog::new().overwrite_cr(true);
        log.push(body);
        if !live {
            log.finish();
        }
        log
    }
    pub(crate) fn log(&self, item: &Item) -> &AnsiLog {
        self.log
            .get_or_init(|| Box::new(Self::decode(&item.body, item.live())))
    }
}

pub(super) fn log(s: &State, chat: ChatId, index: usize) -> &AnsiLog {
    let item = &s.sessions[chat].history.items[index];
    let Detail::Command(cmd) = &item.detail else {
        unreachable!()
    };
    cmd.log(item)
}

pub(super) fn terminal(s: &State, chat: ChatId, index: usize, cmd: &Command) -> El {
    let item = &s.sessions[chat].history.items[index];
    let mut body = col().w_full().gap(5.);
    let size = s.prefs.code_size;
    let font = TextStyle::new(size, 450.).mono().lh(size + 8.);
    body = body.child(
        text(item.title.trim_start_matches("运行  ").to_owned())
            .font(font)
            .wrap_anywhere()
            .selectable(true)
            .color(Color::WHITE),
    );
    for (process, input) in &cmd.interactions {
        let input = if input.is_empty() {
            "等待输出"
        } else {
            input
        };
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(
                    ui::badge(format!("终端 {process}"), ui::Tone::Neutral)
                        .h(19.)
                        .px(6.),
                )
                .child(
                    ui::label(input, size, 480.)
                        .color(ui::muted())
                        .grow(1.)
                        .shrink()
                        .selectable(true)
                        .wrap_anywhere(),
                ),
        );
    }
    if item.body.is_empty() {
        return body.child(empty(item));
    }
    if let Some(highlight) = crate::search::highlight(s, index, &item.body) {
        return body.child(highlight);
    }
    let log = cmd.log(item);
    const PREVIEW: usize = 30;
    if log.line_count() > PREVIEW || item.body.len() > 16384 {
        let caption = if cmd.show_all {
            "收起输出".into()
        } else {
            format!("展开全部（{} 行）", log.line_count())
        };
        let toggle =
            ui::ghost(&caption)
                .h(28.)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    crate::timeline::toggle_row(s, chat, crate::items::Row::Output(index), tx);
                });
        if cmd.show_all {
            let view = LogView::new(move |s: &State| self::log(s, chat, index))
                .style(font)
                .plain()
                .height(440.)
                .scroll_bar()
                .wrap_anywhere(true)
                .selectable(true)
                .stick_bottom(item.live())
                .build(s, kit(true));
            return body.child(view).child(toggle);
        }
        let from = log.line_count().saturating_sub(PREVIEW);
        let mut preview = col().w_full().selection_group(true);
        let palette = rune_kit::AnsiPalette::from_kit(kit(true));
        for line in log.lines().skip(from) {
            let row = rune::rich(line.text().to_owned(), line.resolve_spans(&palette))
                .font(font)
                .color(ui::muted())
                .wrap_anywhere()
                .selectable(true);
            preview = preview.child(row);
        }
        return body
            .child(
                preview
                    .max_h(260.)
                    .scroll(rune::ScrollSpec { stick_bottom: true }),
            )
            .child(toggle);
    }
    body.child(
        AnsiLogView::new(log)
            .style(font)
            .wrap_anywhere(true)
            .plain()
            .selectable(true)
            .internal_scroll(false)
            .build(kit(true)),
    )
}
