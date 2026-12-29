use crate::{State, items::Row, tooltip::Tip, ui};
use rune::{Color, El, ScrollSpec, Tx, col, el, tok::motion};
use std::ops::Range;

const STEP: f32 = 7.;
const HEIGHT: f32 = 294.;
#[derive(Default)]
pub struct Rail {
    active: Option<(usize, usize)>,
    hovered: Option<(usize, usize)>,
    follow: bool,
}
impl Rail {
    pub fn observe(s: &mut State, id: usize, range: Range<usize>) -> bool {
        let h = &s.chats[id].history;
        let Some(row) = h.rows.get(range.start) else {
            return false;
        };
        let item = match *row {
            Row::Message(i)
            | Row::Gallery(i, _)
            | Row::Group(i, _)
            | Row::Agents(i, _)
            | Row::Detail(i)
            | Row::Output(i)
            | Row::End(i) => i,
        };
        let mark = h.prompts.partition_point(|&i| i <= item).saturating_sub(1);
        if s.rail.active == Some((id, mark)) {
            return false;
        }
        s.rail.active = Some((id, mark));
        s.rail.follow = true;
        true
    }
    pub fn follow(&mut self, tx: &mut Tx) {
        if std::mem::take(&mut self.follow)
            && let Some((id, i)) = self.active
        {
            tx.scroll_to_y(
                format!("markers-{id}"),
                (STEP * (i as f32 + 0.5) - HEIGHT / 2.).max(0.),
            );
        }
    }
}
fn mark(s: &State, id: usize, i: usize) -> El {
    let h = &s.chats[id].history;
    let key = Row::Message(h.prompts[i]).key(h);
    let rail = &s.rail;
    let active = rail.active == Some((id, i));
    let over = rail.hovered == Some((id, i));
    let center = rail.hovered.or(rail.active).map_or(0, |(_, j)| j);
    let distance = i.abs_diff(center) as f32;
    let weight = (-distance * distance / 9.).exp();
    let color = if active {
        ui::accent()
    } else {
        Color::WHITE.alpha(0.38 + 0.54 * weight)
    };
    let line = el()
        .key(format!("tick-{id}-{i}"))
        .size(
            if active || over {
                21.
            } else {
                6. + 14. * weight
            },
            2.,
        )
        .radius(1.)
        .fill(color)
        .motion(motion::SNAPPY)
        .frame_motion(motion::SNAPPY);
    el().size(26., STEP)
        .center()
        .focusable(true)
        .role("button")
        .label(format!("跳转到第 {} 条提问", i + 1))
        .child(line)
        .on_hover_change(move |s: &mut State, inside, _| {
            if inside {
                s.rail.hovered = Some((id, i));
                if s.menu.is_none() {
                    s.tip = Some(Tip::Prompt(id, i));
                }
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.tip = None;
            tx.scroll_key_to(key.clone(), 0.);
        })
}
pub fn view(s: &State) -> El {
    let id = s.active;
    let n = s.current().history.prompts.len();
    col()
        .pin(Some(1.), Some(50.), None, Some(125.))
        .w(28.)
        .center()
        .child(
            col()
                .w(26.)
                .h((n as f32 * STEP).min(HEIGHT))
                .shrink()
                .key(format!("markers-{id}"))
                .hover_tracks_bounds()
                .on_hover_change(move |s: &mut State, inside, _| {
                    if !inside {
                        s.rail.hovered = None;
                        if matches!(s.tip,Some(Tip::Prompt(chat,_)) if chat==id) {
                            s.tip = None;
                        }
                    }
                })
                .scroll(ScrollSpec::default())
                .child(col().w_full().key(format!("rail-{id}")).virtual_rows(
                    n,
                    STEP,
                    move |_: &State, i| format!("mark-{id}-{i}").into(),
                    move |s: &State, i| mark(s, id, i),
                )),
        )
}
