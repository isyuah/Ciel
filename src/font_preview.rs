//! Only the current picker viewport owns preview images. DirectWrite faces stay on
//! the worker so browsing a font never registers it in the chat's text system.
use rune::text::{SystemFontFamily, SystemFontStyle, SystemTextEngine};
use rune::{El, Image, ImageCache, SurfaceFit, Waker, el};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};

const WIDTH: usize = 256;
const HEIGHT: usize = 56;
const SAMPLE: &str = "Aa 0123 中文";
pub const TERMINAL_ICONS: [char; 3] = ['\u{f07b}', '\u{e0a0}', '\u{f120}'];

type Name = &'static str;
type Queue = Arc<Mutex<Vec<Name>>>;

pub struct Previews {
    catalog: mpsc::Receiver<&'static [rune::text::InstalledFamily]>,
    images: HashMap<Name, Image>,
    visible: Vec<Name>,
    queue: Queue,
    notify: mpsc::SyncSender<()>,
    results: mpsc::Receiver<(Name, Vec<u8>)>,
}

impl Previews {
    pub fn open(wake: Waker, terminal: bool) -> std::io::Result<Self> {
        let (publish, catalog) = mpsc::sync_channel(1);
        let (notify, work) = mpsc::sync_channel(1);
        let (send, results) = mpsc::sync_channel(8);
        let queue = Queue::default();
        let pending = queue.clone();
        std::thread::Builder::new()
            .name("font-preview".into())
            .spawn(move || {
                crate::crash::register_thread();
                if publish.send(rune::text::installed_families()).is_err() {
                    return;
                }
                wake();
                let Some(mut engine) = SystemTextEngine::new() else {
                    return;
                };
                let [folder, branch, prompt] = TERMINAL_ICONS;
                let terminal_sample = format!("Aa 01 {folder} {branch} {prompt}");
                while work.recv().is_ok() {
                    loop {
                        let Some(name) = pending.lock().unwrap().pop() else {
                            break;
                        };
                        let sample = if terminal
                            && rune::text::family_coverage(name, &TERMINAL_ICONS)
                                == Some(TERMINAL_ICONS.len())
                        {
                            &terminal_sample
                        } else {
                            SAMPLE
                        };
                        if let Some(pixels) = raster(&mut engine, name, sample) {
                            if send.send((name, pixels)).is_err() {
                                return;
                            }
                            wake();
                        }
                    }
                    engine.clear_cache();
                }
            })?;
        Ok(Self {
            catalog,
            images: HashMap::new(),
            visible: Vec::new(),
            queue,
            notify,
            results,
        })
    }

    pub fn poll_catalog(&self) -> Option<&'static [rune::text::InstalledFamily]> {
        self.catalog.try_recv().ok()
    }

    pub fn show(&mut self, names: &[Name]) {
        if names == self.visible {
            return;
        }
        self.visible = names.to_vec();
        self.images.retain(|name, _| names.contains(name));
        *self.queue.lock().unwrap() = names
            .iter()
            .rev()
            .copied()
            .filter(|name| !self.images.contains_key(name))
            .collect();
        // A pending notification already covers every subsequent replacement.
        let _ = self.notify.try_send(());
    }

    pub fn poll(&mut self, cache: &ImageCache) -> bool {
        let mut changed = false;
        for (name, bytes) in self.results.try_iter() {
            if self.visible.contains(&name) {
                self.images
                    .insert(name, cache.rgba(WIDTH as u32, HEIGHT as u32, bytes));
                changed = true;
            }
        }
        changed
    }

    pub fn sample(&self, name: Name) -> El {
        let area = el().size(WIDTH as f32 / 2., HEIGHT as f32 / 2.);
        match self.images.get(name) {
            Some(image) => area.pixels_fit(image.pixels(), SurfaceFit::Fit),
            None => area.child(crate::ui::label(SAMPLE, 16., 400.)),
        }
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.queue.lock().unwrap().clear();
    }
}

fn raster(engine: &mut SystemTextEngine, name: Name, sample: &str) -> Option<Vec<u8>> {
    let style = SystemFontStyle::new(32.).with_family(SystemFontFamily::Named(name));
    let line = engine.shape_line(sample, style)?;
    let mut pixels = vec![0; WIDTH * HEIGHT * 4];
    let left = (WIDTH as f32 - line.width).max(0.);
    let top = (HEIGHT as f32 - line.line_height) / 2.;
    for glyph in &line.glyphs {
        let mask = engine.rasterize_placement(glyph, style.size_px)?;
        let x = (left + glyph.x).round() as i32 + mask.left;
        let y = (top + glyph.y).round() as i32 - mask.top;
        for (i, alpha) in mask.pixels.iter().copied().enumerate() {
            let col = (x + (i as u32 % mask.width) as i32) as usize;
            let row = (y + (i as u32 / mask.width) as i32) as usize;
            if col < WIDTH && row < HEIGHT {
                let offset = (row * WIDTH + col) * 4;
                let alpha = alpha.max(pixels[offset + 3]);
                pixels[offset..offset + 4].copy_from_slice(&[255, 255, 255, alpha]);
            }
        }
    }
    Some(pixels)
}

#[cfg(all(test, windows))]
#[test]
fn preview_is_rasterized_and_released_when_the_font_leaves_the_viewport() {
    let (wake, ready) = mpsc::channel();
    let mut previews = Previews::open(
        Arc::new(move || {
            let _ = wake.send(());
        }),
        false,
    )
    .unwrap();
    let cache = ImageCache::new(Arc::new(|| {}));
    let font = "Microsoft YaHei UI";
    previews.show(&[font]);
    while !previews.poll(&cache) {
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }
    let image = &previews.images[font];
    image.wait().unwrap();
    let (_, _, pixels) = image.pixels().to_rgba().unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    previews.show(&[]);
    assert!(previews.images.is_empty());
}
