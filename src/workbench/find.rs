use super::*;
use crate::ui::*;
use rune::{El, Key, KeyEvent, TextEdit, row};
use rune_theme_opencode::icons as ic;

const FIELD: &str = "output-find";

#[derive(Default)]
pub(crate) struct Query {
    pub input: TextEdit,
    pub case: bool,
    pub pos: usize,
    pub count: usize,
}
impl Query {
    pub fn update(&mut self, count: usize, reset: bool) {
        self.count = count;
        self.pos = if reset {
            0
        } else {
            self.pos.min(count.saturating_sub(1))
        };
    }
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Terminal(u64),
    Command(ChatId),
}

pub(super) fn active(s: &State) -> Option<Target> {
    let chat = s.sessions.active;
    let panel = s.workbench.panel(chat)?;
    if panel.activity {
        panel.jobs.command(s, chat).map(|_| Target::Command(chat))
    } else {
        panel.term.selected.map(Target::Terminal)
    }
}

pub(crate) fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.menu.is_some()
        || s.settings
        || event.mods.alt
        || event.mods.shift
        || !tx.focus_within("workbench")
    {
        return false;
    }
    let Some(target) = active(s) else {
        return activity::records::key(s, event, tx);
    };
    match event.key {
        Key::Command('f') => target.open(s, tx),
        Key::Escape if tx.focused() == Some(FIELD) => target.close(s, tx),
        _ => return false,
    }
    true
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    match active(s) {
        Some(Target::Command(chat)) => activity::refresh_find(s, chat, false, tx),
        Some(Target::Terminal(id)) => s.workbench.terminal(id).unwrap().screen.refresh_find(false),
        None => false,
    }
}

impl Target {
    fn query(self, s: &mut State) -> &mut Query {
        match self {
            Self::Terminal(id) => {
                &mut s
                    .workbench
                    .terminal(id)
                    .unwrap()
                    .screen
                    .find
                    .get_or_insert_default()
                    .query
            }
            Self::Command(chat) => {
                &mut s
                    .workbench
                    .panels
                    .get_mut(&chat)
                    .unwrap()
                    .jobs
                    .find
                    .get_or_insert_default()
                    .query
            }
        }
    }
    pub(super) fn open(self, s: &mut State, tx: &mut Tx) {
        self.query(s);
        tx.focus(FIELD, true);
    }
    pub(super) fn open_with(self, s: &mut State, term: String, tx: &mut Tx) {
        self.query(s).input = TextEdit::new(term);
        tx.focus(FIELD, false);
        self.refresh(s, tx);
    }
    fn close(self, s: &mut State, tx: &mut Tx) {
        match self {
            Self::Terminal(id) => {
                s.workbench.terminal(id).unwrap().screen.clear_find();
                tx.focus(crate::terminal::FOCUS, false);
            }
            Self::Command(chat) => {
                s.workbench.panels.get_mut(&chat).unwrap().jobs.find = None;
                tx.focus("agent-output", false);
            }
        }
    }
    fn refresh(self, s: &mut State, tx: &mut Tx) {
        match self {
            Self::Terminal(id) => {
                s.workbench.terminal(id).unwrap().screen.refresh_find(true);
            }
            Self::Command(chat) => {
                activity::refresh_find(s, chat, true, tx);
            }
        }
    }
    fn next(self, s: &mut State, back: bool, tx: &mut Tx) {
        let query = self.query(s);
        if query.count == 0 {
            return;
        }
        query.pos = (query.pos + if back { query.count - 1 } else { 1 }) % query.count;
        match self {
            Self::Terminal(id) => s.workbench.terminal(id).unwrap().screen.reveal_find(),
            Self::Command(chat) => activity::reveal_find(s, chat, tx),
        }
    }
    pub(super) fn button(self) -> El {
        icon_button(&ic::MAGNIFYING_GLASS, "查找输出")
            .help(shortcut_help("查找输出", "Ctrl+F"))
            .key("find-output")
            .size(25., 25.)
            .on_press(move |s: &mut State, tx: &mut Tx| self.open(s, tx))
    }
    pub(super) fn bar(self, query: &Query) -> El {
        let pos = if query.count == 0 { 0 } else { query.pos + 1 };
        row()
            .key("output-find-bar")
            .w_full()
            .h(40.)
            .center_y()
            .gap(4.)
            .child(
                search(&query.input, FIELD, "查找输出")
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .h(32.)
                    .on_edit(move |s: &mut State| &mut self.query(s).input)
                    .on_input_change(move |s: &mut State, tx| self.refresh(s, tx))
                    .on_input_key(move |s: &mut State, k, tx| {
                        if k.key != Key::Enter || self.query(s).input.is_composing() {
                            return false;
                        }
                        self.next(s, k.mods.shift, tx);
                        true
                    }),
            )
            .child(label(format!("{pos} / {}", query.count), 12., 480.).color(muted()))
            .child(
                ghost("Aa")
                    .h(26.)
                    .px(6.)
                    .help("区分大小写")
                    .fill(rune::Color::WHITE.alpha(if query.case { 0.15 } else { 0. }))
                    .preserve_focus_on_press(true)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        let q = self.query(s);
                        q.case = !q.case;
                        self.refresh(s, tx);
                    }),
            )
            .children(
                [
                    (true, &ic::CHEVRON_LEFT, "上一个  Shift+Enter"),
                    (false, &ic::CHEVRON_RIGHT, "下一个  Enter"),
                ]
                .map(|(back, symbol, title)| {
                    icon_button(symbol, title)
                        .size(25., 25.)
                        .disabled(query.count == 0)
                        .preserve_focus_on_press(true)
                        .on_press(move |s: &mut State, tx: &mut Tx| self.next(s, back, tx))
                }),
            )
            .child(
                icon_button(&ic::CLOSE, "关闭查找  Esc")
                    .size(25., 25.)
                    .on_press(move |s: &mut State, tx: &mut Tx| self.close(s, tx)),
            )
    }
}
