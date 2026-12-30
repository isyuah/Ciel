use super::editing;
use crate::{State, attachments::Attachment, references::Inline, ui::*};
use rune::{Color, El, Tx, col, icon};
use rune_theme_opencode::icons as ic;
use rune_url::Url;
use std::path::PathBuf;

type OpenProject = fn(&mut State, PathBuf, &mut Tx);

fn project_zone(tx: &Tx, width: f32) -> bool {
    let mods = tx.drag_mods();
    mods.shift
        || mods.alt
        || mods.ctrl
        || mods.cmd
        || tx
            .drop_point()
            .is_some_and(|p| p.x < width && p.y >= TITLEBAR_HEIGHT)
}

fn reveal(s: &mut State, tx: &mut Tx) {
    s.suggest.recall = None;
    s.suggest.drop_hover = None;
    s.menu = None;
    s.link_menu = None;
    s.viewer = None;
    s.stress = false;
    if s.settings {
        s.toggle_settings();
    }
    s.save_draft(s.sessions.active);
    tx.focus("prompt", false);
    tx.follow_edge();
}

fn paths(s: &mut State, files: &[PathBuf], project: bool, open: OpenProject, tx: &mut Tx) {
    let mut directories = vec![];
    let draft = &mut s.sessions.current_mut().input.draft;
    for path in files {
        if project && path.is_dir() {
            directories.push(path);
        } else {
            draft.files.push(Attachment::from(path.clone()));
        }
    }
    reveal(s, tx);
    for dir in directories {
        open(s, dir.clone(), tx);
    }
}

fn insert_url(s: &mut State, source: &str, url: &Url) {
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let (a, b) = edit.range();
    let file = Attachment::from(PathBuf::from(url.path()));
    let (mark, title) = match file {
        Attachment::Image(_) => (Inline::Image(source), "图片"),
        Attachment::Audio(_) => (Inline::Audio(source), "音频"),
        _ if source.starts_with("data:image/") => (Inline::Image(source), "图片"),
        _ if source.starts_with("data:audio/") => (Inline::Audio(source), "音频"),
        _ => (Inline::Text(source), "链接"),
    };
    let name = if url.scheme() == "data" {
        title.to_owned()
    } else {
        let file_name = file.name();
        let label = if file_name.is_empty() || file_name == "/" {
            url.host_str().unwrap_or(title)
        } else {
            &file_name
        };
        format!("{title} · {}", label.chars().take(48).collect::<String>())
    };
    mark.insert(edit, a..b, &name);
}

fn text(s: &mut State, body: &str, project: bool, open: OpenProject, tx: &mut Tx) {
    let links = body
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| Url::parse(line.trim()).map(|url| (line.trim(), url)))
        .collect::<Result<Vec<_>, _>>();
    if let Ok(links) = links
        && !links.is_empty()
        && links
            .iter()
            .all(|(_, url)| matches!(url.scheme(), "http" | "https" | "file" | "data"))
    {
        let mut local = vec![];
        for (source, url) in links {
            if url.scheme() == "file" {
                match url.to_file_path() {
                    Ok(path) => local.push(path),
                    Err(()) => s.toast("无法解析拖入的文件路径"),
                }
            } else {
                insert_url(s, source, &url);
            }
        }
        paths(s, &local, project, open, tx);
    } else {
        let edit = &mut s.sessions.current_mut().input.draft.text;
        if !editing::insert_text(edit, body) {
            edit.insert(body);
        }
        reveal(s, tx);
    }
}

pub fn drop_target(s: &State, mut root: El, sidebar_width: f32, open: OpenProject) -> El {
    if let Some(project) = s.suggest.drop_hover {
        let caption = if project {
            "松开以打开项目"
        } else {
            "松开以添加到当前对话"
        };
        root = root.child(appear(
            col()
                .key("composer-drop")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .center()
                .backdrop_blur(frost(12.))
                .fill(modal_scrim(false))
                .child(
                    floating_panel()
                        .center()
                        .gap(10.)
                        .padding(24.)
                        .child(
                            icon(
                                if project {
                                    &ic::FOLDER_ADD_LEFT
                                } else {
                                    &ic::PLUS
                                },
                                29.,
                            )
                            .color(Color::WHITE),
                        )
                        .child(label(caption, 16., 580.))
                        .child(
                            label("按住 Shift 或将文件夹拖到侧栏可打开项目", 13., 450.)
                                .color(muted()),
                        ),
                ),
        ));
    }
    root.on_drop_hover(move |s: &mut State, hover, tx| {
        s.suggest.drop_hover = hover.then(|| {
            project_zone(tx, sidebar_width)
                && tx
                    .drag_paths()
                    .is_some_and(|paths| paths.iter().any(|p| p.is_dir()))
        });
    })
    .on_drop_move(move |s: &mut State, _, tx| {
        s.suggest.drop_hover = Some(
            project_zone(tx, sidebar_width)
                && tx
                    .drag_paths()
                    .is_some_and(|paths| paths.iter().any(|p| p.is_dir())),
        );
    })
    .on_drop_files(move |s: &mut State, files, tx| {
        paths(s, files, project_zone(tx, sidebar_width), open, tx)
    })
    .on_drop_text(move |s: &mut State, source, tx| {
        text(s, source, project_zone(tx, sidebar_width), open, tx)
    })
    .on_drop_offer(move |s: &mut State, offer, tx| {
        let id = offer.id();
        let Some(mime) = offer
            .mimes()
            .iter()
            .find(|m| m.starts_with("image/") || m.starts_with("audio/"))
            .or_else(|| {
                offer
                    .mimes()
                    .iter()
                    .find(|m| m.as_str() == "text/uri-list" || m.starts_with("text/plain"))
            })
            .cloned()
        else {
            tx.finish_drop(id, None);
            s.toast("无法读取此拖放格式");
            return;
        };
        let chat = s.sessions.active;
        let editing = s.current().outbox.editing.as_ref().map(|e| e.id);
        let project = project_zone(tx, sidebar_width);
        tx.read_drop_format(
            id,
            mime.clone(),
            64 * 1024 * 1024,
            move |s: &mut State, result, tx| {
                if s.sessions.active != chat
                    || editing != s.current().outbox.editing.as_ref().map(|e| e.id)
                {
                    tx.finish_drop(id, None);
                    return;
                }
                match result {
                    Ok(bytes) if mime.starts_with("text/") => match String::from_utf8(bytes) {
                        Ok(value) => text(s, &value, project, open, tx),
                        Err(_) => {
                            s.toast("拖入的文本编码无效");
                            tx.finish_drop(id, None);
                            return;
                        }
                    },
                    Ok(bytes) => {
                        use base64::{Engine, engine::general_purpose::STANDARD};
                        let url = format!("data:{mime};base64,{}", STANDARD.encode(bytes));
                        let edit = &mut s.sessions[chat].input.draft.text;
                        let (a, b) = edit.range();
                        if mime.starts_with("image/") {
                            Inline::Image(&url).insert(edit, a..b, "图片");
                        } else {
                            Inline::Audio(&url).insert(edit, a..b, "音频");
                        }
                        reveal(s, tx);
                    }
                    Err(error) => {
                        s.toast(format!("拖入附件失败 · {error}"));
                        tx.finish_drop(id, None);
                        return;
                    }
                }
                tx.finish_drop(id, Some(rune::DragOperation::Copy));
            },
        );
    })
}
