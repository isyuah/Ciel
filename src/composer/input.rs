use super::*;

impl State {
    pub fn input_changed(&mut self, tx: &mut Tx) {
        self.suggest.recall = None;
        if self.current().input.draft.text.text.is_empty() {
            self.sessions.current_mut().input.prompt_height = None;
        }
        self.draft_edited(tx);
        tx.follow_edge();
        let edit = &self.current().input.draft.text;
        let prefix = &edit.text[..edit.focus];
        let after_pill = edit
            .pills()
            .take_while(|(r, _)| r.end <= edit.focus)
            .last()
            .map_or(0, |(r, _)| r.end);
        let part = prefix[after_pill..]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap();
        let part = if let Some(start) = part.rfind(['@', '$'])
            && part[..start].ends_with(|c: char| !c.is_ascii() || "([{".contains(c))
        {
            &part[start..]
        } else {
            part
        };
        let menu = match part.as_bytes().first() {
            Some(b'/') => Menu::Commands,
            Some(b'@') => Menu::Files,
            Some(b'$') => Menu::Skills,
            _ => {
                self.menu = None;
                return;
            }
        };
        self.suggestions(
            menu,
            Some(prefix.len() - part.len()..prefix.len()),
            part[1..].to_lowercase(),
        );
    }
    pub fn reset_prompt_context(&mut self, tx: &mut Tx) {
        self.menu = None;
        self.suggest.recall = None;
        self.suggest.pending = None;
        self.suggest.preview = None;
        focus_prompt(self, tx);
    }
    pub(super) fn submit_prompt(&mut self, mode: crate::chat::SendMode, tx: &mut Tx) {
        if self.suggest.pending.is_some() {
            self.toast("引用仍在加载，可先取消引用");
            return;
        }
        self.suggest.recall = None;
        self.suggest.preview = None;
        self.submit(mode, tx);
    }
}
