use super::*;
use crate::{Menu, ui::*};
use agent::Mode;
use rune::{Align, Side, col};
use rune_theme_opencode::icons as ic;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub web: bool,
    pub local: bool,
    pub detect: bool,
    default: Mode,
    projects: HashMap<PathBuf, Mode>,
    threads: HashMap<String, Mode>,
    pub(super) context: HashSet<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            web: false,
            local: true,
            detect: true,
            default: Mode::Off,
            projects: HashMap::new(),
            threads: HashMap::new(),
            context: HashSet::new(),
        }
    }
}
impl Preferences {
    pub(crate) fn remove_thread(&mut self, thread: &str) -> bool {
        let had_mode = self.threads.remove(thread).is_some();
        self.context.remove(thread) || had_mode
    }
}
fn override_mode(s: &State, chat: ChatId) -> Option<Mode> {
    let c = &s.sessions[chat];
    if let Some(thread) = &c.meta.thread {
        s.prefs.browser.threads.get(thread).copied()
    } else {
        c.session.browser
    }
}
fn inherited(s: &State, chat: ChatId) -> Mode {
    let prefs = &s.prefs.browser;
    prefs
        .projects
        .get(&s.sessions[chat].workspace.project)
        .copied()
        .unwrap_or(prefs.default)
}
pub(super) fn mode(s: &State, chat: ChatId) -> Mode {
    if !s.prefs.browser.enabled {
        return Mode::Off;
    }
    override_mode(s, chat).unwrap_or_else(|| inherited(s, chat))
}
pub(crate) fn bind(s: &mut State, chat: ChatId, thread: &str) {
    if let Some(mode) = s.sessions[chat].session.browser.take() {
        s.prefs.browser.threads.insert(thread.into(), mode);
        s.save_prefs();
    }
}
fn set(s: &mut State, value: Option<Mode>) {
    let chat = s.sessions.active;
    if let Some(thread) = &s.sessions[chat].meta.thread {
        if let Some(value) = value {
            s.prefs.browser.threads.insert(thread.clone(), value);
        } else {
            s.prefs.browser.threads.remove(thread);
        }
    } else {
        s.sessions[chat].session.browser = value;
    }
    revoke_disabled(s);
    s.menu = None;
    s.save_prefs();
}
fn revoke_disabled(s: &mut State) {
    let disabled: Vec<_> = s
        .workbench
        .browser
        .bridges
        .keys()
        .copied()
        .filter(|&chat| mode(s, chat) == Mode::Off)
        .collect();
    for chat in disabled {
        s.workbench.revoke_browser(chat);
    }
}
pub(crate) fn trigger(s: &State) -> El {
    let current = mode(s, s.sessions.active);
    let mut button = icon_button(&ic::WINDOW_CURSOR, "AI 浏览器操作")
        .key("browser-mode")
        .help(format!("AI 浏览器操作：{}", current.label()))
        .on_press(|s: &mut State| {
            s.menu = (s.menu != Some(Menu::Browser)).then_some(Menu::Browser)
        });
    if current != Mode::Off {
        button = button.fill(accent().alpha(0.26));
    }
    button
}
pub(crate) fn menu(s: &State) -> El {
    let chat = s.sessions.active;
    let choice = override_mode(s, chat);
    let mut panel = popup("browser-mode", Side::Top, Align::Start, 248.)
        .child(label("本会话的浏览器操作", 13., 550.).px(8.).py(5.))
        .child(
            action(
                &ic::SETTINGS_GEAR,
                &format!("跟随默认（{}）", inherited(s, chat).label()),
                choice.is_none(),
            )
            .on_press(|s: &mut State| set(s, None)),
        );
    for value in [Mode::Off, Mode::Allow, Mode::Verify] {
        panel = panel.child(
            action(&ic::GLOBE, value.label(), choice == Some(value))
                .on_press(move |s: &mut State| set(s, Some(value))),
        );
    }
    let project = &s.current().workspace.project;
    panel = panel.child(divider()).child(
        action(&ic::FOLDER, "保存为项目默认设置", false)
            .disabled(project.as_os_str().is_empty())
            .on_press(|s: &mut State| {
                let value = mode(s, s.sessions.active);
                let path = s.current().workspace.project.clone();
                s.prefs.browser.projects.insert(path, value);
                set(s, None);
            }),
    );
    if s.prefs.browser.projects.contains_key(project) {
        panel = panel.child(
            action(&ic::RESET, "项目跟随全局设置", false)
                .key("clear-browser-project")
                .on_press(|s: &mut State| {
                    let path = s.current().workspace.project.clone();
                    s.prefs.browser.projects.remove(&path);
                    set(s, None);
                }),
        );
    }
    panel.child(
        label("授权从下轮生效，关闭立即停止操作。", 12., 450.)
            .color(muted())
            .wrap_anywhere()
            .px(8.)
            .py(5.),
    )
}
fn field(title: &str, control: El) -> El {
    rune::row()
        .w_full()
        .center_y()
        .min_h(42.)
        .gap(8.)
        .child(label(title, 14., 510.).grow(1.).shrink().truncate())
        .child(control)
}
pub(crate) fn settings(s: &State) -> El {
    let p = &s.prefs.browser;
    let mut body = col().w_full().gap(4.).key("browser-settings").child(field(
        "启用内置浏览器",
        toggle(p.enabled, false)
            .key("browser-enabled")
            .label("启用内置浏览器")
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.prefs.browser.enabled = !s.prefs.browser.enabled;
                if !s.prefs.browser.enabled {
                    let bench = &mut s.workbench;
                    let mut changed = Vec::new();
                    for (&chat, panel) in &mut bench.panels {
                        let count = panel.files.tabs.len();
                        for id in panel.files.tabs.clone() {
                            if bench.browser.tabs.contains_key(&id) {
                                panel.files.remove(id);
                            }
                        }
                        if count != panel.files.tabs.len() {
                            changed.push(chat);
                        }
                    }
                    for chat in changed {
                        bench.mark_changed(chat, tx);
                    }
                    bench.browser.disable();
                }
                s.save_prefs();
            }),
    ));
    if !p.enabled {
        return body;
    }
    for (title, key, local, enabled) in [
        ("普通网页链接", "browser-web", false, p.web),
        ("本地开发服务器", "browser-local", true, p.local),
    ] {
        let control = segments(
            key,
            &["系统浏览器", "内置浏览器"],
            usize::from(enabled),
            220.,
        )
        .on_pick(move |s: &mut State, i, _| {
            if local {
                s.prefs.browser.local = i == 1;
            } else {
                s.prefs.browser.web = i == 1;
            }
            s.save_prefs();
        });
        body = body.child(field(title, segmented(control)).key(format!("{key}-field")));
    }
    body = body.child(
        field(
            "识别终端中的本地服务地址",
            toggle(p.detect, false)
                .key("browser-detect")
                .label("识别本地服务")
                .on_press(|s: &mut State| {
                    s.prefs.browser.detect = !s.prefs.browser.detect;
                    s.save_prefs();
                }),
        )
        .key("browser-detect-field"),
    );
    let choices = [Mode::Off, Mode::Allow, Mode::Verify];
    let control = segments(
        "browser-default",
        &["关闭", "允许操作", "主动验证"],
        choices.iter().position(|&m| m == p.default).unwrap(),
        270.,
    )
    .on_pick(move |s: &mut State, i, _| {
        s.prefs.browser.default = choices[i];
        revoke_disabled(s);
        s.save_prefs();
    });
    let hint = "开启后，每轮会附上临时命令说明，供 Codex 读取和操作本会话的网页。主动验证会要求它在修改前端后检查页面和错误。";
    body.child(field("AI 浏览器操作", segmented(control)).key("browser-default-field"))
        .child(
            label(hint, 12., 450.)
                .key("browser-help")
                .wrap_anywhere()
                .color(muted()),
        )
}
