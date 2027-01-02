use super::*;
use alacritty_terminal::{grid::Scroll, term::TermMode};
use rune::{Ime, Key, KeyEvent};

fn focused(s: &State, tx: &Tx) -> Option<u64> {
    if tx.focused() != Some(FOCUS) || s.menu.is_some() || s.settings || s.viewer.is_some() {
        return None;
    }
    s.workbench.active(s.sessions.active)
}

fn send(s: &mut State, id: u64, text: String) {
    if let Some(term) = s.workbench.terminal(id)
        && !matches!(term.status, Status::Finished(_))
    {
        term.screen.start_input();
        workbench::write(s, id, text);
    }
}

pub fn ime(s: &mut State, event: &Ime, tx: &mut Tx) -> bool {
    let Some(id) = focused(s, tx) else {
        return false;
    };
    match event {
        Ime::Commit(text) => {
            s.workbench.terminal(id).unwrap().preedit.clear();
            send(s, id, text.clone());
        }
        Ime::Preedit(text, ..) => s.workbench.terminal(id).unwrap().preedit.clone_from(text),
        Ime::Disabled => s.workbench.terminal(id).unwrap().preedit.clear(),
        _ => (),
    }
    true
}

fn paste(text: &str, bracketed: bool) -> String {
    let text = text.replace(['\x1b', '\0'], "").replace("\r\n", "\n");
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text.replace('\n', "\r")
    }
}

pub(super) fn read_clipboard(id: u64, tx: &mut Tx) {
    tx.read_clipboard(move |s: &mut State, c, tx| {
        if s.workbench.active(s.sessions.active) != Some(id) {
            return;
        }
        let bracketed = s
            .workbench
            .terminal(id)
            .unwrap()
            .screen
            .term
            .mode()
            .contains(TermMode::BRACKETED_PASTE);
        send(s, id, paste(c.text(), bracketed));
        tx.focus(FOCUS, false);
    });
}

pub fn key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.settings && s.menu.is_none() && matches!(key.key, Key::Command('`' | '~')) {
        if !tx.key_repeat() {
            if key.mods.shift {
                workbench::new_terminal(s, tx);
            } else {
                workbench::toggle(s, tx);
            }
        }
        return true;
    }
    if key.key == Key::Command('w')
        && !key.mods.shift
        && !key.mods.alt
        && s.menu.is_none()
        && !s.settings
        && tx.focus_within("workbench")
        && let Some(id) = s.workbench.active(s.sessions.active)
    {
        if !tx.key_repeat() && s.workbench.terminal(id).unwrap().preedit.is_empty() {
            workbench::close(s, id, tx);
        }
        return true;
    }
    let Some(id) = focused(s, tx) else {
        return false;
    };
    let term = s.workbench.terminal(id).unwrap();
    if !term.preedit.is_empty() {
        return true;
    }
    match key.key {
        Key::Command('c')
            if cfg!(target_os = "macos") || key.mods.shift || term.screen.term_selection() =>
        {
            if let Some(text) = term.screen.selection() {
                tx.copy(text);
                term.screen.start_input();
            }
        }
        Key::Command('v') => read_clipboard(id, tx),
        Key::Insert if key.mods.shift => read_clipboard(id, tx),
        Key::Insert if key.mods.ctrl => {
            if let Some(text) = term.screen.selection() {
                tx.copy(text);
            }
        }
        Key::PageUp if key.mods.shift => term.screen.scroll(Scroll::PageUp),
        Key::PageDown if key.mods.shift => term.screen.scroll(Scroll::PageDown),
        Key::Home if key.mods.shift => term.screen.scroll(Scroll::Top),
        Key::End if key.mods.shift => term.screen.scroll(Scroll::Bottom),
        Key::Tab if key.mods.ctrl || key.mods.cmd => return false,
        Key::Command(_) if cfg!(target_os = "macos") => return false,
        _ => {
            let app_cursor = term.screen.term.mode().contains(TermMode::APP_CURSOR);
            if let Some(text) = encode(key, app_cursor) {
                send(s, id, text);
            }
        }
    }
    true
}

fn encode(event: &KeyEvent, app_cursor: bool) -> Option<String> {
    let mods = event.mods;
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let cursor = |code: char, app: bool| match modifier {
        1 if app => format!("\x1bO{code}"),
        1 => format!("\x1b[{code}"),
        _ => format!("\x1b[1;{modifier}{code}"),
    };
    let function = |n: u8| {
        if modifier == 1 {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{modifier}~")
        }
    };
    let mut text = match &event.key {
        Key::Text(text) if mods.ctrl && !mods.alt && text == " " => "\0".to_owned(),
        Key::Text(text) if mods.ctrl && !mods.alt && text.len() == 1 => {
            control(text.as_bytes()[0] as char)?
        }
        Key::Text(text) if mods.ctrl && mods.alt => return Some(text.clone()),
        Key::Text(text) => text.clone(),
        Key::Command(c) => control(*c)?,
        Key::Enter => "\r".into(),
        Key::Tab if mods.shift => "\x1b[Z".into(),
        Key::Tab => "\t".into(),
        Key::Escape => "\x1b".into(),
        Key::Backspace if mods.ctrl => "\x08".into(),
        Key::Backspace => "\x7f".into(),
        Key::Up => return Some(cursor('A', app_cursor)),
        Key::Down => return Some(cursor('B', app_cursor)),
        Key::Right => return Some(cursor('C', app_cursor)),
        Key::Left => return Some(cursor('D', app_cursor)),
        Key::Home => return Some(cursor('H', app_cursor)),
        Key::End => return Some(cursor('F', app_cursor)),
        Key::Insert => return Some(function(2)),
        Key::Delete => return Some(function(3)),
        Key::PageUp => return Some(function(5)),
        Key::PageDown => return Some(function(6)),
        Key::Function(n @ 1..=4) => return Some(cursor((b'P' + n - 1) as char, true)),
        Key::Function(n @ 5..=12) => {
            return Some(function([15, 17, 18, 19, 20, 21, 23, 24][*n as usize - 5]));
        }
        _ => return None,
    };
    if mods.alt {
        text.insert(0, '\x1b');
    }
    Some(text)
}
fn control(c: char) -> Option<String> {
    let byte = match c.to_ascii_uppercase() {
        ' ' | '2' => 0,
        '3' => 27,
        '4' => 28,
        '5' => 29,
        '6' => 30,
        '7' | '-' => 31,
        '8' | '?' => 127,
        c @ '@'..='_' => c as u8 & 31,
        _ => return None,
    };
    Some((byte as char).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_cannot_end_bracketed_input_early() {
        assert_eq!(
            paste("a\r\nb\x1b[201~", true),
            "\x1b[200~a\nb[201~\x1b[201~"
        );
        assert_eq!(paste("a\r\nb", false), "a\rb");
    }
}
