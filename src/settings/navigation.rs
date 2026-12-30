use super::*;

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
impl State {
    pub fn tab(&mut self, tab: Tab, tx: &mut Tx) {
        self.menu = None;
        self.panel.tab = tab;
        self.panel.search = TextEdit::new("");
        tx.scroll_to_y("settings-body", 0.);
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

pub(super) fn tab_list(s: &State, mut list: El) -> El {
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
