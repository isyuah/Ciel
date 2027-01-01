mod clip;
mod server;
#[cfg(test)]
mod tests;

use crate::{chat::Options, config::Config, preferences::Preferences};
use serde_json::{Value, json};

pub(crate) use server::serve;

pub(crate) const COMMAND: &str = "--ciel-audio-mcp";
pub(crate) const SERVER: &str = "mcp_servers.ciel_audio";

// A thread-scoped override works on both start and resume. Unlike dynamicTools,
// it can be removed on a later cold resume and isn't persisted in the rollout.
pub(crate) fn configure(
    overrides: &mut Value,
    options: &Options,
    resolved_model: Option<&str>,
    config: &Config,
    prefs: &Preferences,
) {
    if let Some(overrides) = overrides.as_object_mut() {
        overrides.remove(SERVER);
    }
    let model = options
        .model
        .as_deref()
        .or(resolved_model)
        .unwrap_or_else(|| config.default_model());
    if !prefs.expose_audio_tool
        || !crate::rpc::list(&config.model(model)["inputModalities"]).any(|mode| mode == "audio")
    {
        return;
    }
    match std::env::current_exe() {
        Ok(exe) => {
            let mut args = vec![COMMAND];
            args.extend(options.controls.roots.iter().map(String::as_str));
            overrides[SERVER] = json!({
                "command": exe,
                "args": args,
                "tool_timeout_sec": 45,
            });
        }
        Err(error) => tracing::warn!(stage="audio_tool_config", %error, "无法定位音频读取工具"),
    }
}
