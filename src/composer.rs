use crate::ChatId;
use crate::{Menu, rpc::Request as Rpc};
mod context;
mod editing;
mod files;
mod preview;
mod suggestions;

pub use files::drop_target;
pub use suggestions::{Request, disconnect, failed, notify, ready, response};

use crate::references::{self, Reference};
use crate::{State, attachments, preferences::Shortcut, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, auto_grow, col, el,
    icon, row,
};
use rune_theme_opencode::icons as ic;

use std::ops::Range;

#[derive(Default)]
pub struct Suggest {
    pub(crate) queue_target: Option<u64>,
    drop_hover: Option<bool>,
    picked: usize,
    token: Option<Range<usize>>,
    query: String,
    quick: TextEdit,
    choices: Vec<Choice>,
    search: suggestions::Search,
    recall: Option<editing::Recall>,
    pending: Option<context::Pending>,
    preview: Option<preview::Preview>,
    serial: u64,
}

impl Suggest {
    pub(crate) fn dismiss_reference(&mut self) -> bool {
        self.preview.take().is_some()
    }

    fn next_id(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.suggest
        .preview
        .as_ref()
        .is_some_and(|preview| !preview.present(s))
    {
        s.suggest.preview = None;
    }
    let changed = suggestions::poll(s);
    context::poll(s, tx) || changed
}

#[derive(Clone)]
enum Choice {
    Command(Command),
    Reference {
        reference: Reference,
        source: Option<String>,
        description: String,
    },
    Folder(Reference, String),
    Diff,
    Clipboard,
    Thread(ChatId),
}
mod commands;
mod input;
mod keyboard;
mod menu;
mod prompt;
#[cfg(test)]
mod tests;
mod toolbar;

use commands::Command;
pub use menu::{menu, quick_open};
pub use prompt::view;
use toolbar::controls;
pub fn focus_prompt(s: &mut State, tx: &mut Tx) {
    if !s.settings
        && s.viewer.is_none()
        && !s.current().input.draft.text.is_composing()
        && !crate::requests::composing(s)
        && !s.picker.query.is_composing()
    {
        tx.focus("prompt", false);
    }
}
