use super::*;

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

pub(super) fn toggle_row(s: &mut State, id: usize, row: Row, tx: &mut Tx) {
    let h = &mut s.chats[id].history;
    let i = row.first_item();
    let anchor = row.key(h);
    let (open, end, inset) = match row {
        Row::Message(_) => (h.items[i].expanded, None, 0.),
        Row::Group(..) => (h.items[i].group_open, Some(Row::End(i).key(h)), 0.),
        Row::Detail(_) => (h.items[i].expanded, Some(Row::Output(i).key(h)), 33.),
        _ => unreachable!(),
    };
    s.timeline.reveal_epoch += 1;
    let epoch = s.timeline.reveal_epoch;
    tx.stop_scroll("timeline");
    let toggle = move |s: &mut State| {
        let history = &mut s.chats[id].history;
        if matches!(row, Row::Message(_)) {
            history.items[i].expanded = !open;
            history.items[i].revision += 1;
            history.layout_version += 1;
        } else {
            history.toggle_work(i, matches!(row, Row::Group(..)));
        }
    };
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
        if open && end.is_none() && offset < 0. {
            // Rebase while the full row is mounted. Rune skips the part of a fold above the viewport.
            tx.release_stick_bottom("timeline");
            tx.scroll_key_to(&anchor, 0.);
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
        if open && header.stuck > 0. {
            // Rebase a stuck header before the virtual list drops the rows under it.
            tx.instant();
            tx.scroll_key_to(anchor, offset.max(inset));
            return;
        }
        tx.keep_on_screen(&anchor);
        if !open {
            reveal_row(anchor, end, offset, inset, epoch, tx);
        }
    });
}
