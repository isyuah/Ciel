use super::*;

pub fn option_card(selected: bool) -> El {
    let card = row()
        .w_full()
        .center_y()
        .px(12.)
        .py(9.)
        .gap(10.)
        .radius(11.)
        .continuous_corners();
    if selected {
        card.fill(tint(0.10))
            .border_gradient(1., accent().alpha(0.45), accent().alpha(0.16))
    } else {
        card.fill(tint(0.035))
            .border(1., tint(0.065))
            .hover_fill(tint(0.08))
    }
}
pub fn shortcut_text(keys: &str) -> String {
    let keys = crate::app::shortcuts::bindings::label(keys);
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl+Tab", "⌃Tab")
            .replace("Ctrl+Shift+Tab", "⌃⇧Tab")
            .replace("Ctrl+Shift+", "⇧⌘")
            .replace("Ctrl+", "⌘")
            .replace("Shift+", "⇧")
            .replace("Alt+", "⌥")
    } else {
        keys
    }
}

pub fn shortcut_help(title: &str, keys: &str) -> String {
    format!("{title}（{}）", shortcut_text(keys))
}

pub fn keycap(key: &str) -> El {
    row()
        .center()
        .h(18.)
        .px(5.)
        .radius(5.)
        .fill(tint(0.08))
        .border(0.5, tint(0.14))
        .child(
            text(shortcut_text(key))
                .font(TextStyle::new(10.5, 510.).mono())
                .color(ink().alpha(0.78)),
        )
}
pub fn divider() -> El {
    el().w_full()
        .h(1.)
        .border_sides([0.5, 0., 0., 0.], tint(0.08))
}
pub fn section_card() -> El {
    col()
        .w_full()
        .gap(10.)
        .radius(13.)
        .continuous_corners()
        .fill(tint(0.04))
        .border_gradient(1., tint(0.11), tint(0.04))
        .padding(13.)
}

pub fn kv_row(key: impl Into<String>, value: El) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .py(3.)
        .child(label(key, 12.5, 480.).color(faint()).shrink())
        .child(el().grow(1.))
        .child(value)
}

pub fn kv_text(key: impl Into<String>, value: impl Into<String>) -> El {
    kv_row(
        key,
        label(value, 12.5, 530.)
            .color(ink().alpha(0.92))
            .shrink()
            .wrap_anywhere()
            .selectable(true),
    )
}

pub fn stat_card(title: impl Into<String>, value: impl Into<String>, sub: Option<String>) -> El {
    let mut card = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(4.)
        .radius(11.)
        .continuous_corners()
        .fill(tint(0.045))
        .border(1., tint(0.08))
        .px(12.)
        .py(10.)
        .child(label(title, 11.5, 500.).color(faint()).truncate())
        .child(
            label(value, 18., 640.)
                .color(ink())
                .truncate()
                .selectable(true),
        );
    if let Some(sub) = sub {
        card = card.child(label(sub, 11.5, 460.).color(faint()).truncate());
    }
    card
}
