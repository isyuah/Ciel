use super::clip::{self, Request};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
};

const TOOL: &str = "listen_audio";

fn spec() -> Value {
    json!({
        "name": TOOL,
        "description": "Listen to a local audio clip to identify sounds, compare recordings or check edits by ear. Use an absolute path or a path relative to the working directory. Files must be in the workspace or temporary directory. In Code Mode, forward the audio with audio(result.content[0]) on success and use text(result.content[0].text) on error.",
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
        "inputSchema": {
            "type":"object",
            "properties": {
                "path": {"type":"string", "minLength":1, "description":"Local WAV, MP3, M4A, AAC, Ogg, Opus, WebM, FLAC or AIFF file"},
                "start_seconds": {"type":"number", "minimum":0, "default":0},
                "duration_seconds": {"type":"number", "exclusiveMinimum":0, "maximum":clip::MAX_SECONDS, "default":clip::DEFAULT_SECONDS}
            },
            "additionalProperties":false,
            "required":["path"]
        }
    })
}

fn listen(params: &Value, roots: &[PathBuf]) -> Result<Value> {
    ensure!(params["name"] == TOOL, "Unknown audio tool");
    let request = Request::deserialize(&params["arguments"])
        .context("Expected path and optional numeric start_seconds and duration_seconds")?;
    let path = local_path(&request.path, roots)?;
    let wav = clip::read(&path, &request)?;
    let mut item = json!({"type":"audio", "mimeType":"audio/wav"});
    item["data"] = Value::String(STANDARD.encode(wav));
    let mut result = json!({"isError":false});
    result["content"] = Value::Array(vec![item]);
    Ok(result)
}

fn local_path(path: &Path, roots: &[PathBuf]) -> Result<PathBuf> {
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
        ensure!(
            matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            ),
            "Expected a local file"
        );
    }
    let file = roots[0]
        .join(path)
        .canonicalize()
        .context("Cannot locate the audio file")?;
    ensure!(
        roots.iter().any(|root| file.starts_with(root)),
        "Audio must be in the workspace or temporary directory"
    );
    ensure!(file.is_file(), "Expected a regular audio file");
    Ok(file)
}

pub(super) fn reply(request: &Value, roots: &[PathBuf]) -> Option<Value> {
    let id = request.get("id")?;
    let params = &request["params"];
    let mut response = json!({"jsonrpc":"2.0", "id":id});
    response["result"] = match request["method"].as_str()? {
        "initialize" => json!({
            "protocolVersion":params["protocolVersion"],
            "instructions":"Use listen_audio to hear local recordings and verify edits by ear. In Code Mode, pass the returned audio block to audio(result.content[0]).",
            "capabilities":{"tools":{}},
            "serverInfo":{"name":"ciel_audio", "version":env!("CARGO_PKG_VERSION")}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools":[spec()]}),
        "tools/call" => listen(params, roots).unwrap_or_else(|error| {
            json!({"isError":true, "content":[{"type":"text", "text":format!("{error:#}")}]})
        }),
        _ => return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})),
    };
    Some(response)
}

// Codex owns this stdio child and closes stdin when the thread is unloaded.
pub(crate) fn serve() -> io::Result<()> {
    let mut roots = vec![env::current_dir()?.canonicalize()?];
    for root in std::iter::once(env::temp_dir()).chain(env::args_os().skip(2).map(PathBuf::from)) {
        if let Ok(path) = root.canonicalize()
            && path.is_dir()
        {
            roots.push(path);
        }
    }
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let request = serde_json::from_str(&line?)?;
        if let Some(response) = reply(&request, &roots) {
            serde_json::to_writer(&mut output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}
