use super::{Item, UserPart, image_part};
use crate::references::{Kind, Reference};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub(super) fn user_content(v: &Value, item: &mut Item) {
    let Some(content) = v["content"].as_array() else {
        return;
    };
    let (raw, inline) = user_text(content, item);
    let (manifest, body) = split_manifest(&raw);
    let manifest = manifest_parts(manifest);
    let removed = raw.len() - body.len();
    item.body = if removed == 0 { raw } else { body.to_owned() };
    item.references.retain_mut(|(span, _)| {
        if span.start < removed {
            return false;
        }
        span.start -= removed;
        span.end -= removed;
        true
    });
    collect_parts(content, &inline, item);
    merge_manifest(manifest, &mut item.user_parts);
}

fn user_text<'a>(content: &'a [Value], item: &mut Item) -> (String, HashSet<&'a str>) {
    let refs = content
        .iter()
        .filter(|p| matches!(p["type"].as_str(), Some("mention" | "skill")))
        .filter_map(|part| Reference::deserialize(part).ok())
        .map(|reference| (reference.plain(), reference))
        .collect::<HashMap<_, _>>();
    let mut inline = HashSet::new();
    let mut raw = String::new();
    for (index, part) in content.iter().filter(|p| p["type"] == "text").enumerate() {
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
            raw.push_str(&label.replace("\r\n", "\n"));
            item.references.push((begin..raw.len(), reference.clone()));
            offset = end;
        }
        raw.push_str(&text[offset..].replace("\r\n", "\n"));
    }
    (raw, inline)
}

fn remote_input(part: &Value) -> Option<UserPart> {
    let image = part["type"] == "image";
    let alt = if image { "image_url" } else { "audio_url" };
    let url = part["url"]
        .as_str()
        .or_else(|| part[alt].as_str())
        .or_else(|| part[alt]["url"].as_str());
    let address = url.or_else(|| part["fileId"].as_str())?;
    Some(if !image {
        UserPart::Audio(address.into())
    } else if url.is_none() {
        UserPart::File(address.into())
    } else {
        image_part(address).unwrap_or_else(|| UserPart::ImageUrl(address.into()))
    })
}

fn collect_parts(content: &[Value], inline: &HashSet<&str>, item: &mut Item) {
    let parts = &mut item.user_parts;
    let mut attachments = Vec::new();
    for part in content {
        let path = part["path"].as_str();
        let input = match part["type"].as_str() {
            Some("localImage") => path.map(|p| UserPart::Image(p.into())),
            Some("localAudio") => path.map(|p| UserPart::Audio(p.to_owned())),
            Some("image" | "audio") => {
                let Some(input) = remote_input(part) else {
                    continue;
                };
                if !matches!(input, UserPart::ImageData(_)) {
                    item.remote_inputs.push((parts.len(), part.clone()));
                }
                Some(input)
            }
            Some("skill") => {
                let Some(path) = path else { continue };
                let name = part["name"].as_str().unwrap_or(path);
                if inline.contains(format!("${name}").as_str()) {
                    continue;
                }
                item.skills.push(Reference {
                    kind: Kind::Skill,
                    name: name.into(),
                    path: path.into(),
                });
                Some(UserPart::Skill(path.into()))
            }
            Some("mention") => {
                let Some(path) = path else { continue };
                if inline.contains(format!("@{path}").as_str()) {
                    continue;
                }
                attachments.push(path);
                Some(file_part(path))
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
}

fn split_manifest(raw: &str) -> (&str, &str) {
    let text = raw.trim_start();
    let manifest = text.lines().next().is_some_and(|line| {
        matches!(
            line.trim(),
            "# Files mentioned by the user:" | "# Files pasted by the user:"
        )
    });
    if !manifest {
        return ("", raw);
    }
    let Some(start) = request_line_start(text) else {
        return (text, raw);
    };
    let request = text[start..]
        .split_once('\n')
        .map_or("", |(_, request)| request);
    (&text[..start], request.trim_start_matches('\n'))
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

fn manifest_parts(manifest: &str) -> Vec<UserPart> {
    let mut parts = Vec::new();
    let mut pending_name = None;
    for line in manifest.lines().map(str::trim) {
        let (name, path) = if let Some(entry) = line.strip_prefix("## ") {
            let entry = entry.trim_end_matches(':').trim();
            let Some(start) = absolute_path_start(entry) else {
                pending_name = Some(entry);
                continue;
            };
            pending_name = None;
            (entry[..start].trim_end_matches(':').trim(), &entry[start..])
        } else if absolute_path_start(line) == Some(0)
            && let Some(name) = pending_name.take()
        {
            (name, line)
        } else {
            continue;
        };
        if is_image_path(path) || is_image_path(name) {
            parts.push(UserPart::Image(path.into()));
        } else {
            parts.push(file_part(path));
        }
    }
    parts
}

fn merge_manifest(manifest: Vec<UserPart>, parts: &mut Vec<UserPart>) {
    if manifest.is_empty() {
        return;
    }
    // A pasted image can be present both inline and in the file manifest.
    let mut embedded = parts
        .iter()
        .filter(|p| matches!(p, UserPart::ImageData(_) | UserPart::ImageUrl(_)))
        .count();
    for part in manifest {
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
