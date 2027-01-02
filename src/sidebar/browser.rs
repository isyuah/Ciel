pub(super) mod pages;
use super::{
    Group, Navigation, catalog,
    listing::{self, Entry, Listing},
    rows, view,
};
use crate::{ChatId, Menu, State, tooltip, ui::*};
use rune::{Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, el, row};
use rune_theme_opencode::icons as ic;
use std::cell::{Cell, OnceCell};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Scope {
    Group(Group),
    Pinned,
    Loose,
}

impl Scope {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Group(group) => format!("browse-{}", group.storage_key()),
            Self::Pinned => "browse-pinned".into(),
            Self::Loose => "browse-loose".into(),
        }
    }

    fn name<'a>(&self, s: &'a State) -> Option<&'a str> {
        match self {
            Self::Group(Group::Project(key)) => s.nav.catalog.project(key).map(|p| p.name.as_str()),
            Self::Group(Group::Section(key)) if key == catalog::PINNED => Some("置顶"),
            Self::Group(Group::Section(key)) => s.nav.catalog.section(key).map(|p| p.name.as_str()),
            Self::Pinned => Some("置顶"),
            Self::Loose => Some("未归属对话"),
        }
    }

    pub(super) fn contains(
        &self,
        chat: &crate::chat::Chat,
        in_section: bool,
        pinned: bool,
    ) -> bool {
        let workspace = &chat.workspace;
        match self {
            Self::Group(Group::Project(key)) => workspace.project_id.as_ref() == Some(key),
            Self::Group(Group::Section(key)) => workspace.section["id"].as_str() == Some(key),
            Self::Pinned => pinned,
            Self::Loose => workspace.project_id.is_none() && !in_section && !pinned,
        }
    }
}

pub(super) struct Browser {
    pub scope: Scope,
    floating: bool,
    pub query: TextEdit,
    selected: Cell<Option<(usize, ChatId)>>,
    pub pages: pages::Pages,
    pub paging: super::paging::Scroll,
    pub rows: OnceCell<Listing>,
}

impl Browser {
    pub(super) fn listing(&self, s: &State) -> &Listing {
        self.rows.get_or_init(|| {
            let list = listing::build(s, Some(self));
            let mut first = None;
            // A metadata update can remove a highlighted search result or its parent.
            for (index, entry) in list.entries.iter().enumerate() {
                if let Entry::Chat(id, ..) = *entry
                    && !s.nav.deleting(id)
                {
                    first.get_or_insert((index, id));
                    if self
                        .selected
                        .get()
                        .is_some_and(|(_, previous)| previous == id)
                    {
                        self.selected.set(Some((index, id)));
                        return list;
                    }
                }
            }
            self.selected.set(first);
            list
        })
    }

    pub(super) fn selected(&self, s: &State) -> Option<ChatId> {
        self.listing(s);
        self.selected.get().map(|(_, id)| id)
    }
}

impl Navigation {
    pub fn flyout_open(&self) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|browser| browser.floating)
    }

    pub(super) fn docked(&self) -> Option<&Browser> {
        self.browser.as_ref().filter(|b| !b.floating)
    }

    pub(super) fn filtering(&self) -> bool {
        let query = self.browser.as_ref().map_or(&self.query, |b| &b.query);
        !query.text.trim().is_empty()
    }
}

pub(super) fn open(s: &mut State, scope: Scope, tx: &mut Tx) {
    s.nav.classic = Default::default();
    let floating = s.prefs.project_flyout;
    let filter = s.nav.query.text.trim();
    let query = if scope
        .name(s)
        .is_some_and(|name| name.to_lowercase().contains(&filter.to_lowercase()))
    {
        TextEdit::default()
    } else {
        TextEdit::new(filter)
    };
    let offset = if query.text.is_empty() {
        s.nav
            .project_scroll
            .get(&scope)
            .copied()
            .unwrap_or_default()
    } else {
        0.
    };
    s.nav.browser = Some(Browser {
        scope,
        floating,
        query,
        selected: Cell::default(),
        rows: OnceCell::new(),
        pages: Default::default(),
        paging: Default::default(),
    });
    s.nav.filter_collapsed.clear();
    s.tip = None;
    s.nav.invalidate();
    s.menu = floating.then_some(Menu::ProjectBrowser);
    if s.rpc.ready && s.sessions.more_threads() {
        pages::load(s);
    }
    tx.scroll_to_instant(
        if floating {
            "browser-history"
        } else {
            "history"
        },
        0.,
        offset,
    );
    tx.focus("project-search", false);
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(browser) = &s.nav.browser else {
        return false;
    };
    let removed = browser.scope.name(s).is_none();
    let closed = browser.floating
        && (!matches!(s.menu, Some(Menu::ProjectBrowser | Menu::Sidebar))
            || !s.sidebar
            || s.settings);
    if removed || closed || s.nav.archived {
        let docked = !browser.floating;
        s.nav.browser = None;
        if s.menu == Some(Menu::ProjectBrowser) {
            s.menu = None;
        }
        if docked {
            s.nav.invalidate();
            tx.scroll_to_instant("history", 0., s.nav.directory_scroll);
        }
        return true;
    }
    false
}

pub(super) fn back(s: &mut State, tx: &mut Tx) {
    let floating = s.nav.flyout_open();
    s.nav.browser = None;
    s.nav.filter_collapsed.clear();
    s.nav.invalidate();
    s.tip = None;
    s.menu = None;
    if !floating {
        tx.scroll_to_instant("history", 0., s.nav.directory_scroll);
    }
}

pub(super) fn dock(s: &mut State, tx: &mut Tx) {
    let browser = s.nav.browser.as_mut().unwrap();
    browser.floating = false;
    s.menu = None;
    let offset = if browser.query.text.is_empty() {
        s.nav
            .project_scroll
            .get(&browser.scope)
            .copied()
            .unwrap_or_default()
    } else {
        0.
    };
    s.nav.invalidate();
    tx.scroll_to_instant("history", 0., offset);
}

fn edited(s: &mut State, tx: &mut Tx) {
    let browser = s.nav.browser.as_mut().unwrap();
    browser.selected.set(None);
    tx.scroll_to_instant(
        if browser.floating {
            "browser-history"
        } else {
            "history"
        },
        0.,
        0.,
    );
    s.nav.filter_collapsed.clear();
    s.nav.invalidate();
}

fn navigate(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let browser = s.nav.browser.as_ref().unwrap();
    if browser.query.is_composing() {
        return false;
    }
    let entries = &browser.listing(s).entries;
    let Some((index, current)) = browser.selected.get() else {
        return false;
    };
    let step = match key.key {
        Key::Down => 1,
        Key::Up => entries.len() - 1,
        Key::Enter => {
            s.select(current, tx);
            return true;
        }
        _ => return false,
    };
    let mut next = index;
    for _ in 0..entries.len() {
        next = (next + step) % entries.len();
        if let Entry::Chat(id, ..) = entries[next]
            && !s.nav.deleting(id)
        {
            tx.scroll_into_view(format!("nav-{id}"));
            browser.selected.set(Some((next, id)));
            return true;
        }
    }
    false
}

pub(super) fn hover(s: &mut State, index: usize, id: ChatId, tx: &mut Tx) {
    if s.menu == Some(Menu::ProjectBrowser)
        && !s.nav.deleting(id)
        && let Some(browser) = &s.nav.browser
        && browser.selected.get() != Some((index, id))
    {
        browser.selected.set(Some((index, id)));
    } else {
        tx.live_only();
    }
}

pub(super) fn header(s: &State, browser: &Browser) -> El {
    let mut title = row().w_full().center_y().gap(4.).h(36.);
    if !browser.floating {
        title = title.child(
            icon_button(&ic::ARROW_LEFT, "返回项目列表")
                .key("project-back")
                .on_press(back),
        );
    }
    title = title.child(
        label(browser.scope.name(s).unwrap_or_default(), 15., 600.)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .truncate(),
    );
    if browser.floating {
        title = title.child(
            icon_button(&ic::SIDEBAR, "固定到侧栏浏览")
                .key("dock-project")
                .on_press(dock),
        );
    }
    if let Scope::Group(Group::Project(key)) = &browser.scope
        && let Some(root) = s.nav.catalog.project(key).and_then(|p| p.roots.first())
    {
        let dir = root.path.clone();
        title = title.child(
            icon_button(&ic::PLUS_SMALL, "在项目中新建聊天")
                .key("project-new-chat")
                .on_press(move |s: &mut State, tx: &mut Tx| catalog::new_chat(s, dir.clone(), tx)),
        );
    }
    if browser.floating {
        title = title.child(
            icon_button(&ic::CLOSE, "关闭")
                .key("close-project-flyout")
                .on_press(back),
        );
    } else {
        title = title.child(super::activity::button(s));
    }
    let placeholder = match browser.scope {
        Scope::Group(Group::Project(_)) => "搜索项目会话",
        Scope::Group(Group::Section(_)) => "搜索分组会话",
        Scope::Pinned => "搜索置顶会话",
        Scope::Loose => "搜索未归属对话",
    };
    let input = search(&browser.query, "project-search", placeholder)
        .pr(32.)
        .on_edit(|s: &mut State| &mut s.nav.browser.as_mut().unwrap().query)
        .on_input_change(edited)
        .on_input_key(navigate);
    let mut field = row().w_full().center_y().child(input);
    if !browser.query.text.is_empty() {
        field = field.child(
            icon_button(&ic::CLOSE_SMALL, "清空搜索")
                .key("project-clear")
                .size(26., 26.)
                .pin(None, Some(5.), Some(4.), None)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.nav.browser.as_mut().unwrap().query = TextEdit::default();
                    edited(s, tx);
                    tx.focus("project-search", false);
                }),
        );
    }
    col()
        .key("project-header")
        .w_full()
        .gap(6.)
        .child(title)
        .child(field)
}

pub fn flyout(s: &State, window: (f32, f32)) -> El {
    let browser = s.nav.browser.as_ref().unwrap();
    let anchor = match &browser.scope {
        Scope::Group(group) => format!("nav-{group:?}"),
        scope => scope.key(),
    };
    let available = window.0 - view::width(s) - 32.;
    let overlap = available < 268.;
    let width = if overlap {
        (window.0 - 32.).min(390.)
    } else {
        available.min(708.)
    };
    let height = (window.1 - 64.).clamp(240., 504.);
    let wide = width >= 500.;
    let list = col()
        .key("browser-list")
        .grow(1.)
        .shrink()
        .min_h(0.)
        .min_w(0.)
        .gap(6.)
        .child(header(s, browser))
        .child(rows::list(s, browser.listing(s).entries.clone(), true));
    let mut content = if wide { row() } else { col() }
        .w_full()
        .h_full()
        .gap(10.)
        .child(list);
    if let Some(id) = browser.selected(s) {
        let mut preview = col()
            .key(format!("project-preview-{id}"))
            .padding(8.)
            .gap(9.)
            .scroll(ScrollSpec::default());
        if wide {
            content = content.child(
                el().key("preview-rule")
                    .w(1.)
                    .h_full()
                    .border_sides([0., 0., 0., 0.5], Color::WHITE.alpha(0.08)),
            );
            preview = preview.w((width - 40.) * 0.47).h_full();
        } else {
            content = content.child(divider().key("preview-rule"));
            preview = preview.w_full().h((height - 240.).clamp(60., 164.));
        }
        content = content.child(view::scroll(tooltip::thread_panel(s, id, preview)));
    }
    let panel = reveal(floating_panel(), Side::Right);
    // Anchored fit shrinks to the available edge. At high zoom a wide sidebar
    // can leave less than a single readable row, so overlay its right edge.
    let panel = if overlap {
        panel.pin(None, Some(TITLEBAR_HEIGHT + 8.), Some(12.), None)
    } else {
        panel.anchored_fit(anchor, Side::Right, Align::Start, 16.)
    };
    panel.size(width, height).padding(12.).hit().child(content)
}
