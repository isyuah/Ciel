use super::*;

fn entry(s: &State, index: usize) -> El {
    let p = &s.palette;
    let item = &p.entries[p.results[index]];
    let action = item.action;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label(&item.title, 14., 520.).grow(1.).shrink().truncate());
    if !item.hint.is_empty() {
        header = header.child(
            label(&item.hint, 12., 470.)
                .color(Color::WHITE.alpha(0.63))
                .max_w(155.)
                .truncate(),
        );
    }
    let mut text = col().grow(1.).shrink().gap(3.).child(header);
    if item.excerpt
        && let Action::Chat(id) = action
    {
        text = text.child(
            crate::search::excerpt(&s.sessions[id].meta.preview, p.query.text.trim())
                .key("palette-excerpt"),
        );
    }
    let height = if item.excerpt { 58. } else { 40. };
    let mut line = row()
        .w_full()
        .h(height - 2.)
        .center_y()
        .gap(12.)
        .px(13.)
        .radius(10.)
        .role("button")
        .label(&item.title)
        .motion(motion::SNAPPY)
        .hover_fill(Color::WHITE.alpha(0.1))
        .child(icon(item.icon, 17.).color(muted()))
        .child(text)
        .on_press(move |s: &mut State, tx: &mut Tx| s.run_action(action, tx));
    if p.selected == index {
        line = line
            .fill(Color::WHITE.alpha(0.14))
            .border(0.8, Color::WHITE.alpha(0.18))
            .child(icon(&ic::ENTER, 14.).color(muted()));
    }
    col().w_full().h(height).center_y().child(line)
}
pub fn view(s: &State) -> El {
    let p = &s.palette;
    let input = crate::ui::editor(&p.query, TextStyle::new(16., 500.).lh(24.))
        .key("palette-query")
        .label("搜索命令或对话")
        .single_line()
        .h(46.)
        .py(11.)
        .grow(1.)
        .shrink()
        .color(Color::WHITE)
        .placeholder("搜索命令或对话…", muted())
        .on_edit(|s: &mut State| &mut s.palette.query)
        .on_input_change(|s: &mut State, tx| {
            s.palette.filter();
            tx.scroll_to_y("palette-list", 0.);
        })
        .on_input_key(State::palette_key);
    let header = row()
        .w_full()
        .center_y()
        .px(12.)
        .gap(12.)
        .child(icon(&ic::MAGNIFYING_GLASS, 19.).color(muted()))
        .child(input)
        .child(keycap("Esc").focusable(true).on_press(State::close_palette));
    let mut panel = floating_panel()
        .w_full()
        .max_w(560.)
        .shrink()
        .min_h(0.)
        .radius(20.)
        .padding(8.)
        .gap(5.)
        .hit()
        .child(header)
        .child(el().h(1.).w_full().fill(Color::WHITE.alpha(0.10)));
    let count = p.results.len();
    if count == 0 {
        panel = panel.child(
            el().h(76.)
                .w_full()
                .center()
                .child(label("没有匹配的命令或对话", 14., 470.).color(muted())),
        );
    } else {
        let list = col()
            .w_full()
            .virtual_rows(
                count,
                40.,
                |s: &State, i| format!("palette-entry-{}", s.palette.results[i]).into(),
                entry,
            )
            .virtual_row_heights(|s: &State, i| {
                if s.palette.entries[s.palette.results[i]].excerpt {
                    58.
                } else {
                    40.
                }
            });
        panel = panel.child(
            col()
                .key("palette-list")
                .shrink()
                .min_h(0.)
                .w_full()
                .h(p.results
                    .iter()
                    .take(9)
                    .map(|&id| if p.entries[id].excerpt { 58. } else { 40. })
                    .sum::<f32>()
                    .min(360.))
                .scroll(ScrollSpec::default())
                .child(list),
        );
    }
    if !p.query.text.trim().is_empty() {
        panel = panel.child(divider()).child(
            ghost("在全部对话中搜索")
                .key("palette-full-text")
                .child(keycap("Shift+Enter"))
                .on_press(State::search_palette),
        );
    }
    panel_layer(col())
        .pin(Some(12.), Some(78.), Some(12.), Some(12.))
        .items_center()
        .child(reveal(panel, Side::Bottom))
}
