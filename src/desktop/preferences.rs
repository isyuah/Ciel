use super::placement::Frame;
use crate::{State, ui};
use rune::{El, col, row};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub taskbar_progress: bool,
    pub sound: bool,
    pub notify_complete: bool,
    pub notify_approval: bool,
    pub notify_error: bool,
    pub sidebar: bool,
    pub(super) frame: Option<Frame>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            taskbar_progress: true,
            sound: false,
            notify_complete: true,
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

pub fn settings(s: &State) -> El {
    let p = s.prefs.desktop;
    col()
        .w_full()
        .gap(8.)
        .child(ui::label("桌面通知与任务栏", 15., 590.))
        .child(toggle(p, "desktop-complete", "任务完成", |p| {
            &mut p.notify_complete
        }))
        .child(toggle(
            p,
            "desktop-approval",
            "等待审批或回答",
            |p| &mut p.notify_approval,
        ))
        .child(toggle(p, "desktop-error", "运行出错", |p| {
            &mut p.notify_error
        }))
        .child(toggle(p, "desktop-sound", "通知提示音", |p| {
            &mut p.sound
        }))
        .child(toggle(
            p,
            "desktop-progress",
            "任务栏显示运行进度",
            |p| &mut p.taskbar_progress,
        ))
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
