use super::*;
use crate::{
    terminal::{self, Status},
    ui::*,
};
use rune::{El, el, icon, row};
use rune_theme_opencode::icons as ic;

pub fn view(s: &State, scale: f32) -> El {
    let panel = &s.workbench.panels[&s.sessions.active];
    let base = tabs::surface(s, tabs::Kind::Terminal);
    if panel.activity {
        return base.child(activity::view(s, &panel.jobs));
    }
    let id = panel.term.selected.unwrap();
    let term = &s.workbench.terminals[&id];
    if !s.prefs.workbench.local_pty && !s.rpc.ready && matches!(term.status, Status::New) {
        return base.child(pending_label("正在连接 Codex…"));
    }
    let mut footer = row()
        .key("terminal-footer")
        .w_full()
        .h(28.)
        .center_y()
        .gap(5.)
        .px(3.);
    if term.local.is_some() {
        footer = footer.child(badge("本地", Tone::Neutral).key("local-pty"));
    }
    let path = term.cwd().to_string_lossy().into_owned();
    let source = if term.screen.directory().is_some() {
        "当前目录"
    } else {
        "启动目录"
    };
    match &term.status {
        Status::Finished(reason) => {
            let tone = if reason.ends_with("退出码 0") {
                Tone::Success
            } else {
                Tone::Danger
            };
            footer = footer
                .child(
                    badge(reason, tone)
                        .key("exit-reason")
                        .shrink()
                        .min_w(0.)
                        .help(reason.clone()),
                )
                .child(
                    secondary("重新启动")
                        .key("terminal-restart")
                        .h(25.)
                        .px(9.)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            let old = &s.workbench.terminals[&id];
                            let mut term = Terminal::new(old.cwd().to_owned(), old.profile);
                            term.title.clone_from(&old.title);
                            close(s, id, tx);
                            insert_terminal(s, term, tx);
                        }),
                )
                .child(el().grow(1.));
        }
        Status::Starting | Status::New => {
            footer = footer
                .child(badge("正在启动…", Tone::Neutral).key("starting"))
                .child(el().grow(1.));
        }
        Status::Closing(_) => {
            footer = footer
                .child(badge("正在结束进程…", Tone::Warning).key("closing"))
                .child(el().grow(1.));
        }
        _ => {
            footer = footer.child(
                row()
                    .key("cwd-row")
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .center_y()
                    .gap(4.)
                    .child(icon(&ic::FOLDER, 13.).key("cwd-icon").color(muted()))
                    .child(
                        label(&path, 12., 470.)
                            .key("cwd")
                            .color(muted())
                            .shrink()
                            .min_w(0.)
                            .truncate()
                            .help(format!("{source}：{path}")),
                    ),
            );
        }
    }
    let selected = term.screen.term_selection();
    if s.prefs.browser.enabled
        && s.prefs.browser.detect
        && let Some(url) = term
            .screen
            .service
            .get_or_init(|| browser::detected(&term.screen.output()))
    {
        footer = footer.child(browser::shortcut(url.clone()).key("preview-service"));
    }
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
    if selected {
        footer = footer.child(
            icon_button(&ic::FILE_DOCUMENT, "将选区作为文件路径打开")
                .help(format!("打开选区中的路径，相对路径基于{source}  {path}"))
                .key("terminal-open-path")
                .size(25., 25.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let term = &s.workbench.terminals[&id];
                    let Some(selection) = term.screen.selection() else {
                        return;
                    };
                    let address = selection
                        .trim()
                        .trim_end_matches(':')
                        .trim_matches(['"', '\'']);
                    match crate::links::Target::resolve(address, term.cwd()) {
                        Ok(crate::links::Target::Local(path)) if path.is_file() => {
                            let location = crate::link_preview::local::split_location(address).1;
                            crate::links::open_local(s, path, location, tx);
                        }
                        _ => s.toast("选区中未找到可打开的文件路径"),
                    }
                }),
        );
    }
    footer = footer
        .child(find::Target::Terminal(id).button())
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
                "引用屏幕"
            })
            .key("terminal-quote")
            .help(if selected {
                "引用终端选中内容到输入框"
            } else {
                "引用当前终端屏幕内容到输入框"
            })
            .h(25.)
            .px(6.)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let output = s.workbench.terminals[&id].screen.output();
                quote(s, output, tx);
            }),
        );
    base.children(
        term.screen
            .find
            .as_ref()
            .map(|find| find::Target::Terminal(id).bar(&find.query)),
    )
    .child(terminal::view(term, id, s.prefs.terminal_font(), scale))
    .child(footer)
}
