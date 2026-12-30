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
fn request_line_start(text: &str) -> Option<usize> {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim() == "## My request:" {
            return Some(offset);
        }
        offset += line.len();
    }
    None
}

fn clean_user_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let text = normalized.trim_start();
    let manifest = text.lines().next().is_some_and(|line| {
        matches!(
            line.trim(),
            "# Files mentioned by the user:" | "# Files pasted by the user:"
        )
    });
    if manifest && let Some(start) = request_line_start(text) {
        let request = text[start..]
            .split_once('\n')
            .map_or("", |(_, request)| request);
        return request.trim_start_matches('\n').to_owned();
    }
    normalized
}

fn absolute_path_start(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    for start in 0..bytes.len().saturating_sub(2) {
        if bytes[start].is_ascii_alphabetic()
            && bytes[start + 1] == b':'
            && matches!(bytes[start + 2], b'/' | b'\\')
        {
            return Some(start);
        }
    }
    value.find("//").or_else(|| value.find("\\\\")).or_else(|| {
        value
            .starts_with('/')
            .then_some(0)
            .or_else(|| value.find(": /").map(|i| i + 2))
    })
}

fn is_image_path(path: &str) -> bool {
    matches!(
        path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()),
        Some(ext) if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" | "svg" | "ico")
    )
}

fn file_part(path: &str) -> UserPart {
    if matches!(
        crate::attachments::Attachment::from(PathBuf::from(path)),
        crate::attachments::Attachment::Audio(_)
    ) {
        UserPart::Audio(path.into())
    } else {
        UserPart::File(path.into())
    }
}
fn manifest_parts(text: &str) -> Vec<UserPart> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim_start();
    let manifest = text.lines().next().is_some_and(|line| {
        matches!(
            line.trim(),
            "# Files mentioned by the user:" | "# Files pasted by the user:"
        )
    });
    if !manifest {
        return vec![];
    }
    let manifest = request_line_start(text).map_or(text, |start| &text[..start]);
    let mut parts = Vec::new();
    let mut pending_name = None;
    for line in manifest.lines().map(str::trim) {
        if let Some(entry) = line.strip_prefix("## ") {
            let entry = entry.trim_end_matches(':').trim();
            let path_start = absolute_path_start(entry);
            let name =
                path_start.map_or(entry, |start| entry[..start].trim_end_matches(':').trim());
            if let Some(start) = path_start {
                let path = &entry[start..];
                if is_image_path(path) || is_image_path(name) {
                    parts.push(UserPart::Image(path.into()));
                } else {
                    parts.push(file_part(path));
                }
                pending_name = None;
            } else {
                pending_name = Some(name.to_owned());
            }
            continue;
        }
        let Some(name) = pending_name.take() else {
            continue;
        };
        if absolute_path_start(line) == Some(0) {
            if is_image_path(line) || is_image_path(&name) {
                parts.push(UserPart::Image(line.into()));
            } else {
                parts.push(file_part(line));
            }
        } else {
            pending_name = Some(name);
        }
    }
    parts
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

pub(super) fn user_content(v: &Value, item: &mut Item) {
    let content = v["content"].as_array().into_iter().flatten();
    let refs = content
        .clone()
        .filter_map(|p| {
            if !matches!(p["type"].as_str(), Some("mention" | "skill")) {
                return None;
            }
            let r: crate::references::Reference = serde_json::from_value(p.clone()).ok()?;
            let key = match r.kind {
                crate::references::Kind::Mention => format!("@{}", r.path),
                crate::references::Kind::Skill => format!("${}", r.name),
            };
            Some((key, r))
        })
        .collect::<HashMap<_, _>>();
    let mut inline = std::collections::HashSet::new();
    let mut raw = String::new();
    for (index, part) in content.clone().filter(|p| p["type"] == "text").enumerate() {
        if index > 0 {
            raw.push('\n');
        }
        let text = part["text"].as_str().unwrap_or_default();
        let mut offset = 0;
        for element in part["text_elements"].as_array().into_iter().flatten() {
            let range = &element["byteRange"];
            let (Some(start), Some(end), Some(label)) = (
                range["start"].as_u64(),
                range["end"].as_u64(),
                element["placeholder"].as_str(),
            ) else {
                continue;
            };
            let (start, end) = (start as usize, end as usize);
            let Some(value) = text.get(start..end) else {
                continue;
            };
            let Some(reference) = refs.get(value) else {
                continue;
            };
            if start < offset || label.is_empty() {
                continue;
            }
            inline.insert(value);
            raw.push_str(&text[offset..start].replace("\r\n", "\n"));
            let begin = raw.len();
            raw.push_str(label);
            item.references.push((begin..raw.len(), reference.clone()));
            offset = end;
        }
        raw.push_str(&text[offset..].replace("\r\n", "\n"));
    }
    item.body = clean_user_text(&raw);
    let removed = raw.len() - item.body.len();
    item.references.retain_mut(|(span, _)| {
        if span.start < removed {
            return false;
        }
        span.start -= removed;
        span.end -= removed;
        true
    });
    let parts = &mut item.user_parts;
    let mut attachments = Vec::new();
    for part in content {
        let path = part["path"].as_str();
        let input = match part["type"].as_str() {
            Some("localImage") => path.map(|p| UserPart::Image(p.into())),
            Some("localAudio") => path.map(|p| UserPart::Audio(p.to_owned())),
            Some("image" | "audio") => {
                let image = part["type"] == "image";
                let alt = if image { "image_url" } else { "audio_url" };
                let url = part["url"]
                    .as_str()
                    .or_else(|| part[alt].as_str())
                    .or_else(|| part[alt]["url"].as_str());
                let Some(address) = url.or_else(|| part["fileId"].as_str()) else {
                    continue;
                };
                let input = if !image {
                    UserPart::Audio(address.into())
                } else if url.is_none() {
                    UserPart::File(address.into())
                } else {
                    image_part(address).unwrap_or_else(|| UserPart::ImageUrl(address.into()))
                };
                if !matches!(input, UserPart::ImageData(_)) {
                    item.remote_inputs.push((parts.len(), part.clone()));
                }
                Some(input)
            }
            Some("mention" | "skill") => {
                let Some(path) = path else { continue };
                let name = part["name"].as_str().unwrap_or(path);
                if part["type"] == "skill" {
                    if inline.contains(format!("${name}").as_str()) {
                        continue;
                    }
                    item.skills.push(crate::references::Reference {
                        kind: crate::references::Kind::Skill,
                        name: name.into(),
                        path: path.into(),
                    });
                    Some(UserPart::Skill(path.into()))
                } else {
                    if inline.contains(format!("@{path}").as_str()) {
                        continue;
                    }
                    attachments.push(path);
                    Some(file_part(path))
                }
            }
            _ => None,
        };
        parts.extend(input);
    }
    // Draft::input appends a plaintext @path for each separate file mention.
    for path in attachments.into_iter().rev() {
        if let Some(prefix) = item.body.strip_suffix(&format!("\n@{path}")) {
            item.body.truncate(prefix.len());
        } else {
            break;
        }
    }
    // A pasted image can be present both inline and in the file manifest.
    let mut embedded = parts
        .iter()
        .filter(|p| matches!(p, UserPart::ImageData(_) | UserPart::ImageUrl(_)))
        .count();
    for part in manifest_parts(&raw) {
        if parts.contains(&part) {
            continue;
        }
        if matches!(part, UserPart::Image(_)) && embedded > 0 {
            embedded -= 1;
            continue;
        }
        parts.push(part);
    }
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
