use super::*;

impl State {
    pub(super) fn input_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.current().input.draft.text.is_composing() {
            return false;
        }
        if event.key == Key::Tab && event.mods.shift {
            self.toggle_plan(tx);
            return true;
        }
        if matches!(self.menu, Some(Menu::Files | Menu::Commands | Menu::Skills)) {
            let n = self.suggest.choices.len();
            let i = self.suggest.picked;
            match event.key {
                Key::Escape => {
                    self.menu = None;
                    return true;
                }
                Key::Up | Key::Down if n > 0 => {
                    self.suggest.picked = if event.key == Key::Up {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    };
                    tx.scroll_key_to(format!("suggest-{}", self.suggest.picked), 0.5);
                    return true;
                }
                Key::Enter | Key::Tab if n > 0 && !event.mods.shift => {
                    self.choose(i, tx);
                    return true;
                }
                Key::Enter if self.menu == Some(Menu::Commands) && !event.mods.shift => {
                    self.menu = None;
                }
                Key::Tab if self.menu == Some(Menu::Commands) && !event.mods.shift => {
                    self.menu = None;
                    return false;
                }
                Key::Enter | Key::Tab if !event.mods.shift => return true,
                Key::Up | Key::Down => return false,
                _ => (),
            }
        }
        if event.key != Key::Enter {
            return editing::recall(self, event, tx);
        }
        let behavior = if event.mods.shift {
            Shortcut::Newline
        } else if event.mods.cmd {
            self.prefs.ctrl_enter
        } else {
            self.prefs.enter
        };
        if behavior == Shortcut::Newline {
            self.sessions.current_mut().input.draft.text.insert("\n");
            self.draft_edited(tx);
            self.menu = None;
        } else {
            self.submit_prompt(
                if behavior == Shortcut::Steer {
                    crate::chat::SendMode::Steer
                } else {
                    crate::chat::SendMode::Queue
                },
                tx,
            );
        }
        true
    }
}
