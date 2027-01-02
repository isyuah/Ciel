use super::{State, Tx, reader};
use crate::{Menu, references::Reference, ui::*};
use rune::{El, Latest, ScrollSpec, TextEdit, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Tree {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    rows: Vec<Entry>,
    scan: Option<Latest<io::Result<Vec<Entry>>>>,
    action: Option<(Action, PathBuf)>,
    name: TextEdit,
    error: Option<String>,
    version: u64,
}
struct Entry {
    path: PathBuf,
    depth: usize,
    directory: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Menu,
    Create,
    Rename,
    Delete,
}

fn entries(root: &Path, expanded: &HashSet<PathBuf>) -> io::Result<Vec<Entry>> {
    fn visit(
        dir: &Path,
        depth: usize,
        expanded: &HashSet<PathBuf>,
        out: &mut Vec<Entry>,
    ) -> io::Result<()> {
        let mut entries = Vec::new();
        for item in fs::read_dir(dir)? {
            let item = item?;
            if item.file_name() == ".git" {
                continue;
            }
            entries.push(Entry {
                path: item.path(),
                depth,
                directory: item.file_type()?.is_dir(),
            });
        }
        entries.sort_by_cached_key(|e| {
            (
                !e.directory,
                e.path.file_name().unwrap().to_string_lossy().to_lowercase(),
            )
        });
        for entry in entries {
            let child =
                (entry.directory && expanded.contains(&entry.path)).then(|| entry.path.clone());
            out.push(entry);
            if let Some(child) = child {
                visit(&child, depth + 1, expanded, out)?;
            }
        }
        Ok(())
    }
    let mut rows = Vec::new();
    visit(root, 0, expanded, &mut rows)?;
    Ok(rows)
}
fn scan(s: &mut State) {
    let tree = &mut s.workbench.tree;
    tree.action = None;
    tree.error = None;
    let job = tree
        .scan
        .get_or_insert_with(|| Latest::new(s.waker.clone().unwrap()));
    job.request(
        (tree.root.clone(), tree.expanded.clone()),
        |(root, expanded)| entries(&root, &expanded),
    );
}
pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    let root = s.current().workspace.project.clone();
    if root.as_os_str().is_empty() || s.current().workspace.loose {
        s.toast("请先打开项目目录");
        return;
    }
    if s.workbench.tree.root != root {
        s.workbench.tree = Tree {
            root,
            ..Default::default()
        };
    }
    s.menu = Some(Menu::Tree);
    s.git.refresh = true;
    scan(s);
    tx.request_poll();
}
pub(super) fn poll(s: &mut State) -> bool {
    if s.menu != Some(Menu::Tree) {
        return false;
    }
    if s.workbench.tree.root != s.current().workspace.project {
        s.menu = None;
        return true;
    }
    let tree = &mut s.workbench.tree;
    let Some(result) = tree.scan.as_ref().and_then(Latest::take) else {
        return false;
    };
    match result {
        Ok(rows) => {
            tree.rows = rows;
            tree.version += 1;
        }
        Err(e) => {
            tracing::warn!(stage="project-tree",kind=?e.kind(),"目录读取失败");
            tree.error = Some(e.to_string());
        }
    }
    true
}
fn choose(s: &mut State, action: Action, path: PathBuf, tx: &mut Tx) {
    let tree = &mut s.workbench.tree;
    tree.error = None;
    tree.name = if action == Action::Rename {
        TextEdit::new(path.file_name().unwrap().to_string_lossy())
    } else {
        TextEdit::default()
    };
    tree.action = Some((action, path));
    if matches!(action, Action::Create | Action::Rename) {
        tx.focus("tree-name", true);
    }
}
fn child(dir: &Path, name: &str) -> io::Result<PathBuf> {
    if !matches!(
        Path::new(name).components().next(),
        Some(Component::Normal(_))
    ) || name.contains(['/', '\\', ':'])
        || name.eq_ignore_ascii_case(".git")
        || name.trim().is_empty()
    {
        return Err(io::Error::other("请输入当前目录下的文件名"));
    }
    Ok(dir.join(name))
}
fn apply(s: &mut State, tx: &mut Tx) -> io::Result<()> {
    let tree = &s.workbench.tree;
    let (action, path) = tree.action.clone().unwrap();
    let name = &tree.name.text;
    let parent = if action == Action::Create {
        path.as_path()
    } else {
        path.parent().unwrap()
    };
    if !parent
        .canonicalize()?
        .starts_with(tree.root.canonicalize()?)
    {
        return Err(io::Error::other("目录已移出项目"));
    }
    if action != Action::Create && s.workbench.reader.unsaved().any(|p| p == path) {
        return Err(io::Error::other("请先保存或关闭当前文件的修改"));
    }
    let dest = match action {
        Action::Create => {
            let dest = child(&path, name)?;
            fs::File::create_new(&dest)?;
            Some(dest)
        }
        Action::Rename => {
            let dest = child(parent, name)?;
            if dest.symlink_metadata().is_ok() {
                return Err(io::Error::other("同名文件已存在"));
            }
            if !path.symlink_metadata()?.is_file() {
                return Err(io::Error::other("仅支持重命名普通文件"));
            }
            fs::rename(&path, &dest)?;
            Some(dest)
        }
        Action::Delete => {
            fs::remove_file(&path)?;
            None
        }
        Action::Menu => unreachable!(),
    };
    if action != Action::Create {
        let bench = &mut s.workbench;
        for id in bench.reader.moved(&path, dest.as_deref()) {
            if dest.is_none() {
                bench.reader.close(id);
            }
            if let Some((&chat, panel)) = bench
                .panels
                .iter_mut()
                .find(|(_, p)| p.files.tabs.contains(&id))
            {
                if dest.is_none() {
                    panel.files.remove(id);
                }
                bench.mark_changed(chat, tx);
            }
        }
    }
    s.git.refresh = true;
    scan(s);
    if action == Action::Create {
        reader::open(s, dest.unwrap(), None, tx);
    }
    tx.request_poll();
    Ok(())
}
fn submit(s: &mut State, tx: &mut Tx) {
    if let Err(e) = apply(s, tx) {
        tracing::warn!(stage="project-file",kind=?e.kind(),"项目文件操作失败");
        s.workbench.tree.error = Some(e.to_string());
    }
}
fn entry(s: &State, i: usize) -> El {
    let tree = &s.workbench.tree;
    let Entry {
        path,
        depth,
        directory,
    } = &tree.rows[i];
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let glyph = if !directory {
        &ic::FILE_DOCUMENT
    } else if tree.expanded.contains(path) {
        &ic::CHEVRON_DOWN
    } else {
        &ic::CHEVRON_RIGHT
    };
    let mut line = row()
        .key(format!("tree-entry-{i}"))
        .w_full()
        .h(30.)
        .center_y()
        .gap(6.)
        .px(6.)
        .radius(6.)
        .hover_fill(rune::Color::WHITE.alpha(0.09))
        .role("button")
        .label(name.clone())
        .child(el().w((*depth as f32 * 14.).min(145.)))
        .child(icon(glyph, 14.).color(muted()))
        .child(
            label(name, 13., 480.)
                .grow(1.)
                .min_w(0.)
                .shrink()
                .truncate()
                .help(path.display().to_string()),
        );
    if let Some(status) = s.git.file_status.get(path) {
        line = line.child(badge(
            status.to_string(),
            match status {
                'A' => Tone::Success,
                'D' => Tone::Danger,
                _ => Tone::Warning,
            },
        ));
    }
    line.on_press(move |s: &mut State, tx: &mut Tx| {
        let tree = &mut s.workbench.tree;
        let entry = &tree.rows[i];
        if entry.directory {
            if !tree.expanded.remove(&entry.path) {
                tree.expanded.insert(entry.path.clone());
            }
            scan(s);
        } else {
            let path = entry.path.clone();
            reader::open(s, path, None, tx);
        }
    })
    .on_secondary_press(move |s: &mut State, _, tx| {
        let entry = &s.workbench.tree.rows[i];
        choose(
            s,
            if entry.directory {
                Action::Create
            } else {
                Action::Menu
            },
            entry.path.clone(),
            tx,
        );
    })
}
fn actions(s: &State, mode: Action, path: &Path) -> El {
    let mut panel = inline_panel()
        .key("tree-actions")
        .w_full()
        .padding(8.)
        .gap(6.)
        .child(
            label(
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy(),
                12.,
                530.,
            )
            .truncate(),
        );
    let mut bar = row().w_full().gap(5.).center_y().flex_wrap();
    if mode == Action::Menu {
        let file = path.to_owned();
        bar = bar.child(secondary("引用到对话").key("tree-mention").on_press(
            move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                reader::feedback::mention_path(s, Reference::file(&file), tx);
            },
        ));
        for (title, action) in [("重命名", Action::Rename), ("删除", Action::Delete)] {
            let file = path.to_owned();
            bar = bar.child(
                ghost(title)
                    .key(if action == Action::Rename {
                        "tree-rename"
                    } else {
                        "tree-remove"
                    })
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        choose(s, action, file.clone(), tx)
                    }),
            );
        }
    } else if mode == Action::Delete {
        bar = bar.child(danger("确认永久删除").key("tree-delete").on_press(submit));
    } else {
        panel = panel.child(
            search(&s.workbench.tree.name, "tree-name", "文件名")
                .on_edit(|s: &mut State| &mut s.workbench.tree.name)
                .on_submit(submit),
        );
        bar = bar.child(
            primary(if mode == Action::Rename {
                "重命名"
            } else {
                "新建文件"
            })
            .key("tree-submit")
            .on_press(submit),
        );
    }
    panel.child(bar.child(ghost("取消").on_press(|s: &mut State| {
        s.workbench.tree.action = None;
        s.workbench.tree.error = None;
    })))
}
pub(crate) fn view(s: &State, width: f32) -> El {
    let tree = &s.workbench.tree;
    let heading = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(
            label("项目文件树", 15., 620.)
                .grow(1.)
                .help(tree.root.display().to_string()),
        )
        .child(
            icon_button(&ic::PLUS, "新建文件")
                .key("tree-create")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    choose(s, Action::Create, s.workbench.tree.root.clone(), tx)
                }),
        )
        .child(icon_button(&ic::REFRESH, "刷新").on_press(open))
        .child(icon_button(&ic::CLOSE, "关闭").on_press(|s: &mut State| s.menu = None));
    let rows = col()
        .w_full()
        .virtual_rows(
            tree.rows.len(),
            30.,
            |_: &State, i| format!("tree-entry-{i}").into(),
            entry,
        )
        .virtual_rows_version((tree.version, s.git.file_revision));
    let list = col()
        .key("tree-list")
        .w_full()
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec::default())
        .child(rows);
    let mut drawer = floating_panel()
        .key("tree-drawer")
        .pin(None, Some(TITLEBAR_HEIGHT + 6.), Some(7.), Some(7.))
        .w((width - 14.).clamp(1., 360.))
        .padding(10.)
        .gap(7.)
        .hit()
        .child(heading)
        .child(divider())
        .child(list);
    if tree.scan.as_ref().is_some_and(Latest::is_busy) {
        drawer = drawer.child(pending_label("读取目录…"));
    }
    if let Some(error) = &tree.error {
        drawer = drawer.child(
            label(error, 12., 500.)
                .color(Tone::Danger.ink())
                .wrap_anywhere(),
        );
    }
    if let Some((mode, path)) = &tree.action {
        drawer = drawer.child(actions(s, *mode, path));
    }
    drawer
}
