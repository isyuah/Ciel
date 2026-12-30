use super::*;

#[derive(PartialEq, Eq, Hash)]
struct ImageRow {
    chat: ChatId,
    generation: u64,
    index: usize,
}

#[derive(PartialEq, Eq, Hash)]
struct ImageRequest {
    row: ImageRow,
    source: InlineSource,
    side: u32,
}

#[derive(PartialEq, Eq, Hash)]
pub enum InlineSource {
    Local(PathBuf),
    Gallery(String),
}

const IMAGE_BUDGET: usize = 16 * 1024 * 1024;

impl ImageRequest {
    fn reservation(&self) -> usize {
        // RGBA and mip levels, rounded up.
        6 * (self.side as usize).pow(2)
    }
}

#[derive(Default, Clone)]
pub struct InlineImages {
    pending: Rc<RefCell<HashMap<ImageRequest, rune::Image>>>,
    waiting: Rc<RefCell<std::collections::HashSet<ImageRow>>>,
    side: std::cell::Cell<u32>,
}

impl InlineImages {
    pub fn set_width(&self, width_px: f32) {
        self.side
            .set(((width_px / 128.).ceil() * 128.).clamp(128., 1664.) as u32);
    }
    pub fn side(&self) -> u32 {
        self.side.get()
    }
    pub fn request(
        &self,
        chat: ChatId,
        generation: u64,
        index: usize,
        source: InlineSource,
        side: u32,
        load: impl FnOnce() -> rune::Image,
    ) -> Option<rune::Image> {
        let request = ImageRequest {
            row: ImageRow {
                chat,
                generation,
                index,
            },
            source,
            side,
        };
        let mut pending = self.pending.borrow_mut();
        if let Some(image) = pending.get(&request) {
            return Some(image.clone());
        }
        let reserved: usize = pending.keys().map(ImageRequest::reservation).sum();
        if pending.len() >= 2 || reserved + request.reservation() > IMAGE_BUDGET {
            self.waiting.borrow_mut().insert(request.row);
            return None;
        }
        let image = load();
        if !image_settled(&image) {
            pending.insert(request, image.clone());
        }
        Some(image)
    }

    pub fn poll(&self, chats: &mut crate::sessions::Sessions) -> bool {
        let active = chats.active;
        let mut pending = self.pending.borrow_mut();
        let before = pending.len();
        let mut changed = false;
        pending.retain(|request, image| {
            let row = &request.row;
            let h = &mut chats[row.chat].history;
            if h.generation() != row.generation {
                return false;
            }
            if row.chat == active && !image_settled(image) {
                return true;
            }
            h.invalidate(row.index);
            changed = true;
            false
        });
        // Only mounted rows retry. Offscreen messages retain no queued image handles.
        if pending.len() < before {
            for ImageRow {
                chat,
                generation,
                index,
            } in self.waiting.borrow_mut().drain()
            {
                let h = &mut chats[chat].history;
                if h.generation() == generation {
                    h.invalidate(index);
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests;
