use crate::ChatId;
use crate::{
    State,
    attachments::{Attachment, Viewer},
    link_preview::{self, local::split_location},
    media::{ImageLoad, image_settled},
    ui,
    workbench::browser,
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
        .hover_brightness(if crate::ui::is_dark() { 1.2 } else { 0.8 })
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
    if browser::handles(s, address) {
        browser::open(s, address.trim().to_owned(), tx);
        return;
    }
    match Target::resolve(address, &s.current().workspace.project) {
        Ok(Target::Local(path)) => open_local(s, path, split_location(address.trim()).1, tx),
        Ok(target) => {
            if let Err(error) = target.open(s, tx) {
                s.notices.report(error)
            }
        }
        Err(error) => s.notices.report(error),
    }
}

pub fn open_local(
    s: &mut State,
    path: PathBuf,
    location: Option<link_preview::local::Location>,
    tx: &mut Tx,
) {
    if location.is_none() && s.prefs.browser.enabled && browser::html(&path) && path.is_file() {
        browser::open_html(s, &path, tx);
        return;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if path.is_file()
        && matches!(Attachment::from(path.clone()), Attachment::File(_))
        && !crate::wallpaper::VIDEOS.contains(&ext.as_str())
        && !matches!(
            ext.as_str(),
            "pdf"
                | "doc"
                | "docx"
                | "ppt"
                | "pptx"
                | "xlsx"
                | "xls"
                | "mkv"
                | "avi"
                | "webm"
                | "zip"
                | "rar"
                | "7z"
                | "gz"
                | "exe"
                | "com"
                | "lnk"
                | "url"
                | "msi"
                | "scr"
                | "app"
        )
    {
        crate::workbench::reader::open(s, path, location, tx);
    } else if let Err(error) = Target::Local(path).open(s, tx) {
        s.notices.report(error);
    }
}

pub fn external(
    s: &mut State,
    path: &Path,
    location: Option<link_preview::local::Location>,
    tx: &mut Tx,
) {
    let editor = s.prefs.editor.trim();
    if editor.is_empty() {
        if let Err(error) = Target::Local(path.to_owned()).open(s, tx) {
            s.notices.report(error);
        }
        return;
    }
    let mut cmd = crate::desktop::environment::command(editor);
    if matches!(editor, "code" | "cursor" | "zed")
        && let Some(location) = location
    {
        if editor != "zed" {
            cmd.arg("-g");
        }
        cmd.arg(format!("{}{}", path.display(), location.editor_suffix()));
    } else {
        cmd.arg(path);
    }
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => s.notices.report(format!("无法启动编辑器，{error}")),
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
