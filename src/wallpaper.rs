use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use rune::{Color, El, Image, ImageCache, Player, PlayerState, SurfaceFit, Waker, el};
use serde_json::{Value, json};

const DEFAULT: &[u8] = include_bytes!("../assets/twilight.png");
pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp"];
pub const VIDEOS: &[&str] = &["mp4", "m4v", "mov"];

pub struct Appearance {
    pub dim: f32,
    pub blur: f32,
    pub frost: f32,
    path: Option<PathBuf>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            dim: 43.0,
            blur: 0.0,
            frost: 23.0,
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
        let data: Value = serde_json::from_slice(&fs::read(path)?)?;
        let number = |name: &str, limit: f32| {
            data[name]
                .as_f64()
                .map(|v| (v as f32).clamp(0.0, limit))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("无效的外观设置 {name}"))
                })
        };
        Ok(Self {
            dim: number("dim", 95.0)?,
            blur: number("blur", 32.0)?,
            frost: number("frost", 48.0)?,
            path: data["wallpaper"].as_str().map(PathBuf::from),
        })
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::file()?;
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(
            &temp,
            serde_json::to_vec(&json!({
                "dim": self.dim, "blur": self.blur, "frost": self.frost, "wallpaper": self.path,
            }))?,
        )?;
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

    pub fn view(&self) -> El {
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
        let mut shade = layer().fill(Color::srgba(0x050d20ff).alpha(self.appearance.dim / 100.0));
        if self.appearance.blur > 0.0 {
            shade = shade.backdrop_blur(self.appearance.blur);
        }
        // Rune decodes video on demand. Mount the pending player so it can produce a first frame.
        if let Some((_, Media::Video(video))) = &self.pending {
            background = background.child(video_layer(video));
        }
        background.child(shade)
    }
}
