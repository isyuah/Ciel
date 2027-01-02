use super::*;
use crate::ui::*;
use rune::{Align, Side, col, el, row};
use rune_theme_opencode::icons as ic;

pub(super) struct Download {
    pub dir: Arc<tempfile::TempDir>,
    pub guid: String,
    pub name: String,
}
pub(super) struct Dialog {
    message: String,
    alert: bool,
    pub prompt: Option<TextEdit>,
}
impl Dialog {
    pub fn new(params: &Value) -> Self {
        Self {
            message: params["message"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(4096)
                .collect(),
            alert: params["type"] == "alert",
            prompt: (params["type"] == "prompt")
                .then(|| TextEdit::new(params["defaultPrompt"].as_str().unwrap_or_default())),
        }
    }
}
pub(super) fn append(lines: &mut VecDeque<String>, line: String, limit: usize) {
    if lines.len() == limit {
        lines.pop_front();
    }
    lines.push_back(line);
}
pub(crate) fn context_menu(s: &State, id: u64) -> El {
    let Some(page) = s.workbench.browser.tabs.get(&id) else {
        return el();
    };
    let [x, y] = page.point;
    floating_panel()
        .w(184.)
        .padding(6.)
        .anchored_rect_fit([x, y, 0., 0.], Side::Bottom, Align::Start, 3.)
        .child(
            action(&ic::ARROW_LEFT, "后退", false)
                .disabled(!page.back)
                .on_press(move |s: &mut State| {
                    s.menu = None;
                    send(s, id, Action::Go(-1));
                }),
        )
        .child(
            action(&ic::ARROW_RIGHT, "前进", false)
                .disabled(!page.forward)
                .on_press(move |s: &mut State| {
                    s.menu = None;
                    send(s, id, Action::Go(1));
                }),
        )
        .child(
            action(&ic::REFRESH, "刷新", false).on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                view::reload(s, id, tx);
            }),
        )
        .child(divider())
        .child(
            action(&ic::COPY, "复制选中文本", false).on_press(move |s: &mut State| {
                s.menu = None;
                send(s, id, Action::Copy);
            }),
        )
        .child(
            action(&ic::GLOBE, "复制网址", false).on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                tx.copy(tab(s, id).url.clone());
            }),
        )
        .child(action(&ic::MAGNIFYING_GLASS, "页内查找", false).on_press(
            move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                open_find(s, id, tx);
            },
        ))
        .child(
            action(&ic::OUTLINE_BROWSER_ANNOTATE, "截图批注", false).on_press(
                move |s: &mut State| {
                    s.menu = None;
                    send(s, id, Action::Screenshot);
                },
            ),
        )
}
pub(super) fn answer(s: &mut State, id: u64, accept: bool, tx: &mut Tx) {
    let dialog = tab(s, id).dialog.take().unwrap();
    let text = dialog
        .prompt
        .map(|mut p| std::mem::take(&mut p.text))
        .unwrap_or_default();
    send(s, id, Action::Dialog(accept || dialog.alert, text));
    tx.focus("web-page", false);
}
pub(super) fn dialog(id: u64, d: &Dialog, content: El) -> El {
    let panel = floating_panel()
        .padding(12.)
        .w_full()
        .max_w(380.)
        .gap(9.)
        .child(label("网页提示", 14., 600.))
        .child(
            col()
                .max_h(130.)
                .scroll(Default::default())
                .child(label(&d.message, 13., 470.).wrap_anywhere()),
        )
        .children(d.prompt.as_ref().map(|edit| {
            search(edit, "web-prompt", "输入内容")
                .w_full()
                .on_edit_opt(move |s: &mut State| {
                    s.workbench
                        .browser
                        .tabs
                        .get_mut(&id)?
                        .dialog
                        .as_mut()?
                        .prompt
                        .as_mut()
                })
        }))
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(el().grow(1.))
                .children((!d.alert).then(|| {
                    ghost("取消")
                        .key("web-cancel")
                        .on_press(move |s: &mut State, tx: &mut Tx| answer(s, id, false, tx))
                }))
                .child(
                    primary("确定")
                        .key("web-accept")
                        .on_press(move |s: &mut State, tx: &mut Tx| answer(s, id, true, tx)),
                ),
        );
    content.child(
        el().key("web-dialog")
            .pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .padding(10.)
            .center()
            .hit()
            .fill(modal_scrim(false))
            .child(panel),
    )
}
pub(super) fn open_find(s: &mut State, id: u64, tx: &mut Tx) {
    tab(s, id).find.get_or_insert_default();
    tx.focus("web-find", true);
}
pub(super) fn close_find(s: &mut State, id: u64, tx: &mut Tx) {
    let page = tab(s, id);
    page.find = None;
    page.found = None;
    tx.focus("web-page", false);
}
fn next(s: &mut State, id: u64, back: bool) {
    let query = tab(s, id).find.as_ref().unwrap().text.clone();
    if !query.is_empty() {
        send(s, id, Action::Find(query, back));
    }
}
pub(super) fn find(id: u64, page: &Tab, edit: &TextEdit) -> El {
    row()
        .key("web-search")
        .center_y()
        .w_full()
        .gap(3.)
        .child(
            search(edit, "web-find", "查找网页")
                .min_w(0.)
                .grow(1.)
                .shrink()
                .on_edit_opt(move |s: &mut State| {
                    s.workbench.browser.tabs.get_mut(&id)?.find.as_mut()
                })
                .on_input_change(move |s: &mut State, _| tab(s, id).found = None)
                .on_input_key(move |s: &mut State, k, _| {
                    if k.key != rune::Key::Enter || tab(s, id).find.as_ref().unwrap().is_composing()
                    {
                        return false;
                    }
                    next(s, id, k.mods.shift);
                    true
                }),
        )
        .children(
            (page.found == Some(false)).then(|| badge("无匹配", Tone::Warning).key("no-result")),
        )
        .child(
            icon_button(&ic::ARROW_UP, "上一个")
                .key("web-prev")
                .on_press(move |s: &mut State| next(s, id, true)),
        )
        .child(
            icon_button(&ic::CHEVRON_DOWN, "下一个")
                .key("web-next")
                .on_press(move |s: &mut State| next(s, id, false)),
        )
        .child(
            icon_button(&ic::CLOSE, "关闭查找")
                .key("web-find-close")
                .on_press(move |s: &mut State, tx: &mut Tx| close_find(s, id, tx)),
        )
}
fn upload(
    s: &mut State,
    id: u64,
    node: u64,
    files: Result<Option<Vec<std::path::PathBuf>>, rune::FileDialogError>,
) {
    if let Err(error) = &files {
        s.notices.report(error.to_string());
    }
    if let Some(page) = s.workbench.browser.tabs.get_mut(&id)
        && page.upload.is_some_and(|(target, _)| target == node)
    {
        page.upload = None;
        send(
            s,
            id,
            Action::Upload(node, files.ok().flatten().unwrap_or_default()),
        );
    }
}

pub(super) type Save = (u64, rune::Latest<(Download, std::io::Result<u64>)>);

pub(super) fn poll_saves(s: &mut State) -> bool {
    let mut changed = false;
    let mut jobs = std::mem::take(&mut s.workbench.browser.saves);
    jobs.retain_mut(|(id, job)| {
        let Some((file, result)) = job.take() else {
            return true;
        };
        changed = true;
        if let Err(error) = result {
            tracing::warn!(stage = "download", kind = ?error.kind(), "下载保存失败");
            s.notices.report(error.to_string());
            if let Some(page) = s.workbench.browser.tabs.get_mut(id) {
                page.downloads.push_front(file);
            }
        } else {
            s.toast("文件已保存");
        }
        false
    });
    s.workbench.browser.saves = jobs;
    changed
}

pub(super) fn transfer(id: u64, page: &Tab) -> Option<El> {
    let bar = row().key("web-transfer").w_full().center_y().gap(4.);
    if let Some((node, multiple)) = page.upload {
        return Some(
            bar.child(label("网页请求上传文件", 12., 500.).shrink().grow(1.))
                .child(ghost("取消").on_press(move |s: &mut State| upload(s, id, node, Ok(None))))
                .child(
                    secondary("选择文件").on_press(move |_: &mut State, tx: &mut Tx| {
                        let opts = rune::FileDialogOptions::new();
                        if multiple {
                            tx.open_files(opts, move |s: &mut State, result, _| {
                                upload(s, id, node, result)
                            });
                        } else {
                            tx.open_file(opts, move |s: &mut State, result, _| {
                                upload(s, id, node, result.map(|v| v.map(|p| vec![p])))
                            });
                        }
                    }),
                ),
        );
    }
    let file = page.downloads.front()?;
    Some(
        bar.child(label(&file.name, 12., 500.).grow(1.).shrink().truncate())
            .child(
                secondary("另存为").on_press(move |s: &mut State, tx: &mut Tx| {
                    let file = tab(s, id).downloads.pop_front().unwrap();
                    let mut opts = rune::FileDialogOptions::new();
                    opts.file_name = Some(file.name.clone());
                    tx.save_file(opts, move |s: &mut State, result, _| {
                        match result {
                            Ok(Some(path)) => {
                                let job = rune::Latest::new(s.waker.clone().unwrap());
                                job.request(file, move |file| {
                                    let result =
                                        std::fs::copy(file.dir.path().join(&file.guid), path);
                                    (file, result)
                                });
                                s.workbench.browser.saves.push((id, job));
                                return;
                            }
                            Err(e) => s.notices.report(e.to_string()),
                            Ok(None) => (),
                        }
                        if let Some(page) = s.workbench.browser.tabs.get_mut(&id) {
                            page.downloads.push_front(file);
                        }
                    });
                }),
            )
            .child(
                icon_button(&ic::CLOSE, "忽略下载").on_press(move |s: &mut State| {
                    tab(s, id).downloads.pop_front();
                }),
            ),
    )
}
