use super::*;
use crate::{
    terminal::{self, Status},
    ui::*,
};
use rune::{Color, El, el, icon, row};
use rune_theme_opencode::icons as ic;

pub fn view(s: &State, scale: f32) -> El {
    let panel = &s.workbench.panels[&s.sessions.active];
    let mut tabs = row()
        .key("terminal-tabs")
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(32.)
        .center_y()
        .gap(3.)
        .scroll_x()
        .scroll_x_wheel(true);
    for &id in &panel.tabs {
        let term = &s.workbench.terminals[&id];
        let active = !panel.activity && panel.selected == Some(id);
        let mut tab = row()
            .key(format!("terminal-tab-{id}"))
            .h(28.)
            .w(118.)
            .center_y()
            .radius(8.)
            .pr(3.);
        if active {
            tab = tab.fill(Color::WHITE.alpha(0.11));
        }
        let title = format!("{} {id}", term.name());
        let color = if active { Color::WHITE } else { muted() };
        tabs = tabs.child(
            tab.child(
                row()
                    .key(format!("terminal-select-{id}"))
                    .grow(1.)
                    .min_w(0.)
                    .h_full()
                    .center_y()
                    .gap(5.)
                    .pl(8.)
                    .pr(4.)
                    .role("button")
                    .label(title.clone())
                    .help(term.cwd.to_string_lossy().into_owned())
                    .focusable(true)
                    .on_press(move |s: &mut State, tx: &mut Tx| select(s, id, tx))
                    .child(
                        icon(
                            if matches!(term.status, Status::Finished(_)) {
                                &ic::STOP
                            } else {
                                &ic::TERMINAL
                            },
                            14.,
                        )
                        .color(color),
                    )
                    .child(label(title, 12., 530.).color(color).shrink().truncate()),
            )
            .child(
                icon_button(&ic::CLOSE, "关闭终端并结束进程")
                    .key(format!("terminal-close-{id}"))
                    .size(20., 20.)
                    .disabled(matches!(term.status, Status::Closing(_)))
                    .on_press(move |s: &mut State, tx: &mut Tx| close(s, id, tx)),
            ),
        );
    }
    let mut commands = ghost("Agent 命令")
        .key("terminal-commands")
        .h(28.)
        .px(7.)
        .on_press(activity::show);
    if panel.activity {
        commands = commands.fill(Color::WHITE.alpha(0.12));
    }
    let right = s.prefs.workbench.right;
    let header = row()
        .w_full()
        .h(38.)
        .center_y()
        .gap(2.)
        .child(tabs)
        .child(
            icon_button(&ic::PLUS, "新建终端")
                .key("terminal-new")
                .size(27., 27.)
                .on_press(new_terminal),
        )
        .child(commands)
        .child(el().w(1.).h(15.).fill(Color::WHITE.alpha(0.13)))
        .child(
            icon_button(
                if right {
                    &ic::LAYOUT_BOTTOM
                } else {
                    &ic::LAYOUT_RIGHT
                },
                if right {
                    "停靠到底部"
                } else {
                    "停靠到右侧，窄窗口自动改到底部"
                },
            )
            .key("workbench-dock")
            .size(27., 27.)
            .preserve_focus_on_press(true)
            .on_press(|s: &mut State| {
                s.prefs.workbench.right = !s.prefs.workbench.right;
                s.workbench
                    .panels
                    .get_mut(&s.sessions.active)
                    .unwrap()
                    .maximized = false;
                s.save_prefs();
            }),
        )
        .child(
            icon_button(
                if panel.maximized {
                    &ic::COLLAPSE
                } else {
                    &ic::OUTLINE_MAXIMIZE
                },
                if panel.maximized {
                    "还原工作区"
                } else {
                    "最大化工作区"
                },
            )
            .key("workbench-maximize")
            .size(27., 27.)
            .preserve_focus_on_press(true)
            .on_press(|s: &mut State, tx: &mut Tx| {
                let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
                panel.maximized = !panel.maximized;
                if !panel.activity {
                    focus(panel.selected.unwrap(), tx);
                }
            }),
        )
        .child(
            icon_button(&ic::MINUS, "收起工作区，保留进程")
                .key("workbench-hide")
                .size(27., 27.)
                .on_press(hide),
        );
    let base = code_surface()
        .key("workbench")
        .clip_rounded(12.)
        .px(8.)
        .pb(4.)
        .child(header);
    if panel.activity {
        return base.child(activity::view(s, &panel.jobs));
    }
    let id = panel.selected.unwrap();
    let term = &s.workbench.terminals[&id];
    let mut footer = row()
        .key("terminal-footer")
        .w_full()
        .h(28.)
        .center_y()
        .gap(5.)
        .px(3.);
    let path = term.cwd.to_string_lossy().into_owned();
    match &term.status {
        Status::Finished(reason) => {
            footer = footer
                .child(
                    label(reason, 12., 510.)
                        .key("exit-reason")
                        .shrink()
                        .truncate()
                        .help(reason.clone()),
                )
                .child(ghost("重新启动").key("terminal-restart").h(25.).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        close(s, id, tx);
                        new_terminal(s, tx);
                    },
                ));
        }
        Status::Starting | Status::New => {
            footer = footer.child(label("正在启动…", 12., 500.).key("starting").color(muted()))
        }
        Status::Closing(_) => {
            footer = footer.child(
                label("正在结束进程…", 12., 500.)
                    .key("closing")
                    .color(muted()),
            )
        }
        _ => {
            footer = footer
                .child(icon(&ic::FOLDER, 13.).key("cwd-icon").color(muted()))
                .child(
                    label(&path, 12., 470.)
                        .key("cwd")
                        .color(muted())
                        .shrink()
                        .truncate()
                        .help(format!("启动目录  {path}")),
                )
        }
    }
    let selected = term.screen.term_selection();
    footer = footer.child(el().grow(1.));
    if term.screen.scrolled() {
        footer = footer.child(
            icon_button(&ic::ARROW_DOWN_TO_LINE, "返回底部")
                .key("terminal-bottom")
                .size(25., 25.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.workbench
                        .terminal(id)
                        .unwrap()
                        .screen
                        .scroll(alacritty_terminal::grid::Scroll::Bottom);
                    tx.focus(terminal::FOCUS, false);
                }),
        );
    }
    footer = footer
        .child(
            icon_button(
                &ic::COPY,
                if selected {
                    "复制选区"
                } else {
                    "复制当前屏幕"
                },
            )
            .key("terminal-copy")
            .size(25., 25.)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.copy(s.workbench.terminals[&id].screen.output());
                s.toast("已复制终端输出");
            }),
        )
        .child(
            ghost(if selected {
                "引用选区"
            } else {
                "引用当前屏幕"
            })
            .key("terminal-quote")
            .h(25.)
            .px(6.)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let output = s.workbench.terminals[&id].screen.output();
                quote(s, output, tx);
            }),
        );
    base.child(terminal::view(term, id, s.prefs.code_size, scale))
        .child(footer)
}
