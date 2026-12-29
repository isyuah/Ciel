use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use rune::{Color, El, Image, ImageCache, Player, PlayerState, SurfaceFit, Waker, el};
use serde::{Deserialize, Serialize};

const DEFAULT: &[u8] = include_bytes!("../assets/twilight.png");
pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp"];
pub const VIDEOS: &[&str] = &["mp4", "m4v", "mov"];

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
        let panel = panel.fill(Color::BLACK.alpha(self.shade / 100.));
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

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub dim: f32,
    pub blur: f32,
    #[serde(flatten)]
    pub sidebar: Surface,
    pub content: Surface,
    #[serde(rename = "wallpaper")]
    path: Option<PathBuf>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            dim: 43.0,
            blur: 0.0,
            sidebar: Surface::default(),
            content: Surface {
                glass: Glass::Plain,
                frost: 10.,
                shade: 14.,
                saturation: 100.,
            },
            path: None,
        }
    }
}

impl Appearance {
    pub fn file() -> io::Result<PathBuf> {
        let dir = env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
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
        a.dim = a.dim.clamp(0., 95.);
        a.blur = a.blur.clamp(0., 32.);
        for surface in [&mut a.sidebar, &mut a.content] {
            surface.frost = surface.frost.clamp(0., 48.);
            surface.shade = surface.shade.clamp(0., 95.);
            surface.saturation = surface.saturation.clamp(0., 200.);
        }
        Ok(a)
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

#[derive(Default)]
pub struct Wallpaper {
    pub appearance: Appearance,
    pub paused: bool,
    current: Option<Media>,
    pending: Option<(Option<PathBuf>, Media)>,
}

impl Wallpaper {
    pub fn setup(&mut self, waker: &Waker) -> Result<(), String> {
        let source = rune::extra_args()
            .first()
            .map(PathBuf::from)
            .or(self.appearance.path.take());
        self.load(source, waker)
    }

    pub fn load(&mut self, path: Option<PathBuf>, waker: &Waker) -> Result<(), String> {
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
                let video = Player::video_only(file.clone());
                video.set_waker(waker.clone());
                video.set_looping(true);
                video.preload();
                video.play();
                Media::Video(video)
            } else if PICTURES.contains(&ext.as_str()) {
                Media::Picture(ImageCache::new(waker.clone()).file_scaled(file, 4096.0, 1.0))
            } else {
                return Err("请选择 PNG、JPEG、WebP 或 MP4、M4V、MOV 文件".into());
            }
        } else {
            Media::Picture(ImageCache::new(waker.clone()).load(DEFAULT))
        };
        if rune::is_headless()
            && let Media::Picture(image) = &media
        {
            image.wait().map_err(|e| e.to_string())?;
        }
        // Keep showing the previous wallpaper until the replacement is decoded.
        self.pending = Some((path, media));
        Ok(())
    }

    pub fn poll(&mut self, visible: bool) -> Result<bool, String> {
        if let Some((_, media)) = &self.pending {
            match media.ready() {
                Ok(true) => {
                    let (path, media) = self.pending.take().unwrap();
                    self.current = Some(media);
                    self.appearance.path = path;
                    self.paused = false;
                    self.visibility(visible);
                    return Ok(true);
                }
                Err(e) => {
                    self.pending = None;
                    return Err(e);
                }
                Ok(false) => return Ok(false),
            }
        }
        if let Some(Media::Video(video)) = &self.current
            && let PlayerState::Failed(e) = video.state()
        {
            self.current = None;
            self.appearance.path = None;
            return Err(e);
        }
        Ok(false)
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

    pub fn visibility(&self, visible: bool) {
        if let Some(Media::Video(video)) = &self.current {
            if visible && !self.paused {
                video.play();
            } else {
                video.pause();
            }
        }
    }

    pub fn view(&self, sidebar: bool) -> El {
        let layer = || el().absolute(0.0, 0.0).w_full().h_full();
        // A separate DirectComposition video plane would bypass backdrop sampling on Windows.
        let video_layer =
            |video: &Player| layer().video(video, SurfaceFit::Fill).layer_isolated(true);
        let mut background = layer();
        if let Some(current) = &self.current {
            background = background.child(match current {
                Media::Picture(image) => layer().pixels_fit(image.pixels(), SurfaceFit::Fill),
                Media::Video(player) => video_layer(player),
            });
        }
        let mut shade = layer().fill(Color::BLACK.alpha(self.appearance.dim / 100.0));
        if self.appearance.blur > 0.0 {
            shade = shade.backdrop_blur(self.appearance.blur);
        }
        // Rune decodes video on demand. Mount the pending player so it can produce a first frame.
        if let Some((_, Media::Video(video))) = &self.pending {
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
