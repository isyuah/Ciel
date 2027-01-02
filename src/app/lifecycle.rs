use super::benchmarking;
use crate::{
    State, desktop, preferences, sidebar, ui,
    wallpaper::{self, Appearance},
};
use rune::{TextEdit, Waker};
use std::path::PathBuf;

impl State {
    pub(crate) fn setup(&mut self, waker: Waker) {
        let wallpaper = (!cfg!(test))
            .then(|| desktop::wallpaper_arg(rune::extra_args()))
            .flatten();
        if !cfg!(test) && !rune::is_headless() && wallpaper.is_none() {
            match Appearance::read() {
                Ok(settings) => self.wallpaper.appearance = settings,
                Err(e) => self.notices.report(e.to_string()),
            }
        }
        let limits = rune::ImageLimits::new()
            .with_first_frame_only(true)
            .with_gpu_only(!cfg!(test) && !rune::is_headless());
        let cache = rune::ImageCache::new(waker.clone()).with_default_limits(limits);
        if let Err(e) = self.wallpaper.setup(wallpaper, &cache, &waker) {
            self.notices.report(e);
        }
        let logo = cache.load_scaled(ui::LOGO, 192., 1.);
        if cfg!(test) || rune::is_headless() {
            logo.wait().expect("内置图标解码失败");
        }
        self.logo = Some(logo);
        self.cache = Some(std::rc::Rc::new(cache));
        self.config.opening.set_waker(waker.clone());
        self.desktop.setup_sound(waker.clone());
        self.waker = Some(waker);
        if !cfg!(test) && !rune::is_headless() {
            match preferences::Preferences::read() {
                Ok(prefs) => {
                    self.prefs = prefs;
                    self.prefs.codex_input = TextEdit::new(&self.prefs.codex);
                    sidebar::restore_closed(self);
                    sidebar::restore_sort(self);
                    self.apply_fonts = true;
                }
                Err(e) => self.notices.report(e.to_string()),
            }
            if !benchmarking() {
                self.updater.setup(&self.prefs.updates);
                if let Err(e) = self.open_drafts(self.waker.clone().unwrap()) {
                    tracing::error!(stage = "draft_open", "无法加载事项和草稿");
                    self.notices.report(format!("无法读取事项和草稿，{e}"));
                }
                self.connect();
            }
        }
        if self.wallpaper.appearance.background == wallpaper::Background::Wallpaper
            && self.wallpaper.empty()
            && !self.notices.has_error()
        {
            self.load(None);
        }
    }

    pub(crate) fn clear_wallpaper(&mut self) {
        self.wallpaper.clear();
        self.save_after_load = false;
        self.save();
    }

    pub(crate) fn enable_wallpaper(&mut self) {
        if let Err(e) = self.wallpaper.enable_wallpaper(
            self.cache.as_ref().unwrap(),
            self.waker.as_ref().unwrap(),
        ) {
            self.notices.report(e);
        } else if self.settings {
            self.save_after_load = true;
        }
    }

    pub(crate) fn load(&mut self, path: Option<PathBuf>) {
        if let Err(e) = self.wallpaper.load(
            path.clone(),
            self.cache.as_ref().unwrap(),
            self.waker.as_ref().unwrap(),
        ) {
            if let Some(file) = path {
                self.wallpaper.forget(&file);
            }
            self.notices.report(e);
        } else if self.settings {
            self.save_after_load = true;
        }
    }

    pub(crate) fn set_hardware_cache(&mut self, enabled: bool) {
        self.wallpaper
            .set_hardware_cache(enabled, self.waker.as_ref().unwrap());
        self.save();
    }

    pub(crate) fn save(&mut self) {
        if !cfg!(test)
            && !rune::is_headless()
            && let Err(e) = self.wallpaper.appearance.save()
        {
            self.notices.report(format!("无法保存外观，{e}"));
        }
    }

    pub(crate) fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.notices.report(e.to_string());
        }
    }
    pub(crate) fn toggle_settings(&mut self) {
        self.panel.recording = None;
        self.menu = None;
        self.panel.search = TextEdit::new("");
        if !self.settings {
            self.prefs.codex_input = TextEdit::new(&self.prefs.codex);
            let accent = self.prefs.accent;
            let hex = if accent & 0xff == 0xff {
                format!("#{:06x}", accent >> 8)
            } else {
                format!("#{accent:08x}")
            };
            self.config.accent_input = TextEdit::new(hex);
            if self.rpc.ready && !self.config.writing {
                crate::config::refresh_settings(self);
            }
        }
        self.settings = !self.settings;
        if !self.settings {
            self.wallpaper.trim_memory(false);
            self.save_after_load = self.wallpaper.loading();
            if !self.save_after_load {
                self.save();
            }
        }
    }
}
