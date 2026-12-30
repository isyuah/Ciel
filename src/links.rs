use crate::ChatId;
use crate::{
    State,
    attachments::{Attachment, Viewer},
    link_preview::{self, local::split_location},
    media::{ImageLoad, image_settled},
    ui,
};
use rune::{Align, Cursor, El, PointerPress, Side, Tx, el};
use rune_kit::Markdown;
use rune_theme_opencode::icons as ic;
use rune_url::{Url, percent_decode_str};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) enum Target {
    Web(String),
    Local(PathBuf),
}

pub(crate) fn thread_id(address: &str) -> Option<&str> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let path = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let id = match scheme {
        "codex" => path
            .strip_prefix("threads/")
            .or_else(|| path.strip_prefix("thread/"))?,
        "thread" | "conversation" => path,
        _ => return None,
    };
    (!id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then_some(id)
}

impl Target {
    pub(crate) fn resolve(address: &str, project: &Path) -> Result<Self, &'static str> {
        let address = address.trim();
        let scheme = address.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
        match scheme.as_deref() {
            Some("http" | "https" | "mailto") => return Ok(Self::Web(address.to_owned())),
            Some("file") => {
                let url = Url::parse(split_location(address).0).map_err(|_| "文件链接格式无效")?;
                if url.host_str().is_some_and(|host| !host.is_empty()) {
                    return Err("仅支持本机文件链接");
                }
                let path = url.to_file_path().map_err(|_| "文件路径无效")?;
                return Ok(Self::Local(path));
            }
            _ => (),
        }
        let (path, _) = split_location(address);
        let raw = percent_decode_str(path)
            .decode_utf8()
            .map_err(|_| "文件路径编码无效")?;
        let path = raw.replace('\\', "/");
        let path = if cfg!(windows) && path.as_bytes().get(2..4) == Some(b":/") {
            path.strip_prefix('/').unwrap_or(&path)
        } else {
            &path
        };
        if path.is_empty() || path.starts_with("//") || path.contains('\0') {
            return Err("本地文件路径无效");
        }
        if let Some((prefix, rest)) = path.split_once(':')
            && !(prefix.len() == 1
                && prefix.as_bytes()[0].is_ascii_alphabetic()
                && rest.starts_with('/'))
        {
            return Err("暂不支持此类链接");
        }
        Ok(Self::Local(project.join(path)))
    }

    fn open(self, state: &mut State, tx: &mut Tx) -> Result<(), String> {
        match self {
            Self::Web(url) => tx.open_url(&url).map_err(|e| e.to_string()),
            Self::Local(path) => {
                if !path.try_exists().map_err(|e| e.to_string())? {
                    return Err(format!("找不到文件 {}", path.display()));
                }
                if let image @ Attachment::Image(_) = Attachment::from(path.clone()) {
                    state.viewer = Some(Viewer::new(&image, None));
                    return Ok(());
                }
                // Hand media and documents to the OS. Reveal scripts and executables as files.
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                match ext.as_str() {
                    "exe" | "cmd" | "bat" | "com" | "ps1" | "vbs" | "js" | "lnk" | "url"
                    | "msi" | "scr" | "sh" | "py" | "app" => tx.reveal_path(path),
                    _ => tx.open_path(path),
                }
                .map_err(|e| e.to_string())
            }
        }
    }
}

pub fn link(tile: El, target: &str) -> El {
    let address = target.to_owned();
    let context = address.clone();
    tile.focusable(true)
        .role("link")
        .label(target.to_owned())
        .hover_brightness(1.2)
        .on_press(move |s: &mut State, tx: &mut Tx| open(s, &address, tx))
        .on_secondary_press(move |s: &mut State, p, tx| LinkMenu::show(s, &context, p, tx))
}

pub fn open(s: &mut State, address: &str, tx: &mut Tx) {
    s.link_preview.dismiss();
    if let Some(thread) = thread_id(address) {
        if let Some(&id) = s.sessions.threads.get(thread) {
            s.select(id, tx);
        } else if s.rpc.ready {
            s.open_thread(thread);
        } else {
            s.toast("请先连接 Codex");
        }
        return;
    }
    let target = Target::resolve(address, &s.current().workspace.project).map_err(str::to_owned);
    if let Ok(Target::Local(path)) = &target
        && path.is_file()
        && matches!(s.prefs.editor.as_str(), "code" | "cursor" | "zed")
        && !matches!(
            Attachment::from(path.clone()),
            Attachment::Image(_) | Attachment::Audio(_)
        )
    {
        let location = split_location(address.trim())
            .1
            .map(|loc| loc.editor_suffix())
            .unwrap_or_default();
        let mut cmd = std::process::Command::new(&s.prefs.editor);
        if !location.is_empty() && s.prefs.editor != "zed" {
            cmd.arg("-g");
        }
        if let Err(error) = cmd.arg(format!("{}{location}", path.display())).spawn() {
            s.notices.report(format!("无法启动编辑器，{error}"));
        }
        return;
    }
    if let Err(error) = target.and_then(|t| t.open(s, tx)) {
        s.notices.report(error);
    }
}

mod inline;
mod markdown;
mod menu;
#[cfg(test)]
mod tests;

pub use inline::{InlineImages, InlineSource};
pub use markdown::wire;
pub use menu::LinkMenu;
