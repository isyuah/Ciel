use super::*;
use rune::{Color, Key, ScrollSpec, TextEdit, col, el, memo, row};
use rune_theme_opencode::icons as ic;

pub(super) struct Confirm {
    title: String,
    op: Op,
    params: Value,
}
pub(super) fn confirm(s: &mut State, title: String, op: Op, params: Value) {
    s.hub.confirm = Some(Confirm { title, op, params });
}
pub(super) fn button(title: &str) -> El {
    ui::button(title)
        .focusable(true)
        .focus_ring(1.5, 1., ui::muted())
}
pub(super) fn choice(title: &str, active: bool) -> El {
    if active {
        button(title).fill(Color::WHITE.alpha(0.16))
    } else {
        button(title)
    }
}
pub(super) fn action(title: &str, disabled: bool, run: impl Fn(&mut State) + 'static) -> El {
    if disabled {
        return ui::label(title, 13., 510.)
            .px(9.)
            .color(Color::WHITE.alpha(0.43))
            .disabled(true);
    }
    button(title)
        .fill(Color::WHITE.alpha(0.09))
        .on_press(move |s: &mut State| {
            if !s.hub.busy() && s.hub.same_chat(s) {
                run(s);
            }
        })
}
pub(super) fn bar() -> El {
    row().w_full().center_y().gap(6.)
}
pub(super) fn column() -> El {
    col().grow(1.).shrink().min_w(0.).min_h(0.).h_full().gap(9.)
}
pub(super) fn card() -> El {
    col()
        .w_full()
        .radius(12.)
        .padding(13.)
        .gap(7.)
        .fill(Color::BLACK.alpha(0.16))
}
pub(super) fn scroll(key: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .gap(9.)
        .scroll(ScrollSpec::default())
}
pub(super) fn heading(title: impl Into<String>) -> El {
    ui::label(title, 15., 620.).wrap_anywhere().selectable(true)
}
pub(super) fn note(text: impl Into<String>) -> El {
    ui::label(text, 13., 460.)
        .color(ui::muted())
        .wrap_anywhere()
        .selectable(true)
}
pub(super) fn warning(text: impl Into<String>) -> El {
    note(text).color(Color::srgba(0xffc7a4ff))
}
pub(super) fn input(
    s: &State,
    key: &str,
    title: &str,
    field: fn(&mut State) -> &mut TextEdit,
    value: fn(&State) -> &TextEdit,
) -> El {
    ui::search(value(s), key, title).label(title).on_edit(field)
}
pub(super) fn empty(s: &State, message: &str) -> El {
    let text = if !s.hub.pending.is_empty() {
        "正在载入…"
    } else {
        message
    };
    el().grow(1.).w_full().center().child(note(text))
}
pub(super) fn item(title: &str, subtitle: &str, selected: bool) -> El {
    let mut line = col()
        .w_full()
        .h(60.)
        .center_y()
        .gap(5.)
        .px(11.)
        .radius(10.)
        .role("button")
        .label(title)
        .focusable(true)
        .focus_ring(1., -1., ui::muted())
        .hover_fill(Color::WHITE.alpha(0.1))
        .motion(rune::tok::motion::SNAPPY)
        .child(ui::label(title, 14., 560.).w_full().truncate())
        .child(
            ui::label(subtitle, 12., 460.)
                .color(ui::muted())
                .w_full()
                .truncate(),
        );
    if selected {
        line = line.fill(Color::WHITE.alpha(0.15));
    }
    line
}
pub(super) fn rows(
    s: &State,
    key: &'static str,
    count: usize,
    draw: fn(&State, usize) -> El,
) -> El {
    let revision = s.hub.revision;
    col()
        .w_full()
        .key(format!("{key}-rows"))
        .virtual_rows(
            count,
            60.,
            move |_: &State, i| format!("{key}-{i}").into(),
            move |s: &State, i| {
                memo(format!("{key}-row-{i}"), (revision, s.hub.busy()), || {
                    draw(s, i)
                })
            },
        )
        .virtual_rows_version((count, revision))
}
pub(super) fn index(
    s: &State,
    key: &'static str,
    count: usize,
    selected: Option<usize>,
    draw: fn(&State, usize) -> El,
    select: fn(&mut State, usize),
    message: &str,
) -> El {
    if count == 0 {
        return empty(s, message);
    }
    scroll(key)
        .child(rows(s, key, count, draw))
        .on_key(move |s: &mut State, event, tx| {
            let i = match event.key {
                Key::Down => selected.map_or(0, |i| (i + 1).min(count - 1)),
                Key::Up => selected.map_or(count - 1, |i| i.saturating_sub(1)),
                Key::Home => 0,
                Key::End => count - 1,
                _ => return false,
            };
            select(s, i);
            let target = format!("{key}-{i}");
            tx.scroll_key_to(&target, 80.);
            tx.focus_when_shown(target, true);
            true
        })
}
pub(super) fn problems(s: &mut State, errors: &Value, field: &str) {
    for e in list(errors) {
        s.hub
            .warn(format!("{} · {}", string(&e[field]), string(&e["message"])));
    }
}
fn confirmation(c: &Confirm) -> El {
    column().center().child(
        card().max_w(490.).child(heading(&c.title)).child(
            bar()
                .child(el().grow(1.))
                .child(
                    button("取消")
                        .key("hub-cancel")
                        .on_press(|s: &mut State| s.hub.confirm = None),
                )
                .child(
                    action("确认", false, |s| {
                        let c = s.hub.confirm.take().unwrap();
                        send(s, c.op, c.params);
                    })
                    .key("hub-confirm"),
                ),
        ),
    )
}

pub(super) fn panel(s: &State) -> El {
    let p = &s.hub;
    let mut header = bar().child(ui::label("扩展与记忆", 17., 640.).px(6.));
    for (tab, title, key) in [
        (Tab::Mcp, "MCP", "hub-mcp"),
        (Tab::Plugins, "插件市场", "hub-plugins"),
        (Tab::Skills, "Skills", "hub-skills"),
        (Tab::Hooks, "Hooks", "hub-hooks"),
        (Tab::Memory, "记忆", "hub-memory"),
    ] {
        header = header.child(
            choice(title, p.tab == tab)
                .key(key)
                .on_press(move |s: &mut State| open(s, tab)),
        );
    }
    header = header.child(el().grow(1.));
    if !p.pending.is_empty() {
        header = header.child(
            note(if p.busy() {
                "处理中…"
            } else {
                "载入中…"
            })
            .key("hub-loading"),
        );
    }
    if s.rpc.ready && !p.busy() && p.confirm.is_none() && p.mcp.editor.is_none() {
        header = header.child(
            ui::icon_button(&ic::REFRESH, "刷新")
                .key("hub-refresh")
                .on_press(|s: &mut State| {
                    s.hub.messages.clear();
                    refresh(s);
                }),
        );
    }
    header = header.child(
        ui::icon_button(&ic::CLOSE, "关闭")
            .key("hub-close")
            .on_press(|s: &mut State| s.menu = None),
    );
    let mut panel = ui::floating_panel()
        .key("hub-panel")
        .role("dialog")
        .label("扩展与记忆")
        .modal(true, |s: &mut State| s.menu = None)
        .hit()
        .w_full()
        .h_full()
        .max_w(920.)
        .max_h(700.)
        .radius(20.)
        .padding(16.)
        .gap(12.)
        .child(header)
        .child(el().w_full().h(1.).fill(Color::WHITE.alpha(0.1)));
    if !p.messages.is_empty() {
        panel = panel.child(
            bar()
                .key("hub-messages")
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .max_h(76.)
                        .scroll(ScrollSpec::default())
                        .child(warning(p.messages.join("\n"))),
                )
                .child(
                    ui::icon_button(&ic::CLOSE, "收起提示")
                        .on_press(|s: &mut State| s.hub.messages.clear()),
                ),
        );
    }
    let body = if !s.rpc.ready {
        empty(s, "等待连接 Codex…")
    } else if let Some(c) = &p.confirm {
        confirmation(c)
    } else {
        match p.tab {
            Tab::Mcp => mcp::view(s),
            Tab::Plugins => plugins::view(s),
            Tab::Skills => skills::view(s),
            Tab::Hooks => hooks::view(s),
            Tab::Memory => memory::view(s),
        }
    };
    col()
        .pin(Some(24.), Some(48.), Some(24.), Some(24.))
        .center()
        .child(ui::appear(
            panel.child(
                row()
                    .key(format!(
                        "hub-body-{:?}-{}-{}",
                        p.tab,
                        p.confirm.is_some(),
                        p.mcp.editor.is_some()
                    ))
                    .w_full()
                    .min_h(0.)
                    .grow(1.)
                    .shrink()
                    .gap(14.)
                    .child(body),
            ),
        ))
}
