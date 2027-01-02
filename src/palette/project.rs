mod directory;

use super::*;
use directory::{Listing, Reply};
use rune::Latest;
use std::{
    io,
    path::{Path, PathBuf},
};

const INPUT: &str = "new-project-path";

pub(super) struct Picker {
    input: TextEdit,
    base: PathBuf,
    selected: usize,
    request_id: u64,
    job: Latest<io::Result<Reply>>,
    listing: Option<Listing>,
    opening: bool,
    error: Option<String>,
}

fn directory(path: &Path) -> TextEdit {
    let mut text = path.to_string_lossy().into_owned();
    if !text.ends_with(std::path::is_separator) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    TextEdit::new(text)
}

pub(super) fn start(s: &mut State, tx: &mut Tx) {
    let workspace = &s.current().workspace;
    let base = s
        .prefs
        .project_root
        .clone()
        .or_else(|| {
            if workspace.loose {
                std::env::home_dir()
            } else {
                workspace.project.parent().map(Path::to_owned)
            }
        })
        .unwrap_or_else(|| workspace.project.clone());
    s.palette.project = Some(Picker {
        input: directory(&base),
        base,
        selected: 0,
        request_id: 0,
        job: Latest::new(s.waker.clone().unwrap()),
        listing: None,
        opening: false,
        error: None,
    });
    changed(s, tx);
    tx.focus(INPUT, false);
}

impl State {
    pub(crate) fn palette_composing(&self) -> bool {
        match &self.palette.project {
            Some(picker) => picker.input.is_composing(),
            None => self.palette.query.is_composing(),
        }
    }

    pub(crate) fn palette_escape(&mut self, tx: &mut Tx) {
        if self.palette.project.take().is_some() {
            tx.focus("palette-query", false);
            if let Some(index) = self.palette.results.get(self.palette.selected) {
                tx.scroll_into_view(format!("palette-entry-{index}"));
            }
        } else {
            self.close_palette(tx);
        }
    }
}

impl Picker {
    fn path(&self) -> PathBuf {
        let value = self.input.text.trim().trim_matches('"');
        if value.is_empty() {
            return PathBuf::new();
        }
        self.base.join(value)
    }
    fn children(&self) -> &[PathBuf] {
        self.listing
            .as_ref()
            .map_or(&[], |listing| &listing.children)
    }
    fn request(&mut self, open: bool) {
        self.error = None;
        let path = self.path();
        if !path.is_absolute() {
            self.job.cancel();
            self.error = Some("请输入项目目录".into());
            return;
        }
        self.request_id += 1;
        self.opening = open;
        let request_id = self.request_id;
        self.job.request(path, move |path| {
            directory::resolve(path, open).inspect_err(|err| {
                let stage = if open { "open" } else { "list" };
                tracing::warn!(stage, request_id, error_code = ?err.raw_os_error(), kind = ?err.kind(), "访问项目目录失败");
            })
        });
    }
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.menu != Some(Menu::Palette) {
        s.palette.project = None;
        return false;
    }
    let Some(p) = &mut s.palette.project else {
        return false;
    };
    match p.job.take() {
        None => return false,
        Some(Ok(Reply::Listed(listing))) => p.listing = Some(listing),
        Some(Ok(Reply::Open(path))) => {
            s.close_palette(tx);
            crate::sidebar::open(s, path, tx);
        }
        Some(Err(err)) => {
            if p.opening {
                tx.focus(INPUT, false);
            }
            p.opening = false;
            p.error = Some(err.to_string());
        }
    }
    true
}

fn picker(s: &mut State) -> &mut Picker {
    s.palette.project.as_mut().unwrap()
}
fn changed(s: &mut State, tx: &mut Tx) {
    let p = picker(s);
    p.selected = 0;
    p.listing = None;
    p.request(false);
    tx.scroll_to_instant("project-children", 0., 0.);
}
fn enter(s: &mut State, dir: PathBuf, tx: &mut Tx) {
    picker(s).input = directory(&dir);
    changed(s, tx);
    tx.focus(INPUT, false);
}
fn up(s: &mut State, tx: &mut Tx) {
    if let Some(parent) = picker(s).path().parent() {
        enter(s, parent.to_owned(), tx);
    }
}
fn submit(s: &mut State, tx: &mut Tx) {
    if !s.rpc.ready {
        picker(s).error = Some("请先连接 Codex 再打开项目".into());
        tx.focus(INPUT, false);
        return;
    }
    if !picker(s).opening {
        picker(s).request(true);
    }
}
fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let p = picker(s);
    if p.input.is_composing() || p.opening {
        return false;
    }
    let count = p.children().len() + 1;
    match event.key {
        Key::Up if event.mods.alt => up(s, tx),
        Key::Up | Key::Down => {
            p.selected = (p.selected + if event.key == Key::Up { count - 1 } else { 1 }) % count;
            if p.selected > 0 {
                tx.scroll_into_view(format!("project-child-{}", p.selected - 1));
            }
        }
        Key::Enter if p.selected == 0 => submit(s, tx),
        Key::Enter | Key::Tab if count > 1 => {
            let dir = p.children()[p.selected.saturating_sub(1)].clone();
            enter(s, dir, tx);
        }
        _ => return false,
    }
    true
}

fn child(s: &State, i: usize) -> El {
    let p = s.palette.project.as_ref().unwrap();
    let path = p.children()[i].clone();
    let name = path.file_name().unwrap().to_string_lossy();
    action(&ic::FOLDER, &name, p.selected == i + 1)
        .w_full()
        .h(36.)
        .disabled(p.opening)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            enter(s, path.clone(), tx);
        })
}

pub(super) fn view(s: &State, p: &Picker) -> El {
    let path = p.path();
    let count = p.children().len();
    let existing = p.listing.as_ref().is_some_and(|l| l.exists);
    let default = s.prefs.project_root.as_ref() == Some(&path);
    let input = editor(&p.input, TextStyle::new(15., 500.).lh(24.))
        .key(INPUT)
        .label("项目目录")
        .placeholder("输入项目目录", muted())
        .single_line()
        .h(46.)
        .py(11.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .disabled(p.opening)
        .on_edit(|s: &mut State| &mut picker(s).input)
        .on_input_change(changed)
        .on_input_key(key);
    let header = row()
        .key("project-header")
        .w_full()
        .center_y()
        .gap(8.)
        .child(icon_button(&ic::ARROW_LEFT, "返回命令面板  Esc").on_press(State::palette_escape))
        .child(input)
        .child(
            icon_button(&ic::ARROW_UP, "上一级  Alt+↑")
                .key("project-up")
                .disabled(p.opening || path.parent().is_none())
                .on_press(up),
        );
    let mut panel = view::panel()
        .key("project-picker")
        .child(header)
        .child(divider());
    if let Some(error) = &p.error {
        panel = panel.child(
            label(error, 13., 480.)
                .key("project-error")
                .color(Tone::Danger.ink())
                .px(12.)
                .wrap_anywhere(),
        );
    } else if p.listing.is_none() {
        panel = panel.child(
            label("正在读取目录…", 13., 480.)
                .key("project-loading")
                .px(12.)
                .color(muted()),
        );
    }
    if count > 0 {
        panel = panel.child(
            col()
                .key("project-children")
                .w_full()
                .h(count.min(8) as f32 * 36.)
                .shrink()
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .virtual_rows(
                            count,
                            36.,
                            |_: &State, i| format!("project-child-{i}").into(),
                            child,
                        )
                        .virtual_rows_version(p.request_id),
                ),
        );
    }
    let title = if p.opening {
        "正在打开…"
    } else if existing {
        "打开项目"
    } else {
        "创建并打开"
    };
    panel.child(divider().key("project-divider")).child(
        row()
            .key("project-actions")
            .w_full()
            .center_y()
            .gap(7.)
            .child(
                ghost(if default {
                    "已设为默认目录"
                } else {
                    "设为默认目录"
                })
                .key("set-project-root")
                .disabled(default || !existing || p.opening)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.prefs.project_root = Some(picker(s).path());
                    s.save_prefs();
                    tx.focus(INPUT, false);
                }),
            )
            .child(el().grow(1.))
            .child(label("Tab 补全", 12., 460.).color(muted()))
            .child(
                primary(title)
                    .key("project-submit")
                    .disabled(p.opening || !path.is_absolute())
                    .on_press(submit),
            ),
    )
}
