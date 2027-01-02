mod lifecycle;
mod poll;
mod state;
#[cfg(test)]
mod tests;

pub(crate) mod shortcuts;
#[cfg(feature = "memory-profile")]
use crate::memory_profile;
use crate::{attachments, desktop, picker, shell, timeline, turn_error, ui};
use rune::{App, AppSpec};
pub(crate) use state::State;
use std::path::PathBuf;
pub(crate) fn app() -> App<State> {
    let spec = AppSpec {
        min_size: Some((840.0, 590.0)),
        families: (crate::preferences::UI_FONTS, "ui-monospace"),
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
                s.sessions.current_mut().input.draft.files = vec![
                    attachments::Attachment::screenshot(
                        include_bytes!("../assets/twilight.png").as_slice().into(),
                    ),
                    PathBuf::from("meeting.wav").into(),
                    PathBuf::from("Cargo.toml").into(),
                ];
            }),
            ("appearance", |s| {
                s.settings = true;
                s.panel.tab = crate::config::Tab::Appearance;
            }),
        ],
        ..AppSpec::new("Ciel", (1340.0, 840.0), State::new, shell::view)
    };
    let app = App::new(spec)
        .on_key_capture(shortcuts::capture)
        .on_ime(crate::workbench::browser::ime)
        .on_modifiers(shortcuts::modifiers)
        .titlebar(rune::Titlebar::new(ui::TITLEBAR_HEIGHT).own_frame(true))
        .color_scheme(crate::preferences::ThemeMode::default().native())
        .font_smoothing(rune::FontSmoothing::System)
        .srgb_blend(true)
        .pipeline_cache_app_id(desktop::APP_ID);
    #[cfg(target_os = "linux")]
    let app = app.transparent(true);
    #[cfg(target_os = "macos")]
    let app = desktop::macos::menu(app);
    let app = app
        .on_active_trim(State::trim_memory)
        .on_rest(State::trim_memory)
        .on_visibility(|s, visible, _| s.wallpaper.visibility(visible))
        .on_close(|s, _| {
            #[cfg(feature = "memory-profile")]
            memory_profile::report(Some(s));
            s.close_drafts();
            crate::workbench::shutdown(s);
            if let Some(mut server) = s.rpc.server.take()
                && let Err(error) = server.shutdown()
            {
                tracing::error!(%error, "退出时无法停止 Codex 服务");
            }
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
pub(crate) fn benchmarking() -> bool {
    std::env::var_os("CIEL_BENCH").is_some()
}
