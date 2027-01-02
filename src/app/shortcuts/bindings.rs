use crate::State;
use rune::{Key, KeyEvent, Mods, Tx};
use std::collections::HashMap;

pub(crate) const MODEL_KEYS: &str = if cfg!(target_os = "macos") {
    "Ctrl+Shift+M"
} else {
    "Ctrl+M"
};

const COMMANDS: &[&str] = &[
    "Ctrl+K",
    "Ctrl+Shift+P",
    "Ctrl+Shift+F",
    "Ctrl+B",
    "Ctrl+,",
    "Ctrl+O",
    "Ctrl+N",
    "Ctrl+Shift+N",
    MODEL_KEYS,
    "Ctrl+F",
    "Ctrl+Shift+C",
    "Ctrl+P",
    "Ctrl+Shift+T",
    "Ctrl+`",
    "Ctrl+Shift+`",
    "Ctrl+W",
    "Ctrl+T",
    "Ctrl+L",
    "Ctrl+R",
    "Ctrl++",
    "Ctrl+-",
    "Ctrl+0",
];
pub(crate) fn editable(keys: &str) -> bool {
    COMMANDS.contains(&keys)
}
fn chord(event: &KeyEvent) -> Option<String> {
    match event.key {
        Key::Command(c)
            if !event.mods.alt
                && (c.is_ascii_alphanumeric()
                    || matches!(
                        c,
                        ',' | '`' | '~' | '=' | '+' | '-' | '.' | '/' | ';' | '[' | ']'
                    )) =>
        {
            let c = match c {
                '~' => '`',
                '=' => '+',
                _ => c.to_ascii_uppercase(),
            };
            let shift = if event.mods.shift && !matches!(c, '+' | '-' | '0') {
                "Shift+"
            } else {
                ""
            };
            Some(format!("Ctrl+{shift}{c}"))
        }
        Key::Function(n) if event.mods == Mods::NONE => Some(format!("F{n}")),
        _ => None,
    }
}
fn command(default: &str) -> KeyEvent {
    let c = default.chars().next_back().unwrap().to_ascii_lowercase();
    let mut mods = Mods::CMD;
    mods.shift = default.starts_with("Ctrl+Shift+");
    mods.ctrl = !cfg!(target_os = "macos");
    KeyEvent {
        key: Key::Command(c),
        mods,
    }
}

pub(super) fn record(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(default) = s.panel.recording else {
        return false;
    };
    if !s.settings || !s.panel.includes(crate::config::Tab::Shortcuts) || s.menu.is_some() {
        s.panel.recording = None;
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    if event.key == Key::Escape {
        s.panel.recording = None;
        return true;
    }
    let Some(keys) = chord(event) else {
        s.toast(if cfg!(target_os = "macos") {
            "请按 ⌘ 组合键或功能键，Esc 取消"
        } else {
            "请按 Ctrl 组合键或功能键，Esc 取消"
        });
        return true;
    };
    let bindings = &mut s.prefs.bindings;
    if keys != default
        && (editable(&keys)
            || (cfg!(target_os = "macos")
                && matches!(keys.as_str(), "Ctrl+Q" | "Ctrl+H" | "Ctrl+M"))
            || matches!(
                keys.as_str(),
                "Ctrl+A"
                    | "Ctrl+C"
                    | "Ctrl+V"
                    | "Ctrl+X"
                    | "Ctrl+S"
                    | "Ctrl+Y"
                    | "Ctrl+Z"
                    | "Ctrl+Shift+Z"
                    | "F5"
            )
            || bindings
                .iter()
                .any(|(name, key)| name != default && key == &keys))
    {
        s.toast("该快捷键已被占用，请换一个组合");
        return true;
    }
    if keys == default {
        bindings.remove(default);
    } else {
        bindings.insert(default.into(), keys);
    }
    s.panel.recording = None;
    s.save_prefs();
    true
}

pub(super) fn dispatch(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let bindings = &s.prefs.bindings;
    if bindings.is_empty() {
        return None;
    }
    let keys = chord(event)?;
    if let Some((default, _)) = bindings
        .iter()
        .find(|(default, bound)| **bound == keys && editable(default))
    {
        let command = command(default);
        return Some(super::dispatch(s, &command, tx));
    }
    bindings.contains_key(&keys).then_some(false)
}

thread_local! {
    static LABELS:std::cell::RefCell<HashMap<String,String>>=std::cell::RefCell::default();
}
pub(crate) fn begin_frame(s: &State) {
    LABELS.with_borrow_mut(|shown| {
        if *shown != s.prefs.bindings {
            shown.clone_from(&s.prefs.bindings);
        }
    });
}
pub(crate) fn label(default: &str) -> String {
    LABELS.with_borrow(|shown| {
        shown
            .get(default)
            .cloned()
            .unwrap_or_else(|| default.to_owned())
    })
}

#[test]
fn recording_rejects_conflicts_and_replaces_old_command() {
    let mut rt = crate::app().headless_runtime((1100., 780.), rune::Env::new(true, 1.));
    rt.state.settings = true;
    rt.state.panel.tab = crate::config::Tab::General;
    rt.state.panel.search = rune::TextEdit::new("打开命令面板");
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.find("record-0-Ctrl+K").is_some());
    rt.click("record-0-Ctrl+K");
    assert_eq!(rt.state.panel.recording, Some("Ctrl+K"));
    rt.key(Key::Command('n').into());
    rt.frame(0.01);
    assert!(rt.state.prefs.bindings.is_empty());
    assert_eq!(rt.state.panel.recording, Some("Ctrl+K"));
    rt.key(Key::Function(8).into());
    rt.frame(0.02);
    assert_eq!(rt.state.prefs.bindings["Ctrl+K"], "F8");
    rt.state.settings = false;
    rt.frame(0.1);
    rt.key(Key::Command('k').into());
    rt.frame(0.11);
    assert!(rt.state.menu.is_none());
    rt.key(Key::Function(8).into());
    rt.frame(0.12);
    assert_eq!(rt.state.menu, Some(crate::Menu::Palette));
}
