use super::*;

fn keyboard(s: &State, ctrl: bool) -> El {
    let selected = if ctrl {
        s.prefs.ctrl_enter
    } else {
        s.prefs.enter
    };
    let values = [Shortcut::Queue, Shortcut::Steer, Shortcut::Newline];
    let buttons = segmented(
        segments(
            if ctrl { "ctrl-enter" } else { "enter" },
            &values.map(Shortcut::label),
            values.iter().position(|v| *v == selected).unwrap(),
            216.,
        )
        .on_pick(move |s: &mut State, i, _| {
            if ctrl {
                s.prefs.ctrl_enter = values[i];
            } else {
                s.prefs.enter = values[i];
            }
            s.save_prefs();
        }),
    );
    field(if ctrl { "Ctrl + Enter" } else { "Enter" }, buttons)
}
pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    if matches("enter 发送 换行 排队 插队") {
        rows.push(keyboard(s, false));
    }
    if matches("ctrl + enter 发送 换行 排队 插队") {
        rows.push(keyboard(s, true));
    }
    if matches("双击 Esc 中断 生成 停止 double_esc escape") {
        rows.push(
            col()
                .key("input-double-esc")
                .w_full()
                .gap(4.)
                .child(field(
                    "双击 Esc 中断",
                    toggle(s.prefs.double_esc, false)
                        .key("double-esc")
                        .label("双击 Esc 中断")
                        .on_press(|s: &mut State| {
                            s.prefs.double_esc = !s.prefs.double_esc;
                            s.save_prefs();
                        }),
                ))
                .child(
                    label(
                        "开启后需在 0.8 秒内连续按两次 Esc 才会中断生成，防止误触；关闭后单次 Esc 立即中断。",
                        12.,
                        450.,
                    )
                    .color(muted())
                    .wrap_anywhere(),
                ),
        );
    }
    if matches("自动跟随展开最新活跃步骤 工作流 子代理") {
        rows.push(field(
            "自动跟随展开最新活跃步骤",
            option(if s.prefs.follow_latest {
                "开启"
            } else {
                "关闭"
            })
            .on_press(|s: &mut State| {
                s.prefs.follow_latest = !s.prefs.follow_latest;
                for c in s.sessions.iter_mut() {
                    c.history.set_follow(s.prefs.follow_latest);
                }
                s.save_prefs();
            }),
        ));
    }
    if matches("本地文件与代码行悬停预览 link_preview_local") {
        rows.push(field(
            "本地文件与代码行悬停预览",
            option(if s.prefs.link_preview_local {
                "开启"
            } else {
                "关闭"
            })
            .key("link-preview-local")
            .on_press(|s: &mut State| {
                s.prefs.link_preview_local = !s.prefs.link_preview_local;
                s.save_prefs();
            }),
        ));
    }
    if matches("外部网页与远程链接悬停预览 GitHub link_preview_web") {
        let toggle = option(if s.prefs.link_preview_web {
            "开启"
        } else {
            "关闭"
        })
        .key("link-preview-web")
        .on_press(|s: &mut State| {
            s.prefs.link_preview_web = !s.prefs.link_preview_web;
            s.save_prefs();
        });
        let hint = "开启后，悬停会请求目标网站和封面图片。GitHub 链接优先使用已登录的 gh。";
        rows.push(
            col()
                .w_full()
                .child(field("外部网页与远程链接悬停预览", toggle))
                .child(label(hint, 12., 450.).color(muted()).wrap_anywhere()),
        );
    }
    if matches("上下文占用 压缩阈值") {
        rows.push(field(
            "上下文用量基准",
            option(if s.prefs.compact_meter {
                "自动压缩阈值"
            } else {
                "模型窗口"
            })
            .on_press(|s: &mut State| {
                s.prefs.compact_meter = !s.prefs.compact_meter;
                s.save_prefs();
            }),
        ));
    }
}
