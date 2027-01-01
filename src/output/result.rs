use super::*;

pub(super) fn result(s: &State, chat: ChatId, index: usize, copies: &Copies) -> El {
    let item = &s.sessions[chat].history.items[index];
    let style = MarkdownStyle::from_kit(kit(true))
        .body_font(TextStyle::new(s.prefs.font_size - 1., 450.).lh(s.prefs.font_size + 8.))
        .code_block_font(
            TextStyle::new(s.prefs.code_size, 450.)
                .mono()
                .lh(s.prefs.code_size + 8.),
        )
        .text(ui::muted());
    if matches!(item.detail, Detail::Reasoning { .. }) {
        if s.search.local.finding && !s.search.local.query.text.is_empty() {
            return crate::search::markdown(
                s,
                index,
                &item.body,
                crate::links::wire(Markdown::borrowed(), s, index),
            )
            .wrap_anywhere(true)
            .selectable(true)
            .render_str(&style, &item.body);
        }
        let mut panel = col().w_full().gap(7.);
        let mut sections = item.reasoning_sections().peekable();
        if sections.peek().is_none() {
            return empty(item);
        }
        for value in sections {
            let text = crate::links::wire(Markdown::borrowed(), s, index)
                .wrap_anywhere(true)
                .selectable(true)
                .render_str(&style, value);
            panel = panel.child(text);
        }
        return panel;
    }
    let mut head = row().w_full().center_y().gap(7.).min_h(28.);
    let title = match &item.detail {
        Detail::Search(search) => search.action.clone(),
        Detail::Command(cmd) => {
            let cwd = std::path::Path::new(&cmd.cwd);
            let relative = cwd
                .strip_prefix(&s.sessions[chat].workspace.project)
                .unwrap_or(cwd);
            if cmd.cwd.is_empty() {
                "运行结果".into()
            } else if relative.as_os_str().is_empty() {
                "工作目录 · .".into()
            } else {
                format!("工作目录 · {}", relative.display())
            }
        }
        _ if item.failed() => "错误信息".into(),
        _ => "执行结果".into(),
    };
    head = head
        .child(
            ui::label(&title, 12., 520.)
                .help(title)
                .color(ui::muted())
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(badge(item));
    if matches!(item.detail, Detail::Command(_)) {
        let key = item.key.clone();
        head = head.child(
            ui::icon_button(&rune_theme_opencode::icons::CONSOLE, "在工作区查看完整输出")
                .key(format!("open-command-{key}"))
                .size(27., 27.)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    crate::workbench::show_output(s, &key, tx);
                }),
        );
    }
    if !item.body.is_empty() {
        head = head.children(crate::workbench::browser::command_shortcut(s, item));
        head = head.child(
            copies
                .button(Part::Output, "复制输出", move |s| {
                    let item = &s.sessions[chat].history.items[index];
                    if let Detail::Command(cmd) = &item.detail {
                        cmd.log(item).plain_text()
                    } else {
                        item.body.clone()
                    }
                })
                .size(27., 27.),
        );
    }
    let mut panel = ui::code_surface().px(13.).pt(6.).pb(12.).gap(5.);
    if let Detail::Tool {
        arguments,
        show_input,
        ..
    } = &item.detail
    {
        panel = panel.child(
            ui::button(if *show_input {
                "▾  输入参数"
            } else {
                "▸  输入参数"
            })
            .focusable(true)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                crate::timeline::toggle_row(s, chat, crate::items::Row::Output(index), tx);
            }),
        );
        if *show_input {
            panel = panel.child(
                Markdown::new(format!("~~~json\n{arguments}\n~~~"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .render(&style),
            );
        }
    }
    panel = panel.child(head);
    match &item.detail {
        Detail::Command(cmd) => return panel.child(terminal(s, chat, index, cmd)),
        Detail::Search(search) => return panel.child(sources(search, item)),
        _ => (),
    }
    if !item.user_parts.is_empty() {
        panel = panel.child(crate::media::parts(s, &item.user_parts, &item.key, false));
    }
    if !item.body.trim().is_empty() {
        let value = crate::search::highlight(s, index, &item.body).unwrap_or_else(|| {
            text(item.body.clone())
                .font(
                    TextStyle::new(s.prefs.code_size, 450.)
                        .lh(s.prefs.code_size + 8.)
                        .mono(),
                )
                .color(ui::muted())
                .wrap_anywhere()
                .selectable(true)
        });
        panel = panel.child(value);
    } else if item.user_parts.is_empty() {
        panel = panel.child(empty(item));
    }
    panel
}
