use super::*;
use serde::{Deserialize, Serialize};

mod raster;
pub(super) use raster::INK;

pub struct Annotated {
    pub name: String,
    pub drawing: Drawing,
    pub original: Arc<[u8]>,
    pub output: Arc<[u8]>,
}

pub type Point = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    pub fn between(a: Point, b: Point) -> Option<Self> {
        let [x, y] = [a[0].min(b[0]), a[1].min(b[1])].map(|n| n.round() as u32);
        let width = a[0].max(b[0]).round() as u32 - x;
        let height = a[1].max(b[1]).round() as u32 - y;
        (width > 0 && height > 0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Edit {
    Crop(Option<Region>),
    Stroke { points: Vec<Point>, width: f32 },
    Text { at: Point, size: f32, body: String },
    Erase(usize),
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Drawing {
    pub edits: Vec<Edit>,
    pub include_original: bool,
}

impl Drawing {
    pub fn region(&self) -> Option<Region> {
        self.edits
            .iter()
            .rev()
            .find_map(|edit| match edit {
                Edit::Crop(region) => Some(*region),
                _ => None,
            })
            .flatten()
    }
    pub fn modified(&self) -> bool {
        self.region().is_some() || self.layers().next().is_some()
    }
    pub fn layers(&self) -> impl DoubleEndedIterator<Item = (usize, &Edit)> {
        let erased = self
            .edits
            .iter()
            .filter_map(|edit| match edit {
                Edit::Erase(index) => Some(*index),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        self.edits.iter().enumerate().filter(move |(index, edit)| {
            matches!(edit, Edit::Stroke { .. } | Edit::Text { .. }) && !erased.contains(index)
        })
    }
    pub fn with_original(&self) -> bool {
        self.include_original && self.region().is_some()
    }
}

impl Annotated {
    // The source stays in the editable draft unless the user opted into a second image.
    pub fn extra_image(&self) -> Option<Attachment> {
        self.drawing.with_original().then(|| Attachment::Clipboard {
            name: self.name.clone(),
            bytes: self.original.clone(),
        })
    }
}
