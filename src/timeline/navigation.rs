use super::*;

#[derive(Default)]
pub struct Navigation {
    pub(super) viewport: StreamViewport,
    pub(super) math: math::Client,
    wake_attached: bool,
    pub timers: crate::agents::Timers,
    anchors: HashMap<usize, (String, f32)>,
    distance: f32,
    scroll_offset: [f32; 2],
    near_top: bool,
    pub(super) reveal_epoch: u64,
    requested: Option<(usize, String)>,
}

pub fn history_changed(s: &mut State, id: usize) {
    if s.chats[id].history.items.is_empty() {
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

pub fn reindexed(s: &mut State, id: usize) {
    if s.active == id {
        s.timeline.viewport = StreamViewport::default();
        s.rail = Default::default();
        s.tip = None;
        s.link_preview.dismiss();
    }
}

pub fn select(s: &mut State, id: usize, tx: &mut Tx) {
    let old = s.active;
    if old == id && !s.stress {
        return;
    }
    if !s.stress && s.timeline.distance > 12. {
        tx.read_anchor(format!("rows-{old}"), move |s: &mut State, anchor, _| {
            if let Some(anchor) = anchor
                && !s.chats[old].history.items.is_empty()
            {
                s.timeline.anchors.insert(old, anchor);
            }
        });
    } else if !s.stress {
        s.timeline.anchors.remove(&old);
    }
    s.timeline.viewport = StreamViewport::default();
    s.timeline.near_top = false;
    s.timeline.distance = 0.;
    s.timeline.reveal_epoch += 1;
    if let Some((key, offset)) = s.timeline.anchors.get(&id) {
        tx.scroll_key_to(key.clone(), *offset);
    } else {
        tx.scroll_to_bottom_instant("timeline");
    }
}

pub fn jump(s: &mut State, i: usize, tx: &mut Tx) {
    s.timeline.reveal_epoch += 1;
    let h = &mut s.chats[s.active].history;
    let (row, inset) = match h.items[i].kind {
        Kind::Work(Activity::Agent) => {
            h.expand(i);
            (Row::Agents(h.group_start(i), i + 1), 35.)
        }
        Kind::Work(_) => {
            h.expand(i);
            (Row::Output(i), 70.)
        }
        Kind::Gallery => {
            let group = h
                .rows
                .iter()
                .copied()
                .find(|r| matches!(*r,Row::Gallery(start,end) if (start..end).contains(&i)))
                .unwrap();
            if let Row::Gallery(start, _) = group {
                h.items[start].group_open = true;
            }
            (group, 8.)
        }
        Kind::User => {
            h.items[i].expanded = true;
            (Row::Message(i), 8.)
        }
        Kind::Plan => {
            h.items[i].expanded = false;
            (Row::Message(i), 8.)
        }
        _ => (Row::Message(i), 8.),
    };
    h.items[i].revision += 1;
    tx.scroll_key_to(row.key(h), inset);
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
    let c = s.current();
    if !s.stress
        && !s.settings
        && s.menu.is_none()
        && s.timeline.near_top
        && s.rpc.ready
        && !c.loading
        && !c.failed
        && c.read
        && let Some(cursor) = &c.cursor
    {
        if !s
            .timeline
            .requested
            .as_ref()
            .is_some_and(|(id, last)| *id == s.active && last == cursor)
        {
            s.timeline.requested = Some((s.active, cursor.clone()));
            s.earlier();
            return true;
        }
    }
    math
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
