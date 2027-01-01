use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::{io::Cursor, path::Path};

fn recording(path: &Path) {
    let mut writer = WavWriter::create(
        path,
        WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        },
    )
    .unwrap();
    for n in 0..16000i16 {
        writer.write_sample(n).unwrap();
        writer.write_sample(-n).unwrap();
    }
    writer.finalize().unwrap();
}

fn call(root: &Path, arguments: Value) -> Value {
    let request = json!({"id":"check", "method":"tools/call", "params":{"name":"listen_audio", "arguments":arguments}});
    let mut reply = server::reply(&request, &[root.canonicalize().unwrap()]).unwrap();
    assert_eq!(reply["id"], "check");
    reply["result"].take()
}

#[test]
fn listen_returns_native_audio_at_the_requested_frame_and_clamps_at_eof() {
    let dir = tempfile::tempdir().unwrap();
    let name = "录音 sample.WAV";
    recording(&dir.path().join(name));
    let result = call(
        dir.path(),
        json!({"path":name, "start_seconds":0.25, "duration_seconds":5}),
    );
    let block = &result["content"][0];
    assert_eq!(block["type"], "audio");
    assert_eq!(block["mimeType"], "audio/wav");
    let bytes = STANDARD.decode(block["data"].as_str().unwrap()).unwrap();
    let mut wav = WavReader::new(Cursor::new(bytes)).unwrap();
    assert_eq!(wav.duration(), 14000);
    assert_eq!(wav.spec().channels, 2);
    assert_eq!(
        wav.samples::<i16>()
            .take(2)
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        [2000, -2000]
    );
    let item = crate::items::Item::parse(
        "turn",
        &json!({
            "id":"call", "type":"mcpToolCall", "tool":"listen_audio", "result":result
        }),
        false,
    )
    .unwrap();
    assert!(item.body.is_empty());
    assert!(
        matches!(&item.user_parts[..], [crate::items::UserPart::Audio(url)] if url.starts_with("data:audio/wav;base64,"))
    );
}

#[test]
fn rejects_out_of_scope_files_and_invalid_intervals() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir(&root).unwrap();
    recording(&dir.path().join("outside.wav"));
    recording(&root.join("sound.wav"));
    std::fs::write(root.join("invalid.wav"), b"not audio").unwrap();
    for arguments in [
        json!({"path":"../outside.wav"}),
        json!({"path":"invalid.wav"}),
        json!({"path":"sound.wav","start_seconds":-0.01}),
        json!({"path":"sound.wav","start_seconds":2.0}),
        json!({"path":"sound.wav","duration_seconds":0}),
        json!({"path":"sound.wav","duration_seconds":61}),
    ] {
        let result = call(&root, arguments);
        assert_eq!(result["isError"], true);
        assert_eq!(result["content"][0]["type"], "text");
    }
}
