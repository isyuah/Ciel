use super::*;

const GROUPS: &[(&str, &[Tab])] = &[
    (
        "基础设置",
        &[Tab::General, Tab::Appearance, Tab::Fonts, Tab::Shortcuts],
    ),
    (
        "工作与通知",
        &[Tab::Sessions, Tab::Input, Tab::Notifications, Tab::Browser],
    ),
    (
        "Codex 与账户",
        &[Tab::Account, Tab::Models, Tab::Permissions, Tab::Agent],
    ),
    ("高级", &[Tab::Experiments, Tab::Diagnostics]),
];

pub fn all_tabs() -> impl DoubleEndedIterator<Item = Tab> {
    GROUPS.iter().flat_map(|(_, tabs)| tabs.iter().copied())
}

impl State {
    pub fn tab(&mut self, tab: Tab, tx: &mut Tx) {
        self.menu = None;
        self.panel.recording = None;
        self.panel.tab = tab;
        self.panel.search = TextEdit::new("");
        tx.scroll_to_y("settings-body", 0.);
    }
}
impl Tab {
    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Self::General => &ic::SLIDERS,
            Self::Appearance => &ic::APPEARANCE,
            Self::Fonts => &ic::OUTLINE_TEXT,
            Self::Shortcuts => &ic::KEYBOARD,
            Self::Sessions => &ic::CHECKLIST,
            Self::Input => &ic::PROMPT,
            Self::Notifications => &ic::NOTIFICATIONS,
            Self::Browser => &ic::WINDOW_CURSOR,
            Self::Account => &ic::SETTINGS_GEAR,
            Self::Models => &ic::MODELS,
            Self::Permissions => &ic::SHIELD,
            Self::Agent => &ic::BRAIN,
            Self::Experiments => &ic::FLASK,
            Self::Diagnostics => &ic::FILE_DOCUMENT,
        }
    }
}

pub(super) fn tab_list(s: &State, mut list: El) -> El {
    for (gi, &(group_title, tabs)) in GROUPS.iter().enumerate() {
        list = list.child(
            label(group_title, 11., 580.)
                .key(format!("tab-group-{gi}"))
                .color(Color::WHITE.alpha(0.46))
                .px(11.)
                .pt(if gi == 0 { 4. } else { 10. })
                .pb(2.),
        );
        for &tab in tabs {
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
    }
    list
}
pub fn tabs(s: &State) -> El {
    sidebar::frame(s).child(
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
                    .on_focus_change(|s: &mut State, focused, _| {
                        if focused {
                            s.panel.recording = None;
                        }
                    })
                    .on_input_change(|_: &mut State, tx| tx.scroll_to_y("settings-body", 0.)),
            )
            .child(tab_list(
                s,
                col()
                    .key("settings-navigation")
                    .min_h(0.)
                    .shrink()
                    .grow(1.)
                    .gap(3.)
                    .scroll(ScrollSpec::default()),
            )),
    )
}
