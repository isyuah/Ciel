use super::*;

fn switch(s: &mut State, next: bool, tx: &mut Tx) {
    let queue = &mut s.chats[s.active].approvals;
    let i = index(queue);
    let target = (i + if next { 1 } else { queue.len() - 1 }) % queue.len();
    queue[i].selected = false;
    queue[target].selected = true;
    queue[target].collapsed = false;
    focus(s, tx);
}
fn collapse(s: &mut State, tx: &mut Tx) {
    let queue = &mut s.chats[s.active].approvals;
    let i = index(queue);
    queue[i].collapsed = !queue[i].collapsed;
    focus(s, tx);
}

pub fn visible(s: &State) -> bool {
    !s.current().approvals.is_empty() || guardian::visible(s)
}

pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.settings || s.menu.is_some() || s.viewer.is_some() || s.link_menu.is_some() || s.stress {
        return false;
    }
    let Some(entry) = current(s) else {
        return false;
    };
    if event.mods.cmd || event.mods.ctrl || event.mods.alt || event.mods.logo {
        return false;
    }
    let in_panel = tx.focus_within("interaction");
    if !in_panel
        && tx.focused().is_some()
        && (tx.focused() != Some("prompt") || !s.current().draft.empty())
    {
        return false;
    }
    if tx.key_repeat() && matches!(event.key, Key::Enter | Key::Escape) {
        return true;
    }
    if event.key == Key::Escape && !entry.collapsed {
        collapse(s, tx);
        return true;
    }
    if entry.collapsed {
        return false;
    }
    if matches!(event.key, Key::PageUp | Key::PageDown) && s.current().approvals.len() > 1 {
        switch(s, event.key == Key::PageDown, tx);
        return true;
    }
    match entry.kind {
        Kind::Ask(_) => ask::key(s, entry.token, event, tx),
        Kind::Mcp(_) => false,
        _ => approval::key(s, entry.token, event, tx),
    }
}

pub(super) fn button(label: impl Into<String>) -> El {
    ui::button(label).focusable(true)
}
pub(super) fn choice(label: &str, selected: bool) -> El {
    row()
        .w_full()
        .px(9.)
        .py(6.)
        .gap(8.)
        .center_y()
        .radius(8.)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .fill(Color::WHITE.alpha(if selected { 0.16 } else { 0.035 }))
        .hover_fill(Color::WHITE.alpha(0.13))
        .child(ui::label(if selected { "✓" } else { "○" }, 13., 560.))
        .child(ui::label(label, 13.5, 520.).shrink().wrap_anywhere())
}
pub(super) fn detail(value: impl Into<String>) -> El {
    ui::label(value, 13., 480.)
        .color(ui::muted())
        .wrap_anywhere()
        .selectable(true)
}
pub(super) fn input(edit: &TextEdit, key: String, label: &str) -> El {
    crate::ui::editor(edit, TextStyle::new(14., 470.))
        .single_line()
        .key(key)
        .label(label.to_owned())
        .placeholder(label.to_owned(), ui::muted())
        .color(Color::WHITE)
        .fill(Color::WHITE.alpha(0.09))
        .radius(8.)
        .px(9.)
        .h(34.)
        .grow(1.)
        .shrink()
}

pub fn view(s: &State) -> El {
    let mut panel = col().w_full().gap(5.);
    if guardian::visible(s) {
        panel = panel.child(guardian::view(s));
    }
    let Some(entry) = current(s) else {
        return panel;
    };
    let queue = &s.current().approvals;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(5.)
        .child(ui::label(entry.title(), 14., 610.));
    if let Kind::Ask(a) = &entry.kind
        && a.deadline.is_some()
    {
        header = header.child(detail(format!("{} 秒后跳过", a.seconds)));
    }
    header = header.child(el().grow(1.));
    if queue.len() > 1 {
        header = header
            .child(
                button("‹")
                    .help("上一个请求 · Page Up")
                    .on_press(|s: &mut State, tx: &mut Tx| switch(s, false, tx)),
            )
            .child(detail(format!(
                "待处理 {} / {}",
                index(queue) + 1,
                queue.len()
            )))
            .child(
                button("›")
                    .help("下一个请求 · Page Down")
                    .on_press(|s: &mut State, tx: &mut Tx| switch(s, true, tx)),
            );
    }
    header = header.child(button(if entry.collapsed { "展开" } else { "收起" }).on_press(collapse));
    let mut card = col().key("interaction").w_full().gap(5.).child(header);
    if !entry.collapsed {
        let content = match &entry.kind {
            Kind::Ask(a) => a.view(entry.token),
            Kind::Mcp(m) => m.view(entry),
            _ => approval::view(s, entry),
        };
        card = card.child(
            col()
                .key(format!("request-{}", entry.token))
                .w_full()
                .max_h(248.)
                .scroll(ScrollSpec::default())
                .child(content),
        );
    }
    panel.child(card)
}
