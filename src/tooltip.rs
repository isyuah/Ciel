use crate::ChatId;
use crate::Menu;
use crate::{State, ui::*};
use rune::{Align, Color, El, Icon, Side, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    time::Duration,
};

const LEAVE_DELAY_MS: u64 = 160;

#[derive(Default)]
struct HoverState {
    trigger: Option<Tip>,
    card: Option<Tip>,
}

thread_local! {
    static HOVER: RefCell<HoverState> = RefCell::new(HoverState::default());
}

fn hover_trigger(s: &mut State, tip: &Tip, inside: bool) {
    HOVER.with(|cell| {
        let mut h = cell.borrow_mut();
        if inside {
            if s.menu.is_none() {
                h.trigger = Some(tip.clone());
                if h.card.as_ref() != Some(tip) {
                    h.card = None;
                }
                s.tip = Some(tip.clone());
            }
        } else {
            if h.trigger.as_ref() == Some(tip) {
                h.trigger = None;
            }
            if s.tip.as_ref() == Some(tip) && h.card.as_ref() != Some(tip) {
                s.tip = None;
            }
        }
    });
}

fn hover_card(s: &mut State, tip: &Tip, inside: bool) {
    HOVER.with(|cell| {
        let mut h = cell.borrow_mut();
        if inside {
            if s.tip.as_ref() == Some(tip) {
                h.card = Some(tip.clone());
            }
        } else {
            if h.card.as_ref() == Some(tip) {
                h.card = None;
            }
            if s.tip.as_ref() == Some(tip) && h.trigger.as_ref() != Some(tip) {
                s.tip = None;
            }
        }
    });
}

fn clear_card(tip: &Tip) {
    HOVER.with(|cell| {
        let mut h = cell.borrow_mut();
        if h.card.as_ref() == Some(tip) {
            h.card = None;
        }
    });
}

fn project_session_count(s: &State, path: &Path) -> usize {
    let project_id = crate::sidebar::project_id(s, path);
    s.sessions
        .indexed()
        .filter(|&(id, c)| {
            if c.meta.deleted || c.meta.archived || c.meta.subagent || c.meta.parent.is_some() {
                return false;
            }
            if c.meta.thread.is_none() && !c.busy() && !s.has_local_session(id) {
                return false;
            }
            match project_id.as_deref() {
                Some(pid) => c.workspace.project_id.as_deref() == Some(pid),
                None => !c.workspace.loose && crate::sidebar::same_path(&c.workspace.project, path),
            }
        })
        .count()
}

#[derive(Clone, Debug, PartialEq)]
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
            .hover_delays(
                Duration::from_millis(delay),
                Duration::from_millis(LEAVE_DELAY_MS),
            )
            .on_hover_change(move |s: &mut State, inside, _| {
                hover_trigger(s, &self, inside);
            })
    }
    pub fn card(&self, s: &State) -> Option<El> {
        let card = match self {
            Self::Context => context(s).panel(),
            Self::Model => model_panel(s),
            Self::Project(path) => {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                let count = project_session_count(s, path);
                let panel = card()
                    .child(heading(&ic::FOLDER, &name, &format!("{count} 个对话")))
                    .child(description(&path.to_string_lossy(), 190));
                reveal(panel, Side::Right).anchored_fit(
                    format!("nav-{}", path.display()),
                    Side::Right,
                    Align::Center,
                    9.,
                )
            }
            Self::Thread(id) => {
                let panel = thread_panel(s, *id, card().w(376.).max_h(480.));
                reveal(panel, Side::Right).anchored_fit(
                    format!("nav-{id}"),
                    Side::Right,
                    Align::Center,
                    9.,
                )
            }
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
                reveal(panel, Side::Right).anchored_fit(
                    format!("mark-{id}-{i}"),
                    Side::Right,
                    Align::Center,
                    9.,
                )
            }
        };
        let tip = self.clone();
        let unmount_tip = self.clone();
        Some(
            card.hit()
                .hover_delays(Duration::ZERO, Duration::from_millis(LEAVE_DELAY_MS))
                .on_hover_change(move |s: &mut State, inside, _| {
                    hover_card(s, &tip, inside);
                })
                .on_unmount(move |_: &mut State, _| {
                    clear_card(&unmount_tip);
                }),
        )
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
        .selectable(true)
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
