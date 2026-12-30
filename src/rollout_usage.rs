use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

const CHUNK_SIZE: usize = 64 * 1024;
const MAX_SCAN: u64 = 2 * 1024 * 1024;

fn map_counts(raw: &Value) -> Value {
    let pick = |snake: &str, camel: &str| raw[snake].as_u64().or_else(|| raw[camel].as_u64());
    let mut out = serde_json::Map::new();
    for (dst, snake, camel) in [
        ("totalTokens", "total_tokens", "totalTokens"),
        ("inputTokens", "input_tokens", "inputTokens"),
        (
            "cachedInputTokens",
            "cached_input_tokens",
            "cachedInputTokens",
        ),
        ("outputTokens", "output_tokens", "outputTokens"),
        (
            "reasoningOutputTokens",
            "reasoning_output_tokens",
            "reasoningOutputTokens",
        ),
    ] {
        if let Some(value) = pick(snake, camel) {
            out.insert(dst.into(), json!(value));
        }
    }
    Value::Object(out)
}

fn parse_token_count_line(line: &str) -> Option<Value> {
    if !line.contains("token_count") {
        return None;
    }
    let parsed: Value = serde_json::from_str(line).ok()?;
    if parsed["type"] != "event_msg" {
        return None;
    }
    let payload = &parsed["payload"];
    if payload["type"] != "token_count" {
        return None;
    }
    let info = payload.get("info").filter(|v| v.is_object())?;
    let last = map_counts(&info["last_token_usage"]);
    if last["totalTokens"].as_u64().is_none() {
        return None;
    }
    let mut usage = serde_json::Map::new();
    usage.insert("last".into(), last);
    if info["total_token_usage"].is_object() {
        usage.insert("total".into(), map_counts(&info["total_token_usage"]));
    }
    if let Some(window) = info["model_context_window"].as_u64().filter(|&n| n > 0) {
        usage.insert("modelContextWindow".into(), json!(window));
    }
    Some(Value::Object(usage))
}

fn scan_lines_reverse(buf: &[u8]) -> Option<Value> {
    for raw in buf.rsplit(|&b| b == b'\n') {
        if raw.is_empty() {
            continue;
        }
        if let Ok(line) = std::str::from_utf8(raw)
            && let Some(usage) = parse_token_count_line(line.trim())
        {
            return Some(usage);
        }
    }
    None
}

/// Scans backwards from the end of a Codex rollout JSONL file to recover the
/// most recent `token_count` event without loading the session into `app-server`.
pub fn read_latest(path: PathBuf) -> Option<Value> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let floor = len.saturating_sub(MAX_SCAN);
    let mut cursor = len;
    let mut carry: Vec<u8> = Vec::new();
    while cursor > floor {
        let read_len = ((cursor - floor) as usize).min(CHUNK_SIZE);
        let start = cursor - read_len as u64;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut chunk = vec![0u8; read_len];
        file.read_exact(&mut chunk).ok()?;
        chunk.extend_from_slice(&carry);

        let split = if start > floor {
            match chunk.iter().position(|&b| b == b'\n') {
                Some(idx) => {
                    carry = chunk[..idx].to_vec();
                    idx + 1
                }
                None => {
                    carry = chunk;
                    cursor = start;
                    continue;
                }
            }
        } else {
            carry.clear();
            0
        };
        if let Some(usage) = scan_lines_reverse(&chunk[split..]) {
            return Some(usage);
        }
        cursor = start;
    }
    if !carry.is_empty()
        && let Ok(line) = std::str::from_utf8(&carry)
    {
        return parse_token_count_line(line.trim());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_latest_non_null_token_count_across_chunk_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let older = json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "last_token_usage": {
                        "input_tokens": 1000,
                        "cached_input_tokens": 500,
                        "output_tokens": 100,
                        "total_tokens": 1100
                    },
                    "model_context_window": 272000
                }
            }
        });
        let latest = json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "last_token_usage": {
                        "input_tokens": 172509,
                        "cached_input_tokens": 150030,
                        "output_tokens": 377,
                        "total_tokens": 172886
                    },
                    "total_token_usage": {
                        "input_tokens": 200000,
                        "cached_input_tokens": 150030,
                        "output_tokens": 500,
                        "total_tokens": 200500
                    },
                    "model_context_window": 875900
                }
            }
        });
        let null_heartbeat = json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": null
            }
        });
        // Pad more than CHUNK_SIZE after `latest` to exercise multi-chunk reverse scanning.
        let filler = format!(
            "{{\"type\":\"response_item\",\"text\":\"{}\"}}\n",
            "x".repeat(4000)
        );
        let mut content = format!("{older}\n{latest}\n");
        for _ in 0..20 {
            content.push_str(&filler);
        }
        content.push_str(&format!("{null_heartbeat}\n"));
        std::fs::write(&path, content).unwrap();

        let usage = read_latest(path).expect("should recover latest non-null token_count");
        assert_eq!(usage["modelContextWindow"], 875900);
        assert_eq!(usage["last"]["totalTokens"], 172886);
        assert_eq!(usage["last"]["cachedInputTokens"], 150030);
        assert_eq!(usage["last"]["inputTokens"], 172509);
        assert_eq!(usage["last"]["outputTokens"], 377);
        assert_eq!(usage["total"]["totalTokens"], 200500);
    }
}
