use super::*;
use crate::ui::*;
use rune::{Color, El, Icon, el, icon, row};
use rune_theme_opencode::icons as ic;

mod commands;
mod menu;
pub(crate) use commands::{TabCommand, tab_commands};
pub(crate) use menu::{TabMenu, menu};

#[derive(Default)]
pub(super) struct Group {
    pub open: bool,
    pub maximized: bool,
    pub tabs: Vec<u64>,
    pub selected: Option<u64>,
    pub pinned: usize,
    strip_width: f32,
}

impl Group {
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(index) = self.tabs.iter().position(|&tab| tab == id) else {
            return false;
        };
        self.tabs.remove(index);
        if index < self.pinned {
            self.pinned -= 1;
        }
        if self.selected == Some(id) {
            self.selected = self.tabs.get(index).or_else(|| self.tabs.last()).copied();
        }
        if self.tabs.is_empty() {
            self.open = false;
            self.maximized = false;
        }
        true
    }
    pub fn merge(&mut self, mut previous: Self) {
        self.open |= previous.open;
        self.maximized |= previous.maximized;
        self.selected = self.selected.or(previous.selected);
        self.tabs.splice(
            self.pinned..self.pinned,
            previous.tabs.drain(..previous.pinned),
        );
        self.pinned += previous.pinned;
        self.tabs.append(&mut previous.tabs);
    }
    fn pin(&mut self, id: u64) {
        let index = self.tabs.iter().position(|&tab| tab == id).unwrap();
        self.tabs.remove(index);
        if index < self.pinned {
            self.pinned -= 1;
            self.tabs.insert(self.pinned, id);
        } else {
            self.tabs.insert(self.pinned, id);
            self.pinned += 1;
        }
    }
    fn reorder(&mut self, id: u64, target: u64) {
        let Some(from) = self.tabs.iter().position(|&tab| tab == id) else {
            return;
        };
        let to = self.tabs.iter().position(|&tab| tab == target).unwrap();
        let to = if from < self.pinned {
            to.min(self.pinned - 1)
        } else {
            to.max(self.pinned)
        };
        self.tabs.remove(from);
        self.tabs.insert(to, id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Terminal,
    File,
}
impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::File => "file",
        }
    }
    fn group(self, s: &mut State) -> &mut Group {
        let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
        match self {
            Self::Terminal => &mut panel.term,
            Self::File => &mut panel.files,
        }
    }
    fn select(self, s: &mut State, id: u64, tx: &mut Tx) {
        match self {
            Self::Terminal => select(s, id, tx),
            Self::File => reader::select(s, id, tx),
        }
    }
    fn change_dock(self, s: &mut State, tx: &mut Tx) {
        dock(s, tx);
        if self == Self::Terminal
            && let Some(id) = s.workbench.active(s.sessions.active)
        {
            focus(id, tx);
        } else if let Some(id) = reader::active(s) {
            reader::select(s, id, tx);
        }
    }
    fn maximize(self, s: &mut State, tx: &mut Tx) {
        let group = self.group(s);
        group.maximized = !group.maximized;
        mark_changed(s, tx);
        if self == Self::Terminal
            && let Some(id) = s.workbench.active(s.sessions.active)
        {
            focus(id, tx);
        }
    }
}

struct Drag {
    chat: ChatId,
    kind: Kind,
    id: u64,
}

fn dock(s: &mut State, tx: &mut Tx) {
    s.prefs.workbench.right = !s.prefs.workbench.right;
    let panel = s.workbench.panels.get_mut(&s.sessions.active).unwrap();
    panel.term.maximized = false;
    panel.files.maximized = false;
    mark_changed(s, tx);
    s.save_prefs();
}

fn describe(s: &State, kind: Kind, id: u64) -> (String, String, &'static rune::Icon, bool) {
    match kind {
        Kind::Terminal => {
            let term = &s.workbench.terminals[&id];
            let symbol = if matches!(term.status, Status::Finished(_)) {
                &ic::STOP
            } else {
                &ic::TERMINAL
            };
            (
                term.caption(id),
                term.cwd().to_string_lossy().into_owned(),
                symbol,
                matches!(term.status, Status::Closing(_)),
            )
        }
        Kind::File if s.workbench.browser.tabs.contains_key(&id) => {
            let p = &s.workbench.browser.tabs[&id];
            let title = if !p.title.is_empty() {
                p.title.clone()
            } else if !p.url.is_empty() {
                p.url.clone()
            } else {
                "新标签页".into()
            };
            (title, p.url.clone(), &ic::GLOBE, false)
        }
        Kind::File => {
            let path = s.workbench.reader.path(id);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (
                if s.workbench.reader.dirty(id) {
                    format!("* {name}")
                } else {
                    name.into_owned()
                },
                path.to_string_lossy().into_owned(),
                &ic::FILE_DOCUMENT,
                false,
            )
        }
    }
}

fn tab_icon(
    symbol: &'static Icon,
    icon_size: f32,
    box_size: f32,
    ink: Color,
    title: &'static str,
) -> El {
    el().size(box_size, box_size)
        .center()
        .radius(5.)
        .role("button")
        .label(title)
        .help(title)
        .help_delay(0.45)
        .focusable(true)
        .hover_fill(Color::WHITE.alpha(0.14))
        .press_scale(0.9)
        .child(icon(symbol, icon_size).color(ink))
}

fn tab(s: &State, kind: Kind, id: u64, selected: bool, pinned: bool, width: f32) -> El {
    let prefix = kind.prefix();
    let (title, path, symbol, closing) = describe(s, kind, id);
    let color = if selected { Color::WHITE } else { muted() };
    let pin = if pinned {
        "取消固定"
    } else {
        "固定标签"
    };
    let mut tab = row()
        .key(format!("{prefix}-tab-{id}"))
        .h(28.)
        .w(width)
        .center_y()
        .gap(1.)
        .radius(8.)
        .px(2.)
        .hover_fill(Color::WHITE.alpha(0.065))
        .on_secondary_press(move |s: &mut State, _, _| {
            s.menu = Some(crate::Menu::Workbench(TabMenu::Tab(kind, id)));
        })
        .on_payload_drop_as(move |s: &mut State, drag: &Drag, _, tx| {
            if drag.chat != s.sessions.active {
                return;
            }
            if drag.kind == kind {
                kind.group(s).reorder(drag.id, id);
            } else {
                dock(s, tx);
            }
            drag.kind.select(s, drag.id, tx);
        });
    if selected {
        tab = tab
            .fill(Color::WHITE.alpha(0.11))
            .on_mount(move |_: &mut State, tx: &mut Tx| {
                tx.scroll_into_view(format!("{prefix}-tab-{id}"));
            });
    }
    let marker = if pinned { &PIN } else { symbol };
    let marker_ink = if pinned {
        accent()
    } else if selected {
        Color::WHITE.alpha(0.86)
    } else {
        Color::WHITE.alpha(0.55)
    };
    let close_title = if s.workbench.browser.tabs.contains_key(&id) {
        "关闭网页"
    } else if kind == Kind::File {
        "关闭文件"
    } else {
        "关闭终端并结束进程"
    };
    let close_ink = if selected {
        Color::WHITE.alpha(0.76)
    } else {
        Color::WHITE.alpha(0.42)
    };
    tab.child(
        tab_icon(marker, 12., 18., marker_ink, pin)
            .key(format!("{prefix}-pin-{id}"))
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                kind.group(s).pin(id);
                mark_changed(s, tx);
                tx.scroll_into_view(format!("{prefix}-tab-{id}"));
            }),
    )
    .child(
        row()
            .key(format!("{prefix}-select-{id}"))
            .grow(1.)
            .min_w(0.)
            .h_full()
            .center_y()
            .px(2.)
            .role("button")
            .label(title.clone())
            .help(path)
            .focusable(true)
            .drag_payload(Drag {
                chat: s.sessions.active,
                kind,
                id,
            })
            .drag_preview_label(title.clone())
            .on_press(move |s: &mut State, tx: &mut Tx| kind.select(s, id, tx))
            .child(label(title, 12., 530.).color(color).shrink().truncate()),
    )
    .child(
        tab_icon(&ic::CLOSE, 11., 16., close_ink, close_title)
            .help(shortcut_help(close_title, "Ctrl+W"))
            .key(format!("{prefix}-close-{id}"))
            .disabled(closing)
            .on_press(move |s: &mut State, tx: &mut Tx| match kind {
                Kind::Terminal => close(s, id, tx),
                Kind::File => reader::close(s, id, tx),
            }),
    )
}

pub(super) fn surface(s: &State, kind: Kind) -> El {
    const TAB_GAP: f32 = 3.;
    const MIN_WIDTH: f32 = 116.;
    let panel = &s.workbench.panels[&s.sessions.active];
    let terminal = kind == Kind::Terminal;
    let (group, key) = if terminal {
        (&panel.term, "workbench")
    } else {
        (&panel.files, "reader")
    };
    let count = group.tabs.len().max(1) as f32;
    let available = (group.strip_width + TAB_GAP) / count - TAB_GAP;
    let show_list = (group.strip_width > 0. && available < MIN_WIDTH && group.tabs.len() > 1)
        || s.menu == Some(crate::Menu::Workbench(TabMenu::List(kind)));
    let width = available.clamp(MIN_WIDTH, if terminal { 128. } else { 154. });
    let mut tabs = row()
        .key(format!("{}-tabs", kind.prefix()))
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(32.)
        .center_y()
        .gap(TAB_GAP)
        .scroll_x()
        .scroll_x_wheel(true);
    for (i, &id) in group.tabs.iter().enumerate() {
        let active = (!terminal || !panel.activity) && group.selected == Some(id);
        tabs = tabs.child(tab(s, kind, id, active, i < group.pinned, width));
    }
    // Measure the entire strip so the list button cannot change its own visibility.
    let mut strip = row()
        .key(format!("{key}-strip-{}", s.sessions.active))
        .grow(1.)
        .shrink()
        .min_w(0.)
        .center_y()
        .on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
            let group = kind.group(s);
            if group.strip_width == width {
                tx.live_only();
            } else {
                group.strip_width = width;
                if let Some(id) = group.selected {
                    tx.scroll_into_view(format!("{}-tab-{id}", kind.prefix()));
                }
            }
        })
        .child(tabs);
    if show_list {
        strip = strip.child(
            icon_button(&ic::BULLET_LIST, "所有标签")
                .key(format!("{}-list", kind.prefix()))
                .size(26., 27.)
                .on_press(move |s: &mut State| {
                    s.menu = Some(crate::Menu::Workbench(TabMenu::List(kind)))
                }),
        );
    }
    let mut header = row()
        .key(format!("{key}-header"))
        .w_full()
        .h(38.)
        .center_y()
        .gap(2.)
        .child(strip);
    if terminal {
        let mut commands = ghost("Agent 命令")
            .key("terminal-commands")
            .h(28.)
            .px(7.)
            .on_press(activity::show);
        if panel.activity {
            commands = commands.fill(Color::WHITE.alpha(0.12));
        }
        header = header
            .child(
                icon_button(&ic::PLUS, "新建终端")
                    .key("terminal-new")
                    .size(27., 27.)
                    .on_press(new_terminal),
            )
            .child(
                icon_button(&ic::CHEVRON_DOWN, "选择终端类型")
                    .key("terminal-profiles")
                    .size(22., 27.)
                    .on_press(|s: &mut State| {
                        s.menu = Some(crate::Menu::Workbench(TabMenu::Profiles))
                    }),
            )
            .child(commands);
    } else {
        if s.prefs.browser.enabled {
            header = header.child(
                icon_button(&ic::OUTLINE_GLOBE_PLUS, "新建网页标签")
                    .key("web-new")
                    .size(27., 27.)
                    .on_press(browser::new_tab),
            );
        }
        header = header.child(
            icon_button(&ic::PLUS, "快速打开文件")
                .help(shortcut_help("快速打开文件", "Ctrl+P"))
                .key("file-new")
                .size(27., 27.)
                .on_press(crate::composer::quick_open),
        );
    }
    let right = s.prefs.workbench.right == terminal;
    let header = header
        .child(
            el().key("tab-divider")
                .w(1.)
                .h(15.)
                .fill(Color::WHITE.alpha(0.13)),
        )
        .child(
            icon_button(
                if right {
                    &ic::LAYOUT_BOTTOM
                } else {
                    &ic::LAYOUT_RIGHT
                },
                if right {
                    "将这组标签停靠到底部"
                } else {
                    "将这组标签停靠到右侧"
                },
            )
            .key(format!("{key}-dock"))
            .size(27., 27.)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut State, tx: &mut Tx| kind.change_dock(s, tx)),
        )
        .child(
            icon_button(
                if group.maximized {
                    &ic::COLLAPSE
                } else {
                    &ic::OUTLINE_MAXIMIZE
                },
                if group.maximized {
                    "还原工作区"
                } else {
                    "最大化工作区"
                },
            )
            .key(format!("{key}-maximize"))
            .size(27., 27.)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut State, tx: &mut Tx| kind.maximize(s, tx)),
        )
        .child(
            icon_button(&ic::MINUS, "收起面板，保留标签")
                .key(format!("{key}-hide"))
                .size(27., 27.)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if terminal {
                        hide(s, tx)
                    } else {
                        reader::hide(s, tx)
                    }
                }),
        );
    code_surface()
        .key(key)
        .clip_rounded(12.)
        .px(8.)
        .pb(4.)
        .min_w(0.)
        .min_h(0.)
        .child(header)
}
