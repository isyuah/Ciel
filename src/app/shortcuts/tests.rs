use super::*;
use crate::ChatId;
use rune::{Env, Mods, PhysicalInput, PhysicalKeyCode};
use serde_json::json;

fn chats(s: &mut State, tx: &mut Tx) -> [ChatId; 3] {
    ["one", "two", "three"].map(|thread| {
        s.register(&json!({"id": thread}));
        let id = s.sessions.threads[thread];
        s.sessions[id].history.loaded = true;
        s.select(id, tx);
        id
    })
}

#[test]
fn ctrl_tab_previews_until_release_and_escape_or_blur_cancels() {
    // Desktop installs on_focus only on native windows.
    let mut rt = crate::app()
        .on_focus(|s, focused, _| s.desktop.focused = Some(focused))
        .headless_runtime((840., 590.), Env::new(true, 1.));
    let [one, two, three] = chats(&mut rt.state, &mut Tx::default());
    let visits = rt.state.prefs.visits.clone();
    rt.window_focus(true);
    rt.frame(0.);
    rt.click("prompt");
    let tab = |mods| KeyEvent {
        key: Key::Tab,
        mods,
    };
    rt.key_with(tab(Mods::CTRL), PhysicalKeyCode::Tab, None);
    rt.frame(0.01);
    assert!(rt.find_by_role("dialog", "切换对话").is_ok());
    assert_eq!(rt.state.sessions.active, three);
    rt.key(Key::Escape.into());
    rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    rt.frame(0.02);
    assert!(switcher(&rt.state).is_none());
    assert_eq!(rt.state.prefs.visits, visits);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));

    rt.key_with(tab(Mods::CTRL), PhysicalKeyCode::Tab, None);
    rt.frame(0.03);
    rt.window_focus(false);
    rt.frame(0.04);
    assert!(switcher(&rt.state).is_none());
    assert_eq!(rt.state.sessions.active, three);

    rt.window_focus(true);
    rt.key_with(tab(Mods::CTRL), PhysicalKeyCode::Tab, None);
    rt.key_with(tab(Mods::CTRL), PhysicalKeyCode::Tab, None);
    rt.key_with(tab(Mods::CTRL | Mods::SHIFT), PhysicalKeyCode::Tab, None);
    rt.physical_input(PhysicalInput::Modifiers(Mods::CTRL));
    rt.frame(0.05);
    assert_eq!(rt.state.prefs.visits, visits);
    rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    rt.frame(0.06);
    assert_eq!(rt.state.sessions.active, two);
    assert!(rt.state.visit_order(two) > rt.state.visit_order(three));
    assert_eq!(rt.state.visit_order(one), Some(visits["one"]));

    // A quick tap can deliver both the press and the release before one frame.
    rt.key_with(tab(Mods::CTRL), PhysicalKeyCode::Tab, None);
    rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    rt.frame(0.07);
    assert_eq!(rt.state.sessions.active, three);
    assert!(switcher(&rt.state).is_none());
}

#[test]
fn rapid_switches_use_the_frozen_visit_order_and_skip_invalid_destinations() {
    let mut s = State::new();
    let mut tx = Tx::default();
    let [one, two, three] = chats(&mut s, &mut tx);
    let next = KeyEvent {
        key: Key::Tab,
        mods: Mods::CTRL,
    };
    s.register(&json!({"id":"unseen", "updatedAt": i64::MAX}));
    handle(&mut s, &next, &mut tx);
    s.sessions[two].meta.archived = true;
    modifiers(&mut s, Mods::NONE, &mut tx);
    assert_eq!(s.sessions.active, three);
    assert!(switcher(&s).is_none());

    s.sessions[two].meta.archived = false;
    handle(&mut s, &next, &mut tx);
    handle(&mut s, &next, &mut tx);
    modifiers(&mut s, Mods::NONE, &mut tx);
    assert_eq!(s.sessions.active, one);
    handle(&mut s, &next, &mut tx);
    modifiers(&mut s, Mods::NONE, &mut tx);
    assert_eq!(s.sessions.active, three);
}

#[test]
fn alt_arrows_cycle_immediately_without_reordering_the_cycle() {
    let mut s = State::new();
    let mut tx = Tx::default();
    let [one, two, three] = chats(&mut s, &mut tx);
    for (key, target) in [
        (Key::Down, two),
        (Key::Down, one),
        (Key::Up, two),
        (Key::Up, three),
    ] {
        let event = KeyEvent {
            key,
            mods: Mods::ALT,
        };
        assert!(handle(&mut s, &event, &mut tx));
        assert_eq!(s.sessions.active, target);
        assert!(switcher(&s).is_none());
    }
    assert!(s.visit_order(two) > s.visit_order(one));
}

#[test]
fn switcher_supports_arrow_keys_enter_and_mouse_click() {
    let mut rt = crate::app()
        .on_focus(|s, focused, _| s.desktop.focused = Some(focused))
        .headless_runtime((840., 590.), Env::new(true, 1.));
    let [one, two, three] = chats(&mut rt.state, &mut Tx::default());
    rt.window_focus(true);
    rt.frame(0.);
    let ctrl_tab = KeyEvent {
        key: Key::Tab,
        mods: Mods::CTRL,
    };

    // Arrow keys navigate and Enter confirms selection.
    rt.key_with(ctrl_tab.clone(), PhysicalKeyCode::Tab, None);
    rt.frame(0.01);
    assert_eq!(rt.state.sessions.active, three);
    // Initial selection is index 1 (two); Down moves to index 2 (one); Up returns to two; Down moves back to one.
    rt.key(Key::Down.into());
    rt.key(Key::Up.into());
    rt.key(Key::Down.into());
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.03);
    assert_eq!(rt.state.sessions.active, one);
    assert!(switcher(&rt.state).is_none());

    // Clicking inside the panel header does not dismiss, and clicking an option card switches immediately.
    rt.key_with(ctrl_tab.clone(), PhysicalKeyCode::Tab, None);
    rt.frame(0.04);
    assert!(rt.find("switch-header").is_some());
    rt.click("switch-header");
    rt.frame(0.05);
    assert!(switcher(&rt.state).is_some());
    rt.click(&format!("switch-chat-{two}"));
    rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    rt.frame(0.06);
    assert_eq!(rt.state.sessions.active, two);
    assert!(switcher(&rt.state).is_none());

    // Clicking the backdrop scrim outside the panel cancels without switching.
    rt.key_with(ctrl_tab, PhysicalKeyCode::Tab, None);
    rt.frame(0.07);
    assert!(switcher(&rt.state).is_some());
    rt.pointer_down(8., 8.);
    rt.pointer_up(8., 8.);
    rt.frame(0.08);
    assert_eq!(rt.state.sessions.active, two);
    assert!(switcher(&rt.state).is_none());
}
