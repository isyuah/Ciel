use crate::ChatId;
use crate::Menu;
use crate::{State, ui::*};
use rune::{Align, Color, El, Icon, Side, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;
use std::{path::PathBuf, time::Duration};

#[derive(Clone, PartialEq)]
pub enum Tip {
    Project(PathBuf),
    Thread(ChatId),
    Prompt(ChatId, usize),
    Context,
    Model,
}
impl Tip {
    pub fn bind(self, element: El) -> El {
        let delay = match self {
            Self::Prompt(..) => 0,
            Self::Context | Self::Model => 160,
            _ => 320,
        };
        element
            .hover_delays(Duration::from_millis(delay), Duration::ZERO)
            .on_hover_change(move |s: &mut State, inside, _| {
                if inside && s.menu.is_none() {
                    s.tip = Some(self.clone());
                } else if s.tip.as_ref() == Some(&self) {
                    s.tip = None;
                }
            })
    }
    pub fn card(&self, s: &State) -> Option<El> {
        let (anchor, body) = match self {
            Self::Context => return Some(context(s).panel()),
            Self::Model => return Some(model_panel(s)),
            Self::Project(path) => {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                let count = s
                    .sessions
                    .iter()
                    .filter(|c| {
                        c.meta.thread.is_some()
                            && !c.workspace.loose
                            && c.workspace.project == *path
                    })
                    .count();
                let panel = card()
                    .child(heading(&ic::FOLDER, &name, &format!("{count} 个对话")))
                    .child(description(&path.to_string_lossy(), 190));
                (format!("nav-{}", path.display()), panel)
            }
            Self::Thread(id) => (
                format!("nav-{id}"),
                thread_panel(s, *id, card().w(376.).max_h(480.)),
            ),
            Self::Prompt(id, i) => {
                let h = &s.sessions[*id].history;
                let msg = &h.items[*h.prompts.get(*i)?];
                let panel = card()
                    .child(heading(
                        &ic::NEW_SESSION,
                        "我的提问",
                        &format!("{} / {}", i + 1, h.prompts.len()),
                    ))
                    .child(description(
                        if msg.body.is_empty() {
                            "附件消息"
                        } else {
                            &msg.body
                        },
                        280,
                    ));
                (format!("mark-{id}-{i}"), panel)
            }
        };
        Some(reveal(body, Side::Right).anchored_fit(&anchor, Side::Right, Align::Center, 9.))
    }
}
fn card() -> El {
    floating_panel()
        .key("info-card")
        .scroll(rune::ScrollSpec::default())
        .w(314.)
        .padding(15.)
        .gap(9.)
}
fn heading(symbol: &'static Icon, title: &str, suffix: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(icon(symbol, 15.).color(accent()))
        .child(label(title, 14., 620.).grow(1.).shrink().truncate())
        .child(label(suffix, 12., 520.).color(accent()))
}
fn description(value: &str, limit: usize) -> El {
    let mut chars = value
        .split_whitespace()
        .take(limit)
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((end, _)) = chars.char_indices().nth(limit) {
        chars.truncate(end);
        chars.push('…');
    }
    label(chars, 13., 460.)
        .color(muted())
        .w_full()
        .wrap_anywhere()
}
fn rule() -> El {
    el().w_full().h(1.).fill(Color::WHITE.alpha(0.11))
}

mod context;
mod model;
#[cfg(test)]
mod tests;
mod thread;

pub use context::context;
use model::model_panel;
pub use thread::thread_panel;
pub fn cache_hit_rate(cached: u64, input: u64) -> Option<f64> {
    (input > 0).then(|| cached.min(input) as f64 * 100. / input as f64)
}
