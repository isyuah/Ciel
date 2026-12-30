use super::{Request, send};
use crate::ChatId;
use crate::{
    State,
    items::{Item, Kind, UserPart},
};
use rune::{FileDialogOptions, Tx};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

// Keep partial output beside the destination so the final rename stays on one volume.
pub(super) struct Export {
    path: PathBuf,
    temporary: PathBuf,
    output: Option<BufWriter<File>>,
    cursors: HashSet<String>,
}

impl Drop for Export {
    fn drop(&mut self) {
        if self.output.take().is_some() {
            let _ = fs::remove_file(&self.temporary);
        }
    }
}

impl Export {
    fn create(path: PathBuf, title: &str, project: &str) -> io::Result<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!(".ciel-{}-{serial}.tmp", std::process::id()));
        let file = File::create_new(&temporary)?;
        let mut export = Self {
            path,
            temporary,
            output: Some(BufWriter::new(file)),
            cursors: HashSet::new(),
        };
        let out = export.output.as_mut().unwrap();
        writeln!(out, "# {}", title.replace(['\r', '\n'], " "))?;
        if !project.is_empty() {
            writeln!(out, "\n项目：{project}")?;
        }
        Ok(export)
    }

    fn finish(mut self) -> io::Result<()> {
        self.output.as_mut().unwrap().flush()?;
        drop(self.output.take());
        fs::rename(&self.temporary, &self.path).inspect_err(|_| {
            let _ = fs::remove_file(&self.temporary);
        })
    }
}

pub fn export(s: &mut State, id: ChatId, tx: &mut Tx) {
    s.menu = None;
    let chat = &s.sessions[id];
    if chat.meta.thread.is_none() || chat.meta.deleted {
        s.toast("请选择已保存的对话");
        return;
    }
    if s.nav.exports.contains_key(&id) {
        s.toast("正在导出对话");
        return;
    }
    let name: String = chat
        .title()
        .chars()
        .take(60)
        .map(|ch| {
            if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let mut options = FileDialogOptions::new()
        .filter("Markdown", &["md"])
        .confirm_label("导出");
    options.file_name = Some(format!("Ciel - {}.md", name.trim()));
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => start(s, id, path),
        Ok(None) => (),
        Err(error) => s.notices.report(error.to_string()),
    });
}

pub(super) fn start(s: &mut State, id: ChatId, path: PathBuf) {
    if s.sessions[id].meta.deleted {
        s.toast("对话已删除");
        return;
    }
    if s.nav.exports.contains_key(&id) || s.nav.exports.values().any(|e| e.path == path) {
        s.toast("该对话或文件正在导出");
        return;
    }
    match Export::create(path, &s.sessions[id].title(), &super::project_name(s, id)) {
        Ok(export) => {
            s.nav.exports.insert(id, export);
            request(s, id, None);
        }
        Err(error) => s.notices.report(format!("无法创建 Markdown 文件，{error}")),
    }
}

fn request(s: &mut State, id: ChatId, cursor: Option<&str>) {
    send(
        s,
        Request::Export(id),
        json!({
            "threadId": s.sessions[id].meta.thread, "cursor": cursor, "limit": 24,
            "sortDirection": "asc", "itemsView": "full"
        }),
    );
}

pub(super) fn page(s: &mut State, id: ChatId, response: &Value) -> Result<(), String> {
    // Delete and disconnect cancel the export even if a response was already queued.
    let Some(mut export) = s.nav.exports.remove(&id) else {
        return Ok(());
    };
    let turns = response["data"].as_array().ok_or("无法解析会话历史")?;
    for turn in turns {
        let key = turn["id"].as_str().ok_or("会话轮次缺少 ID")?;
        if turn.get("itemsView").is_some_and(|view| view != "full") {
            return Err("会话历史未完整加载".into());
        }
        for value in turn["items"].as_array().ok_or("会话轮次缺少消息列表")? {
            if !matches!(
                value["type"].as_str(),
                Some("userMessage" | "agentMessage" | "plan")
            ) {
                continue;
            }
            let item = Item::parse(key, value, false).ok_or("无法解析对话消息")?;
            message(export.output.as_mut().unwrap(), &item)
                .map_err(|e| format!("无法写入 Markdown，{e}"))?;
        }
    }
    match &response["nextCursor"] {
        Value::String(cursor) => {
            if !export.cursors.insert(cursor.clone()) {
                return Err("会话历史分页游标重复".into());
            }
            s.nav.exports.insert(id, export);
            request(s, id, Some(cursor));
        }
        Value::Null => {
            export
                .finish()
                .map_err(|e| format!("无法保存 Markdown，{e}"))?;
            s.toast("已导出对话 Markdown");
        }
        _ => return Err("无效的会话历史分页游标".into()),
    }
    Ok(())
}

fn message(out: &mut impl Write, item: &Item) -> io::Result<()> {
    let heading = match item.kind {
        Kind::User => "用户",
        Kind::Reply => "Codex",
        Kind::Plan => "计划",
        _ => unreachable!(),
    };
    if item.body.is_empty() && item.user_parts.is_empty() {
        return Ok(());
    }
    writeln!(out, "\n## {heading}\n")?;
    if !item.body.is_empty() {
        writeln!(out, "{}", item.body)?;
    }
    for part in &item.user_parts {
        match part {
            UserPart::Image(path) => writeln!(out, "- 图片：{}", path.display())?,
            UserPart::ImageData(_) | UserPart::ImageUrl(_) => writeln!(out, "- 图片附件")?,
            UserPart::Audio(_) => writeln!(out, "- 音频附件")?,
            UserPart::File(path) => writeln!(out, "- 文件：{path}")?,
            UserPart::Skill(path) => writeln!(out, "- 技能：{path}")?,
        }
    }
    Ok(())
}
