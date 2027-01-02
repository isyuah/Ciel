use super::*;
use crate::ui::*;
use rune::{TextStyle, col, el, row};
use rune_theme_opencode::icons as ic;

pub(super) fn friendly_error(raw: &str) -> (String, Option<&str>) {
    let summary = if raw.contains("ERR_CONNECTION_REFUSED") {
        Some("无法连接到服务器，请确认目标服务已启动")
    } else if raw.contains("ERR_NAME_NOT_RESOLVED") {
        Some("无法解析域名，请检查网址拼写或网络连接")
    } else if raw.contains("ERR_CONNECTION_TIMED_OUT") || raw.contains("ERR_TIMED_OUT") {
        Some("连接超时，目标服务器长时间未响应")
    } else if raw.contains("ERR_INTERNET_DISCONNECTED") {
        Some("当前网络已断开，无法加载网页")
    } else if raw.contains("ERR_CONNECTION_RESET") {
        Some("网络连接被意外重置，请重试")
    } else if raw.contains("ERR_CONNECTION_CLOSED") {
        Some("服务器意外关闭了连接")
    } else if raw.contains("ERR_ADDRESS_UNREACHABLE") {
        Some("无法访问目标地址，请检查网络或代理设置")
    } else if raw.contains("ERR_CERT_") || raw.contains("ERR_SSL_") {
        Some("安全证书或 HTTPS 连接校验失败")
    } else if raw.contains("ERR_FILE_NOT_FOUND") {
        Some("找不到指定的本地文件")
    } else if raw.contains("ERR_EMPTY_RESPONSE") {
        Some("服务器未返回任何内容")
    } else if raw.contains("ERR_TOO_MANY_REDIRECTS") {
        Some("页面重定向次数过多")
    } else if raw.contains("ERR_ABORTED") {
        Some("页面加载已中止")
    } else if raw.contains("ERR_BLOCKED_BY_") {
        Some("页面加载被安全策略拦截")
    } else if raw.contains("net::ERR_") {
        Some("网页加载失败，请检查网络连接或网址")
    } else if raw.split_once('.').is_some_and(|(domain, method)| {
        domain.starts_with(|c: char| c.is_ascii_uppercase())
            && domain.chars().all(|c| c.is_ascii_alphabetic())
            && method.starts_with(|c: char| c.is_ascii_lowercase())
    }) {
        Some("浏览器未能完成操作，请刷新网页后重试")
    } else if raw.is_ascii() || raw.contains('\n') {
        Some("浏览器连接异常，请重试")
    } else {
        None
    };
    match summary {
        Some(text) => (text.to_owned(), Some(raw)),
        None => (raw.to_owned(), None),
    }
}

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
        .child(if p.loading {
            icon_button(&ic::STOP, "停止加载")
                .key("web-stop")
                .size(25., 25.)
                .on_press(move |s: &mut State| send(s, id, Action::Stop))
        } else {
            icon_button(&ic::REFRESH, "刷新")
                .help(shortcut_help("刷新", "Ctrl+R"))
                .key("web-refresh")
                .size(25., 25.)
                .on_press(move |s: &mut State, tx: &mut Tx| reload(s, id, tx))
        })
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
                        tab(s, id).fail("请输入有效网址或本机 HTML 文件路径".into());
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
    let mut errors_btn = ghost("调试")
        .key("web-errors")
        .h(26.)
        .px(5.)
        .gap(3.)
        .help("错误、控制台与网络请求")
        .on_press(move |s: &mut State| {
            let page = tab(s, id);
            page.show_issues = !page.show_issues;
            page.selection = None;
            page.picking = false;
        });
    if !p.issues.is_empty() {
        errors_btn = errors_btn.child(
            badge(p.issues.len().to_string(), Tone::Danger)
                .px(4.)
                .h(18.),
        );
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
        .child(errors_btn)
        .child(
            icon_button(&ic::MAGNIFYING_GLASS, "页内查找")
                .size(24., 24.)
                .help(shortcut_help("页内查找", "Ctrl+F"))
                .disabled(disabled)
                .on_press(move |s: &mut State, tx: &mut Tx| tools_ui::open_find(s, id, tx)),
        )
        .child(el().grow(1.))
        .child(
            ghost(&p.viewport.label())
                .key("web-device")
                .help("切换手机、平板、桌面和自适应视口")
                .h(26.)
                .px(6.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let page = tab(s, id);
                    page.viewport = page.viewport.next();
                    page.selection = None;
                    let size = page.metrics();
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
    let data = [&p.issues, &p.console, &p.network][p.panel];
    let header = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(segmented(
            segments("web-inspector", &["错误", "控制台", "网络"], p.panel, 175.)
                .on_pick(move |s: &mut State, i, _| tab(s, id).panel = i),
        ))
        .child(badge(data.len().to_string(), Tone::Neutral))
        .child(el().grow(1.))
        .child(
            ghost("清空")
                .key("web-issues-clear")
                .h(24.)
                .px(7.)
                .on_press(move |s: &mut State| {
                    let page = tab(s, id);
                    [&mut page.issues, &mut page.console, &mut page.network][page.panel].clear();
                    page.show_issues = false;
                }),
        )
        .child(
            icon_button(&ic::CLOSE, "收起错误列表")
                .size(22., 22.)
                .on_press(move |s: &mut State| tab(s, id).show_issues = false),
        );
    let mut list = col()
        .w_full()
        .max_h(132.)
        .gap(4.)
        .scroll(Default::default());
    for (i, error) in data.iter().rev().enumerate() {
        let text = error.clone();
        list =
            list.child(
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
    inline_panel()
        .key("web-issues")
        .padding(7.)
        .gap(6.)
        .child(header)
        .child(divider())
        .child(list)
}
pub(in crate::workbench) fn view(s: &State, id: u64, base: El, dpi: f32) -> El {
    let p = &s.workbench.browser.tabs[&id];
    let scale = p.scale();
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
            if page.size == size && page.dpi == dpi {
                tx.live_only();
                return;
            }
            let before = page.metrics();
            page.size = size;
            page.dpi = dpi;
            let metrics = page.metrics();
            let owner = page.owner;
            if before != metrics && !page.url.is_empty() && !page.deferred {
                page.selection = None;
                send(s, id, Action::Resize(metrics));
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
        let (summary, raw_code) = friendly_error(error);
        let mut banner = row()
            .w_full()
            .center_y()
            .gap(7.)
            .child(rune::icon(&ic::WARNING, 15.).color(Tone::Danger.ink()))
            .child(
                label(summary, 12.5, 540.)
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .color(Tone::Danger.ink())
                    .wrap_anywhere(),
            );
        if raw_code.is_some() {
            banner = banner.child(
                ghost(if p.error_expanded { "收起" } else { "详情" })
                    .key("web-error-toggle")
                    .h(25.)
                    .on_press(move |s: &mut State| {
                        let page = tab(s, id);
                        page.error_expanded = !page.error_expanded;
                    }),
            );
        }
        if !p.url.is_empty() {
            banner = banner.child(
                secondary("重试")
                    .key("web-retry")
                    .h(25.)
                    .px(9.)
                    .on_press(move |s: &mut State, tx: &mut Tx| reload(s, id, tx)),
            );
        }
        banner = banner.child(
            icon_button(&ic::CLOSE, "关闭错误")
                .size(24., 24.)
                .on_press(move |s: &mut State| tab(s, id).error = None),
        );
        content = content.child(
            inline_panel()
                .key("browser-error")
                .w((p.size[0] as f32 - 12.).max(0.))
                .pin(Some(6.), Some(6.), None, None)
                .border(1., Tone::Danger.colors().1)
                .padding(9.)
                .gap(6.)
                .child(banner)
                .children(raw_code.filter(|_| p.error_expanded).map(|raw| {
                    inset(
                        col()
                            .key("web-error-detail")
                            .w_full()
                            .max_h((p.size[1] as f32 * 0.4).min(124.))
                            .scroll(rune::ScrollSpec::default())
                            .padding(7.)
                            .child(
                                label(raw, 11.5, 450.)
                                    .font(TextStyle::new(11.5, 450.).mono())
                                    .color(muted())
                                    .wrap_anywhere()
                                    .selectable(true),
                            ),
                    )
                })),
        );
    } else if p.selection.is_some() || p.show_issues {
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
    if let Some(dialog) = &p.dialog {
        content = tools_ui::dialog(id, dialog, content);
    }
    base.child(toolbar(id, p))
        .children(p.loading.then(|| {
            el().key("web-progress")
                .h(2.)
                .w(p.size[0] as f32 * p.progress)
                .fill(accent())
        }))
        .children(p.find.as_ref().map(|edit| tools_ui::find(id, p, edit)))
        .children(tools_ui::transfer(id, p))
        .child(content)
        .child(footer(id, p))
}
