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
    field(
        &shortcut_text(if ctrl { "Ctrl+Enter" } else { "Enter" }),
        buttons,
    )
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
}
