#[cfg(windows)]
mod cache;
#[cfg(windows)]
mod posters;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use rune::{El, Image, ImageCache, Player, PlayerState, SurfaceFit, Waker, el};
use serde::{Deserialize, Serialize};

const DEFAULT: &[u8] = include_bytes!("../assets/twilight.png");
pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp"];
pub const VIDEOS: &[&str] = &["mp4", "m4v", "mov"];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Background {
    #[default]
    Solid,
    Wallpaper,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Glass {
    Plain,
    #[default]
    Soft,
    Frosted,
    Liquid,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Surface {
    pub glass: Glass,
    pub frost: f32,
    pub shade: f32,
    pub saturation: f32,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            glass: Glass::Soft,
            frost: 23.,
            shade: 12.,
            saturation: 115.,
        }
    }
}

impl Surface {
    pub fn paint(&self, panel: El) -> El {
        let mut opacity = self.shade / 100.;
        if !crate::ui::is_dark() {
            let base = match self.glass {
                Glass::Liquid => 0.32,
                Glass::Soft => 0.42,
                Glass::Plain => 0.48,
                Glass::Frosted => 0.56,
            };
            opacity = base + (1. - base) * opacity;
        }
        let panel = panel.fill(crate::ui::glass_fill(opacity));
        let strength = self.frost;
        let blur = match self.glass {
            Glass::Plain => return panel,
            Glass::Soft => rune::BackdropBlur::new(strength),
            Glass::Frosted => rune::BackdropBlur::new(strength * 1.3)
                .contrast(0.72)
                .saturate(0.50),
            Glass::Liquid => rune::BackdropBlur::new(strength * 0.18).contrast(1.06),
        };
        panel.backdrop_blur(blur.saturate(self.saturation / 100.))
    }
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub background: Background,
    pub dim: f32,
    pub blur: f32,
    #[serde(default = "default_true")]
    pub hardware_cache: bool,
    #[serde(flatten)]
    pub sidebar: Surface,
    pub content: Surface,
    #[serde(rename = "wallpaper")]
    path: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            background: Background::Solid,
            dim: 43.0,
            blur: 0.0,
            hardware_cache: true,
            sidebar: Surface::default(),
            content: Surface {
                glass: Glass::Plain,
                frost: 10.,
                shade: 14.,
                saturation: 100.,
            },
            path: None,
            recent: Vec::new(),
        }
    }
}

impl Appearance {
    pub fn file() -> io::Result<PathBuf> {
        #[cfg(windows)]
        let dir = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let dir = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let dir = dir
            .or_else(|| env::home_dir().map(|p| p.join(".config")))
            .ok_or_else(|| io::Error::other("找不到用户配置目录"))?;
        Ok(dir.join("Ciel").join("appearance.json"))
    }

    pub fn read() -> io::Result<Self> {
        let path = Self::file()?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let mut a: Self = serde_json::from_slice(&fs::read(path)?)?;
        a.prune();
        a.dim = a.dim.clamp(0., 95.);
        a.blur = a.blur.clamp(0., 32.);
        for surface in [&mut a.sidebar, &mut a.content] {
            surface.frost = surface.frost.clamp(0., 48.);
            surface.shade = surface.shade.clamp(0., 95.);
            surface.saturation = surface.saturation.clamp(0., 200.);
        }
        Ok(a)
    }

    fn prune(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.recent.retain(|p| {
            seen.insert(p.clone())
                && p.is_file()
                && p.extension().and_then(|v| v.to_str()).is_some_and(|v| {
                    PICTURES
                        .iter()
                        .chain(VIDEOS)
                        .any(|ext| ext.eq_ignore_ascii_case(v))
                })
        });
        self.recent.truncate(8);
    }
    fn remember(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.prune();
    }
    pub fn save(&self) -> io::Result<()> {
        let path = Self::file()?;
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec(self)?)?;
        fs::rename(temp, path)
    }

    pub fn name(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "星月海岸".to_owned())
    }
}

enum Media {
    Picture(Image),
    Video(Player),
}

impl Media {
    fn ready(&self) -> Result<bool, String> {
        match self {
            Self::Picture(image) => match image.error() {
                Some(e) => Err(e.to_string()),
                None => Ok(image.is_ready()),
            },
            Self::Video(player) => match player.state() {
                PlayerState::Failed(error) => Err(error),
                _ => Ok(player.natural_size().is_some()),
            },
        }
    }
}

fn is_video_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| VIDEOS.iter().any(|v| v.eq_ignore_ascii_case(ext)))
}

struct PendingMedia {
    path: Option<PathBuf>,
    media: Media,
    cached: Option<PathBuf>,
    hot_swap: bool,
}

#[derive(Default)]
pub struct Wallpaper {
    pub appearance: Appearance,
    pub paused: bool,
    current: Option<Media>,
    playing_cached: Option<PathBuf>,
    pending: Option<PendingMedia>,
    hidden: bool,
    restoring: bool,
    #[cfg(windows)]
    cache: cache::VideoCache,
    #[cfg(windows)]
    thumbnails: std::cell::RefCell<posters::Posters>,
    #[cfg(not(windows))]
    thumbnails: std::cell::RefCell<std::collections::HashMap<PathBuf, rune::Thumbnails>>,
}

impl Wallpaper {
    pub fn setup(
        &mut self,
        wallpaper: Option<PathBuf>,
        cache: &ImageCache,
        waker: &Waker,
    ) -> Result<(), String> {
        if wallpaper.is_some() {
            self.restoring = true;
            self.replace(wallpaper, cache, waker)?;
            self.appearance.background = Background::Wallpaper;
            return Ok(());
        }
        if self.appearance.background == Background::Solid {
            self.current = None;
            self.pending = None;
            return Ok(());
        }
        let source = self.appearance.path.take();
        self.restoring = true;
        self.replace(source, cache, waker)
    }

    pub fn load(
        &mut self,
        path: Option<PathBuf>,
        cache: &ImageCache,
        waker: &Waker,
    ) -> Result<(), String> {
        self.restoring = false;
        self.replace(path, cache, waker)?;
        self.appearance.background = Background::Wallpaper;
        Ok(())
    }

    pub fn enable_wallpaper(&mut self, cache: &ImageCache, waker: &Waker) -> Result<(), String> {
        let path = self.appearance.path.clone();
        self.restoring = true;
        self.replace(path, cache, waker)?;
        self.appearance.background = Background::Wallpaper;
        Ok(())
    }

    pub fn clear(&mut self) {
        self.appearance.background = Background::Solid;
        self.current = None;
        self.playing_cached = None;
        self.pending = None;
        self.paused = false;
        #[cfg(windows)]
        self.cache.cancel();
    }

    pub fn is_using_cache(&self) -> bool {
        self.playing_cached.is_some()
    }

    pub fn is_transcoding(&self) -> bool {
        #[cfg(windows)]
        {
            self.cache.active()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn set_hardware_cache(&mut self, enabled: bool, waker: &Waker) {
        if self.appearance.hardware_cache == enabled {
            return;
        }
        self.appearance.hardware_cache = enabled;
        #[cfg(windows)]
        if !enabled {
            self.cache.cancel();
        }
        if self.appearance.background != Background::Wallpaper {
            return;
        }
        if let Some(pending) = &self.pending {
            if !pending.hot_swap {
                if let Some(source) = pending.path.clone().filter(|p| is_video_path(p)) {
                    self.select_video(source, waker);
                }
                return;
            }
            // Keep an in-flight original when recovering a failed cached player.
            if self.current.is_none() {
                return;
            }
            self.pending = None;
        }
        let Some(orig) = self.appearance.path.clone().filter(|p| is_video_path(p)) else {
            return;
        };
        if let Some(Media::Video(video)) = &self.current {
            video.set_max_output_size(enabled.then_some((1920, 1080)));
        }
        if enabled && self.playing_cached.is_none() {
            #[cfg(windows)]
            if let Some(hit) = self.cache.select(&orig, waker) {
                self.queue_video(orig, Some(hit), true, waker);
            }
        } else if !enabled && self.playing_cached.is_some() {
            self.queue_video(orig, None, true, waker);
        }
    }

    fn select_video(&mut self, source: PathBuf, waker: &Waker) {
        #[cfg(windows)]
        let cached = if self.appearance.hardware_cache {
            self.cache.select(&source, waker)
        } else {
            self.cache.cancel();
            None
        };
        #[cfg(not(windows))]
        let cached = None;
        self.queue_video(source, cached, false, waker);
    }

    fn queue_video(
        &mut self,
        source: PathBuf,
        cached: Option<PathBuf>,
        hot_swap: bool,
        waker: &Waker,
    ) {
        let playback_file = cached.as_ref().unwrap_or(&source).clone();
        let start_time = match &self.current {
            Some(Media::Video(player)) if hot_swap => {
                let t = player.time();
                (t.is_finite() && t > 0.25).then_some(t)
            }
            _ => None,
        };
        let video = Player::wallpaper(playback_file);
        video.set_waker(waker.clone());
        if cfg!(windows) && cached.is_none() && self.appearance.hardware_cache {
            video.set_max_output_size(Some((1920, 1080)));
        }
        if let Some(t) = start_time {
            video.seek_fast(t);
        }
        if !self.hidden {
            video.preload();
            if !hot_swap || !self.paused {
                video.play();
            }
        }
        self.pending = Some(PendingMedia {
            path: Some(source),
            media: Media::Video(video),
            cached,
            hot_swap,
        });
    }

    pub fn trim_memory(&mut self, keep_posters: bool) {
        if !keep_posters {
            #[cfg(windows)]
            self.thumbnails.get_mut().clear_ready();
            #[cfg(not(windows))]
            self.thumbnails.get_mut().clear();
        }
    }

    pub fn has_wallpaper(&self) -> bool {
        self.appearance.background == Background::Wallpaper && self.current.is_some()
    }

    pub fn is_custom(&self) -> bool {
        self.appearance.path.is_some()
    }
    fn replace(
        &mut self,
        path: Option<PathBuf>,
        cache: &ImageCache,
        waker: &Waker,
    ) -> Result<(), String> {
        let media = if let Some(file) = &path {
            if !file.is_file() {
                return Err(format!("找不到壁纸 {}", file.display()));
            }
            let ext = file
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if VIDEOS.contains(&ext.as_str()) {
                self.select_video(file.clone(), waker);
                return Ok(());
            } else if PICTURES.contains(&ext.as_str()) {
                Media::Picture(cache.file_scaled(file, 4096.0, 1.0))
            } else {
                return Err("请选择 PNG、JPEG、WebP 或 MP4、M4V、MOV 文件".into());
            }
        } else {
            Media::Picture(cache.load_scaled(DEFAULT, 2560.0, 1.0))
        };
        if rune::is_headless()
            && let Media::Picture(image) = &media
        {
            image.wait().map_err(|e| e.to_string())?;
        }
        #[cfg(windows)]
        self.cache.cancel();
        // Keep showing the previous wallpaper until the replacement is decoded.
        self.pending = Some(PendingMedia {
            path,
            media,
            cached: None,
            hot_swap: false,
        });
        Ok(())
    }

    pub fn poll(&mut self, visible: bool, _cache_waker: Option<&Waker>) -> Result<bool, String> {
        if self.hidden == visible {
            self.visibility(visible);
        }
        #[cfg(not(windows))]
        let cache_changed = false;
        #[cfg(windows)]
        let cache_changed = if self.pending.is_none()
            && let Some(outcome) = self.cache.poll()
        {
            if let cache::Outcome::Ready { source, cached } = outcome
                && self.appearance.hardware_cache
                && self.appearance.background == Background::Wallpaper
                && self.appearance.path.as_deref() == Some(source.as_path())
                && self.playing_cached.is_none()
            {
                self.queue_video(source, Some(cached), true, _cache_waker.unwrap());
            }
            true
        } else {
            false
        };
        if let Some(pending) = &self.pending {
            match pending.media.ready() {
                Ok(true) => {
                    let pending = self.pending.take().unwrap();
                    self.current = Some(pending.media);
                    self.playing_cached = pending.cached;
                    if !pending.hot_swap {
                        if !self.restoring
                            && let Some(file) = &pending.path
                        {
                            self.appearance.remember(file.clone());
                            #[cfg(windows)]
                            self.thumbnails.get_mut().retain(&self.appearance.recent);
                            #[cfg(not(windows))]
                            self.thumbnails
                                .get_mut()
                                .retain(|p, _| self.appearance.recent.contains(p));
                        }
                        self.appearance.path = pending.path;
                        self.paused = false;
                    }
                    self.visibility(visible);
                    return Ok(true);
                }
                Err(e) => {
                    let pending = self.pending.take().unwrap();
                    #[cfg(windows)]
                    if let Some(cached) = pending.cached {
                        let waker = _cache_waker.unwrap();
                        let source = pending.path.unwrap();
                        drop(pending.media);
                        self.cache.repair(&source, cached, waker);
                        if !pending.hot_swap {
                            self.queue_video(source, None, false, waker);
                        }
                        return Ok(true);
                    }
                    if pending.hot_swap {
                        return Err(e);
                    }
                    #[cfg(windows)]
                    self.cache.cancel();
                    if let Some(path) = pending.path {
                        self.forget(&path);
                    }
                    return Err(e);
                }
                Ok(false) => return Ok(cache_changed),
            }
        }
        if let Some(Media::Video(video)) = &self.current
            && let PlayerState::Failed(e) = video.state()
        {
            #[cfg(windows)]
            if let Some(cached) = self.playing_cached.take() {
                let waker = _cache_waker.unwrap();
                let source = self.appearance.path.clone().unwrap();
                self.queue_video(source.clone(), None, true, waker);
                self.current = None;
                if self.appearance.hardware_cache {
                    self.cache.repair(&source, cached, waker);
                }
                return Ok(true);
            }
            self.current = None;
            self.playing_cached = None;
            self.appearance.path = None;
            return Err(e);
        }
        #[cfg(windows)]
        let changed = self.thumbnails.get_mut().poll(&self.appearance.recent);
        #[cfg(not(windows))]
        let changed = false;
        Ok(changed || cache_changed)
    }

    pub fn empty(&self) -> bool {
        self.current.is_none() && self.pending.is_none()
    }
    pub fn is_video(&self) -> bool {
        matches!(self.current, Some(Media::Video(_)))
    }
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn visibility(&mut self, visible: bool) {
        // Rune includes Win32 session lock and system occlusion in window visibility.
        self.hidden = !visible;
        if let Some(Media::Video(video)) = &self.current {
            if visible && !self.paused {
                video.play();
            } else {
                video.pause();
            }
        }
        if let Some(PendingMedia {
            media: Media::Video(video),
            hot_swap,
            ..
        }) = &self.pending
        {
            if visible && (!*hot_swap || !self.paused) {
                video.play();
            } else {
                video.pause();
            }
        }
    }
    pub fn toggle(&mut self) {
        self.paused = !self.paused;
        self.visibility(!self.hidden);
    }
    pub fn forget(&mut self, path: &Path) {
        self.appearance.recent.retain(|p| p != path);
        self.thumbnails.get_mut().remove(path);
    }
    pub fn preview(&self, path: &Path, cache: &ImageCache, wake: &Waker) -> El {
        let tile = crate::ui::media_surface(el().size(98., 57.).radius(8.).clip_rounded(8.));
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| VIDEOS.iter().any(|v| v.eq_ignore_ascii_case(ext)))
        {
            if self.hidden {
                return tile;
            }
            let mut previews = self.thumbnails.borrow_mut();
            #[cfg(windows)]
            {
                if let Some(pixels) = previews.get(path, wake) {
                    return tile.pixels_fit(pixels, SurfaceFit::Fill);
                }
                tile
            }
            #[cfg(not(windows))]
            {
                let frames = previews.entry(path.into()).or_insert_with(|| {
                    rune::Thumbnails::request(path)
                        .at(0.)
                        .max_size(204)
                        .waker(wake.clone())
                        .start()
                });
                tile.pixels_fit(frames.frame(0).unwrap().pixels(), SurfaceFit::Fill)
            }
        } else {
            tile.pixels_fit(cache.file_scaled(path, 204., 1.).pixels(), SurfaceFit::Fill)
        }
    }

    pub fn view(&self, sidebar: bool) -> El {
        let layer = || el().absolute(0.0, 0.0).w_full().h_full();
        // DX12 samples the main pass directly when a later element needs the backdrop.
        let video_layer = |video: &Player| {
            layer()
                .video(video, SurfaceFit::Fill)
                .layer_isolated(!cfg!(windows))
        };
        if !self.has_wallpaper() {
            // Rune decodes video on demand. Mount a pending video even while still showing solid UI.
            if !self.hidden
                && let Some(PendingMedia {
                    media: Media::Video(video),
                    ..
                }) = &self.pending
            {
                return layer().child(video_layer(video));
            }
            return el();
        }
        let mut background = layer();
        if let Some(current) = &self.current {
            background = background.child(match current {
                Media::Picture(image) => layer().pixels_fit(image.pixels(), SurfaceFit::Fill),
                Media::Video(player) if !self.hidden => video_layer(player),
                Media::Video(_) => layer(),
            });
        }
        let mut opacity = self.appearance.dim / 100.;
        if !crate::ui::is_dark() {
            // Keep the minimum legible over black while retaining texture at the default 43%.
            opacity = 0.62 + 0.38 * opacity * opacity;
        }
        let mut shade = layer().fill(crate::ui::glass_fill(opacity));
        if self.appearance.blur > 0.0 {
            shade = shade.backdrop_blur(self.appearance.blur);
        }
        // Rune decodes video on demand. Mount the pending player so it can produce a first frame.
        if !self.hidden
            && let Some(PendingMedia {
                media: Media::Video(video),
                ..
            }) = &self.pending
        {
            background = background.child(video_layer(video));
        }
        let background = background.child(shade);
        let left = sidebar && self.appearance.sidebar.glass == Glass::Liquid;
        let right = self.appearance.content.glass == Glass::Liquid;
        if !left && !right {
            return background;
        }
        // Refract the shared wallpaper once, before painting either pane or its text.
        background.shader(
            rune::ElementShader::new(include_str!("glass.wgsl")).uniform_vec4([
                if sidebar {
                    crate::ui::SIDEBAR_WIDTH
                } else {
                    0.
                },
                crate::ui::TITLEBAR_HEIGHT,
                u8::from(left) as f32,
                u8::from(right) as f32,
            ]),
        )
    }
}

#[test]
fn recent_wallpapers_prune_invalid_entries_and_preserve_manual_pause() {
    let mut wall = Wallpaper::default();
    let file = PathBuf::from("assets/twilight.png");
    wall.appearance.remember(file.clone());
    wall.appearance.remember(PathBuf::from("missing.jpg"));
    wall.appearance.remember(file.clone());
    let restored: Appearance =
        serde_json::from_slice(&serde_json::to_vec(&wall.appearance).unwrap()).unwrap();
    assert_eq!(restored.recent, std::slice::from_ref(&file));
    wall.forget(&file);
    assert!(wall.appearance.recent.is_empty());
    wall.toggle();
    wall.visibility(false);
    wall.visibility(true);
    assert!(wall.paused && !wall.hidden);
}

#[test]
fn recent_wallpaper_switch_and_removal_leave_selected_background_visible() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    let _rx = crate::test_support::connect(&mut rt.state);
    assert_eq!(rt.state.wallpaper.appearance.background, Background::Solid);
    assert!(!rt.state.wallpaper.has_wallpaper());
    let file = PathBuf::from("assets/twilight.png");
    rt.state.settings = true;
    rt.state.panel.tab = crate::config::Tab::Appearance;
    rt.state.wallpaper.appearance.remember(file.clone());
    rt.frame(0.);
    rt.settle_all();
    rt.click("wallpaper-0");
    let PendingMedia {
        media: Media::Picture(image),
        ..
    } = rt.state.wallpaper.pending.as_ref().unwrap()
    else {
        panic!()
    };
    image.wait().unwrap();
    rt.frame(0.1);
    assert_eq!(
        rt.state.wallpaper.appearance.background,
        Background::Wallpaper
    );
    assert!(rt.state.wallpaper.has_wallpaper());
    assert_eq!(rt.state.wallpaper.appearance.path.as_ref(), Some(&file));
    rt.click("remove-wallpaper-0");
    assert!(rt.state.wallpaper.appearance.recent.is_empty());
    assert_eq!(rt.state.wallpaper.appearance.path, Some(file));
    rt.click("bg-solid");
    rt.frame(0.05);
    assert_eq!(rt.state.wallpaper.appearance.background, Background::Solid);
    assert!(!rt.state.wallpaper.has_wallpaper());
}

#[cfg(windows)]
#[test]
fn hardware_cache_defaults_on_for_legacy_appearance_and_toggles_in_settings() {
    let legacy: Appearance = serde_json::from_str(r#"{"background":"Wallpaper"}"#).unwrap();
    assert!(legacy.hardware_cache);

    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    let _rx = crate::test_support::connect(&mut rt.state);
    rt.state.settings = true;
    rt.state.panel.tab = crate::config::Tab::Appearance;
    rt.frame(0.05);
    rt.click("bg-wallpaper");
    rt.frame(0.05);
    assert!(rt.state.wallpaper.appearance.hardware_cache);
    rt.click("wallpaper-hardware-cache");
    rt.frame(0.05);
    assert!(!rt.state.wallpaper.appearance.hardware_cache);
    rt.click("wallpaper-hardware-cache");
    rt.frame(0.05);
    assert!(rt.state.wallpaper.appearance.hardware_cache);
}
