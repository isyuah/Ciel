use crate::ChatId;
use crate::{
    State,
    attachments::{Attachment, Viewer},
    link_preview::{self, local::split_location},
    media::{ImageLoad, image_settled},
    ui,
};
use rune::{Align, Cursor, El, PointerPress, Side, Tx, el};
use rune_kit::Markdown;
use rune_theme_opencode::icons as ic;
use rune_url::{Url, percent_decode_str};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) enum Target {
    Web(String),
    Local(PathBuf),
}

pub(crate) fn thread_id(address: &str) -> Option<&str> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let path = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let id = match scheme {
        "codex" => path
            .strip_prefix("threads/")
            .or_else(|| path.strip_prefix("thread/"))?,
        "thread" | "conversation" => path,
        _ => return None,
    };
    (!id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then_some(id)
}

impl Target {
    pub(crate) fn resolve(address: &str, project: &Path) -> Result<Self, &'static str> {
        let address = address.trim();
        let scheme = address.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
        match scheme.as_deref() {
            Some("http" | "https" | "mailto") => return Ok(Self::Web(address.to_owned())),
            Some("file") => {
                let url = Url::parse(split_location(address).0).map_err(|_| "文件链接格式无效")?;
                if url.host_str().is_some_and(|host| !host.is_empty()) {
                    return Err("仅支持本机文件链接");
                }
                let path = url.to_file_path().map_err(|_| "文件路径无效")?;
                return Ok(Self::Local(path));
            }
            _ => (),
        }
        let (path, _) = split_location(address);
        let raw = percent_decode_str(path)
            .decode_utf8()
            .map_err(|_| "文件路径编码无效")?;
        let path = raw.replace('\\', "/");
        let path = if cfg!(windows) && path.as_bytes().get(2..4) == Some(b":/") {
            path.strip_prefix('/').unwrap_or(&path)
        } else {
            &path
        };
        if path.is_empty() || path.starts_with("//") || path.contains('\0') {
            return Err("本地文件路径无效");
        }
        if let Some((prefix, rest)) = path.split_once(':')
            && !(prefix.len() == 1
                && prefix.as_bytes()[0].is_ascii_alphabetic()
                && rest.starts_with('/'))
        {
            return Err("暂不支持此类链接");
        }
        Ok(Self::Local(project.join(path)))
    }

    fn open(self, state: &mut State, tx: &mut Tx) -> Result<(), String> {
        match self {
            Self::Web(url) => tx.open_url(&url).map_err(|e| e.to_string()),
            Self::Local(path) => {
                if !path.try_exists().map_err(|e| e.to_string())? {
                    return Err(format!("找不到文件 {}", path.display()));
                }
                if let image @ Attachment::Image(_) = Attachment::from(path.clone()) {
                    state.viewer = Some(Viewer::new(&image, None));
                    return Ok(());
                }
                // Hand media and documents to the OS. Reveal scripts and executables as files.
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                match ext.as_str() {
                    "exe" | "cmd" | "bat" | "com" | "ps1" | "vbs" | "js" | "lnk" | "url"
                    | "msi" | "scr" | "sh" | "py" | "app" => tx.reveal_path(path),
                    _ => tx.open_path(path),
                }
                .map_err(|e| e.to_string())
            }
        }
    }
}

pub fn link(tile: El, target: &str) -> El {
    let address = target.to_owned();
    let context = address.clone();
    tile.focusable(true)
        .role("link")
        .label(target.to_owned())
        .hover_brightness(1.2)
        .on_press(move |s: &mut State, tx: &mut Tx| open(s, &address, tx))
        .on_secondary_press(move |s: &mut State, p, tx| LinkMenu::show(s, &context, p, tx))
}

pub fn open(s: &mut State, address: &str, tx: &mut Tx) {
    s.link_preview.dismiss();
    if let Some(thread) = thread_id(address) {
        if let Some(&id) = s.sessions.threads.get(thread) {
            s.select(id, tx);
        } else if s.rpc.ready {
            s.open_thread(thread);
        } else {
            s.toast("请先连接 Codex");
        }
        return;
    }
    let target = Target::resolve(address, &s.current().workspace.project).map_err(str::to_owned);
    if let Ok(Target::Local(path)) = &target
        && path.is_file()
        && matches!(s.prefs.editor.as_str(), "code" | "cursor" | "zed")
        && !matches!(
            Attachment::from(path.clone()),
            Attachment::Image(_) | Attachment::Audio(_)
        )
    {
        let location = split_location(address.trim())
            .1
            .map(|loc| loc.editor_suffix())
            .unwrap_or_default();
        let mut cmd = std::process::Command::new(&s.prefs.editor);
        if !location.is_empty() && s.prefs.editor != "zed" {
            cmd.arg("-g");
        }
        if let Err(error) = cmd.arg(format!("{}{location}", path.display())).spawn() {
            s.notices.report(format!("无法启动编辑器，{error}"));
        }
        return;
    }
    if let Err(error) = target.and_then(|t| t.open(s, tx)) {
        s.notices.report(error);
    }
}

pub struct LinkMenu {
    point: [f32; 2],
    address: String,
    path: Option<PathBuf>,
    selection: Option<String>,
    audio: bool,
    image: Option<ImageLoad>,
}
fn quote(s: &mut State, tx: &mut Tx) {
    let selection = s.link_menu.take().unwrap().selection.unwrap();
    s.sessions.current_mut().input.draft.quotes.push(selection);
    s.save_draft(s.sessions.active);
    crate::composer::focus_prompt(s, tx);
}
impl LinkMenu {
    pub fn poll(&mut self) -> bool {
        self.image.as_mut().is_some_and(ImageLoad::poll)
    }
    pub fn file(s: &mut State, path: PathBuf, press: PointerPress) {
        s.link_preview.dismiss();
        s.tip = None;
        s.menu = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address: String::new(),
            path: Some(path),
            image: None,
            selection: None,
            audio: false,
        });
    }
    pub fn selection(s: &mut State, press: PointerPress, tx: &mut Tx) {
        let Some(text) = tx
            .text_selection()
            .map(|v| v.text().to_owned())
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        s.menu = None;
        s.link_preview.dismiss();
        s.tip = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address: String::new(),
            path: None,
            image: None,
            selection: Some(text),
            audio: false,
        });
    }
    pub fn audio(s: &mut State, address: &str, p: PointerPress, tx: &mut Tx) {
        Self::show(s, address, p, tx);
        let menu = s.link_menu.as_mut().unwrap();
        menu.audio = true;
        menu.path = crate::audio::path(address);
    }
    pub fn image(
        s: &mut State,
        address: String,
        image: rune::Image,
        press: PointerPress,
        tx: &mut Tx,
    ) {
        let path = Path::new(&address)
            .is_absolute()
            .then(|| PathBuf::from(&address));
        Self::open_menu(s, address, path, Some(image), press, tx);
    }
    pub fn show(s: &mut State, address: &str, press: PointerPress, tx: &mut Tx) {
        let path = match Target::resolve(address, &s.current().workspace.project) {
            Ok(Target::Local(path)) => Some(path),
            _ => None,
        };
        let image = path
            .as_ref()
            .filter(|p| matches!(Attachment::from((*p).clone()), Attachment::Image(_)))
            .map(|p| {
                s.cache.as_ref().unwrap().file_scaled_with_limits(
                    p,
                    4096.,
                    1.,
                    rune::ImageLimits::new(),
                )
            });
        Self::open_menu(s, address.to_owned(), path, image, press, tx);
    }
    fn open_menu(
        s: &mut State,
        address: String,
        path: Option<PathBuf>,
        image: Option<rune::Image>,
        press: PointerPress,
        tx: &mut Tx,
    ) {
        s.menu = None;
        s.link_preview.dismiss();
        s.tip = None;
        s.link_menu = Some(Self {
            point: [press.x, press.y],
            address,
            audio: false,
            image: image.map(ImageLoad::new),
            path,
            selection: tx
                .text_selection()
                .map(|selected| selected.text().to_owned())
                .filter(|v| !v.is_empty()),
        });
    }

    pub fn view(&self, s: &State) -> El {
        let [x, y] = self.point;
        let (label, copy) = match &self.path {
            Some(path) if matches!(Attachment::from(path.clone()), Attachment::Image(_)) => {
                ("预览图片", "复制路径")
            }
            Some(_) => ("打开文件", "复制路径"),
            None if self.image.is_some() => ("预览图片", "复制名称或链接"),
            None if thread_id(&self.address).is_some() => ("跳转到会话", "复制会话链接"),
            None => ("打开链接", "复制链接"),
        };
        let mut panel = ui::floating_panel()
            .key("link-menu")
            .w(if self.audio { 218. } else { 190. })
            .scroll(rune::ScrollSpec::default())
            .padding(6.)
            .gap(2.)
            .hit()
            .anchored_rect_fit([x, y, 0., 0.], Side::Bottom, Align::Start, 3.);
        if self.audio {
            panel = crate::audio::menu(s, panel, &self.address);
        } else if self.address.is_empty() && self.path.is_some() {
            panel = panel.child(
                ui::action(&ic::COPY, "复制路径", false)
                    .key("copy-path")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let path = s.link_menu.take().unwrap().path.unwrap();
                        tx.copy(path.to_string_lossy().into_owned());
                    }),
            );
        } else if !self.address.is_empty() {
            panel = panel
                .child(
                    ui::action(&ic::OPEN_FILE, label, false)
                        .key("open-link")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = s.link_menu.take().unwrap();
                            if let Some(load) = menu.image {
                                s.viewer = Some(Viewer::image(menu.address, load.handle));
                            } else {
                                open(s, &menu.address, tx);
                            }
                        }),
                )
                .child(
                    ui::action(&ic::COPY, copy, false)
                        .key("copy-link")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = s.link_menu.take().unwrap();
                            tx.copy(
                                menu.path
                                    .map_or(menu.address, |p| p.to_string_lossy().into_owned()),
                            );
                        }),
                );
        }
        if let Some(load) = &self.image {
            let pending = load.handle.size().is_none();
            panel = panel
                .child(ui::button("复制图片").disabled(pending).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let menu = s.link_menu.take().unwrap();
                        tx.copy_image(&menu.image.unwrap().handle);
                    },
                ))
                .child(ui::button("另存为…").disabled(pending).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        let menu = s.link_menu.take().unwrap();
                        let name = Path::new(&menu.address)
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy();
                        crate::media::save_png(s, &name, menu.image.unwrap().handle.pixels(), tx);
                    },
                ));
            if self.path.is_some() {
                panel = panel.child(ui::button("系统默认应用打开").on_press(
                    |s: &mut State, tx: &mut Tx| {
                        if let Err(e) = tx.open_path(s.link_menu.take().unwrap().path.unwrap()) {
                            s.notices.report(e.to_string());
                        }
                    },
                ));
            }
        }
        if let Some(id) = thread_id(&self.address) {
            let id = id.to_owned();
            panel = panel.child(ui::action(&ic::COPY, "复制会话 ID", false).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    s.link_menu = None;
                    tx.copy(id.clone());
                },
            ));
        }
        if self.path.is_some() {
            panel = panel.child(
                ui::action(
                    &ic::FOLDER,
                    if cfg!(windows) {
                        "在资源管理器中显示"
                    } else {
                        "在文件夹中显示"
                    },
                    false,
                )
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let path = s.link_menu.take().unwrap().path.unwrap();
                    if let Err(err) = tx.reveal_path(path) {
                        s.notices.report(err.to_string());
                    }
                }),
            );
        }
        if self.selection.is_some() {
            panel = panel
                .child(ui::action(&ic::COPY, "复制所选文本", false).on_press(
                    |s: &mut State, tx: &mut Tx| {
                        tx.copy(s.link_menu.take().unwrap().selection.unwrap());
                    },
                ))
                .child(
                    ui::action(&ic::PENCIL_LINE, "引用到输入框", false)
                        .key("quote-selection")
                        .on_press(quote),
                );
        }
        panel
    }
}

// A decode can finish after the virtual list has already cached the row's measured height.
// Invalidate just that message, and discard requests for superseded history generations.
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

pub fn wire(markdown: Markdown, s: &State, index: usize) -> Markdown {
    let cache = s.cache.as_ref().unwrap().clone();
    let project = s.current().workspace.project.clone();
    let chat = s.sessions.active;
    let generation = s.current().history.generation();
    let images = s.inline_images.clone();
    let side = images.side();
    markdown
        .link_mark(file_icon)
        .link_mark_key(())
        .link_menu(false)
        .on_link_tx(open)
        .on_link_hover(link_preview::hover)
        .on_link_secondary(LinkMenu::show)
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
            let address = src.to_owned();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_menu_enables_export_once_after_decode() {
        let (mut state, image, release) = crate::media::deferred_image("assets/ciel.png");
        LinkMenu::image(
            &mut state,
            "ciel.png".into(),
            image.clone(),
            PointerPress { x: 120., y: 100. },
            &mut Tx::default(),
        );
        let mut rt = rune::Runtime::new(
            state,
            |s, _| {
                el().w_full()
                    .h_full()
                    .child(s.link_menu.as_ref().unwrap().view(s))
            },
            (600., 400.),
            rune::Env::new(true, 1.),
        );
        rt.frame(0.);
        let buttons_disabled = |rt: &rune::Runtime<State>| {
            ["复制图片", "另存为…"].map(|label| rt.find_by_role("button", label).unwrap().disabled)
        };
        assert_eq!(buttons_disabled(&rt), [true; 2]);
        assert!(!rt.state.poll(1., &mut Tx::default()));

        release();
        image.wait().unwrap();
        assert!(rt.update_if(|s, tx| s.poll(2., tx)));
        rt.frame(1. / 60.);
        assert_eq!(buttons_disabled(&rt), [false; 2]);
        assert!(!rt.state.poll(3., &mut Tx::default()));
    }

    #[test]
    fn plain_selection_adds_a_quote_without_changing_the_editor() {
        let mut rt = rune::Runtime::new(
            State::new(),
            |s, _| {
                let mut root = rune::col()
                    .w_full()
                    .h_full()
                    .child(
                        rune::col()
                            .w_full()
                            .on_secondary_press(LinkMenu::selection)
                            .child(
                                ui::label("selected text", 16., 450.)
                                    .key("sample")
                                    .selectable(true),
                            ),
                    )
                    .child(
                        ui::search(&s.current().input.draft.text, "prompt", "对话输入")
                            .on_edit(|s: &mut State| &mut s.sessions[ChatId(0)].input.draft.text),
                    );
                if let Some(menu) = &s.link_menu {
                    root = root.child(menu.view(s));
                }
                root
            },
            (600., 400.),
            rune::Env::new(true, 1.),
        );
        let edit = &mut rt.state.sessions[ChatId(0)].input.draft.text;
        edit.insert("ab");
        edit.set_selection(1, 1);
        rt.frame(0.);
        let (x, y) = rt.find("sample").unwrap();
        rt.pointer_down(1., y);
        rt.pointer_move(x + 65., y);
        rt.pointer_up(x + 65., y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.link_menu.is_some());
        rt.click("quote-selection");
        rt.frame(0.2);
        assert_eq!(rt.state.current().input.draft.text.text, "ab");
        assert_eq!(rt.state.current().input.draft.quotes, ["selected text"]);
        assert_eq!(rt.presented_focus_key(), Some("prompt"));
    }
    #[test]
    fn missing_image_at_window_corner_copies_path_without_clipping() {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let missing = cache.file_scaled("missing.png", 320., 1.);
        assert!(missing.wait().is_err() && missing.is_not_found());
        let mut state = State::new();
        state.cache = Some(Rc::new(cache));
        let mut rt = rune::Runtime::new(
            state,
            |s, _| {
                let image = s
                    .cache
                    .as_ref()
                    .unwrap()
                    .file_scaled("missing.png", 320., 1.);
                let mut root = rune::col().w_full().h_full().child(
                    crate::media::broken(Path::new("missing.png"), image)
                        .w_full()
                        .h_full(),
                );
                if let Some(menu) = &s.link_menu {
                    root = root.child(menu.view(s));
                }
                root
            },
            (320., 200.),
            rune::Env::new(true, 1.),
        );
        let clip = rune::clipboard::memory();
        rt.use_clipboard(&clip);
        rt.frame(0.);
        rt.secondary_down(317., 198.);
        rt.secondary_up(317., 198.);
        rt.frame(0.1);
        let (x, y) = rt.find("link-menu").unwrap();
        assert!(x + 95. <= 320. && y < 180.);
        rt.click("copy-path");
        assert_eq!(
            clip.text().as_deref().map(String::as_str),
            Some("missing.png")
        );
    }
    #[test]
    fn broken_gallery_images_settle_and_let_later_tiles_load() {
        let mut rt = crate::app().headless_runtime((1200., 900.), rune::Env::new(true, 1.));
        crate::timeline::demo(&mut rt.state);
        rt.state.sessions[ChatId(0)].history.items[3].body = [
            "![a](data:image/png;base64,YQ==)",
            "![b](data:image/png;base64,Yg==)",
            "![c](data:image/png;base64,Yw==)",
            "![icon](assets/ciel.png)",
        ]
        .join("\n\n");
        rt.frame(0.);
        for frame in 1..=5 {
            for image in rt.state.inline_images.pending.borrow().values() {
                let _ = image.wait();
            }
            rt.frame(frame as f64 / 60.);
        }
        assert!(rt.state.inline_images.pending.borrow().is_empty());
        assert!(rt.state.inline_images.waiting.borrow().is_empty());
        let cache = rt.state.cache.as_ref().unwrap();
        let icon = cache.file_scaled(
            rt.state.current().workspace.project.join("assets/ciel.png"),
            352.,
            1.,
        );
        assert!(icon.is_ready());
        rt.click_by_role("button", "ciel.png");
        assert!(rt.state.viewer.is_some());
    }

    #[test]
    fn missing_gallery_image_in_memoized_markdown_keeps_its_project_path() {
        let mut rt = crate::app().headless_runtime((1020., 900.), rune::Env::new(true, 1.));
        crate::timeline::demo(&mut rt.state);
        let project = std::env::temp_dir();
        let path = project.join("ciel-missing-gallery-1.png");
        rt.state.sessions[ChatId(0)].workspace.project = project;
        rt.state.sessions[ChatId(0)].history.items[3].body =
            "![a](ciel-missing-gallery-1.png)\n\n![b](ciel-missing-gallery-2.png)".into();
        rt.frame(0.);
        let missing = rt
            .state
            .cache
            .as_ref()
            .unwrap()
            .file_scaled(&path, 352., 1.);
        assert!(missing.wait().is_err());
        rt.frame(0.1);
        rt.settle_all();
        let (x, y) = rt.find("media-inline-0-demo/4-0-0").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.2);
        let menu = rt.state.link_menu.as_ref().unwrap();
        assert_eq!(menu.path.as_ref(), Some(&path));
        assert!(menu.image.is_none());
    }
    #[test]
    fn local_targets_resolve_from_the_project_and_decode_once() {
        let root = std::env::current_dir().unwrap();
        let path = root.join("预览 图.png");
        let file_url = Url::from_file_path(&path).unwrap();
        for address in [
            "预览%20图.png",
            "预览%20图.png:15:8",
            "预览 图.png#L4",
            file_url.as_str(),
        ] {
            let Target::Local(actual) = Target::resolve(address, &root).unwrap() else {
                panic!()
            };
            assert_eq!(actual, path);
        }
        assert!(Target::resolve("javascript:alert(1)", &root).is_err());
        assert!(Target::resolve("file://server/share/a.png", &root).is_err());
        #[cfg(windows)]
        for address in [
            "E:/Proj/image.png",
            "file:///E:/Proj/image.png",
            r"E:\Proj\image.png",
            "/E:/Proj/image.png",
        ] {
            let Target::Local(actual) = Target::resolve(address, &root).unwrap() else {
                panic!()
            };
            assert_eq!(actual, Path::new("E:/Proj/image.png"));
        }
    }

    #[test]
    fn inline_image_remeasures_after_decode_and_opens_without_a_draft() {
        let mut rt = crate::app().headless_runtime((1020., 1000.), rune::Env::new(true, 1.));
        crate::timeline::demo(&mut rt.state);
        rt.state.sessions[ChatId(0)].history.items[3].body = "![壁纸](assets/twilight.png)".into();
        rt.frame(0.);
        let path = rt
            .state
            .current()
            .workspace
            .project
            .join("assets/twilight.png");
        let image = rt.state.cache.as_ref().unwrap().file_resized(
            path,
            [rt.state.inline_images.side() as f32; 2],
            1.,
            rune::SurfaceFit::Fit,
        );
        image.wait().unwrap();
        let [w, h] = image.intrinsic_size().unwrap();
        rt.frame(1. / 60.);
        rt.settle_all();
        rt.frame(1. / 60.);
        let rect = rt.find_by_role("button", "壁纸").unwrap().rect;
        assert!((rect[3] - rect[2] * h / w).abs() < 1.);
        rt.click_by_role("button", "壁纸");
        assert!(rt.state.viewer.is_some());
    }

    #[test]
    fn markdown_links_open_files_preview_images_and_copy_from_context_menu() {
        let mut rt = crate::app().headless_runtime((1040., 940.), rune::Env::new(true, 1.));
        let clip = rune::clipboard::memory();
        rt.use_clipboard(&clip);
        crate::timeline::demo(&mut rt.state);
        let project = rt.state.current().workspace.project.clone();
        rt.state.sessions[ChatId(0)].history.items[3].body =
            "[项目文件](Cargo.toml) · [图标](assets/ciel.png) · [文档](https://openai.com/)".into();
        rt.frame(0.);
        rt.click_by_role("link", "项目文件");
        let paths = rt.take_path_requests();
        assert_eq!(paths[0].path, project.join("Cargo.toml"));
        assert_eq!(paths[0].action, rune::PathAction::Open);
        let (x, y) = rt.find("https://openai.com/").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.);
        assert!(rt.popup_menu().is_none());
        rt.click_by_role("button", "复制链接");
        assert_eq!(
            clip.text().as_deref().map(String::as_str),
            Some("https://openai.com/")
        );
        rt.click_by_role("link", "图标");
        assert!(rt.state.viewer.is_some());
        assert!(rt.state.current().input.draft.files.is_empty());
        rt.click("close-image");
        assert!(rt.state.viewer.is_none());
    }
}
