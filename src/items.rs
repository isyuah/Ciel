mod change;
mod content;
mod disclosure;
mod events;
mod history;
mod layout;
mod memory;
mod merge;
mod model;
mod parse;
#[cfg(test)]
mod tests;
mod user;

use base64::{Engine, engine::general_purpose::STANDARD};
pub use change::Change;
pub use content::image_part;
use content::{heading, output_parts, strings, text_list, without_heading};
pub use layout::Row;
use model::Progress;
pub use model::*;
use serde_json::Value;
use std::sync::Arc;
use std::{collections::HashMap, path::PathBuf};
use user::user_content;

#[derive(Default)]
pub struct History {
    pub loading: bool,
    pub loaded: bool,
    pub cursor: Option<String>,

    pub items: Vec<Item>,
    pub turns: HashMap<String, crate::timing::TurnTime>,
    index: HashMap<String, usize>,
    scratch_key: String,
    older: Vec<memory::OlderPage>,
    first_visible: Option<usize>,
    pub rows: Vec<Row>,
    pub headers: Vec<(usize, u8)>,
    pub prompts: Vec<usize>,
    generation: u64,
    layout_version: u64,
    followed: Option<String>,
    last_group_row: usize,
    pub agent_events: HashMap<String, Vec<(usize, usize)>>,
}
