use super::*;
use crate::ui::*;
use crate::workbench::browser;
use rune::{Color, El, ScrollSpec, TextHighlight, TextStyle, col, el, row};
use rune_kit::{CodeEditor, ScrollBar, syntax::lang_for_path};
use rune_theme_opencode::{icons as ic, kit};

fn toolbar(s: &State, id: u64, file: &Tab) -> El {
    let short = file
        .path
        .strip_prefix(&s.current().workspace.project)
        .unwrap_or(&file.path);
    let mut bar = row()
        .key("file-toolbar")
        .w_full()
        .h(30.)
        .center_y()
        .gap(3.)
        .child(
            label(short.display().to_string(), 12., 480.)
                .shrink()
                .grow(1.)
                .min_w(0.)
                .truncate()
                .color(muted())
                .help(file.path.display().to_string()),
        );
    if s.prefs.browser.enabled && browser::html(&file.path) {
        bar = bar.child(
            icon_button(&ic::GLOBE, "预览网页")
                .key("file-html")
                .size(26., 26.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let path = s.workbench.reader.path(id).to_owned();
                    browser::open_html(s, &path, tx);
                }),
        );
    }
    if file.document.is_some() && file.error.is_none() {
        if matches!(
            source::extension(&file.path).as_str(),
            "md" | "markdown" | "svg"
        ) {
            bar = bar.child(
                icon_button(
                    &ic::EYE,
                    if file.preview {
                        "查看源码"
                    } else {
                        "预览"
                    },
                )
                .key("file-preview")
                .size(26., 26.)
                .disabled(file.dirty)
                .on_press(move |s: &mut State| {
                    let file = tab(s, id);
                    file.preview = !file.preview;
                    file.baseline = None;
                }),
            );
        }
        bar = bar.child(
            icon_button(
                &ic::PENCIL_LINE,
                if file.baseline.is_some() {
                    "切换只读"
                } else {
                    "编辑"
                },
            )
            .key("file-edit")
            .size(26., 26.)
            .disabled(file.dirty)
            .on_press(move |s: &mut State, tx: &mut Tx| editing::toggle(s, id, tx)),
        );
        if file.baseline.is_some() {
            bar = bar.child(
                secondary(if file.saving.is_some() {
                    "保存中"
                } else {
                    "保存"
                })
                .key("file-save")
                .h(26.)
                .px(7.)
                .help(shortcut_help("保存", "Ctrl+S"))
                .disabled(!file.dirty || file.saving.is_some())
                .on_press(move |s: &mut State| editing::save(s, id)),
            );
        }
        let mut wrap = icon_button(&ic::TEXT_WRAP, "自动换行")
            .key("file-wrap")
            .size(26., 26.)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let file = tab(s, id);
                file.wrap = !file.wrap;
                let doc = file.document.as_mut().unwrap();
                doc.reveal = Some(doc.edit.focus);
                crate::workbench::mark_changed(s, tx);
            });
        if file.wrap {
            wrap = wrap.fill(Color::WHITE.alpha(0.14));
        }
        bar = bar.child(wrap).child(
            icon_button(&ic::MAGNIFYING_GLASS, "文件内查找")
                .help(shortcut_help("文件内查找", "Ctrl+F"))
                .key("file-search")
                .size(26., 26.)
                .on_press(move |s: &mut State, tx: &mut Tx| start_find(s, id, tx)),
        );
    }
    bar.child(
        icon_button(&ic::COPY, "复制文件路径")
            .key("file-copy")
            .size(26., 26.)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.copy(s.workbench.reader.path(id).display().to_string());
                s.toast("已复制文件路径");
            }),
    )
    .child(
        icon_button(&ic::OPEN_FILE, "在外部编辑器打开")
            .key("file-external")
            .size(26., 26.)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let file = tab(s, id);
                let path = file.path.clone();
                let loc = file.document.as_ref().map(Document::location);
                crate::links::external(s, &path, loc, tx);
            }),
    )
}
fn find_bar(id: u64, find: &Find) -> El {
    let (index, count) = find.position();
    let position = if find.invalid() {
        "查询过长".to_owned()
    } else if find.pending() {
        "查找中…".to_owned()
    } else {
        format!("{index}/{count}")
    };
    row()
        .key("file-find-bar")
        .w_full()
        .center_y()
        .h(36.)
        .gap(4.)
        .child(
            search(&find.query, "file-find", "查找")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .h(30.)
                .py(5.)
                .on_edit(move |s: &mut State| &mut tab(s, id).find.as_mut().unwrap().query)
                .on_input_change(move |s: &mut State, _: &mut Tx| tab(s, id).search())
                .on_input_key(move |s: &mut State, event: &KeyEvent, _: &mut Tx| {
                    if event.key != Key::Enter {
                        return false;
                    }
                    tab(s, id).seek(if event.mods.shift { -1 } else { 1 });
                    true
                }),
        )
        .child(
            chip_button(find.case)
                .key("file-case")
                .help("区分大小写")
                .h(25.)
                .px(6.)
                .child(label("Aa", 12., 560.))
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| {
                    let file = tab(s, id);
                    let find = file.find.as_mut().unwrap();
                    find.case = !find.case;
                    file.search();
                }),
        )
        .child(label(position, 12., 510.).color(muted()))
        .child(
            icon_button(&ic::CHEVRON_LEFT, "上一处  Shift+Enter")
                .size(25., 25.)
                .disabled(count == 0)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| tab(s, id).seek(-1)),
        )
        .child(
            icon_button(&ic::CHEVRON_RIGHT, "下一处  Enter")
                .size(25., 25.)
                .disabled(count == 0)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| tab(s, id).seek(1)),
        )
        .child(
            icon_button(&ic::CLOSE, "关闭查找")
                .size(25., 25.)
                .on_press(move |s: &mut State| tab(s, id).find = None),
        )
}

fn viewport(chat: ChatId, id: u64, file: &Tab, doc: &Document, code: El) -> El {
    let key = format!("source-scroll-{id}");
    let mut pane = col()
        .w_full()
        .key(key.clone())
        .grow(1.)
        .shrink()
        .min_h(0.)
        .min_w(0.);
    pane = if file.wrap {
        pane.scroll(ScrollSpec::default())
    } else {
        pane.scroll_xy()
    };
    pane = pane.on_layout_tx(move |s: &mut State, [_, _, width, height], tx| {
        if let Some(file) = s.workbench.reader.docs.get_mut(&id)
            && (file.width != width || file.height != height)
        {
            file.width = width;
            file.height = height;
        } else {
            tx.live_only();
        }
    });
    let offset = file.offset;
    pane = pane.on_mount(move |s: &mut State, tx: &mut Tx| {
        if let Some(doc) = s
            .workbench
            .reader
            .docs
            .get(&id)
            .and_then(|file| file.document.as_ref())
            && doc.reveal.is_none()
        {
            tx.scroll_to_instant(key.clone(), offset[0], offset[1]);
        }
    });
    pane = pane
        .on_scroll_offset_state(move |s: &mut State, pos, tx| {
            if let Some(file) = s.workbench.reader.docs.get_mut(&id)
                && file.offset != pos.offset
            {
                file.offset = pos.offset;
                let refresh = file.find.is_some();
                s.workbench.mark_changed(chat, tx);
                if refresh {
                    return;
                }
            }
            tx.live_only();
        })
        .child(code);
    if let Some(byte) = doc.reveal
        && file.width > 0.
    {
        let layout = doc.layout.clone();
        let wrap = file.wrap;
        pane = pane.child(
            el().key(format!("jump-{id}-{byte}"))
                .size(0., 0.)
                .pin(Some(0.), Some(0.), None, None)
                .on_mount(move |s: &mut State, tx: &mut Tx| {
                    let Some(doc) = s
                        .workbench
                        .reader
                        .docs
                        .get_mut(&id)
                        .and_then(|file| file.document.as_mut())
                    else {
                        return;
                    };
                    if doc.reveal != Some(byte) {
                        return;
                    }
                    let [x, y] = layout.position_for_byte(byte).unwrap();
                    tx.scroll_to_instant(
                        format!("source-scroll-{id}"),
                        if wrap { 0. } else { (x - 90.).max(0.) },
                        (y - 52.).max(0.),
                    );
                    doc.reveal = None;
                }),
        );
    }
    if file.wrap {
        kit(true).scroll_bar(pane)
    } else {
        pane.scroll_bars_xy(kit(true))
    }
}

pub(in crate::workbench) fn view(s: &State, dpi: f32) -> El {
    let id = active(s).unwrap();
    let base = tabs::surface(s, tabs::Kind::File).child(divider());
    if s.workbench.browser.tabs.contains_key(&id) {
        return browser::view(s, id, base, dpi);
    }
    let file = &s.workbench.reader.docs[&id];
    let mut base = base.child(toolbar(s, id, file));
    if file.error.is_none()
        && (file.preview || file.document.is_none())
        && let Some(image) = &file.image
    {
        let frame = el()
            .key("image-preview")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .center();
        return base.child(if let Some(error) = image.handle.error() {
            frame.child(label(format!("图片解码失败，{error}"), 12., 500.).wrap_anywhere())
        } else {
            frame.pixels_fit(image.handle.pixels(), rune::SurfaceFit::Fit)
        });
    }
    let Some(doc) = file.document.as_ref().filter(|_| file.error.is_none()) else {
        if let Some(note) = &file.note {
            base = base.child(feedback::editor_view(id, note, true));
        }
        let message = if let Some(err) = &file.error {
            col()
                .key("source-status")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .justify_center()
                .items_center()
                .padding(16.)
                .child(
                    section_card()
                        .max_w(380.)
                        .items_center()
                        .padding(16.)
                        .gap(10.)
                        .child(rune::icon(&ic::WARNING, 26.).color(Tone::Danger.ink()))
                        .child(label("无法读取文件", 14., 600.))
                        .child(
                            inset(col().w_full().padding(8.))
                                .border(1., Tone::Danger.colors().1)
                                .child(
                                    label(err, 12., 480.)
                                        .color(Tone::Danger.ink())
                                        .wrap_anywhere()
                                        .selectable(true),
                                ),
                        )
                        .child(
                            row()
                                .w_full()
                                .center()
                                .flex_wrap()
                                .gap(6.)
                                .child(
                                    primary("重新加载")
                                        .key("file-reload")
                                        .h(28.)
                                        .px(11.)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.workbench.reader.watch = None;
                                            tx.request_poll();
                                        }),
                                )
                                .child(
                                    secondary("外部打开")
                                        .key("file-error-external")
                                        .h(28.)
                                        .px(10.)
                                        .on_press(move |s: &mut State, tx: &mut Tx| {
                                            let path = s.workbench.reader.path(id).to_owned();
                                            crate::links::external(s, &path, None, tx);
                                        }),
                                )
                                .child(
                                    ghost("关闭标签")
                                        .key("file-error-close")
                                        .h(28.)
                                        .px(9.)
                                        .on_press(move |s: &mut State, tx: &mut Tx| {
                                            close(s, id, tx);
                                        }),
                                ),
                        ),
                )
        } else {
            col()
                .key("source-status")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .justify_center()
                .items_center()
                .child(pending_label("正在读取文件…"))
        };
        return base.child(message);
    };
    if file.preview {
        let style = rune_kit::MarkdownStyle::from_kit(kit(true));
        let markdown = rune_kit::Markdown::new(doc.edit.text.clone())
            .selectable(true)
            .wrap_anywhere(true)
            .render(&style);
        return base.child(
            kit(true).scroll_bar(
                col()
                    .key(format!("markdown-{id}"))
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .padding(12.)
                    .scroll(ScrollSpec::default())
                    .child(markdown),
            ),
        );
    }
    if file.dirty && (file.confirm_close || file.conflict.is_some()) {
        let message = file.conflict.as_deref().unwrap_or("有未保存的修改");
        base = base.child(
            inline_panel()
                .key("edit-warning")
                .w_full()
                .padding(6.)
                .gap(5.)
                .child(
                    label(message, 12., 510.)
                        .color(Tone::Warning.ink())
                        .wrap_anywhere(),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(4.)
                        .children(file.confirm_close.then(|| {
                            ghost("继续编辑")
                                .h(26.)
                                .on_press(move |s: &mut State| tab(s, id).confirm_close = false)
                        }))
                        .child(
                            danger(if file.confirm_close {
                                "放弃并关闭"
                            } else {
                                "放弃并重新加载"
                            })
                            .key("file-discard")
                            .h(26.)
                            .disabled(file.saving.is_some())
                            .on_press(
                                move |s: &mut State, tx: &mut Tx| {
                                    let file = tab(s, id);
                                    file.dirty = false;
                                    if file.confirm_close {
                                        close(s, id, tx);
                                    } else {
                                        file.document = None;
                                        file.conflict = None;
                                        s.workbench.reader.watch = None;
                                        tx.request_poll();
                                    }
                                },
                            ),
                        ),
                ),
        );
    }
    if let Some(line) = &file.goto {
        base = base.child(
            row()
                .key("jump-bar")
                .w_full()
                .center_y()
                .gap(5.)
                .child(
                    search(line, "file-goto", "跳转到行")
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .on_edit(move |s: &mut State| tab(s, id).goto.as_mut().unwrap())
                        .on_submit(move |s: &mut State, tx: &mut Tx| editing::jump(s, id, tx)),
                )
                .child(
                    secondary("跳转")
                        .on_press(move |s: &mut State, tx: &mut Tx| editing::jump(s, id, tx)),
                )
                .child(
                    icon_button(&ic::CLOSE, "取消跳转")
                        .on_press(move |s: &mut State| tab(s, id).goto = None),
                ),
        );
    }
    let size = s.prefs.code_size;
    let text_width = (file.width - 62.).max(180.);
    let mut editor = CodeEditor::new(&doc.edit)
        .key(format!("source-{id}"))
        .language_opt(lang_for_path(&file.path.to_string_lossy()).map(str::to_owned))
        .label("文件内容")
        .plain()
        .read_only(file.baseline.is_none() || file.saving.is_some())
        .on_change(move |s: &mut State, _: &mut Tx| editing::change(s, id))
        .rows(1)
        .line_numbers(true)
        .gutter_width(48.)
        .wrap_width(Some(text_width))
        .style(TextStyle::new(size, 450.).mono().lh(size + 8.))
        .padding(7., 5.)
        .accepts_text_drop(false)
        .wrap_anywhere(file.wrap)
        .internal_scroll(false)
        .layout_handle(&doc.layout)
        .on_edit_opt(move |s: &mut State| {
            Some(
                &mut s
                    .workbench
                    .reader
                    .docs
                    .get_mut(&id)?
                    .document
                    .as_mut()?
                    .edit,
            )
        });
    let (start, end) = doc.edit.range();
    if start != end && !doc.edit.focused {
        editor = editor.text_highlight(TextHighlight::new(start..end, accent().alpha(0.22)));
    }
    if let Some(find) = &file.find {
        base = base.child(find_bar(id, find));
        for range in find.highlights(doc, file.offset[1], file.height) {
            let alpha = if Some(range.start) == find.hit {
                0.45
            } else {
                0.23
            };
            editor =
                editor.text_highlight(TextHighlight::new(range, Tone::Warning.ink().alpha(alpha)));
        }
    }
    if let Some(note) = &file.note {
        if let Some(loc) = note.location {
            editor = editor.line_room(
                loc.end - 1,
                108.,
                feedback::editor_view(id, note, false)
                    .max_w(text_width)
                    .sticky_left(0.),
            );
        } else {
            base = base.child(feedback::editor_view(id, note, true));
        }
    }
    let mut detached = 0;
    let comments = doc.comments(&s.current().input.draft.text, &file.path);
    for cached in comments.iter() {
        if file.note.as_ref().and_then(|note| note.previous.as_deref()) == Some(&*cached.key) {
            continue;
        }
        let Some((text, location)) = &cached.comment else {
            continue;
        };
        if let Some(loc) = location {
            let previous = cached.key.clone();
            let comment = row()
                .key(format!("note-{}", cached.offset))
                .h(30.)
                .w_full()
                .radius(7.)
                .px(8.)
                .center_y()
                .gap(8.)
                .fill(accent().alpha(0.13))
                .hover_fill(accent().alpha(0.2))
                .child(label("批注", 12., 580.).color(accent()))
                .child(
                    label(text, 13., 490.)
                        .shrink()
                        .truncate()
                        .help(text.clone()),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    revisit(s, Code::decode(&previous).unwrap(), &previous, tx)
                });
            editor = editor.line_room(loc.end - 1, 34., comment.max_w(text_width).sticky_left(0.));
        } else {
            detached += 1;
        }
    }
    let code = editor.build(kit(true));
    let loc = doc.location();
    let position = if loc.start == loc.end {
        format!("行 {}", loc.start)
    } else {
        format!("行 {}–{}", loc.start, loc.end)
    };
    let narrow = file.width > 0. && file.width < 340.;
    let has_selection = !doc.edit.selected().is_empty();
    let mention_text = if narrow { "文件" } else { "引用文件" };
    let quote_text = match (narrow, has_selection) {
        (true, true) => "选区",
        (true, false) => "此行",
        (false, true) => "引用选区",
        (false, false) => "引用此行",
    };
    let mut footer = row()
        .key("source-actions")
        .h(32.)
        .w_full()
        .gap(4.)
        .center_y()
        .child(label(position, 12., 510.).color(muted()).min_w(44.));
    if detached > 0 {
        footer = footer.child(
            badge(format!("{detached} 条原文"), Tone::Warning)
                .help("代码已变化，可从输入框查看原文"),
        );
    }
    footer = footer
        .child(el().grow(1.).min_w(4.))
        .child(
            ghost(mention_text)
                .key("file-mention")
                .help("引用整个文件路径到输入框")
                .h(26.)
                .px(if narrow { 5. } else { 6. })
                .on_press(move |s: &mut State, tx: &mut Tx| feedback::mention(s, id, tx)),
        )
        .child(
            ghost(quote_text)
                .key("file-quote")
                .help(if has_selection {
                    "引用选中代码到输入框"
                } else {
                    "引用当前行代码到输入框"
                })
                .h(26.)
                .px(if narrow { 5. } else { 6. })
                .on_press(move |s: &mut State, tx: &mut Tx| feedback::selected(s, id, false, tx)),
        )
        .child(
            secondary("批注")
                .key("file-comment")
                .h(26.)
                .px(if narrow { 7. } else { 9. })
                .help("选择代码或拖动行号后添加批注")
                .on_press(move |s: &mut State, tx: &mut Tx| feedback::selected(s, id, true, tx)),
        );
    base.child(viewport(s.sessions.active, id, file, doc, code))
        .child(footer)
}
