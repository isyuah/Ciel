use super::placement::Frame;
use crate::{State, ui};
use rune::{El, row};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    pub exit_on_close: bool,
    pub taskbar_progress: bool,
    pub sound: bool,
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
            notify_complete: true,
            notify_reminder: true,
            notify_approval: true,
            notify_error: true,
            sidebar: true,
            frame: None,
        }
    }
}

fn toggle(
    mut prefs: Preferences,
    key: &str,
    title: &str,
    field: fn(&mut Preferences) -> &mut bool,
) -> El {
    let enabled = *field(&mut prefs);
    let control = ui::segments(key, &["关闭", "开启"], usize::from(enabled), 116.)
        .on_pick(move |s: &mut State, choice, _| {
            *field(&mut s.prefs.desktop) = choice == 1;
            s.save_prefs();
        })
        .build(&ui::segment_theme());
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(ui::label(title, 14., 510.).grow(1.).shrink())
        .child(control)
}

impl super::Desktop {
    pub fn setup_sound(&self, wake: rune::Waker) {
        self.feedback.chime.setup(wake);
    }
}
pub(crate) fn general(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = s.prefs.desktop;
    if matches("启用系统托盘图标 tray") {
        rows.push(toggle(p, "desktop-tray", "启用系统托盘图标", |p| {
            &mut p.tray
        }));
    }
    if matches("关闭主窗口时 最小化到托盘 直接退出应用 exit_on_close") {
        rows.push(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(ui::label("关闭主窗口时", 14., 510.).grow(1.))
                .child(
                    ui::segments(
                        "desktop-close",
                        &["最小化到托盘", "直接退出应用"],
                        usize::from(p.exit_on_close || !p.tray),
                        238.,
                    )
                    .on_pick(|s: &mut State, choice, _| {
                        s.prefs.desktop.exit_on_close = choice == 1;
                        if choice == 0 {
                            s.prefs.desktop.tray = true;
                        }
                        s.save_prefs();
                    })
                    .build(&ui::segment_theme()),
                ),
        );
    }
    if matches("任务栏显示运行进度 taskbar_progress") {
        rows.push(toggle(
            p,
            "desktop-progress",
            "任务栏显示运行进度",
            |p| &mut p.taskbar_progress,
        ));
    }
}

pub(crate) fn notifications(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = s.prefs.desktop;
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
            toggle(p, "desktop-sound", "通知提示音", |p| &mut p.sound).child(
                ui::secondary("试听").key("preview-notification").on_press(
                    |s: &mut State, tx: &mut rune::Tx| {
                        s.desktop.feedback.chime.play(tx.clock(), true);
                        tx.request_poll();
                    },
                ),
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
