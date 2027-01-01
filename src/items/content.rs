use super::*;

pub(super) fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) fn heading(text: &str) -> Option<&str> {
    let line = text.trim_start().lines().next()?;
    let line = line.trim_start_matches(['#', ' ', '*', '_']);
    let title = line
        .split_once("**")
        .map_or(line, |(title, _)| title)
        .trim_end_matches(['*', '_', ' ']);
    (!title.is_empty()).then_some(title)
}

pub(super) fn without_heading<'a>(text: &'a str, title: &str) -> &'a str {
    let first = text.trim_start();
    let (line, rest) = first.split_once('\n').unwrap_or((first, ""));
    let plain = line
        .trim()
        .trim_start_matches(['#', ' ', '*', '_'])
        .trim_end_matches(['*', '_', ' ']);
    if plain == title {
        rest.trim_start_matches(['\r', '\n'])
    } else {
        text
    }
}

pub fn image_part(src: &str) -> Option<UserPart> {
    if let Some(data) = src.strip_prefix("data:image/") {
        let (meta, encoded) = data.split_once(',')?;
        return meta
            .ends_with(";base64")
            .then(|| STANDARD.decode(encoded).ok())
            .flatten()
            .filter(|bytes| !bytes.is_empty())
            .map(|bytes| UserPart::ImageData(bytes.into()));
    }
    if src.starts_with("http://") || src.starts_with("https://") {
        return Some(UserPart::ImageUrl(src.to_owned()));
    }
    if src.starts_with("file:") {
        return rune_url::Url::parse(src)
            .ok()?
            .to_file_path()
            .ok()
            .map(UserPart::Image);
    }
    if src.is_empty() || src.contains("://") || src.starts_with("data:") {
        return None;
    }
    let path = rune_url::percent_decode_str(src).decode_utf8().ok()?;
    let path = if cfg!(windows) && path.as_bytes().get(2..4) == Some(b":/") {
        path.strip_prefix('/').unwrap_or(&path)
    } else {
        &path
    };
    Some(UserPart::Image(path.into()))
}

pub(super) fn text_list(v: &Value, field: &str) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part[field].as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(super) fn output_parts(item: &mut Item, parts: &Value) {
    let mut text = Vec::new();
    for part in parts.as_array().into_iter().flatten() {
        match part["type"].as_str() {
            Some("inputImage" | "input_image") => {
                if let Some(image) = part["imageUrl"]
                    .as_str()
                    .or_else(|| part["image_url"].as_str())
                    .and_then(image_part)
                {
                    item.user_parts.push(image);
                } else {
                    text.push(
                        part["file_id"]
                            .as_str()
                            .unwrap_or("图片数据不可用")
                            .to_owned(),
                    );
                }
            }
            Some("inputAudio" | "input_audio") => {
                if let Some(url) = part["audioUrl"]
                    .as_str()
                    .or_else(|| part["audio_url"].as_str())
                {
                    item.user_parts.push(UserPart::Audio(url.into()));
                } else if let Some(id) = part["file_id"].as_str() {
                    text.push(id.into());
                }
            }
            Some("audio") => {
                if let (Some(mime), Some(data)) = (part["mimeType"].as_str(), part["data"].as_str())
                    && mime.starts_with("audio/")
                    && !data.is_empty()
                {
                    item.user_parts
                        .push(UserPart::Audio(format!("data:{mime};base64,{data}")));
                } else {
                    text.push("音频数据不可用".into());
                }
            }
            Some("image") if part["data"].is_string() => {
                match STANDARD.decode(part["data"].as_str().unwrap()) {
                    Ok(bytes) => item.user_parts.push(UserPart::ImageData(bytes.into())),
                    Err(_) => text.push("图片数据解码失败".to_owned()),
                }
            }
            Some("encrypted_content") => text.push("已加密的输出".into()),
            _ => text.push(
                part["text"]
                    .as_str()
                    .map_or_else(|| format!("{part:#}"), str::to_owned),
            ),
        }
    }
    item.body = text.join("\n\n");
}
