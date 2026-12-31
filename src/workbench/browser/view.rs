use super::*;
use crate::ui::*;
use rune::{col, el, row};
use rune_theme_opencode::icons as ic;

pub(super) fn reload(s: &mut State, id: u64, tx: &mut Tx) {
    let page = &s.workbench.browser.tabs[&id];
    if page.url.is_empty() {
        tx.focus("web-address", true);
    } else if page.error.is_some() || !s.workbench.browser.engines.contains_key(&page.owner) {
        navigate(s, id, page.url.clone(), tx);
    } else {
        send(s, id, Action::Reload);
    }
}
fn toolbar(id: u64, p: &Tab) -> El {
    row()
        .w_full()
        .key("web-toolbar")
        .center_y()
        .h(36.)
        .gap(2.)
        .child(
            icon_button(&ic::ARROW_LEFT, "后退")
                .key("web-back")
                .size(25., 25.)
                .disabled(!p.back)
                .on_press(move |s: &mut State| send(s, id, Action::Go(-1))),
        )
        .child(
            icon_button(&ic::ARROW_RIGHT, "前进")
                .key("web-forward")
                .size(25., 25.)
                .disabled(!p.forward)
                .on_press(move |s: &mut State| send(s, id, Action::Go(1))),
        )
        .child(
            icon_button(&ic::REFRESH, "刷新  Ctrl+R")
                .key("web-refresh")
                .size(25., 25.)
                .on_press(move |s: &mut State, tx: &mut Tx| reload(s, id, tx)),
        )
        .child(
            search(&p.address, "web-address", "输入网址或本地 HTML 路径")
                .h(29.)
                .py(5.)
                .min_w(0.)
                .grow(1.)
                .shrink()
                .on_edit_opt(move |s: &mut State| {
                    Some(&mut s.workbench.browser.tabs.get_mut(&id)?.address)
                })
                .on_submit(move |s: &mut State, tx: &mut Tx| {
                    if let Some(url) = address::parse(&tab(s, id).address.text) {
                        navigate(s, id, url, tx);
                        tx.focus("web-page", false);
                    } else {
                        tab(s, id).error = Some("请输入有效网址或本机 HTML 文件路径".into());
                    }
                }),
        )
        .child(
            icon_button(&ic::SQUARE_ARROW_TOP_RIGHT, "在外部打开")
                .key("web-external")
                .size(25., 25.)
                .disabled(p.url.is_empty())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let value = &tab(s, id).url;
                    if let Some(url) = address::web(value) {
                        if let Err(e) = tx.open_url(url.as_str()) {
                            s.notices.report(e.to_string());
                        }
                    } else if let Ok(url) = rune_url::Url::parse(value)
                        && url.scheme() == "file"
                        && url.host_str().is_none_or(str::is_empty)
                        && let Ok(path) = url.to_file_path()
                        && html(&path)
                    {
                        if let Err(e) = tx.open_path(path) {
                            s.notices.report(e.to_string());
                        }
                    } else {
                        s.toast("此页面无法在外部打开");
                    }
                }),
        )
}
fn footer(id: u64, p: &Tab) -> El {
    let disabled = p.frame.is_none();
    let mut pick = icon_button(&ic::SELECT_ELEMENT, "选择元素")
        .key("web-pick")
        .size(26., 26.)
        .disabled(disabled)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let page = tab(s, id);
            page.picking = !page.picking;
            page.selection = None;
            page.show_issues = false;
            tx.focus("web-page", false);
        });
    if p.picking {
        pick = pick.fill(accent().alpha(0.28));
    }
    row()
        .w_full()
        .key("web-footer")
        .h(31.)
        .center_y()
        .gap(3.)
        .child(pick)
        .child(
            icon_button(&ic::OUTLINE_BROWSER_ANNOTATE, "截图批注")
                .key("web-screenshot")
                .size(26., 26.)
                .disabled(disabled)
                .on_press(move |s: &mut State| send(s, id, Action::Screenshot)),
        )
        .child(
            ghost("引用网页")
                .key("web-reference")
                .h(26.)
                .px(5.)
                .disabled(disabled)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    reference(s, id, WebContent::Page, tx);
                }),
        )
        .child(
            ghost(&format!("错误 {}", p.issues.len()))
                .key("web-errors")
                .h(26.)
                .px(5.)
                .disabled(p.issues.is_empty())
                .on_press(move |s: &mut State| {
                    let page = tab(s, id);
                    page.show_issues = !page.show_issues;
                    page.selection = None;
                    page.picking = false;
                }),
        )
        .child(el().grow(1.))
        .child(
            ghost(["自适应", "手机 390", "平板 768", "桌面 1440"][p.device])
                .key("web-device")
                .help("切换手机、平板、桌面和自适应视口")
                .h(26.)
                .px(6.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let page = tab(s, id);
                    page.device = (page.device + 1) % 4;
                    page.selection = None;
                    let size = page.viewport();
                    if !page.url.is_empty() {
                        send(s, id, Action::Resize(size));
                    }
                    crate::workbench::mark_changed(s, tx);
                }),
        )
}
fn selection(id: u64, page: &Tab, element: &Element) -> El {
    let mut actions = row().w_full().gap(5.).center_y();
    for (title, checked, image) in [
        ("截图", page.with_image, true),
        ("样式", page.with_styles, false),
    ] {
        actions = actions.child(label(title, 12., 480.)).child(
            toggle(checked, false)
                .key(format!("element-{title}"))
                .label(format!("附上元素{title}"))
                .on_press(move |s: &mut State| {
                    let p = tab(s, id);
                    if image {
                        p.with_image = !p.with_image;
                    } else {
                        p.with_styles = !p.with_styles;
                    }
                }),
        );
    }
    inline_panel()
        .key("web-selection")
        .padding(7.)
        .gap(4.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(5.)
                .child(
                    label(&element.selector, 13., 560.)
                        .truncate()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .help(element.styles.clone()),
                )
                .child(
                    label(
                        format!("{} × {}", element.size[0], element.size[1]),
                        12.,
                        480.,
                    )
                    .color(muted()),
                )
                .child(
                    icon_button(&ic::CLOSE, "取消选择")
                        .size(22., 22.)
                        .on_press(move |s: &mut State| tab(s, id).selection = None),
                ),
        )
        .child(
            actions.child(el().grow(1.)).child(
                primary("引用元素")
                    .key("web-quote-element")
                    .h(27.)
                    .px(7.)
                    .on_press(move |s: &mut State, tx: &mut Tx| quote_element(s, id, tx)),
            ),
        )
}
fn issues(id: u64, p: &Tab) -> El {
    let mut panel = inline_panel()
        .key("web-issues")
        .max_h(158.)
        .padding(6.)
        .gap(4.)
        .scroll(Default::default());
    for (i, error) in p.issues.iter().rev().enumerate() {
        let text = error.clone();
        panel =
            panel.child(
                row()
                    .key(format!("issue-{i}"))
                    .w_full()
                    .center_y()
                    .gap(4.)
                    .child(
                        label(error, 12., 480.)
                            .wrap_anywhere()
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .selectable(true),
                    )
                    .child(ghost("引用").h(25.).px(6.).on_press(
                        move |s: &mut State, tx: &mut Tx| {
                            reference(s, id, WebContent::Error(text.clone()), tx)
                        },
                    )),
            );
    }
    panel
}
pub(in crate::workbench) fn view(s: &State, id: u64, base: El) -> El {
    let p = &s.workbench.browser.tabs[&id];
    let [w, h] = p.viewport().map(|v| v as f32);
    let scale = (p.size[0] as f32 / w).min(p.size[1] as f32 / h).min(1.);
    let mut content = el()
        .key(format!("web-view-{id}"))
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .clip_rounded(4.)
        .center()
        .on_layout_tx(move |s: &mut State, [_, _, w, h], tx| {
            let Some(page) = s.workbench.browser.tabs.get_mut(&id) else {
                return;
            };
            let size = [w, h].map(|side| side.round().clamp(1., 4096.) as u32);
            if page.size == size {
                tx.live_only();
                return;
            }
            page.size = size;
            let owner = page.owner;
            if page.device == 0 && !page.url.is_empty() && !page.deferred {
                page.selection = None;
                send(s, id, Action::Resize(size));
            }
            s.workbench.mark_changed(owner, tx);
        });
    if p.url.is_empty() {
        content = content.child(
            col()
                .key("browser-empty")
                .items_center()
                .gap(9.)
                .child(rune::icon(&ic::GLOBE, 28.).color(muted()))
                .child(
                    label("在地址栏输入网址，或从终端打开本地服务", 13., 470.)
                        .color(muted())
                        .wrap_anywhere(),
                ),
        );
    } else {
        content = content.child(input::page(id, p, scale));
        if p.loading && p.frame.is_none() {
            content = content.child(pending_label("正在加载网页…").key("web-loading").pin(
                Some(12.),
                Some(10.),
                None,
                None,
            ));
        }
    }
    if let Some(error) = &p.error {
        content = content.child(
            inline_panel()
                .key("browser-error")
                .w((p.size[0] as f32 - 12.).max(0.))
                .pin(Some(6.), Some(6.), None, None)
                .padding(8.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            label(error, 12., 480.)
                                .color(Tone::Warning.ink())
                                .wrap_anywhere()
                                .grow(1.)
                                .shrink(),
                        )
                        .child(
                            icon_button(&ic::CLOSE, "关闭错误")
                                .size(24., 24.)
                                .on_press(move |s: &mut State| tab(s, id).error = None),
                        ),
                ),
        );
    } else if p.selection.is_some() || (p.show_issues && !p.issues.is_empty()) {
        let panel = match &p.selection {
            Some(element) => selection(id, p, element),
            None => issues(id, p),
        };
        content = content.child(panel.w((p.size[0] as f32 - 8.).max(0.)).pin(
            Some(4.),
            None,
            None,
            Some(4.),
        ));
    } else if p.picking {
        content = content.child(
            floating_panel()
                .key("pick-hint")
                .padding(6.)
                .pin(Some(6.), Some(6.), None, None)
                .child(label("点击元素，Esc 取消", 12., 480.)),
        );
    }
    base.child(toolbar(id, p))
        .child(content)
        .child(footer(id, p))
}
