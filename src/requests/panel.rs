use super::*;
use rune_theme_opencode::icons as ic;

fn badge(entry: &Pending) -> El {
    let (symbol, tint) = match entry.kind {
        Kind::Command(_) => (&ic::TERMINAL, Color::srgba(0xffcb80ff)),
        Kind::Files(..) => (&ic::OUTLINE_LIST_CHANGELOG, Color::srgba(0xa5baffff)),
        Kind::Permissions(_) => (&ic::SHIELD, Color::srgba(0xf4ce94ff)),
        _ => (&ic::HELP, ui::muted()),
    };
    el().size(28., 28.)
        .center()
        .radius(9.)
        .fill(tint.alpha(0.13))
        .child(rune::icon(symbol, 16.).color(tint))
}

fn switch(s: &mut State, next: bool, tx: &mut Tx) {
    let queue = &mut s.sessions.current_mut().turn_state.approvals;
    let i = index(queue);
    let target = (i + if next { 1 } else { queue.len() - 1 }) % queue.len();
    queue[i].selected = false;
    queue[target].selected = true;
    queue[target].collapsed = false;
    focus(s, tx);
}
fn collapse(s: &mut State, tx: &mut Tx) {
    let queue = &mut s.sessions.current_mut().turn_state.approvals;
    let i = index(queue);
    queue[i].collapsed = !queue[i].collapsed;
    focus(s, tx);
}

pub fn visible(s: &State) -> bool {
    !s.current().turn_state.approvals.is_empty() || guardian::visible(s)
}

pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.settings
        || s.active_task().is_some()
        || s.menu.is_some()
        || s.viewer.is_some()
        || s.link_menu.is_some()
        || s.stress
    {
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
        && (tx.focused() != Some("prompt") || !s.current().input.draft.empty())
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
    if matches!(event.key, Key::PageUp | Key::PageDown)
        && s.current().turn_state.approvals.len() > 1
    {
        switch(s, event.key == Key::PageDown, tx);
        return true;
    }
    match entry.kind {
        Kind::Ask(_) => ask::key(s, entry.token, event, tx),
        Kind::Mcp(_) => false,
        _ => approval::key(s, entry.token, event, tx),
    }
}

pub(super) fn choice(label: &str, selected: bool) -> El {
    let mark = el()
        .size(18., 18.)
        .radius(5.)
        .center()
        .border(
            1.,
            if selected {
                ui::accent().alpha(0.75)
            } else {
                Color::WHITE.alpha(0.24)
            },
        )
        .fill(if selected {
            ui::accent().alpha(0.2)
        } else {
            Color::TRANSPARENT
        })
        .children(selected.then(|| rune::icon(&ic::CHECK, 12.5).color(ui::accent())));
    ui::option_card(selected)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .child(mark)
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
    let queue = &s.current().turn_state.approvals;
    let mut header = match &entry.kind {
        Kind::Ask(a) => a.header(),
        _ => row()
            .w_full()
            .center_y()
            .gap(7.)
            .child(badge(entry))
            .child(ui::label(entry.title(), 14., 610.).shrink().truncate()),
    };
    if let Some(dir) = entry.params["cwd"].as_str().filter(|d| !d.is_empty()) {
        let name = dir
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(dir);
        header = header.child(
            ui::badge(name, ui::Tone::Neutral)
                .key("request-directory")
                .shrink()
                .max_w(148.)
                .help(dir.to_owned()),
        );
    }
    header = header.child(el().grow(1.));
    if queue.len() > 1 {
        header = header.child(
            row()
                .key("request-switcher")
                .center_y()
                .gap(2.)
                .px(3.)
                .radius(14.)
                .fill(Color::WHITE.alpha(0.065))
                .border(0.8, Color::WHITE.alpha(0.10))
                .child(
                    ui::icon_button(&ic::CHEVRON_LEFT, "上一个请求 (Page Up)")
                        .size(26., 26.)
                        .on_press(|s: &mut State, tx: &mut Tx| switch(s, false, tx)),
                )
                .child(detail(format!("{} / {}", index(queue) + 1, queue.len())).px(4.))
                .child(
                    ui::icon_button(&ic::CHEVRON_RIGHT, "下一个请求 (Page Down)")
                        .size(26., 26.)
                        .on_press(|s: &mut State, tx: &mut Tx| switch(s, true, tx)),
                ),
        );
    }
    header =
        header.child(ui::ghost(if entry.collapsed { "展开" } else { "收起" }).on_press(collapse));
    let mut card = col()
        .key("interaction")
        .w_full()
        .gap(10.)
        .child(header.key(format!("request-heading-{}", entry.token)));
    if !entry.collapsed {
        let content = match &entry.kind {
            Kind::Ask(a) => a.view(entry.token),
            Kind::Mcp(m) => m.view(entry),
            _ => approval::view(s, entry),
        };
        let content = match entry.kind {
            Kind::Mcp(_) => col()
                .w_full()
                .max_h(248.)
                .scroll(ScrollSpec::default())
                .child(content),
            _ => content,
        };
        card = card.child(content.key(format!("request-{}", entry.token)));
    }
    panel.child(card)
}
