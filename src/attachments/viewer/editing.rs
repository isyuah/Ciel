use super::*;
use rune::{Drag, Key, KeyEvent, Phase, TextEdit};

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Tool {
    #[default]
    Pan,
    Crop,
    Pen,
    Arrow,
    Text,
    Erase,
}

pub(super) struct Caption {
    pub at: Point,
    pub size: f32,
    pub text: TextEdit,
}

#[derive(Default)]
pub(super) struct Editor {
    pub prompt: TextEdit,
    pub drawing: Drawing,
    pub tool: Tool,
    pub caption: Option<Caption>,
    pub redo: Vec<Edit>,
    pub changed: bool,
    drag: Option<Gesture>,
}

struct Gesture {
    start: Point,
    moving: Option<Region>,
    pending: Edit,
}

impl Region {
    pub(super) fn corners(self) -> [Point; 4] {
        let (x, y) = (self.x as f32, self.y as f32);
        let (right, bottom) = (x + self.width as f32, y + self.height as f32);
        [[x, y], [right, y], [right, bottom], [x, bottom]]
    }
    fn moved(mut self, start: Point, end: Point, bounds: Point) -> Self {
        self.x = (self.x as f32 + end[0] - start[0])
            .round()
            .clamp(0., bounds[0] - self.width as f32) as u32;
        self.y = (self.y as f32 + end[1] - start[1])
            .round()
            .clamp(0., bounds[1] - self.height as f32) as u32;
        self
    }
}

fn arrow(start: Point, end: Point, width: f32) -> Vec<Point> {
    let (dx, dy) = (start[0] - end[0], start[1] - end[1]);
    let length = dx.hypot(dy);
    let factor = (width * 4. / length.max(1.)).min(0.5);
    let wing = |sign: f32| {
        [
            end[0] + (dx - sign * dy) * factor,
            end[1] + (dy + sign * dx) * factor,
        ]
    };
    vec![start, end, wing(0.55), end, wing(-0.55)]
}

fn hit(edit: &Edit, [x, y]: Point, radius: f32) -> bool {
    match edit {
        Edit::Stroke { points, width } => points.windows(2).any(|pair| {
            let [ax, ay] = pair[0];
            let [bx, by] = pair[1];
            let (dx, dy) = (bx - ax, by - ay);
            let projection =
                ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(f32::EPSILON);
            let t = projection.clamp(0., 1.);
            (x - ax - t * dx).hypot(y - ay - t * dy) <= width / 2. + radius
        }),
        Edit::Text { at, size, body } => {
            let (w, h) = rune::text::measure(body, &[], rune::TextStyle::new(*size, 650.), None);
            (at[0]..=at[0] + w).contains(&x) && (at[1]..=at[1] + h).contains(&y)
        }
        Edit::Crop(_) | Edit::Erase(_) => false,
    }
}

impl Editor {
    pub fn composing(&self) -> bool {
        self.prompt.is_composing() || self.caption.as_ref().is_some_and(|c| c.text.is_composing())
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn region(&self) -> Option<Region> {
        if let Some(Gesture {
            pending: Edit::Crop(Some(region)),
            ..
        }) = &self.drag
        {
            return Some(*region);
        }
        self.drawing.region()
    }
    pub fn layers(&self) -> impl Iterator<Item = &Edit> {
        self.drawing
            .layers()
            .map(|(_, edit)| edit)
            .chain(self.drag.iter().map(|g| &g.pending))
    }
    pub fn push(&mut self, edit: Edit) {
        if matches!(edit, Edit::Crop(_)) {
            self.drawing.include_original = false;
        }
        self.drawing.edits.push(edit);
        self.redo.clear();
        self.changed = true;
    }
    pub fn commit_caption(&mut self) {
        if let Some(caption) = self.caption.take() {
            let body = caption.text.text.trim().to_owned();
            if !body.is_empty() {
                self.push(Edit::Text {
                    at: caption.at,
                    size: caption.size,
                    body,
                });
            }
        }
    }
    pub fn history(&mut self, forward: bool) {
        self.drag = None;
        self.commit_caption();
        let (from, to) = if forward {
            (&mut self.redo, &mut self.drawing.edits)
        } else {
            (&mut self.drawing.edits, &mut self.redo)
        };
        if let Some(edit) = from.pop() {
            if matches!(edit, Edit::Crop(_)) {
                self.drawing.include_original = false;
            }
            to.push(edit);
            self.changed = true;
        }
    }
    fn start(&mut self, at: Point, scale: f32, tx: &mut Tx) {
        self.commit_caption();
        let mut start = at;
        let mut moving = None;
        let pending = match self.tool {
            Tool::Pan => return,
            Tool::Erase => {
                let selected = self
                    .drawing
                    .layers()
                    .rev()
                    .find(|(_, edit)| hit(edit, at, 5. / scale));
                if let Some((index, _)) = selected {
                    self.push(Edit::Erase(index));
                }
                return;
            }
            Tool::Text => {
                self.caption = Some(Caption {
                    at,
                    size: (20. / scale).max(3.),
                    text: TextEdit::default(),
                });
                tx.focus("picture-caption", false);
                return;
            }
            Tool::Crop => {
                if let Some(region) = self.drawing.region() {
                    let corners = region.corners();
                    if let Some(i) = corners
                        .iter()
                        .position(|p| (at[0] - p[0]).hypot(at[1] - p[1]) * scale < 10.)
                    {
                        start = corners[(i + 2) % 4];
                    } else if (corners[0][0]..corners[2][0]).contains(&at[0])
                        && (corners[0][1]..corners[2][1]).contains(&at[1])
                    {
                        moving = Some(region);
                    }
                }
                Edit::Crop(None)
            }
            Tool::Pen | Tool::Arrow => Edit::Stroke {
                points: vec![at],
                width: (3.5 / scale).max(1.),
            },
        };
        self.drag = Some(Gesture {
            start,
            moving,
            pending,
        });
    }
    fn drag_to(&mut self, at: Point, bounds: Point, finish: bool) {
        let Some(gesture) = &mut self.drag else {
            return;
        };
        let start = gesture.start;
        match &mut gesture.pending {
            Edit::Crop(region) => {
                *region = if let Some(previous) = gesture.moving {
                    Some(previous.moved(start, at, bounds))
                } else {
                    Region::between(start, at)
                };
            }
            Edit::Stroke { points, width } => {
                if self.tool == Tool::Arrow {
                    *points = arrow(start, at, *width);
                } else if points.last() != Some(&at) {
                    points.push(at);
                }
            }
            Edit::Text { .. } | Edit::Erase(_) => unreachable!(),
        }
        if finish {
            let edit = self.drag.take().unwrap().pending;
            match &edit {
                Edit::Crop(region) if region.is_none() || *region == self.drawing.region() => (),
                Edit::Stroke { points, .. } if points.iter().all(|p| *p == start) => (),
                _ => self.push(edit),
            }
        }
    }
}

pub(super) fn drag(s: &mut State, d: &mut Drag, tx: &mut Tx) {
    let v = s.viewer.as_mut().unwrap();
    if v.pending.is_some() || v.editor.composing() {
        return;
    }
    if d.cancelled() {
        v.editor.drag = None;
        return;
    }
    let [x, y] = v.zoom.to_content([d.x, d.y]);
    let bounds = v.zoom.geom().content;
    let at = [x.clamp(0., bounds[0]), y.clamp(0., bounds[1])];
    if d.phase == Phase::Down {
        if at != [x, y] {
            return;
        }
        tx.focus("image-canvas", false);
        v.editor.start(at, v.zoom.scale(), tx);
    } else {
        v.editor.drag_to(at, bounds, d.phase == Phase::Up);
    }
}

impl State {
    pub(crate) fn viewer_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let v = self.viewer.as_mut().unwrap();
        if v.editor.composing() {
            return false;
        }
        if event.key == Key::Escape {
            if v.pending.take().is_some()
                || v.editor.drag.take().is_some()
                || v.editor.caption.take().is_some()
            {
                tx.focus("image-canvas", false);
            } else {
                self.close_viewer(tx);
            }
            return true;
        }
        if matches!(tx.focused(), Some("picture-prompt" | "picture-caption")) {
            return false;
        }
        if v.pending.is_none() {
            match event.key {
                Key::Left => self.next_image(false),
                Key::Right => self.next_image(true),
                Key::Command('z') => v.editor.history(event.mods.shift),
                Key::Command('y') => v.editor.history(true),
                _ => (),
            }
        }
        true
    }
}
