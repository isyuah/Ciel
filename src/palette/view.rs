use super::*;

const HEADING: f32 = 28.;

impl Palette {
    fn row_height(&self, index: usize) -> f32 {
        let line = if self.entries[self.results[index]].excerpt.is_some() {
            58.
        } else {
            40.
        };
        if self.group_starts.contains(&index) {
            line + HEADING
        } else {
            line
        }
    }
}

fn entry(s: &State, index: usize) -> El {
    let p = &s.palette;
    let item = &p.entries[p.results[index]];
    let action = item.action;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label(&item.title, 14., 520.).grow(1.).shrink().truncate());
    if matches!(action, Action::Chat(id) if id == s.sessions.active && s.active_task().is_none())
        || matches!(action, Action::Task(group) if Some(group) == s.active_task())
    {
        header = header.child(badge("当前", Tone::Neutral).key("palette-current"));
    }
    let hint = match action {
        Action::Chat(_) if item.hint.is_empty() => "无项目",
        _ => &item.hint,
    };
    if !hint.is_empty() {
        if item.shortcut {
            header = header.child(keycap(hint));
        } else {
            header = header.child(
                label(hint, 12., 470.)
                    .color(Color::WHITE.alpha(0.56))
                    .max_w(155.)
                    .truncate(),
            );
        }
    }
    let mut text = col().grow(1.).shrink().gap(3.).child(header);
    if let Some(token) = item.excerpt {
        let term = p.query.text.split_whitespace().nth(token).unwrap();
        let preview = match action {
            Action::Chat(id) => crate::search::excerpt(&s.sessions[id].meta.preview, term),
            Action::Task(group) => crate::search::excerpt(&s.prefs.tasks.task_text(group), term),
            _ => unreachable!(),
        };
        text = text.child(preview.key("palette-excerpt"));
    }
    let height = p.row_height(index);
    let selected = p.selected == index;
    let mut line = row()
        .key("result")
        .w_full()
        .grow(1.)
        .mb(2.)
        .center_y()
        .gap(12.)
        .px(13.)
        .radius(10.)
        .role("button")
        .label(&item.title)
        .motion(motion::SNAPPY)
        .hover_fill(Color::WHITE.alpha(if selected { 0.18 } else { 0.075 }))
        .child(icon(item.icon, 17.).color(if selected { accent() } else { muted() }))
        .child(text)
        .on_pointer_move_local(move |s: &mut State, e, tx| {
            let pos = (e.window_x, e.window_y);
            let moved = s
                .palette
                .last_pointer
                .is_some_and(|prev| (prev.0 - pos.0).abs() > 0.5 || (prev.1 - pos.1).abs() > 0.5);
            s.palette.last_pointer = Some(pos);
            if !moved || s.palette.selected == index {
                tx.live_only();
            } else {
                s.palette.selected = index;
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| s.run_action(action, tx));
    if selected {
        line = line
            .fill(Color::WHITE.alpha(0.16))
            .border(1., accent().alpha(0.38))
            .child(icon(&ic::ENTER, 14.).color(accent()));
    }
    let mut result = col().w_full().h(height);
    if p.group_starts.contains(&index) {
        let name = match action.category() {
            Category::Task => "事项",
            Category::Chat if p.query.text.trim().is_empty() => "最近会话",
            Category::Chat => "会话",
            Category::Command => "命令",
        };
        result = result.child(
            row()
                .key("category")
                .w_full()
                .h(HEADING)
                .center_y()
                .px(12.)
                .child(label(name, 12.5, 600.).color(muted())),
        );
    }
    result.child(line)
}

fn preview_slot(s: &State, item: &Entry, height: f32) -> El {
    match item.action {
        Action::Chat(id) => {
            let preview = section_card()
                .key(format!("palette-preview-{id}"))
                .h(height)
                .scroll(ScrollSpec::default())
                .padding(12.)
                .gap(6.);
            crate::tooltip::thread_panel(s, id, preview)
        }
        Action::Task(group) => {
            let notes = s.prefs.tasks.task_text(group);
            let mut card = section_card()
                .key(format!("palette-preview-task-{group}"))
                .h(height)
                .scroll(ScrollSpec::default())
                .padding(12.)
                .gap(6.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(icon(&ic::CHECKLIST, 15.).color(accent()))
                        .child(label(&item.title, 13.5, 600.).grow(1.).shrink().truncate())
                        .child(badge(&item.hint, Tone::Neutral)),
                );
            if notes.trim().is_empty() {
                card = card.child(
                    label("按 Enter 打开该事项详情与关联会话", 12.5, 450.)
                        .color(Color::WHITE.alpha(0.58)),
                );
            } else {
                card = card.child(
                    label(notes.trim(), 12.5, 460.)
                        .color(Color::WHITE.alpha(0.76))
                        .wrap_anywhere(),
                );
            }
            card
        }
        _ => {
            let mut top = row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(icon(item.icon, 15.).color(accent()))
                .child(label(&item.title, 13.5, 600.).grow(1.).shrink().truncate());
            if !item.hint.is_empty() {
                if item.shortcut {
                    top = top.child(keycap(&item.hint));
                } else {
                    top = top.child(badge(&item.hint, Tone::Neutral));
                }
            }
            section_card()
                .key("palette-preview-command")
                .h(height)
                .justify_center()
                .padding(12.)
                .gap(6.)
                .child(top)
                .child(
                    label("按 Enter 执行当前选中的命令", 12.5, 450.)
                        .color(Color::WHITE.alpha(0.58)),
                )
        }
    }
}

fn shortcuts(s: &State) -> El {
    let mut actions = row()
        .key("palette-shortcuts")
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            ghost("命令")
                .key("palette-commands")
                .child(keycap(">"))
                .on_press(|s: &mut State, tx: &mut Tx| s.set_palette_commands(true, tx)),
        )
        .child(el().grow(1.));
    if !s.settings {
        actions = actions.child(
            ghost("对话内查找")
                .key("palette-find")
                .child(keycap("Ctrl+F"))
                .on_press(|s: &mut State, tx: &mut Tx| s.run_action(Action::Find, tx)),
        );
    }
    actions.child(
        ghost("全文搜索")
            .key("palette-global-search")
            .child(keycap("Ctrl+Shift+F"))
            .on_press(State::search_palette),
    )
}

pub fn view(s: &State, window_height: f32) -> El {
    let p = &s.palette;
    let panel = if let Some(picker) = &p.project {
        project::view(s, picker)
    } else {
        commands(s, window_height)
    };
    panel_layer(col())
        .pin(
            Some(12.),
            Some((window_height * 0.12).clamp(44., 78.)),
            Some(12.),
            Some(12.),
        )
        .items_center()
        .child(reveal(panel, Side::Bottom))
}

pub(super) fn panel() -> El {
    floating_panel()
        .w_full()
        .max_w(560.)
        .shrink()
        .min_h(0.)
        .radius(20.)
        .padding(8.)
        .gap(5.)
        .hit()
}

fn commands(s: &State, window_height: f32) -> El {
    let p = &s.palette;
    let scope = if s.prefs.tasks.enabled {
        "搜索事项、会话或命令"
    } else {
        "搜索会话或命令"
    };
    let input = crate::ui::editor(&p.query, TextStyle::new(16., 500.).lh(24.))
        .key("palette-query")
        .label(scope)
        .single_line()
        .h(46.)
        .py(11.)
        .grow(1.)
        .shrink()
        .color(Color::WHITE)
        .placeholder(format!("{scope}，@项目 筛选，> 查找命令"), muted())
        .on_edit(|s: &mut State| &mut s.palette.query)
        .on_input_change(State::filter_palette)
        .on_input_key(State::palette_key);
    let header = row()
        .w_full()
        .center_y()
        .px(12.)
        .gap(12.)
        .child(icon(&ic::MAGNIFYING_GLASS, 19.).color(muted()))
        .child(input)
        .children((p.group_starts.len() > 1).then(|| {
            row()
                .key("jump-group")
                .center_y()
                .gap(5.)
                .help("Tab 下一组，Shift+Tab 上一组")
                .child(keycap("Tab"))
                .child(label("切组", 12., 500.).color(muted()))
        }))
        .child(
            keycap("Esc")
                .key("close")
                .focusable(true)
                .on_press(State::close_palette),
        );
    let mut panel = panel().child(header).child(divider());
    let count = p.results.len();
    if count == 0 {
        panel = panel.child(
            el().key("palette-empty")
                .h(76.)
                .w_full()
                .center()
                .child(label("没有匹配结果", 14., 470.).color(muted())),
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
            .virtual_row_heights(|s: &State, i| s.palette.row_height(i));
        panel = panel.child(
            col()
                .key("palette-list")
                .shrink()
                .min_h(0.)
                .w_full()
                .h((0..count.min(9))
                    .map(|i| p.row_height(i))
                    .sum::<f32>()
                    .min(360.))
                .scroll(ScrollSpec::default())
                .child(list),
        );
        // Leave room for the search controls and at least four result rows,
        // keeping a fixed preview height across chats, tasks, and commands.
        let preview_height = (window_height - 404.).min(168.);
        if preview_height >= 88. {
            let selected_item = &p.entries[p.results[p.selected]];
            panel = panel.child(preview_slot(s, selected_item, preview_height));
        }
    }
    if p.query.text.trim().is_empty() {
        panel = panel.child(divider()).child(shortcuts(s));
    } else {
        panel = panel.child(divider()).child(
            ghost("在全部对话中搜索")
                .key("palette-full-text")
                .child(keycap(if count == 0 { "Enter" } else { "Shift+Enter" }))
                .on_press(State::search_palette),
        );
    }
    panel
}
