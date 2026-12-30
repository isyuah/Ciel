use crate::{State, attachments::Viewer, items::UserPart, ui, ui::*};
use rune::{Color, Cursor, El, Image, ImageCache, SurfaceFit, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::path::Path;

// A placeholder, a previous zoom level or a disabled menu has no pixel subscription
// to the new image. Invalidate that view once when the cache wakes us.
pub struct ImageLoad {
    pub handle: Image,
    pending: bool,
}

pub fn image_settled(image: &Image) -> bool {
    image.is_ready() || image.error().is_some()
}

impl ImageLoad {
    pub fn new(handle: Image) -> Self {
        Self {
            pending: !image_settled(&handle),
            handle,
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.pending && image_settled(&self.handle) {
            self.pending = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
pub fn deferred_image(path: &'static str) -> (State, Image, impl FnOnce()) {
    // Hold the worker until the first frame has actually shown the loading state.
    let cache = ImageCache::new(std::sync::Arc::new(|| {}));
    let (release, start) = std::sync::mpsc::channel();
    let image = cache.fetch_keyed([1; 32], move |_| {
        start.recv().unwrap();
        Ok(std::fs::read(path).unwrap().into())
    });
    let mut s = State::new();
    s.cache = Some(std::rc::Rc::new(cache));
    s.poll(0., &mut rune::Tx::default());
    (s, image, move || release.send(()).unwrap())
}

pub fn save_png(s: &mut State, name: &str, pixels: &rune::Pixels, tx: &mut rune::Tx) {
    let Ok(data) = pixels.to_png() else {
        s.toast("图片编码失败");
        return;
    };
    save(name, "png", data, tx);
}
pub fn save(name: &str, ext: &'static str, data: Vec<u8>, tx: &mut rune::Tx) {
    let mut options = rune::FileDialogOptions::new().filter("图片", &[ext]);
    options.file_name = Some(format!("{name}.{ext}"));
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => match std::fs::write(path, data) {
            Ok(()) => s.toast("已保存图片"),
            Err(e) => s.notices.report(e.to_string()),
        },
        Err(e) => s.notices.report(e.to_string()),
        Ok(None) => (),
    });
}
fn preview(part: &UserPart, cache: &ImageCache, size: f32) -> Option<Image> {
    match part {
        UserPart::Image(path) => Some(cache.file_scaled(path, size, 1.)),
        UserPart::ImageData(bytes) => Some(cache.load_scaled(bytes.clone(), size, 1.)),
        UserPart::ImageUrl(url) => Some(cache.url(url, size, 1.)),
        _ => None,
    }
}

// Copy and save need CPU pixels even after the display texture was uploaded.
pub fn export(part: &UserPart, cache: &ImageCache) -> Image {
    let limits = rune::ImageLimits::new();
    match part {
        UserPart::Image(path) => cache.file_scaled_with_limits(path, 4096., 1., limits),
        UserPart::ImageData(bytes) => {
            cache.load_scaled_with_limits(bytes.clone(), 4096., 1., limits)
        }
        UserPart::ImageUrl(url) => cache.url(url, 4096., 1.),
        _ => unreachable!("export requires an image"),
    }
}

pub fn name(part: &UserPart) -> String {
    match part {
        UserPart::Image(path) => path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        UserPart::ImageData(_) => "内嵌图片".into(),
        UserPart::ImageUrl(url) => Path::new(url.split(['?', '#']).next().unwrap_or(url))
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("远程图片")
            .to_owned(),
        _ => String::new(),
    }
}

pub fn broken(path: &Path, image: Image) -> El {
    let title = if image.is_not_found() {
        "图片文件已不存在"
    } else {
        "图片无法读取"
    };
    let file = path.to_owned();
    media_surface(col().center().gap(6.).radius(12.))
        .child(icon(&ic::OUTLINE_PHOTO, 20.).color(muted()))
        .child(label(title, 12., 520.).color(muted()))
        .child(
            label(
                path.file_name().unwrap_or_default().to_string_lossy(),
                11.,
                460.,
            )
            .truncate()
            .max_w(146.)
            .color(muted().alpha(0.8)),
        )
        .help(path.to_string_lossy().into_owned())
        .on_secondary_press(move |s: &mut State, p, _| {
            // Rune's cache is weak. Keep the failed decode alive while this tile is mounted.
            let _keep_alive = &image;
            crate::links::LinkMenu::file(s, file.clone(), p)
        })
}
fn tile(
    parts: std::rc::Rc<Vec<UserPart>>,
    index: usize,
    key: String,
    size: (f32, f32),
    s: &State,
    inline: Option<usize>,
) -> El {
    let mut picture = media_surface(
        el().size(size.0, size.1)
            .radius(12.)
            .clip_rounded(12.)
            .center(),
    );
    let cache = s.cache.as_ref().unwrap();
    let side = size.0.max(size.1) * 2.;
    let load = || preview(&parts[index], cache, side).unwrap();
    let image = if let Some(i) = inline {
        s.inline_images.request(
            s.sessions.active,
            s.current().history.generation(),
            i,
            crate::links::InlineSource::Gallery(key.clone()),
            side as u32,
            load,
        )
    } else {
        Some(load())
    };
    let mut failed = None;
    if let Some(image) = image {
        if image.error().is_some() {
            if let UserPart::Image(path) = &parts[index] {
                return broken(path, image).key(key).size(size.0, size.1);
            }
            failed = Some(image);
            picture = picture.child(
                col()
                    .center()
                    .gap(5.)
                    .child(icon(&ic::OUTLINE_PHOTO, 20.).color(muted()))
                    .child(label("图片无法读取", 11., 470.).color(muted())),
            );
        } else {
            picture = picture.child(
                el().w_full()
                    .h_full()
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            );
        }
    } else {
        picture = picture.child(icon(&ic::OUTLINE_PHOTO, 20.).color(muted()));
    }
    let alt = name(&parts[index]);
    let address = match &parts[index] {
        UserPart::Image(path) => path.to_string_lossy().into_owned(),
        UserPart::ImageUrl(url) => url.clone(),
        _ => alt.clone(),
    };
    let source = parts.clone();
    picture
        .key(key)
        .on_secondary_press(move |s: &mut State, p, tx| {
            // Failed previews have no mounted pixels to keep Rune's weak cache entry alive.
            // Keep the error with its tile so later batches can finish without retrying it.
            let _keep_alive = &failed;
            let image = export(&source[index], s.cache.as_ref().unwrap());
            crate::links::LinkMenu::image(s, address.clone(), image, p, tx);
        })
        .cursor(Cursor::ZoomIn)
        .role("button")
        .label(alt)
        .on_press(move |s: &mut State| {
            s.viewer = Some(Viewer::from_parts(parts.clone(), index));
        })
}

pub fn strip(content: El, right: bool) -> El {
    // A flexible spacer consumes only positive free space. End justification puts
    // the first card before scroll offset zero when the strip overflows.
    row()
        .w_full()
        .scroll_x()
        .scroll_x_wheel(true)
        .children(right.then(|| el().grow(1.)))
        .child(content)
}

pub enum Gallery {
    User,
    Tool,
    Inline(usize),
}
pub fn gallery(s: &State, parts: &[UserPart], key: &str, placement: Gallery) -> El {
    let parts = parts
        .iter()
        .filter(|part| {
            matches!(
                part,
                UserPart::Image(_) | UserPart::ImageData(_) | UserPart::ImageUrl(_)
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return el();
    }
    let parts = std::rc::Rc::new(parts);
    let multiple = parts.len() > 1;
    let size = if multiple { (176., 132.) } else { (550., 300.) };
    let inline = match placement {
        Gallery::Inline(i) => Some(i),
        _ => None,
    };
    let mut cards = row().gap(8.);
    for index in 0..parts.len() {
        cards = cards.child(tile(
            parts.clone(),
            index,
            format!("media-{key}-{index}"),
            size,
            s,
            inline,
        ));
    }
    strip(cards, matches!(placement, Gallery::User)).key(format!("media-{key}"))
}

pub fn parts(s: &State, parts: &[UserPart], key: &str, right: bool) -> El {
    let mut body = col().w_full().gap(6.);
    let mut list = row().gap(6.);
    let mut images = vec![];
    for (index, part) in parts.iter().enumerate() {
        let (symbol, kind, address) = match part {
            UserPart::Audio(address) => {
                list = list.child(crate::audio::card(
                    s,
                    address,
                    &format!("audio-{key}-{index}"),
                    false,
                ));
                continue;
            }
            UserPart::File(address) => (&ic::FILE_DOCUMENT, "文件", address),
            UserPart::Skill(address) => (&ic::EXTENSIONS, "Skill", address),
            _ => {
                images.push(part.clone());
                continue;
            }
        };
        let name = address.rsplit(['/', '\\']).next().unwrap_or(address);
        let tile = part_tile(format!("part-{key}-{index}"), symbol, kind, Some(name))
            .help(address.clone());
        list = list.child(crate::links::link(tile, address));
    }
    if !images.is_empty() {
        let placement = if right { Gallery::User } else { Gallery::Tool };
        body = body.child(gallery(s, &images, key, placement));
    }
    if images.len() < parts.len() {
        body = body.child(strip(list, right).key(format!("parts-{key}")));
    }
    body
}

fn part_tile(key: String, symbol: &'static rune::Icon, kind: &str, name: Option<&str>) -> El {
    col()
        .key(key)
        .size(132., 68.)
        .radius(10.)
        .fill(Color::WHITE.alpha(0.10))
        .px(9.)
        .center_y()
        .gap(4.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(rune::icon(symbol, 16.).color(ui::muted()))
                .child(ui::label(kind, 11., 560.).color(ui::muted())),
        )
        .child(
            ui::label(name.unwrap_or_default(), 12., 500.)
                .w_full()
                .shrink()
                .truncate(),
        )
}
