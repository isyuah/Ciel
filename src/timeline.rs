mod disclosure;
mod markdown;
mod message;
mod navigation;
mod optimistic;
mod scenes;
#[cfg(test)]
mod tests;
mod viewport;
mod welcome;
mod work;
use std::{borrow::Cow, time::Duration};

use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, el, memo, row};
use rune_kit::{
    Markdown, MarkdownStyle, ScrollBar, ScrollBarStyle,
    markdown::{Block, StreamSourceKey},
    math,
};
use rune_theme_opencode::{icons as ic, kit};
use serde_json::Value;
use std::collections::HashMap;

use crate::{
    State,
    items::{Activity, Detail, Item, Kind, Row, UserPart},
    media::Gallery,
    ui,
};

use disclosure::toggle_row;
use message::render_message;
pub use navigation::{Navigation, history_changed, jump, poll, reindexed, select};
use navigation::{navigation, scrolled};
use optimistic::{optimistic_bubble, optimistic_version};
pub use scenes::{
    Replay, STRESS_ROWS, demo, navigation_demo, parts_demo, progress_demo, replay, sticky_demo,
};
use viewport::StreamViewport;
pub use viewport::redraw_reply;
use work::work;
const FOLD: rune::Spring = rune::Spring::new(0.25, 0.);
const BOTTOM_FADE: f32 = 12.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Stress,
    Chat(usize),
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    let Some(&id) = p["threadId"].as_str().and_then(|t| s.rpc.threads.get(t)) else {
        return;
    };
    let history = &mut s.chats[id].history;
    history.event(method, p, s.prefs.follow_latest);
    if method == "item/completed"
        && let Some(thread) = p["item"]["agentThreadId"].as_str()
    {
        s.preview_thread(thread);
    }
    if method == "item/completed" && p["item"]["type"] == "collabAgentToolCall" {
        for target in p["item"]["receiverThreadIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            s.preview_thread(target);
        }
    }
}

pub fn view(s: &State, width: f32, scale: f32) -> El {
    s.inline_images.set_width(width * scale);
    let c = s.current();
    let h = &c.history;
    let id = s.active;
    let has_optimistic = !s.stress && c.has_optimistic_message();
    let opt_ver = optimistic_version(c);
    let rows = if s.stress {
        scenes::stress_rows(width)
    } else if h.rows.is_empty() && !has_optimistic {
        return welcome::view(s, width);
    } else {
        let base_len = h.rows.len();
        let total = base_len + usize::from(has_optimistic);
        col()
            .key(format!("rows-{id}"))
            .w_full()
            .max_w(width + 60.)
            .px(30.)
            .whole_rows()
            .growth(GrowthSpec::default())
            .virtual_rows(
                total,
                110.,
                move |s: &State, i| {
                    let h = &s.chats[id].history;
                    if let Some(row) = h.rows.get(i) {
                        row.key(h).into()
                    } else {
                        format!("optimistic-row-{}", optimistic_version(&s.chats[id]).1).into()
                    }
                },
                move |s: &State, i| {
                    let c = &s.chats[id];
                    let Some(&row) = c.history.rows.get(i) else {
                        return optimistic_bubble(s);
                    };
                    let mut element = work(s, id, row, width);
                    if let Some(i) = c
                        .history_edit
                        .as_ref()
                        .and_then(|e| c.history.index_of(&e.key))
                    {
                        let first = row.first_item();
                        if first >= i || c.history.items[first].turn() == c.history.items[i].turn()
                        {
                            element = element.opacity(0.46);
                        }
                    }
                    // Streaming messages use Rune's speed cap. Disclosures have a fixed duration.
                    if matches!(row, Row::Message(i) if !c.history.items[i].long_prompt) {
                        element
                    } else {
                        element.fold_glide(FOLD).fold_feather(8.)
                    }
                },
            )
            .on_visible_rows(move |s: &mut State, range| {
                let end = range.end.min(s.chats[id].history.rows.len());
                let start = range.start.min(end);
                let refresh = s.timeline.viewport.observe(Page::Chat(id), end);
                crate::rail::Rail::observe(s, id, start..end) || refresh
            })
            .virtual_rows_version((h.layout_version, opt_ver))
            .virtual_sticky_header_levels(h.headers.iter().copied())
    };
    col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .child(scroller(s, rows))
        .child(navigation(s))
}
fn scroller(s: &State, rows: El) -> El {
    let mut pane = col()
        .key("timeline")
        .on_secondary_press(crate::links::LinkMenu::selection)
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .maintain_visible_content_position(rune::MaintainVisibleContentPosition::follow_bottom(12.))
        .clip_fade(0., 3., 0., BOTTOM_FADE)
        .child(rows);
    if !s.stress {
        pane = pane.on_scroll_offset_state(scrolled);
    }
    pane.scroll_bar_styled(
        ScrollBarStyle::from_kit(kit(true))
            .thumb(Color::WHITE.alpha(0.24))
            .thumb_hover(Color::WHITE.alpha(0.42))
            .inside(),
    )
}
