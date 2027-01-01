use super::*;
use crate::ChatId;

#[derive(Default)]
pub struct Navigation {
    pub(super) viewport: StreamViewport,
    pub(super) math: math::Client,
    wake_attached: bool,
    pub timers: crate::agents::Timers,
    anchors: HashMap<ChatId, (String, f32)>,
    distance: f32,
    scroll_offset: [f32; 2],
    near_top: bool,
    pub(super) reveal_epoch: u64,
    pub(super) live_fold: Option<(usize, f64)>,
    requested: Option<(ChatId, String)>,
}

pub fn history_changed(s: &mut State, id: ChatId) {
    if s.sessions[id].history.items.is_empty() {
        s.timeline.anchors.remove(&id);
    }
    if s.timeline
        .requested
        .as_ref()
        .is_some_and(|(chat, _)| *chat == id)
    {
        s.timeline.requested = None;
    }
    reindexed(s, id);
}

pub fn reindexed(s: &mut State, id: ChatId) {
    if s.sessions.active == id {
        s.timeline.viewport = StreamViewport::default();
        s.timeline.live_fold = None;
        s.rail = Default::default();
        s.tip = None;
        s.link_preview.dismiss();
    }
}

pub fn select(s: &mut State, id: ChatId, tx: &mut Tx) {
    let old = s.sessions.active;
    if old == id && !s.stress {
        return;
    }
    if !s.stress && s.timeline.distance > 12. {
        tx.read_anchor(format!("rows-{old}"), move |s: &mut State, anchor, _| {
            if let Some(anchor) = anchor
                && !s.sessions[old].history.items.is_empty()
            {
                s.timeline.anchors.insert(old, anchor);
            }
        });
    } else if !s.stress {
        s.timeline.anchors.remove(&old);
    }
    s.timeline.viewport = StreamViewport::default();
    s.timeline.live_fold = None;
    s.timeline.near_top = false;
    s.timeline.distance = 0.;
    s.timeline.reveal_epoch += 1;
    if let Some((key, offset)) = s.timeline.anchors.get(&id) {
        tx.scroll_key_to(key.clone(), *offset);
    } else {
        tx.scroll_to_bottom_instant("timeline");
    }
}

pub fn jump(s: &mut State, i: usize, mark: String, tx: &mut Tx) {
    s.timeline.reveal_epoch += 1;
    let epoch = s.timeline.reveal_epoch;
    let generation = s.search.local.generation;
    let h = &mut s.sessions.current_mut().history;
    let row = h.reveal(i);
    let key = row.key(h);
    tx.release_stick_bottom("timeline");
    tx.scroll_center_in_instant("timeline", format!("{key}/{mark}"));
    tx.read_highlights_after_layout(
        "timeline",
        [mark.clone()],
        move |s: &mut State, batch, tx| {
            if epoch != s.timeline.reveal_epoch
                || generation != s.search.local.generation
                || batch.highlights[0].is_some()
            {
                tx.live_only();
                return;
            }
            tx.scroll_center_in_instant("timeline", format!("{key}/source-{mark}"));
            s.search.local.source_row = Some(key);
        },
    );
}

fn earlier_cursor(s: &State) -> Option<&str> {
    if s.stress || s.settings || s.menu.is_some() || !s.timeline.near_top || !s.rpc.ready {
        return None;
    }
    let c = s.current();
    if !c.history.loaded || c.history.loading || c.turn_state.failed {
        return None;
    }
    let cursor = c.history.cursor.as_deref()?;
    let requested = s
        .timeline
        .requested
        .as_ref()
        .is_some_and(|(id, last)| *id == s.sessions.active && last == cursor);
    (!requested).then_some(cursor)
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    s.timeline.timers.poll(tx);
    if !s.timeline.wake_attached
        && let Some(wake) = &s.waker
    {
        s.timeline.math.set_waker(wake.clone());
        s.timeline.wake_attached = true;
    }
    let math = s.timeline.math.changed();
    if let Some(cursor) = earlier_cursor(s) {
        s.timeline.requested = Some((s.sessions.active, cursor.to_owned()));
        s.earlier();
        return true;
    }
    let folded = s
        .timeline
        .live_fold
        .take_if(|(_, until)| tx.clock() >= *until)
        .is_some();
    math || folded
}

pub(super) fn scrolled(s: &mut State, pos: rune::ScrollPos, tx: &mut Tx) {
    let dismissed = pos.offset != s.timeline.scroll_offset && s.link_preview.dismiss();
    s.timeline.scroll_offset = pos.offset;
    if matches!(
        pos.source,
        rune::ScrollSource::Direct | rune::ScrollSource::Momentum
    ) {
        s.timeline.reveal_epoch += 1;
    }
    let distance = (pos.max[1] - pos.offset[1]).max(0.);
    let near_top = pos.offset[1] <= 140. && pos.max[1] > 0. && distance > 12.;
    let changed = (distance > 160.) != (s.timeline.distance > 160.);
    if near_top && !s.timeline.near_top {
        tx.request_poll();
    }
    s.timeline.near_top = near_top;
    s.timeline.distance = distance;
    if !changed && !dismissed {
        tx.live_only();
    }
}

pub(super) fn navigation(s: &State) -> El {
    let mut controls = row()
        .pin(None, None, Some(22.), Some(10.))
        .gap(6.)
        .center_y();
    if s.stress {
        return controls;
    }
    if s.timeline.distance > 160. {
        let back = ui::icon_button(&ic::ARROW_DOWN_TO_LINE, "回到底部")
            .key("back-to-bottom")
            .size(36., 36.)
            .radius(18.)
            .fill(if ui::is_solid() {
                Color::srgba(0x262626ff)
            } else {
                Color::srgba(0x1c1c1ce8)
            })
            .border(1., Color::WHITE.alpha(0.14))
            .shadow(6., 16., Color::BLACK.alpha(0.48))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.timeline.reveal_epoch += 1;
                tx.scroll_to_bottom("timeline");
            });
        controls = controls.child(ui::appear(back));
    }
    controls
}
