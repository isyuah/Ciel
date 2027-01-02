use super::*;
use rune::{Color, Cursor, El, Phase, col, el, row};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub right: bool,
    pub local_pty: bool,
    pub shell: Option<crate::terminal::Shell>,
    width: f32,
    height: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            right: false,
            local_pty: false,
            shell: None,
            width: 460.,
            height: 288.,
        }
    }
}

use super::tabs::Kind;

const DIVIDER: f32 = 6.;
const SIDE_SPLIT_MIN_WIDTH: f32 = 820.;
const DUAL_BOTTOM_SIDE_BY_SIDE_MIN_WIDTH: f32 = 560.;

#[derive(Clone, Copy)]
struct Split {
    kind: Kind,
    extent: f32,
    min: f32,
    max: f32,
}

#[derive(Clone, Copy)]
enum BottomContent {
    Single(Kind),
    Dual {
        first: Kind,
        second: Kind,
        side_by_side: bool,
    },
}

#[derive(Clone, Copy)]
struct Bottom {
    content: BottomContent,
    extent: f32,
    min: f32,
    max: f32,
}

impl Bottom {
    fn handle_key(self) -> &'static str {
        let primary = match self.content {
            BottomContent::Single(kind) | BottomContent::Dual { first: kind, .. } => kind,
        };
        if primary == Kind::Terminal {
            "workbench-resize"
        } else {
            "reader-resize"
        }
    }
}

#[derive(Default)]
pub struct Layout {
    maximized: Option<Kind>,
    right: Option<Split>,
    bottom: Option<Bottom>,
    pub compact: bool,
}
impl Layout {
    pub fn new(s: &State, (width, height): (f32, f32)) -> Self {
        let mut layout = Self::default();
        let Some(panel) = s.workbench.panels.get(&s.sessions.active) else {
            return layout;
        };
        let prefs = &s.prefs.workbench;
        let both = panel.term.open && panel.files.open;
        layout.compact = both && width - 18. - crate::sidebar::width(s) < SIDE_SPLIT_MIN_WIDTH;
        let available = width
            - 18.
            - if s.sidebar && !layout.compact {
                crate::sidebar::width(s)
            } else {
                0.
            };
        let vertical = (height - crate::ui::TITLEBAR_HEIGHT - 18.).max(0.);
        let mut bottom_kinds = Vec::with_capacity(2);
        for (kind, group) in [(Kind::Terminal, &panel.term), (Kind::File, &panel.files)] {
            if !group.open {
                continue;
            }
            if group.maximized {
                layout.maximized = Some(kind);
                return layout;
            }
            let right = prefs.right == (kind == Kind::Terminal);
            if right && available >= SIDE_SPLIT_MIN_WIDTH {
                let max = (available - 470.).min(available * 0.58);
                layout.right = Some(Split {
                    kind,
                    extent: prefs.width.clamp(350., max),
                    min: 350.,
                    max,
                });
            } else {
                bottom_kinds.push(kind);
            }
        }
        match bottom_kinds.as_slice() {
            [kind] => {
                let max = (vertical - 290.).max(165.);
                layout.bottom = Some(Bottom {
                    content: BottomContent::Single(*kind),
                    extent: prefs.height.clamp(165., max),
                    min: 165.,
                    max,
                });
            }
            [_, _] => {
                let (first, second) = if prefs.right {
                    (Kind::File, Kind::Terminal)
                } else {
                    (Kind::Terminal, Kind::File)
                };
                let side_by_side = available >= DUAL_BOTTOM_SIDE_BY_SIDE_MIN_WIDTH;
                let (min, max) = if side_by_side {
                    (165., (vertical - 290.).max(165.))
                } else {
                    let min = (220. + DIVIDER).min((vertical * 0.55).max(165.));
                    (min, (vertical - 180.).max(min))
                };
                layout.bottom = Some(Bottom {
                    content: BottomContent::Dual {
                        first,
                        second,
                        side_by_side,
                    },
                    extent: prefs.height.clamp(min, max),
                    min,
                    max,
                });
            }
            _ => {}
        }
        layout
    }
    pub fn occupied(&self) -> (f32, f32) {
        (
            self.right.map_or(0., |split| split.extent + DIVIDER),
            self.bottom.map_or(0., |bottom| bottom.extent + DIVIDER),
        )
    }
    #[cfg(test)]
    pub(super) fn visible_kinds(&self) -> Vec<Kind> {
        if let Some(kind) = self.maximized {
            return vec![kind];
        }
        let mut kinds = Vec::new();
        if let Some(bottom) = self.bottom {
            match bottom.content {
                BottomContent::Single(kind) => kinds.push(kind),
                BottomContent::Dual { first, second, .. } => {
                    kinds.push(first);
                    kinds.push(second);
                }
            }
        }
        if let Some(split) = self.right {
            kinds.push(split.kind);
        }
        kinds
    }
    #[cfg(test)]
    pub(super) fn bottom_side_by_side(&self) -> Option<bool> {
        match self.bottom?.content {
            BottomContent::Dual { side_by_side, .. } => Some(side_by_side),
            BottomContent::Single(_) => None,
        }
    }
    pub fn build(self, s: &State, scale: f32, conversation: impl FnOnce() -> El) -> El {
        let content = |kind| match kind {
            Kind::Terminal => view::view(s, scale),
            Kind::File => reader::view(s, scale),
        };
        if let Some(kind) = self.maximized {
            return content(kind).grow(1.).h_full();
        }
        let mut body = conversation().min_h(0.);
        if let Some(bottom) = self.bottom {
            let panel = match bottom.content {
                BottomContent::Single(kind) => content(kind).w_full().h(bottom.extent),
                BottomContent::Dual {
                    first,
                    second,
                    side_by_side: true,
                } => row()
                    .key("workspace-bottom-dual")
                    .w_full()
                    .h(bottom.extent)
                    .min_w(0.)
                    .min_h(0.)
                    .gap(DIVIDER)
                    .child(content(first).grow(1.).shrink().min_w(0.).h_full())
                    .child(content(second).grow(1.).shrink().min_w(0.).h_full()),
                BottomContent::Dual {
                    first,
                    second,
                    side_by_side: false,
                } => col()
                    .key("workspace-bottom-stack")
                    .w_full()
                    .h(bottom.extent)
                    .min_w(0.)
                    .min_h(0.)
                    .gap(DIVIDER)
                    .child(content(first).w_full().grow(1.).shrink().min_h(0.))
                    .child(content(second).w_full().grow(1.).shrink().min_h(0.)),
            };
            body = col()
                .key("workspace-split")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .min_h(0.)
                .h_full()
                .child(body)
                .child(resize_handle(
                    bottom.handle_key(),
                    false,
                    bottom.extent,
                    bottom.min,
                    bottom.max,
                ))
                .child(panel);
        }
        if let Some(split) = self.right {
            body = row()
                .key("workspace-side")
                .h_full()
                .min_w(0.)
                .grow(1.)
                .shrink()
                .min_h(0.)
                .child(body)
                .child(split.handle(true))
                .child(content(split.kind).w(split.extent).h_full());
        }
        body
    }
}
impl Split {
    fn handle(self, right: bool) -> El {
        let key = if self.kind == Kind::Terminal {
            "workbench-resize"
        } else {
            "reader-resize"
        };
        resize_handle(key, right, self.extent, self.min, self.max)
    }
}

fn resize_handle(key: &'static str, right: bool, extent: f32, min: f32, max: f32) -> El {
    let handle = el()
        .key(key)
        .radius(3.)
        .hover_fill(Color::WHITE.alpha(0.22))
        .on_drag(move |s: &mut State, d, _| {
            let prefs = &mut s.prefs.workbench;
            let pref = if right {
                &mut prefs.width
            } else {
                &mut prefs.height
            };
            if d.phase == Phase::Down {
                d.data = extent;
                d.data_xy[0] = *pref;
            }
            *pref = if d.cancelled() {
                d.data_xy[0]
            } else {
                (d.data - if right { d.dx } else { d.dy }).clamp(min, max)
            };
            if d.phase == Phase::Up && *pref != d.data_xy[0] {
                s.save_prefs();
            }
        });
    if right {
        handle.w(DIVIDER).h_full().cursor(Cursor::ResizeColumn)
    } else {
        handle.h(DIVIDER).w_full().cursor(Cursor::ResizeRow)
    }
}
