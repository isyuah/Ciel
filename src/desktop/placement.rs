use rune::WindowPlacement;
use serde::{Deserialize, Serialize};

// The normal frame is the only frame worth persisting. On Windows it may
// change even while maximized, e.g. after Win+Shift+Arrow moves the window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Frame {
    position: (i32, i32),
    size: (u32, u32),
    scale: f64,
    maximized: bool,
}

impl Frame {
    pub(super) fn capture(p: WindowPlacement, previous: Option<Self>) -> Option<Self> {
        if p.minimized || p.full_screen {
            return previous;
        }
        let (position, size) = if p.maximized {
            match (p.restore, previous) {
                (Some(rect), _) => rect,
                (None, Some(frame)) => {
                    return Some(Self {
                        maximized: true,
                        ..frame
                    });
                }
                (None, None) => (p.position, p.content_size),
            }
        } else {
            (p.position, p.content_size)
        };
        let frame = Self {
            position,
            size,
            scale: p.scale,
            maximized: p.maximized,
        };
        frame.placement().map(|_| frame).or(previous)
    }

    pub(super) fn placement(self) -> Option<WindowPlacement> {
        let (width, height) = self.size;
        if !(0.25..=16.).contains(&self.scale)
            || !(1..=65535).contains(&width)
            || !(1..=65535).contains(&height)
        {
            return None;
        }
        // Negative coordinates are valid. Rune checks the title strip against
        // the connected displays at creation, including mixed-DPI desktops.
        Some(WindowPlacement {
            position: self.position,
            content_position: self.position,
            content_size: self.size,
            scale: self.scale,
            maximized: self.maximized,
            ..WindowPlacement::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximize_and_minimize_preserve_the_normal_frame_on_a_secondary_display() {
        let mut p = WindowPlacement {
            position: (-1800, 120),
            content_size: (1340, 840),
            scale: 1.25,
            ..Default::default()
        };
        let normal = Frame::capture(p, None);
        p.maximized = true;
        p.position = (-1920, 0);
        p.content_size = (1920, 1080);
        let max = Frame::capture(p, normal).unwrap();
        assert_eq!(max.position, (-1800, 120));
        assert!(max.maximized);
        p.restore = Some(((260, 55), (1500, 900)));
        let moved = Frame::capture(p, Some(max));
        p.minimized = true;
        p.position = (-32000, -32000);
        p.maximized = false;
        let saved = serde_json::to_value(Frame::capture(p, moved)).unwrap();
        let restored: Frame = serde_json::from_value(saved).unwrap();
        let placement = restored.placement().unwrap();
        assert_eq!(placement.position, (260, 55));
        assert_eq!(placement.content_size, (1500, 900));
        assert!(placement.maximized && !placement.minimized);
    }

    #[test]
    fn invalid_geometry_does_not_replace_the_last_usable_frame() {
        let frame = Frame {
            position: (10, 20),
            size: (920, 710),
            scale: 1.,
            maximized: false,
        };
        assert_eq!(
            Frame::capture(WindowPlacement::default(), Some(frame)),
            Some(frame)
        );
        assert!(Frame { scale: 0., ..frame }.placement().is_none());
        assert!(
            Frame {
                size: (u32::MAX, 900),
                ..frame
            }
            .placement()
            .is_none()
        );
    }
}
