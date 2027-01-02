mod appearance;
mod diagnostics;
mod editor;
mod experiments;
mod fields;
mod fonts;
mod input;
mod layers;
mod migration;
mod models;
mod navigation;
mod permissions;
mod preferences;
mod profile;
mod shortcuts;
#[cfg(test)]
mod tests;
use crate::Menu;
use crate::{
    State,
    config::{Control, FIELDS, Setting, Tab},
    preferences::{Generative, Shortcut},
    sidebar,
    type_filter::{self, TypeFilter},
    ui::*,
    wallpaper::{self, Appearance, Background, Glass},
};
use rune::{
    Align, El, FileDialogOptions, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, row,
};
use rune_kit::Slider;
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

const SETTING_FILTER_KEY: &str = "setting-choice-filter";

#[derive(Default)]
pub struct Panel {
    pub tab: Tab,
    pub(crate) recording: Option<&'static str>,
    pub search: TextEdit,
    log_search: TextEdit,
    log_level: usize,
    pub(crate) log_revision: u64,
    font_search: TextEdit,
    terminal_size_preview: Option<f32>,
    setting_filter: TypeFilter,
    previews: Option<crate::font_preview::Previews>,
    catalog: Option<&'static [rune::text::InstalledFamily]>,
    fonts: Vec<&'static str>,
    editor: TextEdit,
}

impl Panel {
    pub(crate) fn includes(&self, tab: Tab) -> bool {
        self.tab == tab || !self.search.text.trim().is_empty()
    }
}

pub use editor::{clear_filter, filter_composing, menu};
use fields::{editor, field};
use fonts::font_picker;
use navigation::tab_list;
pub use navigation::{all_tabs, tabs};
pub(crate) use preferences::accent_text;
fn group(s: &State, tab: Tab, query: &str) -> Option<El> {
    let searching = !query.is_empty();
    let query = if tab.title().contains(query) {
        ""
    } else {
        query
    };
    let matches = |name: &str| name.to_lowercase().contains(query);
    let mut rows = vec![];
    match tab {
        Tab::General => {
            crate::desktop::general(s, &matches, &mut rows);
            appearance::tools(s, &matches, &mut rows);
            if matches("更新 下载 代理 github 预发布 稳定版 update proxy") {
                rows.push(crate::update::settings(s));
            }
        }
        Tab::Notifications => crate::desktop::notifications(s, &matches, &mut rows),
        Tab::Sessions => preferences::sessions(s, &matches, &mut rows),
        Tab::Browser => {
            if matches(
                "内置浏览器 网页链接 视口 分辨率 Cookie 登录状态 项目独立 本地开发服务器 终端 地址 AI 操作 验证 browser localhost",
            ) {
                rows.push(crate::workbench::browser::settings(s));
            }
        }
        Tab::Appearance => appearance::rows(s, &matches, &mut rows),
        Tab::Fonts => fonts::rows(s, &matches, &mut rows),
        Tab::Shortcuts => shortcuts::rows(s, &matches, &mut rows),
        Tab::Input => input::rows(s, &matches, &mut rows),
        Tab::Account => {
            profile::rows(s, &matches, &mut rows);
            if matches("账户 登录 配额 消息 Token 工作区") {
                rows.push(crate::account::view(s));
            }
        }
        Tab::Experiments => {
            if matches("侧边栏 项目浮层 会话预览 project flyout") {
                rows.push(experiments::project_browser(s));
            }
            if let Some(panel) = experiments::experiments(s, query) {
                rows.push(panel);
            }
        }
        Tab::Diagnostics => {
            if matches("渲染测试 性能 stress") {
                rows.push(field(
                    "渲染测试",
                    secondary(if s.stress {
                        "结束测试"
                    } else {
                        "开始测试"
                    })
                    .key("stress")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.toggle_settings();
                        s.menu = None;
                        s.stress = !s.stress;
                        tx.scroll_to_bottom_instant("timeline");
                    }),
                ));
            }
            diagnostics::rows(s, &matches, &mut rows);
        }
        Tab::Permissions | Tab::Models | Tab::Agent => {
            match tab {
                Tab::Models => models::rows(s, &matches, &mut rows),
                Tab::Permissions => {
                    if cfg!(windows) && matches("Windows 沙箱 隔离 sandbox") {
                        rows.push(permissions::sandbox(s));
                    }
                }
                Tab::Agent => migration::agent_rows(s, &matches, query, &mut rows),
                _ => unreachable!(),
            }
            for (i, setting) in FIELDS.iter().enumerate() {
                if setting.tab == tab
                    && !matches!(
                        setting.key,
                        "model" | "model_reasoning_effort" | "service_tier"
                    )
                    && (matches(setting.label) || matches(setting.key))
                {
                    rows.push(fields::shared(s, i));
                }
            }
            if !rows.is_empty() {
                rows.insert(0, layers::scope_bar(s));
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    let mut card = settings_card();
    if searching {
        card = card.child(label(tab.title(), 17., 610.).color(accent()));
    }
    for entry in rows {
        card = card.child(entry);
    }
    Some(card)
}
pub const HEADER_HEIGHT: f32 = 62.;

pub fn view(s: &State) -> El {
    let query = s.panel.search.text.trim().to_lowercase();
    let title = if query.is_empty() {
        s.panel.tab.title()
    } else {
        "搜索结果"
    };
    let mut body = col()
        .key("settings-body")
        .grow(1.)
        .min_h(0.)
        .shrink()
        .w_full()
        .items_center()
        .gap(13.)
        .scroll(ScrollSpec::default())
        .pb(25.);
    let mut count = 0;
    for t in all_tabs() {
        if s.panel.includes(t)
            && let Some(card) = group(s, t, &query)
        {
            body = body.child(appear(card.key(format!("panel-{t:?}")).max_w(740.)));
            count += 1;
        }
    }
    if count == 0 {
        body = body.child(label("没有匹配的设置", 14., 500.));
    }
    let mut header = row()
        .w_full()
        .center_y()
        .h(HEADER_HEIGHT)
        .gap(8.)
        .child(
            secondary(title)
                .child(rune::icon(&ic::CHEVRON_DOWN, 13.).color(muted()))
                .key("settings-title")
                .on_press(|s: &mut State| s.menu = Some(Menu::Tab)),
        )
        .child(rune::el().grow(1.));
    if s.config.writing {
        header = header.child(label("正在保存…", 13., 500.));
    } else if matches!(s.panel.tab, Tab::Models | Tab::Agent | Tab::Permissions) {
        header = header
            .child(
                secondary("config.toml")
                    .h(29.)
                    .px(10.)
                    .key("open-config")
                    .disabled(s.config.file().is_none())
                    .on_press(crate::config::open_file)
                    .on_secondary_press(|s: &mut State, p, _| {
                        if let Some(path) = s.config.file() {
                            crate::links::LinkMenu::file(s, path, p);
                        }
                    }),
            )
            .child(icon_button(&ic::REFRESH, "刷新配置").on_press(crate::config::refresh_settings));
    }
    surface(s)
        .key("settings-content")
        .px(20.)
        .child(header.child(icon_button(&ic::CLOSE, "返回对话").on_press(State::toggle_settings)))
        .children(crate::shell::settings_connection(s))
        .child(body)
}
fn note(text: impl Into<String>) -> rune::El {
    crate::ui::label(text, 13., 460.)
        .color(crate::ui::muted())
        .wrap_anywhere()
        .selectable(true)
}
fn bar() -> rune::El {
    rune::row().w_full().center_y().gap(6.)
}
fn column() -> rune::El {
    rune::col().w_full().gap(8.)
}
fn title(text: impl Into<String>) -> rune::El {
    crate::ui::label(text, 15., 610.).wrap_anywhere()
}
fn choice(text: impl Into<String>, selected: bool) -> rune::El {
    let text = text.into();
    if selected {
        crate::ui::secondary(&text)
            .h(29.)
            .px(11.)
            .fill(crate::ui::accent().alpha(0.18))
            .border(1., crate::ui::accent().alpha(0.42))
    } else {
        crate::ui::ghost(&text).h(29.).px(11.)
    }
}
