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

#[derive(Clone, Copy)]
pub enum Layout {
    Hidden,
    Maximized,
    Split {
        right: bool,
        extent: f32,
        min: f32,
        max: f32,
    },
}
const DIVIDER: f32 = 6.;
impl Layout {
    pub fn new(s: &State, (width, height): (f32, f32)) -> Self {
        let Some(panel) = s.workbench.panel(s.sessions.active) else {
            return Self::Hidden;
        };
        if panel.maximized {
            return Self::Maximized;
        }
        let prefs = &s.prefs.workbench;
        let available = width
            - 18.
            - if s.sidebar {
                crate::sidebar::width(s)
            } else {
                0.
            };
        let right = prefs.right && available >= 900.;
        let (min, max, wanted) = if right {
            (350., available - 550., prefs.width)
        } else {
            (
                165.,
                (height - crate::ui::TITLEBAR_HEIGHT - 310.).max(165.),
                prefs.height,
            )
        };
        Self::Split {
            right,
            extent: wanted.clamp(min, max),
            min,
            max,
        }
    }
    pub fn occupied(self) -> (f32, f32) {
        match self {
            Self::Split {
                right: true,
                extent,
                ..
            } => (extent + DIVIDER, 0.),
            Self::Split { extent, .. } => (0., extent + DIVIDER),
            _ => (0., 0.),
        }
    }
    pub fn build(self, s: &State, scale: f32, conversation: impl FnOnce() -> El) -> El {
        let Self::Split {
            right,
            extent,
            min,
            max,
        } = self
        else {
            if matches!(self, Self::Hidden) {
                return conversation();
            }
            return view(s, scale).grow(1.).min_w(0.).h_full();
        };
        let handle = el()
            .key("workbench-resize")
            .radius(3.)
            .hover_fill(Color::WHITE.alpha(0.22))
            .on_drag(move |s: &mut State, d, _| {
                let pref = if right {
                    &mut s.prefs.workbench.width
                } else {
                    &mut s.prefs.workbench.height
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
        let panel = view(s, scale);
        let (container, handle, panel) = if right {
            (
                row(),
                handle.w(DIVIDER).h_full().cursor(Cursor::ResizeColumn),
                panel.w(extent).h_full(),
            )
        } else {
            (
                col(),
                handle.h(DIVIDER).w_full().cursor(Cursor::ResizeRow),
                panel.h(extent).w_full(),
            )
        };
        container
            .key("workspace-split")
            .grow(1.)
            .shrink()
            .min_w(0.)
            .min_h(0.)
            .h_full()
            .child(conversation().min_h(0.))
            .child(handle)
            .child(panel)
    }
}
