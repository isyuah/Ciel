use super::*;
use rune::{Color, Cursor, El, Phase, col, el, row};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub right: bool,
    width: f32,
    height: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            right: false,
            width: 460.,
            height: 288.,
        }
    }
}

use super::tabs::Kind;

const DIVIDER: f32 = 6.;
#[derive(Clone, Copy)]
struct Split {
    kind: Kind,
    extent: f32,
    min: f32,
    max: f32,
}

#[derive(Default)]
pub struct Layout {
    maximized: Option<Kind>,
    right: Option<Split>,
    bottom: Option<Split>,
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
        layout.compact = both && width - 18. - crate::sidebar::width(s) < 820.;
        let available = width
            - 18.
            - if s.sidebar && !layout.compact {
                crate::sidebar::width(s)
            } else {
                0.
            };
        let vertical = (height - crate::ui::TITLEBAR_HEIGHT - 18.).max(0.);
        for (kind, group) in [(Kind::Terminal, &panel.term), (Kind::File, &panel.files)] {
            if !group.open {
                continue;
            }
            if group.maximized {
                layout.maximized = Some(kind);
                return layout;
            }
            let right = prefs.right == (kind == Kind::Terminal);
            if right && available >= 820. {
                let max = (available - 470.).min(available * 0.58);
                layout.right = Some(Split {
                    kind,
                    extent: prefs.width.clamp(350., max),
                    min: 350.,
                    max,
                });
            } else {
                let max = (vertical - 290.).max(165.);
                layout.bottom = Some(Split {
                    kind,
                    extent: prefs.height.clamp(165., max),
                    min: 165.,
                    max,
                });
            }
        }
        layout
    }
    pub fn occupied(&self) -> (f32, f32) {
        let extent = |split: Split| split.extent + DIVIDER;
        (
            self.right.map_or(0., extent),
            self.bottom.map_or(0., extent),
        )
    }
    pub fn build(self, s: &State, scale: f32, conversation: impl FnOnce() -> El) -> El {
        let content = |kind| match kind {
            Kind::Terminal => view::view(s, scale),
            Kind::File => reader::view(s),
        };
        if let Some(kind) = self.maximized {
            return content(kind).grow(1.).h_full();
        }
        let mut body = conversation().min_h(0.);
        if let Some(split) = self.bottom {
            body = col()
                .key("workspace-split")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .min_h(0.)
                .h_full()
                .child(body)
                .child(split.handle(false))
                .child(content(split.kind).w_full().h(split.extent));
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
                    d.data = self.extent;
                    d.data_xy[0] = *pref;
                }
                *pref = if d.cancelled() {
                    d.data_xy[0]
                } else {
                    (d.data - if right { d.dx } else { d.dy }).clamp(self.min, self.max)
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
}
