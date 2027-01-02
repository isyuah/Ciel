use super::{browser, sync};
use crate::{State, ui::ghost};
use rune::{El, ScrollPos, ScrollSource, Tx};

#[derive(Default)]
pub(crate) struct Scroll {
    offset: f32,
    triggered: bool,
}

impl Scroll {
    // A filtered page can add no visible rows. Only load once per approach to
    // the end, and never on initial layout, resize or a search jump.
    pub(crate) fn approaching_end(&mut self, pos: ScrollPos) -> bool {
        let max = pos.max[1];
        let downward = pos.offset[1] > self.offset;
        self.offset = pos.offset[1];
        if max <= 0. || max - self.offset > (max * 0.5).min(160.) {
            self.triggered = false;
        } else if downward
            && !self.triggered
            && matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum)
        {
            self.triggered = true;
            return true;
        }
        false
    }
}

pub(super) fn scrolled(s: &mut State, pos: ScrollPos, tx: &mut Tx) {
    let nav = &mut s.nav;
    if !s.rpc.ready {
        tx.live_only();
        return;
    }
    if let Some(browser) = &mut nav.browser {
        if browser.paging.approaching_end(pos) && browser.pages.can_prefetch() {
            browser::pages::load(s);
            return;
        }
    } else if nav.archived {
        let archive = &mut nav.sessions;
        if archive.paging.approaching_end(pos)
            && archive.cursor.is_some()
            && !archive.loading
            && !archive.retry
        {
            sync::archives(s, false);
            return;
        }
    } else if nav.paging.approaching_end(pos)
        && s.sessions.cursor.is_some()
        && !s.sessions.loading
        && !s.sessions.retry
    {
        s.threads();
        return;
    }
    tx.live_only();
}

// A short or folded list may not have any scroll range.
pub(super) fn more_threads(s: &State) -> El {
    ghost(if s.sessions.loading {
        "加载中…"
    } else if s.sessions.retry {
        "重试加载会话"
    } else {
        "加载更多会话"
    })
    .no_scroll_anchor()
    .disabled(s.sessions.loading || !s.rpc.ready)
    .on_press(State::threads)
}
