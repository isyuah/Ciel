use super::*;

struct DeferredRow {
    row: usize,
    revision: u64,
}
#[derive(Default)]
pub(super) struct StreamViewport {
    visible_end: Option<(Page, usize)>,
    deferred: Option<DeferredRow>,
}
impl StreamViewport {
    pub(super) fn observe(&mut self, page: Page, end: usize) -> bool {
        let previous = self.visible_end.replace((page, end));
        if previous.is_none_or(|(old, _)| old != page) {
            self.deferred = None;
        }
        self.deferred.take_if(|pending| pending.row < end).is_some()
    }
    // Rune keeps overscan rows mounted. Keep their memo keys stable until the
    // row becomes visible, even if scrolling commits another part of the view.
    pub(super) fn revision(&self, page: Page, row: usize, current: u64) -> u64 {
        if self.visible_end.is_some_and(|(shown, _)| shown == page)
            && let Some(pending) = &self.deferred
            && pending.row == row
        {
            return pending.revision;
        }
        current
    }
    pub(super) fn needs_redraw(&mut self, page: Page, row: usize, revision: u64) -> bool {
        if let Some((shown, end)) = self.visible_end
            && shown == page
            && row >= end
        {
            if self
                .deferred
                .as_ref()
                .is_none_or(|previous| previous.row != row)
            {
                self.deferred = Some(DeferredRow { row, revision });
            }
            return false;
        }
        true
    }
}

// Only defer text appended to a known offscreen message. Changes to layout,
// retry notices and interaction cards still have to reach the view immediately.
pub fn redraw_reply(s: &mut State, p: &Value) -> bool {
    let h = &s.sessions[s.sessions.active].history;
    if let Some(&Row::Message(i)) = h.rows.last()
        && let Some((turn, item)) = h.items[i].key.split_once('/')
        && p["turnId"] == turn
        && p["itemId"] == item
    {
        return s.timeline.viewport.needs_redraw(
            Page::Chat(s.sessions.active),
            h.rows.len() - 1,
            h.items[i].revision(),
        );
    }
    true
}
