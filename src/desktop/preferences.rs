use super::placement::Frame;
use crate::{State, ui};
use rune::{El, FileDialogOptions, Tx, col, row};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    pub exit_on_close: bool,
    pub taskbar_progress: bool,
    pub sound: bool,
    pub volume: u8,
    pub quiet: bool,
    pub notify_complete: bool,
    pub notify_reminder: bool,
    pub notify_approval: bool,
    pub notify_error: bool,
    pub sidebar: bool,
    pub(super) frame: Option<Frame>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            tray: true,
            exit_on_close: false,
            taskbar_progress: true,
            sound: false,
            volume: 100,
            quiet: false,
            notify_complete: true,
            notify_reminder: true,
            notify_approval: true,
            notify_error: true,
            sidebar: true,
            frame: None,
        }
    }
}

fn toggle_control(
    mut prefs: Preferences,
    key: &str,
    title: &str,
    field: fn(&mut Preferences) -> &mut bool,
) -> El {
    let enabled = *field(&mut prefs);
    ui::toggle(enabled, false)
        .key(key.to_owned())
        .label(title.to_owned())
        .on_press(move |s: &mut State| {
            let slot = field(&mut s.prefs.desktop);
            *slot = !*slot;
            s.save_prefs();
        })
}

fn toggle(
    prefs: Preferences,
    key: &str,
    title: &str,
    field: fn(&mut Preferences) -> &mut bool,
) -> El {
    row()
        .w_full()
        .center_y()
        .min_h(43.)
        .gap(12.)
        .child(ui::label(title, 14., 510.).grow(1.).shrink())
        .child(toggle_control(prefs, key, title, field))
}

impl super::Desktop {
    pub fn setup_sound(&self, wake: rune::Waker) {
        self.feedback.chime.setup(wake);
    }
}
pub(crate) fn general(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = s.prefs.desktop;
    if matches("开机自启 登录时启动 startup") {
        rows.push(super::startup::view(s));
    }
    let mac = cfg!(target_os = "macos");
    let tray = if mac {
        "显示菜单栏图标"
    } else {
        "启用系统托盘图标"
    };
    if matches("启用系统托盘图标 显示菜单栏图标 tray") {
        rows.push(toggle(p, "desktop-tray", tray, |p| &mut p.tray));
    }
    if matches("关闭主窗口时 最小化到托盘 隐藏窗口 直接退出应用 exit_on_close")
    {
        let hide = if mac {
            "隐藏窗口"
        } else {
            "最小化到托盘"
        };
        rows.push(
            row()
                .w_full()
                .center_y()
                .min_h(43.)
                .gap(12.)
                .child(ui::label("关闭主窗口时", 14., 510.).grow(1.))
                .child(ui::segmented(
                    ui::segments(
                        "desktop-close",
                        &[hide, "直接退出应用"],
                        usize::from(p.exit_on_close || (!mac && !p.tray)),
                        238.,
                    )
                    .on_pick(|s: &mut State, choice, _| {
                        s.prefs.desktop.exit_on_close = choice == 1;
                        if choice == 0 && !cfg!(target_os = "macos") {
                            s.prefs.desktop.tray = true;
                        }
                        s.save_prefs();
                    }),
                )),
        );
    }
    let progress = if mac {
        "在程序坞图标上标记运行中的会话"
    } else {
        "任务栏显示运行进度"
    };
    if matches(progress) || matches("taskbar_progress") || (mac && matches("Dock")) {
        rows.push(toggle(p, "desktop-progress", progress, |p| {
            &mut p.taskbar_progress
        }));
    }
    if matches("codex cli 路径 可执行文件 服务 重启 path executable") {
        let pending_edit = s.prefs.codex_input.text.trim() != s.prefs.codex;
        let is_default = s.prefs.codex == "codex" && !pending_edit;
        let mut footer = row().w_full().center_y().gap(8.).child(
            ui::label(
                "修改 Codex 可执行文件路径后，重启 Codex 服务生效。",
                12.,
                450.,
            )
            .key("desktop-codex-note")
            .color(ui::faint())
            .grow(1.)
            .shrink()
            .wrap_anywhere(),
        );
        if pending_edit {
            footer = footer.child(
                ui::secondary("应用")
                    .h(28.)
                    .px(10.)
                    .key("desktop-codex-apply")
                    .on_press(apply_codex_path),
            );
        }
        footer = footer.child(
            ui::secondary("重启服务")
                .h(28.)
                .px(10.)
                .key("desktop-codex-restart")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    apply_codex_path_silent(s);
                    crate::desktop::tray::restart(s, tx);
                }),
        );
        rows.push(
            col()
                .key("desktop-codex")
                .w_full()
                .gap(6.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(ui::label("Codex CLI 路径", 14., 510.).grow(1.).shrink())
                        .child(
                            ui::search(
                                &s.prefs.codex_input,
                                "desktop-codex-path",
                                "codex（默认从 PATH 查找）",
                            )
                            .w(210.)
                            .on_edit(|s: &mut State| &mut s.prefs.codex_input)
                            .on_submit(|s: &mut State, _| {
                                if !s.prefs.codex_input.is_composing() {
                                    apply_codex_path(s);
                                }
                            }),
                        )
                        .child(
                            ui::secondary("浏览…")
                                .h(36.)
                                .px(11.)
                                .key("desktop-codex-browse")
                                .on_press(pick_codex_path),
                        )
                        .child(
                            ui::ghost("恢复默认")
                                .h(36.)
                                .px(10.)
                                .key("desktop-codex-reset")
                                .disabled(is_default)
                                .on_press(reset_codex_path),
                        ),
                )
                .child(footer),
        );
    }
}

fn apply_codex_path_silent(s: &mut State) -> bool {
    let raw = s.prefs.codex_input.text.clone();
    let previous = s.prefs.codex.clone();
    s.prefs.set_codex_path(raw);
    if s.prefs.codex != previous {
        s.save_prefs();
        true
    } else {
        false
    }
}

fn apply_codex_path(s: &mut State) {
    if apply_codex_path_silent(s) {
        s.toast("已保存 Codex 路径，重启服务后生效");
    }
}

fn reset_codex_path(s: &mut State) {
    let changed = s.prefs.codex != "codex";
    s.prefs.set_codex_path("codex");
    if changed {
        s.save_prefs();
        s.toast("已恢复默认 Codex 路径，重启服务后生效");
    }
}

fn pick_codex_path(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions::new();
    #[cfg(windows)]
    let options = options.filter("可执行文件", &["exe", "cmd", "bat"]);
    tx.open_file(options, |s: &mut State, answer, _| match answer {
        Ok(Some(path)) => {
            s.prefs.set_codex_path(path.display().to_string());
            s.save_prefs();
            s.toast("已保存 Codex 路径，重启服务后生效");
        }
        Err(e) => s.notices.report(e.to_string()),
        Ok(None) => (),
    });
}

pub(crate) fn notifications(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = s.prefs.desktop;
    if matches("免打扰 quiet") {
        rows.push(toggle(p, "desktop-quiet", "免打扰", |p| &mut p.quiet));
    }
    if matches("提示音音量 volume") {
        rows.push(ui::kv_row(
            format!("提示音音量  {}%", p.volume),
            rune_kit::Slider::new("desktop-volume", f32::from(p.volume))
                .range(0.0..=100.)
                .step(1.)
                .label("提示音音量")
                .hide_label()
                .on_change(|s: &mut State, v, _| {
                    s.prefs.desktop.volume = v.round() as u8;
                    s.save_prefs();
                })
                .build(ui::kit())
                .w(190.),
        ));
    }
    if matches("桌面通知 事项到期提醒 notify_reminder") {
        rows.push(toggle(p, "desktop-reminder", "事项到期提醒", |p| {
            &mut p.notify_reminder
        }));
    }
    if matches("任务完成 notify_complete") {
        rows.push(toggle(p, "desktop-complete", "任务完成", |p| {
            &mut p.notify_complete
        }));
    }
    if matches("等待审批或回答 notify_approval") {
        rows.push(toggle(
            p,
            "desktop-approval",
            "等待审批或回答",
            |p| &mut p.notify_approval,
        ));
    }
    if matches("运行出错 notify_error") {
        rows.push(toggle(p, "desktop-error", "运行出错", |p| {
            &mut p.notify_error
        }));
    }
    if matches("通知提示音 试听 sound") {
        rows.push(
            row()
                .key("desktop-sound-row")
                .w_full()
                .center_y()
                .min_h(43.)
                .gap(12.)
                .child(ui::label("通知提示音", 14., 510.).grow(1.).shrink())
                .child(
                    row()
                        .center_y()
                        .gap(10.)
                        .child(
                            ui::secondary("试听")
                                .h(28.)
                                .px(10.)
                                .key("preview-notification")
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    s.desktop.feedback.chime.play(
                                        tx.clock(),
                                        true,
                                        s.prefs.desktop.volume,
                                    );
                                    tx.request_poll();
                                }),
                        )
                        .child(toggle_control(p, "desktop-sound", "通知提示音", |p| {
                            &mut p.sound
                        })),
                ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_preferences_keep_independent_defaults_and_restore_layout() {
        let p: Preferences = serde_json::from_str(r#"{"taskbar_progress":false,"notify_error":false,"sidebar":false,"frame":{"position":[-1200,110],"size":[1000,780],"scale":1.25,"maximized":true}}"#).unwrap();
        assert!(p.notify_complete && p.notify_approval);
        assert!(!p.notify_error && !p.sound && !p.taskbar_progress && !p.sidebar);
        let restored: Preferences =
            serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        assert_eq!(restored, p);
        assert_eq!(
            restored.frame.unwrap().placement().unwrap().position,
            (-1200, 110)
        );
    }
}
