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
    if matches("内置浏览器 网页链接 本地开发服务器 终端 地址 AI 操作 验证 browser localhost")
    {
        rows.push(crate::workbench::browser::settings(s));
    }
    if matches("enter 发送 换行 排队 插队") {
        rows.push(keyboard(s, false));
    }
    if matches("ctrl + enter 发送 换行 排队 插队") {
        rows.push(keyboard(s, true));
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
