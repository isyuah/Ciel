use super::*;

fn file_icon(address: &str) -> Option<rune::InlineIcon> {
    let symbol = if thread_id(address).is_some() {
        &ic::NEW_SESSION
    } else if let Ok(url) = Url::parse(address)
        && matches!(url.scheme(), "http" | "https")
    {
        match url.host_str() {
            Some("github.com" | "www.github.com") => &ic::GITHUB,
            _ if matches!(
                Attachment::from(PathBuf::from(url.path())),
                Attachment::Image(_)
            ) =>
            {
                &ic::OUTLINE_PHOTO
            }
            _ => &ic::GLOBE,
        }
    } else {
        let decoded = percent_decode_str(split_location(address).0)
            .decode_utf8()
            .ok()?;
        local_icon(Path::new(decoded.as_ref()))?
    };
    Some(rune::InlineIcon::glyph(symbol).size(14.).gap(4.))
}

fn local_icon(path: &Path) -> Option<&'static rune::Icon> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let symbol = match Attachment::from(path.to_owned()) {
        Attachment::Image(_) => &ic::OUTLINE_PHOTO,
        Attachment::Audio(_) => &ic::OUTLINE_WAVE_AUDIO,
        _ if crate::wallpaper::VIDEOS.contains(&ext.as_str())
            || matches!(ext.as_str(), "mkv" | "avi" | "webm") =>
        {
            &ic::OUTLINE_VIDEO
        }
        _ => match ext.as_str() {
            "zip" | "rar" | "7z" | "tar" | "gz" => &ic::ARCHIVE,
            "rs" | "py" | "ts" | "tsx" | "js" | "jsx" | "cpp" | "h" | "go" | "css" | "json"
            | "toml" | "yaml" | "yml" => &ic::CODE,
            "md" | "txt" | "pdf" | "csv" | "doc" | "docx" | "xlsx" | "pptx" => &ic::FILE_DOCUMENT,
            _ => return None,
        },
    };
    Some(symbol)
}

// Bind relative links to their original turn before passing them to the shared
// preview, context menu and open handlers, all of which accept absolute URLs.
fn scoped_address<'a>(s: &State, index: usize, address: &'a str) -> std::borrow::Cow<'a, str> {
    let chat = s.current();
    let project = chat.item_directory(index);
    if project != chat.workspace.project
        && let Ok(Target::Local(path)) = Target::resolve(address, project)
        && let Ok(url) = Url::from_file_path(path)
    {
        let raw = address.trim();
        let suffix = &raw[split_location(raw).0.len()..];
        return format!("{url}{suffix}").into();
    }
    address.into()
}

pub fn wire(markdown: Markdown, s: &State, index: usize) -> Markdown {
    let cache = s.cache.as_ref().unwrap().clone();
    let project = s.current().item_directory(index).to_owned();
    let chat = s.sessions.active;
    let generation = s.current().history.generation();
    let images = s.inline_images.clone();
    let side = images.side();
    markdown
        .link_mark(file_icon)
        .link_mark_key(())
        .link_menu(false)
        .on_link_tx(move |s: &mut State, address, tx| {
            open(s, &scoped_address(s, index, address), tx)
        })
        .on_link_hover(move |s: &mut State, address, rect, tx| {
            let path = address.map(|a| scoped_address(s, index, a));
            link_preview::hover(s, path.as_deref(), rect, tx)
        })
        .on_link_secondary(move |s: &mut State, address, press, tx| {
            LinkMenu::show(s, &scoped_address(s, index, address), press, tx)
        })
        .image_fallback(move |src, alt| {
            let title = if alt.is_empty() { src } else { alt };
            let element = match Target::resolve(src, &project) {
                Ok(Target::Local(path)) => {
                    let image = images.request(
                        chat,
                        generation,
                        index,
                        InlineSource::Local(path.clone()),
                        side,
                        || cache.file_resized(&path, [side as f32; 2], 1., rune::SurfaceFit::Fit),
                    );
                    let Some(image) = image else {
                        return Some(el().w_full().h(40.));
                    };
                    if let Some([w, h]) = image.intrinsic_size() {
                        el().pixels(image.pixels())
                            .w_full()
                            .max_w(w)
                            .aspect_ratio(w / h)
                            .radius(10.)
                            .cursor(Cursor::ZoomIn)
                    } else if image.error().is_some() {
                        return Some(crate::media::broken(&path, image).w_full().h(98.));
                    } else {
                        el().w_full()
                            .h(40.)
                            .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                    }
                }
                _ => ui::action(&ic::OPEN_FILE, title, false),
            };
            let address = match Target::resolve(src, &project) {
                Ok(Target::Local(path)) => path.to_string_lossy().into_owned(),
                _ => src.to_owned(),
            };
            let context = address.clone();
            Some(
                element
                    .role("button")
                    .focusable(true)
                    .label(title)
                    .on_press(move |s: &mut State, tx: &mut Tx| open(s, &address, tx))
                    .on_secondary_press(move |s: &mut State, p, tx| {
                        LinkMenu::show(s, &context, p, tx)
                    }),
            )
        })
}
