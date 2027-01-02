use super::*;
use rune::{Key, ScrollSpec, TextEdit, col, el, memo, row};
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
    ui::secondary(title)
        .h(30.)
        .px(11.)
        .focus_ring(1.5, 1., ui::muted())
}
pub(super) fn choice(title: &str, active: bool) -> El {
    if active {
        ui::secondary(title)
            .h(30.)
            .px(11.)
            .fill(crate::ui::tint(0.16))
            .border(1., crate::ui::tint(0.24))
            .focus_ring(1.5, 1., ui::muted())
    } else {
        ui::ghost(title)
            .h(30.)
            .px(11.)
            .focus_ring(1.5, 1., ui::muted())
    }
}
fn styled_action(
    control: El,
    disabled: bool,
    run: impl Fn(&mut State) + 'static,
) -> El {
    if disabled {
        return control.disabled(true).opacity(0.45);
    }
    control
        .focus_ring(1.5, 1., ui::muted())
        .on_press(move |s: &mut State| {
            if !s.hub.busy() && s.hub.same_chat(s) {
                run(s);
            }
        })
}
pub(super) fn action(title: &str, disabled: bool, run: impl Fn(&mut State) + 'static) -> El {
    styled_action(ui::secondary(title).h(30.).px(11.), disabled, run)
}
pub(super) fn ghost_action(title: &str, disabled: bool, run: impl Fn(&mut State) + 'static) -> El {
    styled_action(ui::ghost(title).h(30.).px(11.), disabled, run)
}
pub(super) fn primary_action(title: &str, disabled: bool, run: impl Fn(&mut State) + 'static) -> El {
    styled_action(ui::primary(title).h(30.).px(12.), disabled, run)
}
pub(super) fn danger_action(title: &str, disabled: bool, run: impl Fn(&mut State) + 'static) -> El {
    styled_action(ui::danger(title).h(30.).px(11.), disabled, run)
}
pub(super) fn bar() -> El {
    row().w_full().center_y().gap(6.)
}
pub(super) fn column() -> El {
    col().grow(1.).shrink().min_w(0.).min_h(0.).h_full().gap(9.)
}
pub(super) fn card() -> El {
    ui::section_card()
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
pub(super) fn markdown(body: &str) -> El {
    let style = rune_kit::MarkdownStyle::from_kit(crate::ui::kit());
    rune_kit::Markdown::new(body.to_owned())
        .selectable(true)
        .wrap_anywhere(true)
        .render(&style)
}
pub(super) fn open_source(path: &str) -> El {
    let path = std::path::PathBuf::from(path);
    ui::secondary("在编辑器打开")
        .key("hub-open-source")
        .disabled(!path.is_absolute())
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.menu = None;
            crate::workbench::reader::open(s, path.clone(), None, tx);
        })
}

pub(super) fn note(text: impl Into<String>) -> El {
    ui::label(text, 13., 460.)
        .color(ui::muted())
        .wrap_anywhere()
        .selectable(true)
}
pub(super) fn warning(text: impl Into<String>) -> El {
    note(text).color(ui::Tone::Warning.ink())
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
pub(super) fn item_with_badge(
    title: &str,
    subtitle: &str,
    tag: Option<(&str, ui::Tone)>,
    selected: bool,
) -> El {
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(ui::label(title, 13.5, 570.).grow(1.).shrink().truncate());
    if let Some((text, tone)) = tag {
        header = header.child(ui::badge(text, tone).h(20.).px(7.));
    }
    let mut line = col()
        .w_full()
        .justify_center()
        .gap(5.)
        .px(12.)
        .py(9.)
        .radius(10.)
        .role("button")
        .label(title)
        .focusable(true)
        .focus_ring(1., -1., ui::muted())
        .hover_fill(crate::ui::hover())
        .motion(rune::tok::motion::SNAPPY)
        .child(header);
    if !subtitle.is_empty() {
        line = line.child(
            ui::label(subtitle, 12., 460.)
                .color(crate::ui::faint())
                .w_full()
                .wrap_anywhere(),
        );
    }
    if selected {
        line = line
            .fill(crate::ui::selected_fill())
            .border(0.8, crate::ui::tint(0.18));
    }
    line
}
pub(super) fn rows(
    s: &State,
    key: &'static str,
    count: usize,
    estimated_height: f32,
    draw: fn(&State, usize) -> El,
) -> El {
    let revision = s.hub.revision;
    col()
        .w_full()
        .key(format!("{key}-rows"))
        .virtual_rows(
            count,
            estimated_height,
            move |_: &State, i| format!("{key}-{i}").into(),
            move |s: &State, i| {
                memo(
                    format!("{key}-row-{i}"),
                    (revision, s.hub.busy(), ui::theme_key(s)),
                    || draw(s, i),
                )
            },
        )
        .virtual_rows_version((count, revision, ui::theme_key(s)))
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
        .child(rows(s, key, count, 56., draw))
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
        let target = string(&e[field]);
        let msg = string(&e["message"]);
        if target.is_empty() {
            s.hub.warn(msg);
        } else {
            s.hub.warn(format!("{target}：{msg}"));
        }
    }
}
fn confirmation(c: &Confirm) -> El {
    let destructive = matches!(
        c.op,
        Op::Uninstall | Op::WriteServer | Op::Reset | Op::RemoveMarket
    );
    let confirm_btn = if destructive {
        danger_action("确认", false, |s| {
            let c = s.hub.confirm.take().unwrap();
            send(s, c.op, c.params);
        })
    } else {
        primary_action("确认", false, |s| {
            let c = s.hub.confirm.take().unwrap();
            send(s, c.op, c.params);
        })
    };
    column().center().child(
        card().max_w(490.).child(heading(&c.title)).child(
            bar()
                .child(el().grow(1.))
                .child(
                    ui::ghost("取消")
                        .key("hub-cancel")
                        .on_press(|s: &mut State| s.hub.confirm = None),
                )
                .child(confirm_btn.key("hub-confirm")),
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
        .child(el().w_full().h(1.).fill(crate::ui::tint(0.1)));
    if !p.messages.is_empty() {
        let mut messages = col()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .gap(5.)
            .max_h(116.)
            .scroll(ScrollSpec::default());
        for (i, notice) in p.messages.iter().enumerate() {
            let mut summary = bar()
                .key(format!("hub-message-{i}"))
                .child(warning(&notice.summary).grow(1.).shrink().min_w(0.));
            if notice.detail.is_some() {
                summary = summary.child(
                    ui::ghost(if notice.expanded { "收起" } else { "详情" })
                        .key(format!("hub-message-toggle-{i}"))
                        .h(24.)
                        .on_press(move |s: &mut State| {
                            let notice = &mut s.hub.messages[i];
                            notice.expanded = !notice.expanded;
                        }),
                );
            }
            messages = messages.child(summary);
            if notice.expanded
                && let Some(detail) = &notice.detail
            {
                messages =
                    messages.child(note(detail).w_full().key(format!("hub-message-detail-{i}")));
            }
        }
        let (warn_bg, warn_border, warn_ink) = ui::Tone::Warning.colors();
        panel = panel.child(
            bar()
                .key("hub-messages")
                .px(10.)
                .py(7.)
                .gap(8.)
                .radius(10.)
                .fill(warn_bg)
                .border(0.8, warn_border)
                .child(rune::icon(&ic::WARNING, 14.).color(warn_ink))
                .child(messages)
                .child(
                    ui::icon_button(&ic::CLOSE, "收起提示")
                        .size(26., 26.)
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
    ui::panel_layer(col())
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
