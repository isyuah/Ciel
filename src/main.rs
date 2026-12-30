#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod agents;
mod attachments;
mod audio;
mod blocks;
mod chat;
mod codex;
mod composer;
mod config;
mod controls;
mod crash;
mod desktop;
mod drafts;
mod font_preview;
mod git;
mod history_actions;
mod history_cache;
mod hub;
mod items;
mod link_preview;
mod links;
mod logging;
mod magpie;
mod media;
#[cfg(feature = "memory-profile")]
mod memory_profile;
mod output;
mod palette;
mod parts;
mod picker;
mod plan;
mod preferences;
mod queue;
mod rail;
mod references;
mod requests;
mod rollout_usage;
mod rpc;
mod search;
mod settings;
mod shortcuts;
mod sidebar;
mod timeline;
mod timing;
mod tooltip;
mod turn_error;
mod type_filter;
mod ui;
mod update;
mod wallpaper;

use rune::{App, AppSpec, Key, TextEdit, Tx, Waker};
use std::path::PathBuf;
use timeline::Replay;
use ui::Menu;
use wallpaper::{Appearance, Wallpaper};

struct State {
    audio: audio::Playback,
    desktop: desktop::Desktop,
    updater: update::Updater,
    account: account::Account,
    git: git::Panel,
    hub: hub::Panel,
    requests: requests::Panel,
    search: search::Search,
    timeline: timeline::Navigation,
    recent: Vec<usize>,
    interrupt_at: Option<f64>,
    wallpaper: Wallpaper,
    waker: Option<Waker>,
    sidebar: bool,
    settings: bool,
    save_after_load: bool,
    error: Option<String>,
    removed: Vec<queue::Removed>,
    toast: Option<(String, Option<f64>)>,
    details: bool,
    stress: bool,
    stream: Replay,
    copies: blocks::Feedback,
    drafts: Option<drafts::Store>,
    chats: Vec<chat::Chat>,
    history_cache: history_cache::HistoryCache,
    active: usize,
    rpc: rpc::Connection,
    magpie: magpie::Watcher,
    config: config::Config,
    prefs: preferences::Preferences,
    apply_fonts: bool,
    menu: Option<Menu>,
    link_preview: link_preview::Previews,
    link_menu: Option<links::LinkMenu>,
    inline_images: links::InlineImages,
    cache: Option<std::rc::Rc<rune::ImageCache>>,
    logo: Option<rune::Image>,
    viewer: Option<attachments::Viewer>,
    edit_target: Option<String>,
    rename: TextEdit,
    nav: sidebar::Navigation,
    palette: palette::Palette,
    tip: Option<tooltip::Tip>,
    rail: rail::Rail,
    panel: settings::Panel,
    suggest: composer::Suggest,
    picker: picker::Picker,
}

impl State {
    fn new() -> Self {
        Self {
            audio: Default::default(),
            desktop: Default::default(),
            updater: Default::default(),
            account: Default::default(),
            git: Default::default(),
            hub: Default::default(),
            requests: Default::default(),
            search: Default::default(),
            timeline: Default::default(),
            recent: Default::default(),
            interrupt_at: Default::default(),
            wallpaper: Wallpaper::default(),
            waker: None,
            sidebar: true,
            settings: false,
            save_after_load: false,
            error: None,
            removed: vec![],
            toast: None,
            details: false,
            stress: false,
            stream: Replay::default(),
            copies: Default::default(),
            drafts: None,
            chats: vec![chat::Chat::new(
                std::env::current_dir().expect("无法访问当前工作目录"),
                false,
            )],
            history_cache: Default::default(),
            active: 0,
            rpc: Default::default(),
            magpie: Default::default(),
            config: Default::default(),
            prefs: Default::default(),
            apply_fonts: false,
            menu: None,
            link_preview: Default::default(),
            link_menu: None,
            inline_images: Default::default(),
            cache: None,
            logo: None,
            viewer: None,
            edit_target: None,
            rename: TextEdit::new(""),
            nav: Default::default(),
            palette: Default::default(),
            tip: None,
            rail: Default::default(),
            panel: Default::default(),
            suggest: Default::default(),
            picker: Default::default(),
        }
    }

    fn setup(&mut self, waker: Waker) {
        let wallpaper = (!cfg!(test))
            .then(|| desktop::wallpaper_arg(rune::extra_args()))
            .flatten();
        if !cfg!(test) && !rune::is_headless() && wallpaper.is_none() {
            match Appearance::read() {
                Ok(settings) => self.wallpaper.appearance = settings,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Err(e) = self.wallpaper.setup(wallpaper, &waker) {
            self.error = Some(e);
        }
        let limits = rune::ImageLimits::new()
            .with_first_frame_only(true)
            .with_gpu_only(!cfg!(test) && !rune::is_headless());
        let cache = rune::ImageCache::new(waker.clone()).with_default_limits(limits);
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
                    sidebar::restore_closed(self);
                    self.apply_fonts = true;
                }
                Err(e) => self.error = Some(e.to_string()),
            }
            if !benchmarking() {
                self.updater.setup(&self.prefs.updates);
                if let Err(e) = self.open_drafts(self.waker.clone().unwrap()) {
                    self.error = Some(format!("无法读取草稿，{e}"));
                }
                self.connect();
            }
        }
        if self.wallpaper.appearance.background == wallpaper::Background::Wallpaper
            && self.wallpaper.empty()
            && self.error.is_none()
        {
            self.load(None);
        }
    }

    fn clear_wallpaper(&mut self) {
        self.wallpaper.clear();
        self.save_after_load = false;
        self.save();
    }

    fn enable_wallpaper(&mut self) {
        if let Err(e) = self
            .wallpaper
            .enable_wallpaper(self.waker.as_ref().unwrap())
        {
            self.error = Some(e);
        } else if self.settings {
            self.save_after_load = true;
        }
    }

    fn load(&mut self, path: Option<PathBuf>) {
        if let Err(e) = self
            .wallpaper
            .load(path.clone(), self.waker.as_ref().unwrap())
        {
            if let Some(file) = path {
                self.wallpaper.forget(&file);
            }
            self.error = Some(e);
        } else if self.settings {
            self.save_after_load = true;
        }
    }

    fn save(&mut self) {
        if !cfg!(test)
            && !rune::is_headless()
            && let Err(e) = self.wallpaper.appearance.save()
        {
            self.error = Some(format!("无法保存外观，{e}"));
        }
    }

    fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.error = Some(e.to_string());
        }
    }
    fn toggle_settings(&mut self) {
        self.menu = None;
        self.panel.search = TextEdit::new("");
        if !self.settings && self.rpc.ready && !self.config.writing {
            crate::config::refresh_settings(self);
        }
        self.settings = !self.settings;
        if !self.settings {
            self.save_after_load = self.wallpaper.loading();
            if !self.save_after_load {
                self.save();
            }
        }
    }

    fn toast(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), None));
    }
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut expired = queue::expire(self, now, tx);
        if let Some((_, deadline)) = &mut self.toast {
            let due = *deadline.get_or_insert(now + 3.);
            if now >= due {
                self.toast = None;
                expired = true;
            } else {
                tx.wake_at(due);
            }
        }
        #[cfg(feature = "memory-profile")]
        memory_profile::sample();
        let previews = self.poll_font_previews(tx);
        let fonts = self.apply_fonts;
        if fonts {
            self.prefs.apply(tx);
            self.apply_fonts = false;
        }
        let visible = tx.window_visible() && self.desktop.tray.visible();
        let changed = match self.wallpaper.poll(visible) {
            Ok(changed) => changed,
            Err(e) => {
                self.error = Some(format!("壁纸加载失败，{e}"));
                if self.wallpaper.appearance.background == wallpaper::Background::Wallpaper
                    && self.wallpaper.empty()
                {
                    self.wallpaper.clear();
                }
                true
            }
        };
        if changed && self.save_after_load && !self.wallpaper.loading() {
            self.save_after_load = false;
            self.save();
        }
        self.rail.follow(tx);
        let copied = self.copies.poll(now, tx);
        let folding = sidebar::poll(self, tx);
        let composing = composer::poll(self, tx);
        let replay = self.stress && timeline::replay(self, now, tx);
        let slider = self.menu == Some(Menu::Model) && self.picker.motion.tick(tx);
        let draft_error = self.poll_drafts(now, tx);
        let config_file = config::poll_file(self, tx);
        let catalog = config::poll_catalog(self);
        let audio = self.audio.poll(tx);
        let images = self.inline_images.poll(&mut self.chats, self.active);
        let viewer = self.viewer.as_mut().is_some_and(attachments::Viewer::poll);
        let link_menu = self.link_menu.as_mut().is_some_and(links::LinkMenu::poll);
        let updates = self.poll_server(tx);
        let magpie = magpie::poll(self, now, tx);
        let timelines = timeline::poll(self, tx);
        let search = search::poll(self, tx);
        let git = git::poll(self, tx);
        let interactions = requests::poll(self, tx);
        let hub = hub::poll(self, tx);
        let account = account::poll(self, tx);
        let desktop = desktop::poll(self, tx);
        let updater = update::poll(self, now, tx);
        link_preview::poll(self, now, tx)
            || updater
            || account
            || desktop
            || composing
            || interactions
            || hub
            || updates
            || magpie
            || timelines
            || search
            || git
            || expired
            || copied
            || folding
            || draft_error
            || slider
            || changed
            || replay
            || previews
            || fonts
            || images
            || viewer
            || link_menu
            || audio
            || config_file
            || catalog
    }
}

#[cfg(test)]
#[test]
fn idle_poll_has_no_frame_requests_or_fast_timers() {
    let mut s = State::new();
    s.new_chat(&mut Tx::default());
    s.poll(0., &mut Tx::default());
    let mut tx = Tx::default();
    assert!(!s.poll(1., &mut tx));
    assert!(!tx.request_poll);
    assert!(tx.wakes.is_empty());

    s.register(&serde_json::json!({"id":"idle", "updatedAt":1}));
    s.poll(2., &mut Tx::default());
    let mut tx = Tx::default();
    s.poll(3., &mut tx);
    assert!(!tx.request_poll);
    assert!(tx.wakes.iter().min().unwrap().as_secs_f64() >= 1.);
}

fn app() -> App<State> {
    let spec = AppSpec {
        min_size: Some((840.0, 590.0)),
        families: ("Inter, Microsoft YaHei UI, sans-serif", "ui-monospace"),
        setup: Some(State::setup),
        poll: Some(State::poll),
        scenes: &[
            ("stress", |s| s.stress = true),
            ("conversation", timeline::demo),
            ("parts", timeline::parts_demo),
            ("sticky", timeline::sticky_demo),
            ("progress", timeline::progress_demo),
            ("navigation", timeline::navigation_demo),
            ("models", picker::demo),
            ("error", turn_error::demo),
            ("attachments", |s| {
                timeline::demo(s);
                s.chats[s.active].draft.files = vec![
                    attachments::Attachment::screenshot(
                        include_bytes!("../assets/twilight.png").as_slice().into(),
                    ),
                    PathBuf::from("meeting.wav").into(),
                    PathBuf::from("Cargo.toml").into(),
                ];
            }),
            ("appearance", |s| s.settings = true),
        ],
        ..AppSpec::new("Ciel", (1340.0, 840.0), State::new, ui::view)
    };
    let app = App::new(spec)
        .on_key_capture(|s, key, tx| {
            if desktop::tray::captures(s, &key.key) {
                return true;
            }
            if s.updater.open {
                return false;
            }
            if key.key == Key::Escape && s.link_preview.dismiss() {
                return true;
            }
            if s.link_menu.is_some() && key.key == Key::Escape {
                s.link_menu = None;
                return true;
            }
            if s.viewer.is_some() {
                match key.key {
                    Key::Left => s.next_image(false),
                    Key::Right => s.next_image(true),
                    Key::Escape => s.close_viewer(tx),
                    _ => (),
                }
                return true;
            }
            shortcuts::handle(s, key, tx)
        })
        .titlebar(rune::Titlebar::new(ui::TITLEBAR_HEIGHT).own_frame(true))
        .color_scheme(rune::ColorScheme::Dark)
        .font_smoothing(rune::FontSmoothing::System)
        .srgb_blend(true)
        .transparent(true)
        .on_active_trim(State::trim_memory)
        .on_rest(State::trim_memory)
        .on_visibility(|s, visible, _| s.wallpaper.visibility(visible))
        .on_close(|s, _| {
            #[cfg(feature = "memory-profile")]
            memory_profile::report(Some(s));
            s.close_drafts();
            desktop::close(s);
            if s.settings {
                s.save();
            }
        });
    if benchmarking() {
        #[cfg(feature = "memory-profile")]
        let app = app.on_ready(memory_profile::attach);
        return app;
    }
    desktop::app(app.on_close_request(|s, tx| {
        desktop::tray::close(s, tx);
        rune::CloseResponse::Defer
    }))
}

// Native benchmarks use a private config directory and scripted scenes. They
// must never signal the primary instance, register a tray icon or launch Codex.
fn benchmarking() -> bool {
    std::env::var_os("CIEL_BENCH").is_some()
}

fn run<S: 'static>(app: App<S>) {
    #[cfg(windows)]
    let app = app.frame_latency(1);
    app.run();
}

fn main() -> std::io::Result<()> {
    #[cfg(windows)]
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .set_app_user_model_id(desktop::APP_ID)
        .run();
    crash::install();
    #[cfg(feature = "memory-profile")]
    rune::render::set_residency_tracking(true);
    if let Ok(case @ ("blank" | "text")) = std::env::var("CIEL_BENCH").as_deref() {
        let spec = AppSpec::without_init("Ciel", (1340., 840.), |text: &bool, _| {
            let window = rune::el().w_full().h_full().fill(rune::Color::BLACK);
            if *text {
                window.child(ui::label("中文排版 Ciel", 16., 400.))
            } else {
                window
            }
        });
        let window = spec.with_state(case == "text").transparent(true);
        #[cfg(feature = "memory-profile")]
        let window = window
            .on_ready(memory_profile::attach)
            .on_close(|_, _| memory_profile::report(None));
        run(window);
        return Ok(());
    }
    let _instance = if rune::is_headless() || benchmarking() {
        None
    } else {
        let Some(lock) = desktop::claim()? else {
            return Ok(());
        };
        Some(lock)
    };
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    #[cfg(not(windows))]
    rune::set_app_icon(ui::LOGO).expect("无法设置 Ciel 图标");
    run(app());
    Ok(())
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
        for key in ["toggle-sidebar", "find-message", "prompt"] {
            let (x, y) = rt.find(key).unwrap();
            assert_eq!(drag_hit_at(&hits, x, y), DragHitKind::Client, "{key}");
        }
    }
}
