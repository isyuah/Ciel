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
    Align, Color, El, FileDialogOptions, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col,
    row,
};
use rune_kit::Slider;
use rune_theme_opencode::{icons as ic, kit};
use serde_json::{Value, json};

const SETTING_FILTER_KEY: &str = "setting-choice-filter";

#[derive(Default)]
pub struct Panel {
    pub tab: Tab,
    pub search: TextEdit,
    font_search: TextEdit,
    setting_filter: TypeFilter,
    previews: Option<crate::font_preview::Previews>,
    catalog: Option<&'static [rune::text::InstalledFamily]>,
    fonts: Vec<&'static str>,
    editor: TextEdit,
}

pub fn filter_composing(s: &State) -> bool {
    matches!(s.menu, Some(Menu::Setting(_))) && s.panel.setting_filter.is_composing()
}

pub fn clear_filter(s: &mut State, tx: &mut Tx) -> bool {
    if matches!(s.menu, Some(Menu::Setting(_))) && s.panel.setting_filter.clear() {
        tx.focus(SETTING_FILTER_KEY, false);
        return true;
    }
    false
}
pub const TABS: [Tab; 10] = [
    Tab::Appearance,
    Tab::Fonts,
    Tab::Input,
    Tab::Models,
    Tab::Permissions,
    Tab::Agent,
    Tab::Profile,
    Tab::Account,
    Tab::Experiments,
    Tab::Diagnostics,
];
const FONT_NAMES: [&str; 4] = ["界面字体", "界面中文回退", "代码字体", "代码中文回退"];
impl State {
    pub fn poll_font_previews(&mut self, tx: &mut Tx) -> bool {
        if !matches!(self.menu, Some(Menu::Font(_))) {
            if self.panel.previews.take().is_some() {
                self.panel.catalog = None;
                self.panel.fonts = Vec::new();
                tx.request_cold_trim();
            }
            return false;
        }
        if let Some(catalog) = self.panel.previews.as_ref().and_then(|p| p.poll_catalog()) {
            self.panel.catalog = Some(catalog);
            self.filter_fonts(tx);
            return true;
        }
        self.panel
            .previews
            .as_mut()
            .is_some_and(|p| p.poll(self.cache.as_ref().unwrap()))
    }

    fn filter_fonts(&mut self, tx: &mut Tx) {
        let Some(catalog) = self.panel.catalog else {
            return;
        };
        let filter = self.panel.font_search.text.to_lowercase();
        self.panel.fonts = catalog
            .iter()
            .map(|f| f.name())
            .filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter))
            .collect();
        if let Some(p) = &mut self.panel.previews {
            p.show(&self.panel.fonts[..self.panel.fonts.len().min(7)]);
        }
        tx.scroll_to_y("font-list", 0.);
    }
    fn set_font(&mut self, slot: usize, name: &str, tx: &mut Tx) {
        self.prefs.fonts[slot] = name.into();
        self.prefs.apply(tx);
        self.save_prefs();
        self.menu = None;
    }
    pub fn tab(&mut self, tab: Tab, tx: &mut Tx) {
        self.menu = None;
        self.panel.tab = tab;
        self.panel.search = TextEdit::new("");
        tx.scroll_to_y("settings-body", 0.);
    }
    fn save_edit(&mut self) {
        if self.panel.editor.is_composing() {
            return;
        }
        let value = self.panel.editor.text.trim();
        match self.menu {
            Some(Menu::Nickname) => {
                self.prefs.nickname = value.into();
                self.save_prefs();
                self.menu = None;
            }
            Some(Menu::EditSetting(i)) => {
                let new = if value.is_empty() {
                    Value::Null
                } else if matches!(FIELDS[i].3, Control::Number) {
                    let Some(number) = value.parse::<i64>().ok().filter(|v| *v > 0) else {
                        self.notices.report("请输入正整数");
                        return;
                    };
                    json!(number)
                } else {
                    json!(value)
                };
                self.write_setting(i, new);
            }
            _ => (),
        }
    }
}
impl Tab {
    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Self::Appearance => &ic::APPEARANCE,
            Self::Fonts => &ic::OUTLINE_TEXT,
            Self::Input => &ic::KEYBOARD,
            Self::Models => &ic::MODELS,
            Self::Permissions => &ic::SHIELD,
            Self::Agent => &ic::BRAIN,
            Self::Profile => &ic::EDIT,
            Self::Account => &ic::SETTINGS_GEAR,
            Self::Experiments => &ic::FLASK,
            Self::Diagnostics => &ic::FILE_DOCUMENT,
        }
    }
}

fn tab_list(s: &State, mut list: El) -> El {
    for tab in TABS {
        list = list.child(
            action(
                tab.icon(),
                tab.title(),
                s.panel.tab == tab && s.panel.search.text.is_empty(),
            )
            .key(format!("tab-{tab:?}"))
            .on_press(move |s: &mut State, tx: &mut Tx| s.tab(tab, tx)),
        );
    }
    list
}
pub fn tabs(s: &State) -> El {
    sidebar::frame(s).child(tab_list(
        s,
        col()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .padding(12.)
            .gap(5.)
            .child(
                action(&ic::ARROW_LEFT, "返回对话", false)
                    .key("close-settings")
                    .on_press(State::toggle_settings),
            )
            .child(
                search(&s.panel.search, "settings-search", "搜索设置或配置键")
                    .on_edit(|s: &mut State| &mut s.panel.search)
                    .on_input_change(|_: &mut State, tx| tx.scroll_to_y("settings-body", 0.)),
            ),
    ))
}
fn recent_wallpapers(s: &State) -> El {
    let mut list = row().w_full().gap(9.).scroll_x().scroll_x_wheel(true);
    for (i, file) in s.wallpaper.appearance.recent.iter().enumerate() {
        let select = file.clone();
        let remove = file.clone();
        let preview =
            s.wallpaper
                .preview(file, s.cache.as_ref().unwrap(), s.waker.as_ref().unwrap());
        list = list.child(
            col()
                .w(98.)
                .gap(4.)
                .child(
                    col()
                        .key(format!("wallpaper-{i}"))
                        .gap(4.)
                        .child(preview)
                        .child(
                            label(
                                file.file_name().unwrap_or_default().to_string_lossy(),
                                11.,
                                490.,
                            )
                            .w(98.)
                            .truncate(),
                        )
                        .help(file.display().to_string())
                        .on_press(move |s: &mut State| s.load(Some(select.clone()))),
                )
                .child(
                    icon_button(&ic::CLOSE_SMALL, "移除记录")
                        .key(format!("remove-wallpaper-{i}"))
                        .size(22., 22.)
                        .pin(None, Some(2.), Some(2.), None)
                        .fill(Color::BLACK.alpha(0.7))
                        .on_press(move |s: &mut State| {
                            s.wallpaper.forget(&remove);
                            s.save();
                        }),
                ),
        );
    }
    col()
        .key("recent-wallpapers")
        .w_full()
        .gap(7.)
        .child(label("最近使用的壁纸", 13., 550.).color(muted()))
        .child(list)
}
fn choose_wallpaper(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions::new()
        .filter(
            "图片和视频",
            &[wallpaper::PICTURES, wallpaper::VIDEOS].concat(),
        )
        .filter("图片", wallpaper::PICTURES)
        .filter("视频", wallpaper::VIDEOS);
    tx.open_file(options, |s: &mut State, answer, _| match answer {
        Ok(Some(file)) => s.load(Some(file)),
        Err(e) => s.notices.report(e.to_string()),
        Ok(None) => (),
    });
}

fn slider(
    name: &'static str,
    value: f32,
    limit: f32,
    unit: &str,
    update: impl Fn(&mut Appearance, f32) + 'static,
) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(label(name, 14.0, 500.0))
                .child(label(format!("{value:.0}{unit}"), 13.0, 540.0).color(accent())),
        )
        .child(
            Slider::new(name, value)
                .range(0.0..=limit)
                .step(1.0)
                .label(name)
                .hide_label()
                .fill()
                .on_change(move |s: &mut State, v, _| update(&mut s.wallpaper.appearance, v))
                .build(kit(true))
                .w_full(),
        )
}

fn field(name: &str, control: El) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .min_h(43.)
        .child(label(name, 14., 520.).grow(1.).shrink().truncate())
        .child(control)
}
fn option(value: impl Into<String>) -> El {
    button(value).max_w(280.).fill(Color::WHITE.alpha(0.10))
}
fn editor(value: impl Into<String>, key: &str, menu: Menu) -> El {
    let value = value.into();
    option(if value.is_empty() {
        "默认".into()
    } else {
        value.clone()
    })
    .key(key.to_owned())
    .on_press(move |s: &mut State, tx: &mut Tx| {
        s.panel.editor = TextEdit::new(value.clone());
        s.menu = Some(menu);
        tx.focus("edit-setting", false);
    })
}
fn display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "开启".into()
            } else {
                "关闭".into()
            }
        }
        other => other.to_string(),
    }
}
fn shared(s: &State, i: usize) -> El {
    let Setting(_, name, key, kind) = FIELDS[i];
    let anchor = format!("setting-{i}");
    let value = display(s.config.value(key));
    let locked = s.config.locked(key);
    let mut inherited = None;
    let control = if matches!(kind,Control::Choice(values) if values.len()<=3)
        || matches!(kind, Control::Toggle)
    {
        let (names, ids): (&[&str], &[&str]) = match key {
            "model_verbosity" => (&["简洁", "适中", "详细"], &["low", "medium", "high"]),
            "model_auto_compact_token_limit_scope" => {
                (&["全部", "正文"], &["total", "body_after_prefix"])
            }
            "sandbox_mode" => (
                &["只读", "工作区", "完全访问"],
                &["read-only", "workspace-write", "danger-full-access"],
            ),
            "approval_policy" => (
                &["不受信任", "按需", "从不"],
                &["untrusted", "on-request", "never"],
            ),
            "approvals_reviewer" => (
                &["用户", "自动", "Guardian"],
                &["user", "auto_review", "guardian_subagent"],
            ),
            _ => (&["关闭", "开启"], &["关闭", "开启"]),
        };
        // The effective value can originate from a parent layer even when this file is empty.
        let local = display(s.config.explicit_value(key));
        let selected = ids
            .iter()
            .position(|choice| *choice == local)
            .map_or(0, |i| i + 1);
        if selected == 0 {
            let effective = if let Some(i) = ids.iter().position(|choice| *choice == value) {
                names[i]
            } else if !value.is_empty() {
                &value
            } else {
                match key {
                    "model_verbosity" => "由当前模型决定",
                    "sandbox_mode" | "approval_policy" => "按项目受信任状态和权限集决定",
                    "approvals_reviewer" => "由 Codex 按账户和会话决定",
                    "sandbox_workspace_write.network_access" => "关闭",
                    _ => "由 Codex 决定",
                }
            };
            inherited = Some(effective.to_owned());
        }
        let names = std::iter::once("默认")
            .chain(names.iter().copied())
            .collect::<Vec<_>>();
        segmented(
            segments(
                &anchor,
                &names,
                selected,
                if names.len() > 3 { 264. } else { 206. },
            )
            .segment_key(0, format!("default-{key}"))
            .on_pick(move |s: &mut State, pick, _| {
                let next = if pick == 0 {
                    Value::Null
                } else if matches!(kind, Control::Toggle) {
                    json!(pick == 2)
                } else {
                    json!(ids[pick - 1])
                };
                s.write_setting(i, next);
            }),
        )
    } else if matches!(kind, Control::Text | Control::Number) {
        editor(value, &anchor, Menu::EditSetting(i))
    } else {
        option(if value.is_empty() {
            "默认".into()
        } else {
            value
        })
        .key(anchor)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.panel.setting_filter.reset();
            s.menu = Some(Menu::Setting(i));
            tx.focus(SETTING_FILTER_KEY, false);
        })
    };
    let source = s.config.source(key);
    let source_tone = if source.contains("项目") {
        Tone::Accent
    } else if source.contains("用户") {
        Tone::Success
    } else {
        Tone::Neutral
    };
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .min_h(52.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(4.)
                .child(label(name, 14., 550.))
                .children(inherited.map(|v| {
                    row()
                        .center_y()
                        .gap(6.)
                        .child(badge("继承", Tone::Neutral).h(18.).px(6.))
                        .child(
                            label(v, 12., 470.)
                                .color(Color::WHITE.alpha(0.68))
                                .shrink()
                                .wrap_anywhere(),
                        )
                }))
                .child(
                    row()
                        .center_y()
                        .flex_wrap()
                        .gap(6.)
                        .child(
                            label(key, 11.5, 480.)
                                .font(TextStyle::new(11.5, 480.).mono())
                                .color(Color::WHITE.alpha(0.55)),
                        )
                        .child(badge(source, source_tone).h(18.).px(6.)),
                ),
        )
        .child(if let Some(reason) = locked {
            control.disabled(true).opacity(0.45).help(reason)
        } else {
            control.disabled(s.config.can_edit(s).is_err())
        })
}
fn keyboard(s: &State, ctrl: bool) -> El {
    let selected = if ctrl {
        s.prefs.ctrl_enter
    } else {
        s.prefs.enter
    };
    let values = [Shortcut::Queue, Shortcut::Steer, Shortcut::Newline];
    let buttons = segmented(
        segments(
            if ctrl { "ctrl-enter" } else { "enter" },
            &values.map(Shortcut::label),
            values.iter().position(|v| *v == selected).unwrap(),
            216.,
        )
        .on_pick(move |s: &mut State, i, _| {
            if ctrl {
                s.prefs.ctrl_enter = values[i];
            } else {
                s.prefs.enter = values[i];
            }
            s.save_prefs();
        }),
    );
    field(if ctrl { "Ctrl + Enter" } else { "Enter" }, buttons)
}
fn surface_controls(a: &Appearance, sidebar: bool) -> El {
    let area = if sidebar { &a.sidebar } else { &a.content };
    let key = if sidebar { "sidebar" } else { "content" };
    let select: fn(&mut Appearance) -> &mut wallpaper::Surface = if sidebar {
        |a| &mut a.sidebar
    } else {
        |a| &mut a.content
    };
    let modes = [Glass::Plain, Glass::Soft, Glass::Frosted, Glass::Liquid];
    let control = segmented(
        segments(
            &format!("{key}-glass"),
            &["平面", "柔和", "磨砂", "液态"],
            modes.iter().position(|m| *m == area.glass).unwrap(),
            255.,
        )
        .segment_key(0, format!("{key}-plain"))
        .segment_key(1, format!("{key}-soft"))
        .segment_key(2, format!("{key}-frosted"))
        .segment_key(3, format!("{key}-liquid"))
        .on_pick(move |s: &mut State, i, _| select(&mut s.wallpaper.appearance).glass = modes[i]),
    );
    let mut panel = col()
        .key(format!("{key}-surface"))
        .w_full()
        .gap(13.)
        .child(rune::el().w_full().h(1.).fill(Color::WHITE.alpha(0.10)))
        .child(field(
            if sidebar {
                "侧栏材质"
            } else {
                "主内容区材质"
            },
            control,
        ))
        .child(slider(
            if sidebar {
                "侧栏暗度"
            } else {
                "主内容区暗度"
            },
            area.shade,
            95.,
            "%",
            move |a, v| select(a).shade = v,
        ));
    if area.glass != Glass::Plain {
        panel = panel
            .child(slider(
                if sidebar {
                    "侧栏模糊强度"
                } else {
                    "主内容区模糊强度"
                },
                area.frost,
                48.,
                "",
                move |a, v| select(a).frost = v,
            ))
            .child(slider(
                if sidebar {
                    "侧栏饱和度"
                } else {
                    "主内容区饱和度"
                },
                area.saturation,
                200.,
                "%",
                move |a, v| select(a).saturation = v,
            ));
    }
    panel
}

fn group(s: &State, tab: Tab, query: &str) -> Option<El> {
    let matches = |name: &str| tab.title().contains(query) || name.to_lowercase().contains(query);
    let mut rows = vec![];
    let a = &s.wallpaper.appearance;
    match tab {
        Tab::Appearance => {
            let use_wallpaper = a.background == Background::Wallpaper;
            if matches("背景 纯色 深色 壁纸 图片 视频 动态 最近使用的壁纸") {
                let mode = segmented(
                    segments(
                        "background-mode",
                        &["纯色", "壁纸"],
                        usize::from(use_wallpaper),
                        156.,
                    )
                    .segment_key(0, "bg-solid")
                    .segment_key(1, "bg-wallpaper")
                    .on_pick(|s: &mut State, i, _| {
                        if i == 0 {
                            s.clear_wallpaper();
                        } else {
                            s.enable_wallpaper();
                        }
                    }),
                );
                rows.push(field("背景模式", mode).key("appearance-bg-mode"));
                if use_wallpaper {
                    let mut picker = row().center_y().gap(6.);
                    if s.wallpaper.is_custom() {
                        picker = picker.child(
                            secondary("内置壁纸")
                                .h(30.)
                                .px(10.)
                                .key("default-wallpaper")
                                .on_press(|s: &mut State| s.load(None)),
                        );
                    }
                    picker = picker.child(
                        secondary("选择图片或视频")
                            .h(30.)
                            .px(11.)
                            .key("choose")
                            .on_press(choose_wallpaper),
                    );
                    rows.push(field(&a.name(), picker).key("appearance-wallpaper-source"));
                } else {
                    rows.push(
                        row()
                            .key("appearance-solid-hint")
                            .w_full()
                            .center_y()
                            .gap(12.)
                            .child(
                                label("纯色深灰界面，无背景模糊开销", 12.5, 460.)
                                    .color(Color::WHITE.alpha(0.62))
                                    .grow(1.)
                                    .shrink()
                                    .wrap_anywhere(),
                            )
                            .child(
                                secondary("选择图片或视频")
                                    .h(30.)
                                    .px(11.)
                                    .key("choose")
                                    .on_press(choose_wallpaper),
                            ),
                    );
                }
                if !a.recent.is_empty() {
                    rows.push(recent_wallpapers(s));
                }
                if use_wallpaper && s.wallpaper.is_video() {
                    rows.push(
                        action(
                            &ic::OUTLINE_VIDEO,
                            if s.wallpaper.paused {
                                "继续播放"
                            } else {
                                "暂停视频"
                            },
                            false,
                        )
                        .key("pause")
                        .on_press(|s: &mut State| {
                            s.wallpaper.toggle();
                        }),
                    );
                }
            }
            if use_wallpaper && matches("背景暗度 暗色") {
                rows.push(
                    slider("背景暗度", a.dim, 95., "%", |a, v| a.dim = v).key("appearance-dim"),
                );
            }
            if use_wallpaper && matches("背景模糊") {
                rows.push(
                    slider("背景模糊", a.blur, 32., " px", |a, v| a.blur = v)
                        .key("appearance-blur"),
                );
            }
            if use_wallpaper {
                for (sidebar, name) in [(true, "侧栏 侧边栏"), (false, "主内容区")] {
                    if matches(&format!(
                        "{name}材质 平面 柔和玻璃 磨砂玻璃 液态玻璃 暗度 背景模糊强度 饱和度"
                    )) {
                        rows.push(surface_controls(a, sidebar));
                    }
                }
            }
            if matches("恢复默认外观") {
                rows.push(
                    action(&ic::RESET, "恢复默认外观", false)
                        .key("reset")
                        .on_press(|s: &mut State| {
                            let recent = std::mem::take(&mut s.wallpaper.appearance.recent);
                            s.wallpaper.appearance = Appearance::default();
                            s.wallpaper.appearance.recent = recent;
                            s.clear_wallpaper();
                        }),
                );
            }
            if matches("阅读宽度 对话") {
                rows.push(
                    field(
                        "阅读宽度",
                        segmented(
                            segments(
                                "reading-width",
                                &["适中", "较宽", "铺满"],
                                s.prefs.reading_width,
                                226.,
                            )
                            .on_pick(|s: &mut State, i, _| {
                                s.prefs.reading_width = i;
                                s.save_prefs();
                            }),
                        ),
                    )
                    .key("appearance-reading-width"),
                );
            }
            if matches("外部编辑器 VS Code Cursor Zed") {
                rows.push(
                    field(
                        "文件链接",
                        segmented(
                            segments(
                                "file-editor",
                                &["系统", "Code", "Cursor", "Zed"],
                                ["", "code", "cursor", "zed"]
                                    .iter()
                                    .position(|v| *v == s.prefs.editor)
                                    .unwrap_or(0),
                                258.,
                            )
                            .on_pick(|s: &mut State, i, _| {
                                s.prefs.editor = ["", "code", "cursor", "zed"][i].into();
                                s.save_prefs();
                            }),
                        ),
                    )
                    .key("appearance-file-editor"),
                );
            }
            if let Some(preferences) = crate::config::preference_rows(s, query) {
                rows.push(preferences.key("appearance-preferences"));
            }
        }
        Tab::Fonts => {
            for (i, name) in FONT_NAMES.iter().enumerate() {
                if matches(name) {
                    let value = &s.prefs.fonts[i];
                    rows.push(field(
                        name,
                        option(if value.is_empty() {
                            "系统默认"
                        } else {
                            value.as_str()
                        })
                        .key(format!("font-{i}"))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            match crate::font_preview::Previews::open(s.waker.clone().unwrap()) {
                                Ok(previews) => s.panel.previews = Some(previews),
                                Err(e) => {
                                    s.notices.report(format!("字体预览启动失败，{e}"));
                                    return;
                                }
                            }
                            s.menu = Some(Menu::Font(i));
                            s.panel.font_search = TextEdit::new("");
                            s.panel.catalog = None;
                            s.panel.fonts.clear();
                            tx.focus("font-search", false);
                        }),
                    ));
                }
            }
        }
        Tab::Input => {
            if matches("enter 发送 换行 排队 插队") {
                rows.push(keyboard(s, false));
            }
            if matches("ctrl + enter 发送 换行 排队 插队") {
                rows.push(keyboard(s, true));
            }
            if matches("自动跟随展开最新活跃步骤 工作流 子代理") {
                rows.push(field(
                    "自动跟随展开最新活跃步骤",
                    option(if s.prefs.follow_latest {
                        "开启"
                    } else {
                        "关闭"
                    })
                    .on_press(|s: &mut State| {
                        s.prefs.follow_latest = !s.prefs.follow_latest;
                        for c in &mut s.chats {
                            c.history.set_follow(s.prefs.follow_latest);
                        }
                        s.save_prefs();
                    }),
                ));
            }
            if matches("本地文件与代码行悬停预览 link_preview_local") {
                rows.push(field(
                    "本地文件与代码行悬停预览",
                    option(if s.prefs.link_preview_local {
                        "开启"
                    } else {
                        "关闭"
                    })
                    .key("link-preview-local")
                    .on_press(|s: &mut State| {
                        s.prefs.link_preview_local = !s.prefs.link_preview_local;
                        s.save_prefs();
                    }),
                ));
            }
            if matches("外部网页与远程链接悬停预览 GitHub link_preview_web") {
                let toggle = option(if s.prefs.link_preview_web {
                    "开启"
                } else {
                    "关闭"
                })
                .key("link-preview-web")
                .on_press(|s: &mut State| {
                    s.prefs.link_preview_web = !s.prefs.link_preview_web;
                    s.save_prefs();
                });
                let hint = "开启后，悬停会请求目标网站和封面图片。GitHub 链接优先使用已登录的 gh。";
                rows.push(
                    col()
                        .w_full()
                        .child(field("外部网页与远程链接悬停预览", toggle))
                        .child(label(hint, 12., 450.).color(muted()).wrap_anywhere()),
                );
            }
            if matches("上下文占用 压缩阈值") {
                rows.push(field(
                    "上下文用量基准",
                    option(if s.prefs.compact_meter {
                        "自动压缩阈值"
                    } else {
                        "模型窗口"
                    })
                    .on_press(|s: &mut State| {
                        s.prefs.compact_meter = !s.prefs.compact_meter;
                        s.save_prefs();
                    }),
                ));
            }
        }
        Tab::Account => {
            if matches("账户 登录 配额 消息 Token 工作区") {
                rows.push(crate::account::view(s));
            }
        }
        Tab::Experiments => {
            if let Some(panel) = crate::config::experiments(s, query) {
                rows.push(panel);
            }
        }
        Tab::Diagnostics => {
            if matches("更新 下载 代理 github 预发布 稳定版 update proxy") {
                rows.push(crate::update::settings(s));
            }
            if let Some(panel) = crate::config::diagnostics(s, query) {
                rows.push(panel);
            }
        }
        Tab::Profile => {
            if matches("桌面 通知 任务栏 提示音") {
                rows.push(crate::desktop::settings(s));
            }
            if matches("昵称") {
                rows.push(field(
                    "昵称",
                    editor(&s.prefs.nickname, "nickname", Menu::Nickname),
                ));
            }
            if matches("头像") {
                rows.push(field(
                    "头像",
                    option("选择图片").on_press(|_: &mut State, tx: &mut Tx| {
                        tx.open_file(
                            FileDialogOptions::new().filter("头像", wallpaper::PICTURES),
                            |s: &mut State, result, _| match result {
                                Ok(Some(path)) => {
                                    s.prefs.avatar = path.display().to_string();
                                    s.save_prefs();
                                }
                                Ok(None) => (),
                                Err(e) => s.notices.report(e.to_string()),
                            },
                        )
                    }),
                ));
            }
        }
        _ => {
            if matches!(tab, Tab::Models | Tab::Permissions | Tab::Agent) {
                rows.push(crate::config::scope_bar(s));
            }
            if tab == Tab::Permissions {
                rows.push(crate::config::sandbox(s));
            }
            if tab == Tab::Agent
                && let Some(panel) = crate::config::import_view(s, query)
            {
                rows.push(panel);
            }
            if tab == Tab::Agent && matches("生成式界面 Generative UI Ciel Codex Rune Parts 可视化")
            {
                let modes = [Generative::Off, Generative::Codex, Generative::Ciel];
                let control = segmented(
                    segments(
                        "generative",
                        &["关闭", "Codex", "Ciel"],
                        modes.iter().position(|m| *m == s.prefs.generative).unwrap(),
                        229.,
                    )
                    .segment_key(0, "gen-off")
                    .segment_key(1, "gen-codex")
                    .segment_key(2, "gen-ciel")
                    .on_pick(move |s: &mut State, i, _| {
                        s.prefs.generative = modes[i];
                        s.save_prefs();
                    }),
                );
                let description = match s.prefs.generative {
                    Generative::Off => "使用 Markdown 与 Mermaid",
                    Generative::Codex => "使用 Codex 桌面端可视化格式",
                    Generative::Ciel => "在会话内渲染 Rune Parts",
                };
                rows.push(
                    col()
                        .w_full()
                        .child(field("生成式界面", control))
                        .child(label(description, 12., 450.).color(muted())),
                );
            }
            if tab == Tab::Models
                && matches(
                    "默认模型 model 推理强度 model_reasoning_effort 速度 service_tier Fast 持久 Persistent",
                )
            {
                let value = [
                    s.config.default_model(),
                    s.config.values["model_reasoning_effort"]
                        .as_str()
                        .unwrap_or_default(),
                    s.config.values["service_tier"].as_str().unwrap_or_default(),
                ]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                rows.push(field(
                    "默认模型与推理",
                    option(if value.is_empty() {
                        "选择模型".into()
                    } else {
                        value
                    })
                    .key("default-model")
                    .on_press(State::show_models),
                ));
            }
            if tab == Tab::Models && matches("供应商 model_provider Magpie") {
                let provider = s.config.values["model_provider"].as_str().unwrap_or("默认");
                rows.push(field(
                    "模型供应商",
                    row()
                        .center_y()
                        .gap(6.)
                        .child(badge(provider, Tone::Accent))
                        .child(badge("由 Magpie 管理", Tone::Neutral)),
                ));
            }
            for (i, Setting(category, name, key, _)) in FIELDS.iter().enumerate() {
                if !matches!(*key, "model" | "model_reasoning_effort" | "service_tier")
                    && *category == tab
                    && (matches(name) || matches(key))
                {
                    rows.push(shared(s, i));
                }
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    let mut card = settings_card();
    if !query.is_empty() {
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
    for t in TABS {
        if (!query.is_empty() || t == s.panel.tab)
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
            button(format!("{title}  ▾"))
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
        .px(20.)
        .child(header.child(icon_button(&ic::CLOSE, "返回对话").on_press(State::toggle_settings)))
        .child(body)
}
fn font_picker(s: &State, slot: usize) -> El {
    let preview = col()
        .key("font-rows")
        .w_full()
        .virtual_rows(
            s.panel.fonts.len(),
            42.,
            |s: &State, i| format!("face-{}", s.panel.fonts[i]).into(),
            move |s: &State, i| {
                let name = s.panel.fonts[i];
                row()
                    .w_full()
                    .h(42.)
                    .px(8.)
                    .center_y()
                    .gap(9.)
                    .radius(8.)
                    .hover_fill(Color::WHITE.alpha(0.13))
                    .motion(rune::tok::motion::SNAPPY)
                    .child(label(name, 13., 500.).grow(1.).shrink().truncate())
                    .children(s.panel.previews.as_ref().map(|p| p.sample(name)))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.set_font(slot, name, tx))
            },
        )
        .on_visible_rows(|s: &mut State, range| {
            if let Some(p) = &mut s.panel.previews
                && let Some(names) = s.panel.fonts.get(range)
            {
                p.show(names);
            }
            false
        });
    popup(&format!("font-{slot}"), Side::Bottom, Align::End, 372.)
        .child(
            search(&s.panel.font_search, "font-search", "搜索字体")
                .on_edit(|s: &mut State| &mut s.panel.font_search)
                .on_input_change(State::filter_fonts),
        )
        .child(
            button("系统默认").on_press(move |s: &mut State, tx: &mut Tx| s.set_font(slot, "", tx)),
        )
        .child(
            col()
                .key("font-list")
                .h(224.)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(if s.panel.catalog.is_some() {
                    preview
                } else {
                    label("正在读取字体…", 13., 400.)
                }),
        )
}
fn setting_choices(s: &State, i: usize) -> Vec<String> {
    match FIELDS[i].3 {
        Control::Model => s.config.names(),
        Control::Speed => s.config.model(s.config.default_model())["serviceTiers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect(),
        Control::Effort => s.config.efforts(s.config.default_model()),
        Control::Choice(values) => values.iter().map(|v| v.to_string()).collect(),
        Control::Toggle => vec!["开启".into(), "关闭".into()],
        _ => unreachable!(),
    }
}

fn setting_choice_value(i: usize, name: &str) -> Value {
    if matches!(FIELDS[i].3, Control::Toggle) {
        json!(name == "开启")
    } else {
        json!(name)
    }
}

fn setting_filter_clear(s: &mut State, tx: &mut Tx) {
    s.panel.setting_filter.reset();
    tx.focus(SETTING_FILTER_KEY, false);
}

fn setting_filter_changed(s: &mut State, tx: &mut Tx) {
    s.panel.setting_filter.cursor = 0;
    tx.scroll_to_y("setting-choice-list", 0.);
}

fn setting_filter_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(Menu::Setting(i)) = s.menu else {
        return false;
    };
    let field = &FIELDS[i];
    let matches: Vec<String> = setting_choices(s, i)
        .into_iter()
        .filter(|name| s.panel.setting_filter.matches(&[name.as_str()]))
        .collect();
    let mut moved = None;
    let mut picked = None;
    let handled = type_filter::handle_key(
        &mut s.panel.setting_filter,
        key,
        matches.len(),
        |idx| moved = Some(idx),
        |idx| picked = Some(idx),
    );
    if let Some(idx) = moved {
        tx.scroll_key_to(format!("setting-choice-{idx}"), 0.5);
    }
    if let Some(idx) = picked {
        let name = &matches[idx];
        if s.config.permits(field.2, name) {
            let value = setting_choice_value(i, name);
            s.write_setting(i, value);
        }
    }
    handled
}

pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Tab => tab_list(s, popup("settings-title", Side::Bottom, Align::Start, 210.)),
        Menu::Font(slot) => font_picker(s, slot),
        Menu::Setting(i) => {
            let field = &FIELDS[i];
            let all = setting_choices(s, i);
            let filter = &s.panel.setting_filter;
            let active = filter.active();
            let matches: Vec<String> = all
                .iter()
                .filter(|name| filter.matches(&[name.as_str()]))
                .cloned()
                .collect();
            let highlighted = filter.highlighted(matches.len());
            let mut list = col().w_full().gap(2.);
            if !active {
                list = list.child(
                    button("恢复默认")
                        .w_full()
                        .on_press(move |s: &mut State| s.write_setting(i, Value::Null)),
                );
            }
            if matches.is_empty() && active {
                list = list.child(type_filter::empty("没有匹配的选项"));
            } else {
                for (pos, name) in matches.iter().enumerate() {
                    let v = setting_choice_value(i, name);
                    let mut item = button(name)
                        .key(format!("setting-choice-{pos}"))
                        .w_full()
                        .disabled(!s.config.permits(field.2, name))
                        .on_press(move |s: &mut State| s.write_setting(i, v.clone()));
                    if highlighted == Some(pos) {
                        item = item.fill(accent().alpha(0.16));
                    }
                    list = list.child(item);
                }
            }
            popup(&format!("setting-{i}"), Side::Bottom, Align::End, 275.)
                .child(type_filter::bar(
                    filter,
                    SETTING_FILTER_KEY,
                    "筛选选项",
                    matches.len(),
                    all.len(),
                    |s| &mut s.panel.setting_filter.query,
                    setting_filter_changed,
                    setting_filter_key,
                    setting_filter_clear,
                ))
                .child(
                    col()
                        .key("setting-choice-list")
                        .w_full()
                        .max_h(260.)
                        .scroll(ScrollSpec::default())
                        .child(list),
                )
        }
        Menu::EditSetting(_) | Menu::Nickname => {
            let key = if let Menu::EditSetting(i) = m {
                format!("setting-{i}")
            } else {
                "nickname".into()
            };
            let edit = crate::ui::editor(&s.panel.editor, TextStyle::new(14., 480.))
                .key("edit-setting")
                .w_full()
                .color(Color::WHITE)
                .placeholder("留空恢复默认", muted())
                .on_edit(|s: &mut State| &mut s.panel.editor);
            let edit = if matches!(m,Menu::EditSetting(i) if matches!(FIELDS[i].3,Control::Text)) {
                rune::auto_grow(edit.wrap_anywhere(), 3, 7)
            } else {
                edit.single_line()
                    .h(34.)
                    .on_submit(|s: &mut State, _: &mut Tx| s.save_edit())
            };
            popup(&key, Side::Bottom, Align::End, 340.)
                .padding(12.)
                .gap(8.)
                .child(edit)
                .child(
                    row()
                        .w_full()
                        .child(rune::el().grow(1.))
                        .child(primary("保存").h(30.).on_press(State::save_edit)),
                )
        }
        _ => unreachable!(),
    }
}

#[test]
fn every_settings_tab_can_be_opened() {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| tabs(s),
        (840., 590.),
        rune::Env::new(true, 1.),
    );
    for tab in TABS.into_iter().rev() {
        rt.click(&format!("tab-{tab:?}"));
        assert_eq!(rt.state.panel.tab, tab);
    }
}
#[test]
fn resetting_a_segment_removes_the_local_override() {
    let mut s = State::new();
    let (server, rx) = crate::codex::Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
    s.config.read(&json!({"config":{"model_verbosity":"low","approval_policy":"never"},"layers":[{"name":{"type":"user"},"version":"v1","config":{"model_verbosity":"low"}}]}));
    assert_eq!(s.config.value("approval_policy"), "never");
    assert!(s.config.explicit_value("approval_policy").is_null());
    let mut rt = rune::Runtime::new(
        s,
        |s, _| {
            shared(
                s,
                FIELDS
                    .iter()
                    .position(|f| f.2 == "model_verbosity")
                    .unwrap(),
            )
        },
        (700., 120.),
        rune::Env::new(true, 1.),
    );
    rt.click("default-model_verbosity");
    let req = rx.try_recv().unwrap();
    assert_eq!(
        req["params"]["edits"][0],
        json!({"keyPath":"model_verbosity","value":null,"mergeStrategy":"replace"})
    );
}
