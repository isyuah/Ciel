use super::*;
use rune::{Cursor, Ime, Key, KeyEvent, Phase};
const FOCUS: &str = "web-page";
fn focused(s: &State, tx: &Tx) -> Option<u64> {
    reader::active(s).filter(|id| {
        s.workbench.browser.tabs.contains_key(id)
            && tx.focused() == Some(FOCUS)
            && s.menu.is_none()
            && s.viewer.is_none()
    })
}
pub(crate) fn ime(s: &mut State, event: &Ime, tx: &mut Tx) -> bool {
    let Some(id) = focused(s, tx) else {
        return crate::terminal::ime(s, event, tx);
    };
    match event {
        Ime::Commit(text) => {
            tab(s, id).preedit.clear();
            send(s, id, Action::Text(text.clone()));
        }
        Ime::Preedit(text, ..) => tab(s, id).preedit.clone_from(text),
        Ime::Disabled => tab(s, id).preedit.clear(),
        _ => (),
    }
    true
}
pub(super) fn key_params(name: &str, kind: &str, modifiers: u8) -> Value {
    let code = match name {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Escape" => 27,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        _ => name.as_bytes()[0].to_ascii_uppercase(),
    };
    let mut params =
        json!({"type":kind,"key":name,"windowsVirtualKeyCode":code,"modifiers":modifiers});
    if kind == "keyDown" && name == "Enter" {
        params["text"] = json!("\r");
    }
    params
}
pub(crate) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(id) = reader::active(s).filter(|i| s.workbench.browser.tabs.contains_key(i)) else {
        return false;
    };
    if s.menu.is_some() || !tx.focus_within("reader") {
        return false;
    }
    let page = &s.workbench.browser.tabs[&id];
    if page.dialog.is_some() {
        if matches!(event.key, Key::Escape | Key::Enter)
            && !page
                .dialog
                .as_ref()
                .and_then(|d| d.prompt.as_ref())
                .is_some_and(TextEdit::is_composing)
        {
            tools_ui::answer(s, id, event.key == Key::Enter, tx);
            return true;
        }
        return false;
    }
    match event.key {
        Key::Command('f') => tools_ui::open_find(s, id, tx),
        Key::Escape if page.find.is_some() => tools_ui::close_find(s, id, tx),
        Key::Escape if page.loading => send(s, id, Action::Stop),
        Key::Command('w') if !event.mods.shift && !event.mods.alt => {
            if !tx.key_repeat() && s.workbench.browser.tabs[&id].preedit.is_empty() {
                reader::close(s, id, tx);
            }
        }
        Key::Command('t') => new_tab(s, tx),
        Key::Command('l') => tx.focus("web-address", true),
        Key::Command('r') | Key::Function(5) => view::reload(s, id, tx),
        Key::Left if event.mods.alt => send(s, id, Action::Go(-1)),
        Key::Right if event.mods.alt => send(s, id, Action::Go(1)),
        Key::Escape if tx.focused() == Some("web-address") => {
            let page = tab(s, id);
            page.address = TextEdit::new(&page.url);
            tx.focus(FOCUS, false);
        }
        Key::Escape
            if s.workbench.browser.tabs[&id].picking
                || s.workbench.browser.tabs[&id].selection.is_some() =>
        {
            let page = tab(s, id);
            page.selection = None;
            page.picking = false;
        }
        _ if focused(s, tx).is_none() => return false,
        _ if !s.workbench.browser.tabs[&id].preedit.is_empty() => (),
        Key::Command('v') => tx.read_clipboard(move |s: &mut State, c, tx| {
            if focused(s, tx) == Some(id) {
                send(s, id, Action::Text(c.text().to_owned()));
            }
        }),
        Key::Command('c') => send(s, id, Action::Copy),
        Key::Text(ref text) => send(s, id, Action::Text(text.clone())),
        _ => {
            let name = match event.key {
                Key::Enter => "Enter",
                Key::Tab => "Tab",
                Key::Escape => "Escape",
                Key::Backspace => "Backspace",
                Key::Delete => "Delete",
                Key::Left => "ArrowLeft",
                Key::Right => "ArrowRight",
                Key::Up => "ArrowUp",
                Key::Down => "ArrowDown",
                Key::Home => "Home",
                Key::End => "End",
                Key::PageUp => "PageUp",
                Key::PageDown => "PageDown",
                Key::Command(c) => &c.to_string(),
                _ => return false,
            };
            let m = event.mods;
            let command = if cfg!(target_os = "macos") {
                2 * u8::from(m.ctrl) + 4 * u8::from(m.cmd)
            } else {
                2 * u8::from(m.ctrl || m.cmd)
            };
            let modifiers = u8::from(m.alt) + command + 8 * u8::from(m.shift);
            for kind in ["keyDown", "keyUp"] {
                send(s, id, Action::Key(key_params(name, kind, modifiers)));
            }
        }
    }
    true
}
pub(super) fn page(id: u64, p: &Tab, scale: f32) -> El {
    let picking = p.picking;
    let size = p.viewport();
    let mut page = rune::el()
        .key(FOCUS)
        .role("document")
        .label("网页内容")
        .focusable(true)
        .size(size[0] as f32 * scale, size[1] as f32 * scale)
        .clip_rounded(3.)
        .cursor(if picking { Cursor::Crosshair } else { p.cursor })
        .ime_cursor()
        .on_secondary_press(move |s: &mut State, press, _| {
            tab(s, id).point = [press.x, press.y];
            s.menu = Some(crate::Menu::WebPage(id));
        })
        .on_focus_change(move |s: &mut State, focus, _| {
            if !focus && let Some(p) = s.workbench.browser.tabs.get_mut(&id) {
                p.preedit.clear();
            }
        })
        .on_pointer_move_local(move |s: &mut State, e, tx| {
            if !e.pressing && !picking {
                send(
                    s,
                    id,
                    Action::Move {
                        point: [e.x / scale, e.y / scale],
                        drag: None,
                    },
                );
            }
            tx.live_only();
        })
        .on_drag(move |s: &mut State, d, tx| {
            if d.phase == Phase::Down {
                tx.focus(FOCUS, false);
                tab(s, id).selection = None;
            }
            let x = d.x / scale;
            let y = d.y / scale;
            if picking {
                if d.phase == Phase::Up && !d.cancelled() {
                    send(s, id, Action::Inspect(x as i32, y as i32));
                }
                return;
            }
            let kind = match d.phase {
                Phase::Down => "mousePressed",
                Phase::Up => "mouseReleased",
                _ => {
                    return send(
                        s,
                        id,
                        Action::Move {
                            point: [x, y],
                            drag: Some(d.clicks.max(1)),
                        },
                    );
                }
            };
            let mouse = json!({
                "type": kind, "button": "left", "buttons": u8::from(d.phase != Phase::Up),
                "clickCount": d.clicks.max(1), "x": x, "y": y,
            });
            send(s, id, Action::Mouse(mouse));
        })
        .on_wheel(move |s: &mut State, e, tx| {
            send(
                s,
                id,
                Action::Scroll {
                    point: [e.x / scale, e.y / scale],
                    delta: [-e.dx / scale, -e.dy / scale],
                },
            );
            if tab(s, id).selection.take().is_none() {
                tx.live_only();
            }
            true
        });
    if let Some(frame) = &p.frame {
        page = page.pixels_fit(frame, rune::SurfaceFit::Fit);
    }
    if let Some(el) = &p.selection {
        let [x, y, w, h] = el.rect.map(|n| n * scale);
        let highlight = crate::ui::Tone::Success.colors().0;
        page = page.child(
            rune::el()
                .key("web-highlight")
                .absolute(x, y)
                .size(w, h)
                .border(2., highlight.alpha(1.))
                .fill(highlight),
        );
    }
    if !p.preedit.is_empty() {
        page = page.child(
            crate::ui::floating_panel()
                .key("web-ime")
                .padding(6.)
                .pin(Some(4.), None, None, Some(4.))
                .child(crate::ui::label(&p.preedit, 14., 500.)),
        );
    }
    page
}
