#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod chat;
mod codex;
mod glass;
mod timeline;
mod ui;
mod wallpaper;

use rune::{App, AppSpec, Key, TextEdit, Tx, Waker};
use std::path::PathBuf;
use timeline::{Page, Replay};
use wallpaper::{Appearance, Wallpaper};

struct State {
    wallpaper: Wallpaper,
    waker: Option<Waker>,
    sidebar: bool,
    settings: bool,
    save_after_load: bool,
    error: Option<String>,
    page: Page,
    stream: Replay,
    project: PathBuf,
    chats: Vec<chat::Chat>,
    draft: TextEdit,
    status: String,
    server: Option<codex::Server>,
    running: Option<codex::Run>,
}

impl State {
    fn new() -> Self {
        Self {
            wallpaper: Wallpaper::default(),
            waker: None,
            sidebar: true,
            settings: false,
            save_after_load: false,
            error: None,
            page: Page::Guide,
            stream: Replay::default(),
            project: std::env::current_dir().expect("无法访问当前工作目录"),
            chats: vec![],
            draft: TextEdit::new(""),
            status: "Codex".into(),
            server: None,
            running: None,
        }
    }

    fn setup(&mut self, waker: Waker) {
        if !rune::is_headless() && rune::extra_args().is_empty() {
            match Appearance::read() {
                Ok(settings) => self.wallpaper.appearance = settings,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Err(e) = self.wallpaper.setup(&waker) {
            self.error = Some(e);
        }
        self.waker = Some(waker);
        if self.wallpaper.empty() {
            self.load(None);
        }
    }

    fn load(&mut self, path: Option<PathBuf>) {
        if let Err(e) = self.wallpaper.load(path, self.waker.as_ref().unwrap()) {
            self.error = Some(e);
        }
    }

    fn save(&mut self) {
        if !rune::is_headless()
            && let Err(e) = self.wallpaper.appearance.save()
        {
            self.error = Some(format!("无法保存外观，{e}"));
        }
    }

    fn toggle_settings(&mut self) {
        self.settings = !self.settings;
        if !self.settings {
            self.save_after_load = self.wallpaper.loading();
            if !self.save_after_load {
                self.save();
            }
        }
    }

    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let changed = match self.wallpaper.poll(tx.window_visible()) {
            Ok(changed) => changed,
            Err(e) => {
                self.error = Some(format!("壁纸加载失败，{e}"));
                if self.wallpaper.empty() {
                    self.load(None);
                }
                true
            }
        };
        if changed && self.save_after_load && !self.wallpaper.loading() {
            self.save_after_load = false;
            self.save();
        }
        let replay = self.page == Page::Stress && self.stream.tick(now, tx);
        self.poll_server(tx) || changed || replay
    }
}

fn app() -> App<State> {
    let spec = AppSpec {
        min_size: Some((840.0, 590.0)),
        families: ("Inter, Microsoft YaHei UI, sans-serif", "ui-monospace"),
        setup: Some(State::setup),
        poll: Some(State::poll),
        scenes: &[
            ("stress", |s| s.page = Page::Stress),
            ("appearance", |s| s.settings = true),
        ],
        on_key: Some(|s, key, _| {
            if key.key == Key::Escape && s.settings {
                s.toggle_settings();
                return true;
            }
            false
        }),
        ..AppSpec::new("Ciel", (1340.0, 840.0), State::new, ui::view)
    };
    App::new(spec)
        .titlebar(rune::Titlebar::new(ui::TITLEBAR_HEIGHT).own_frame(true))
        .color_scheme(rune::ColorScheme::Dark)
        .srgb_blend(true)
        .compositor(glass::Glass::default())
        .on_visibility(|s, visible, _| s.wallpaper.visibility(visible))
        .on_close(|s, _| {
            if s.settings {
                s.save();
            }
        })
}

fn main() {
    app().run();
}

#[cfg(all(test, windows))]
#[test]
fn titlebar_routes_drag_and_double_click_but_keeps_controls_interactive() {
    use rune::runtime::{DragHitKind, drag_hit_at};
    for (width, scale) in [(840.0, 1.0), (1340.0, 1.5)] {
        let mut rt = app().headless_runtime(
            (width, 720.0),
            rune::Env {
                scale,
                system_dark: true,
            },
        );
        rt.frame(0.0);
        let hits = rt.core().window_drag_hits();
        assert_eq!(
            drag_hit_at(&hits, width * 0.6, ui::TITLEBAR_HEIGHT / 2.0),
            DragHitKind::Caption { double_click: true }
        );
        for key in ["toggle-sidebar", "settings", "prompt"] {
            let (x, y) = rt.find(key).unwrap();
            assert_eq!(drag_hit_at(&hits, x, y), DragHitKind::Client, "{key}");
        }
    }
}
