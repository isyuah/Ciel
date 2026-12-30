use super::*;
use crate::ChatId;

fn reveal_row(
    anchor: String,
    end: Option<String>,
    offset: f32,
    inset: f32,
    epoch: u64,
    tx: &mut Tx,
) {
    // The next read sees the new rows' final layout while the fold is still opening.
    tx.read_elements(move |s: &mut State, els, tx| {
        tx.live_only();
        if s.timeline.reveal_epoch != epoch {
            return;
        }
        let find = |key: &str| {
            els.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let (Some(view), Some(header)) = (find("timeline"), find(&anchor)) else {
            return;
        };
        // An end marker beyond the virtual window already exceeds the viewport.
        let height = match end {
            None => header.target[3],
            Some(key) => find(&key).map_or(view.rect[3], |e| {
                e.target[1] + e.target[3] - header.target[1]
            }),
        };
        let target = (view.rect[3] - height - BOTTOM_FADE).min(offset).max(inset);
        if (target - offset).abs() <= 0.5 {
            return;
        }
        tx.release_stick_bottom("timeline");
        // Resolving the key can correct estimated heights above the visible rows.
        // Keep the header in place for that correction, then glide from its real position.
        tx.scroll_key_glide(
            &anchor,
            rune::ScrollAlign::Start(offset),
            rune::ScrollGlide::new().curve(rune::Curve::Instant),
        );
        tx.read_presented(anchor.clone(), move |s: &mut State, rect, tx| {
            if s.timeline.reveal_epoch == epoch && rect.is_some() {
                tx.animated();
                tx.scroll_key_glide(
                    anchor,
                    rune::ScrollAlign::Start(target),
                    rune::ScrollGlide::new().spring(FOLD),
                );
            }
        });
    });
}

impl Navigation {
    pub(super) fn folding(&self, i: usize) -> bool {
        self.live_fold.is_some_and(|(index, _)| index == i)
    }
}

struct Disclosure {
    anchor: String,
    end: Option<String>,
    inset: f32,
    open: bool,
    message: Option<usize>,
}

pub(crate) fn toggle_block(
    s: &mut State,
    i: usize,
    anchor: String,
    open: bool,
    tx: &mut Tx,
    toggle: impl FnOnce(&mut State) + 'static,
) {
    let inset = if !s.stress && s.current().history.items[i].kind == Kind::Plan {
        crate::plan::HEADER_HEIGHT
    } else {
        0.
    };
    let block = Disclosure {
        anchor,
        end: None,
        inset,
        open,
        message: (!s.stress).then_some(i),
    };
    toggle_at(s, tx, block, toggle);
}

pub(crate) fn toggle_row(s: &mut State, id: ChatId, row: Row, tx: &mut Tx) {
    let i = row.first_item();
    let h = &s.sessions[id].history;
    let mut anchor = row.key(h);
    let (open, end, inset) = match row {
        Row::Message(_) => (h.items[i].expanded, None, 0.),
        Row::PlanHeader(_) => (h.items[i].expanded, Some(Row::End(i).key(h)), 0.),
        Row::Gallery(..) => (h.items[i].group_open, None, 0.),
        Row::Group(..) => (h.items[i].group_open, Some(Row::End(i).key(h)), 0.),
        Row::Detail(_) => (h.items[i].expanded, Some(Row::Output(i).key(h)), 33.),
        Row::Output(_) => {
            let open = match &h.items[i].detail {
                Detail::Command(cmd) => cmd.show_all,
                Detail::Tool { show_input, .. } => *show_input,
                _ => unreachable!(),
            };
            anchor = Row::Detail(i).key(h);
            (open, Some(Row::Output(i).key(h)), 33.)
        }
        _ => unreachable!(),
    };
    let disclosure = Disclosure {
        anchor,
        end,
        inset,
        open,
        message: matches!(row, Row::Message(_) | Row::PlanHeader(_)).then_some(i),
    };
    toggle_at(s, tx, disclosure, move |s| {
        let history = &mut s.sessions[id].history;
        match row {
            Row::Message(_) | Row::PlanHeader(_) => history.set_message_expanded(i, !open),
            Row::Gallery(..) => history.items[i].group_open = !open,
            Row::Group(..) | Row::Detail(_) => {
                history.toggle_work(i, matches!(row, Row::Group(..)))
            }
            Row::Output(_) => match &mut history.items[i].detail {
                Detail::Command(cmd) => cmd.show_all = !open,
                Detail::Tool { show_input, .. } => *show_input = !open,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    });
}

fn toggle_at(
    s: &mut State,
    tx: &mut Tx,
    disclosure: Disclosure,
    toggle: impl FnOnce(&mut State) + 'static,
) {
    let Disclosure {
        anchor,
        open,
        end,
        inset,
        message,
    } = disclosure;
    let live = message.filter(|&i| s.current().history.items[i].live());
    if let Some(i) = live {
        // New deltas can keep a growth track moving indefinitely. Restore the
        // stream speed cap once the gesture's own duration has elapsed.
        let until = tx.clock() + f64::from(FOLD.duration);
        s.timeline.live_fold = Some((i, until));
        tx.wake_at(until);
    }
    s.timeline.reveal_epoch += 1;
    let epoch = s.timeline.reveal_epoch;
    tx.stop_scroll("timeline");
    tx.read_elements(move |s: &mut State, els, tx| {
        let find = |key: &str| {
            els.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let (Some(view), Some(header)) = (find("timeline"), find(&anchor)) else {
            toggle(s);
            tx.keep_on_screen(anchor);
            return;
        };
        let offset = header.rect[1] - view.rect[1];
        let rebase = header.stuck > 0. || offset < inset;
        if open && (rebase || live.is_some()) {
            // Rune reads a removed row's glide from its last mounted frame and
            // skips height above the viewport. Commit both before collapsing.
            if rebase {
                tx.release_stick_bottom("timeline");
                tx.scroll_key_to(&anchor, inset);
            }
            tx.read_presented(anchor.clone(), move |s: &mut State, rect, tx| {
                if s.timeline.reveal_epoch == epoch && rect.is_some() {
                    tx.animated();
                    tx.keep_on_screen(anchor);
                    toggle(s);
                }
            });
            return;
        }
        toggle(s);
        tx.keep_on_screen(&anchor);
        if !open {
            reveal_row(anchor, end, offset, inset, epoch, tx);
        }
    });
}
