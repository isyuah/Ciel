#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod agents;
mod app;
mod attachments;
mod audio;
mod audio_tool;
mod auto_title;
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
mod shell;

mod sessions;
mod sidebar;
mod terminal;
#[cfg(test)]
mod test_support;
mod timeline;
mod timing;
mod tooltip;
mod turn_error;
mod type_filter;
mod ui;
mod update;
mod wallpaper;
mod workbench;
use app::{State, app, benchmarking};
use rune::{App, AppSpec};
use sessions::ChatId;
use shell::Menu;
fn run<S: 'static>(app: App<S>) {
    #[cfg(windows)]
    let app = app.frame_latency(1);
    app.run();
}

fn main() -> std::io::Result<()> {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--ciel-browser") => return workbench::browser::agent::client(),
        Some(audio_tool::COMMAND) => return audio_tool::serve(),
        _ => {}
    }
    #[cfg(target_os = "linux")]
    rune::set_app_id(desktop::APP_ID);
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
        let window = spec
            .with_state(case == "text")
            .pipeline_cache_app_id(desktop::APP_ID);
        #[cfg(not(windows))]
        let window = window.transparent(true);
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
    let _logs = if _instance.is_some() {
        let guard = logging::install();
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            revision = env!("CIEL_GIT_REVISION"),
            "Ciel 启动"
        );
        guard
    } else {
        None
    };
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    #[cfg(not(windows))]
    rune::set_app_icon(ui::LOGO).expect("无法设置 Ciel 图标");
    run(app());
    tracing::info!("Ciel 退出");
    Ok(())
}
