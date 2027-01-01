use crate::ChatId;
use crate::{Menu, hub, shell::open_folder, workbench};
use crate::{State, config::Tab, settings::TABS, ui::*};
use rune::{
    Color, El, Icon, Key, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, icon, row,
    tok::motion,
};
use rune_theme_opencode::icons as ic;

#[derive(Clone, Copy)]
enum Action {
    New,
    NewProject,
    NewHere,
    Plan,
    Compact,
    Export,
    Search,
    Find,
    Review,
    Diff,
    Run(fn(&mut State, &mut Tx)),
    Hub(hub::Tab),
    Launch(&'static crate::terminal::Profile),
    Workspace(workbench::TabCommand),
    Open,
    Models,
    Sidebar,
    CollapseGroups,
    ExpandGroups,
    Settings,
    Tab(Tab),
    Chat(ChatId),
    Task(u64),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    Task,
    Chat,
    Command,
}

impl Action {
    fn category(self) -> Category {
        match self {
            Self::Task(_) => Category::Task,
            Self::Chat(_) => Category::Chat,
            _ => Category::Command,
        }
    }
}

struct Entry {
    action: Action,
    icon: &'static Icon,
    title: String,
    hint: String,
    search: query::SearchText,
    excerpt: Option<usize>,
}
#[derive(Default)]
pub struct Palette {
    project: Option<project::Picker>,
    query: TextEdit,
    entries: Vec<Entry>,
    recent_count: usize,
    results: Vec<usize>,
    group_starts: Vec<usize>,
    selected: usize,
    filter_focus: Option<&'static str>,
}

mod catalog;
mod project;
mod query;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use project::poll;
pub(crate) use query::matches_query;
pub use view::view;
impl State {
    pub fn toggle_palette(&mut self, commands: bool, tx: &mut Tx) {
        if self.menu == Some(Menu::Palette) {
            if self.palette.project.is_some()
                || self.palette.query.text.trim_start().starts_with('>') == commands
            {
                self.close_palette(tx);
            } else {
                self.set_palette_commands(commands, tx);
            }
            return;
        }
        self.tip = None;
        self.link_menu = None;
        self.palette = Palette::build(self);
        self.palette.filter_focus = match tx.focused() {
            Some("project-search") if !self.nav.flyout_open() => Some("project-search"),
            _ if self.nav.query.focused => Some("search-threads"),
            _ => None,
        };
        self.menu = Some(Menu::Palette);
        if commands {
            self.set_palette_commands(true, tx);
        } else {
            tx.focus("palette-query", false);
            tx.scroll_to_y("palette-list", 0.);
        }
    }
    pub fn close_palette(&mut self, tx: &mut Tx) {
        self.menu = None;
        if self.settings {
            tx.focus("settings-search", false);
        } else if self.sidebar_visible()
            && let Some(field) = self.palette.filter_focus
        {
            tx.focus(field, false);
        } else if self.active_task().is_some() {
            tx.focus("task-back", false);
        } else if !self.stress {
            tx.focus("prompt", false);
        }
        self.palette = Palette::default();
    }
    fn run_action(&mut self, action: Action, tx: &mut Tx) {
        if !matches!(action, Action::NewProject) {
            self.close_palette(tx);
        }
        match action {
            Action::NewProject => project::start(self, tx),
            Action::New => self.new_chat(tx),
            Action::Plan => self.toggle_plan(tx),
            Action::Export => crate::sidebar::export(self, self.sessions.active, tx),
            Action::Compact => self.compact(),
            Action::Search => self.global_search(String::new()),
            Action::Find => crate::search::open(self, tx),
            Action::Diff => self.open_git(self.sessions.active),
            Action::Review => self.open_review(),
            Action::Run(run) => run(self, tx),
            Action::Hub(tab) => hub::open(self, tab),
            Action::Launch(profile) => workbench::launch(self, profile, tx),
            Action::Workspace(command) => command.run(self, tx),
            Action::NewHere => self.new_in(
                self.current().workspace.project.clone(),
                crate::chat::WorkspaceKind::Project,
                tx,
            ),
            Action::Open => open_folder(self, tx),
            Action::Models => self.show_models(tx),
            Action::Sidebar => self.toggle_sidebar(),
            Action::CollapseGroups => crate::sidebar::collapse_all_groups(self, tx),
            Action::ExpandGroups => crate::sidebar::expand_all_groups(self, tx),
            Action::Chat(id) => self.select(id, tx),
            Action::Task(group) => crate::sidebar::open_task(self, group, tx),
            Action::Settings | Action::Tab(_) => {
                if !self.settings {
                    self.toggle_settings();
                }
                if let Action::Tab(tab) = action {
                    self.tab(tab, tx);
                }
                tx.focus("settings-search", false);
            }
        }
    }
    fn search_palette(&mut self, tx: &mut Tx) {
        let query = self.palette.query.text.trim().to_owned();
        self.close_palette(tx);
        self.global_search(query);
    }
    fn filter_palette(&mut self, tx: &mut Tx) {
        self.palette.filter(self.sessions.active);
        tx.scroll_to_y("palette-list", 0.);
    }
    fn set_palette_commands(&mut self, commands: bool, tx: &mut Tx) {
        let query = self.palette.query.text.trim_start();
        let terms = query.trim_start_matches('>').trim_start();
        self.palette.query = TextEdit::new(if commands {
            format!(">{terms}")
        } else {
            terms.to_owned()
        });
        self.filter_palette(tx);
        tx.focus("palette-query", false);
    }
    fn palette_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let p = &mut self.palette;
        if p.query.is_composing() {
            return false;
        }
        let count = p.results.len();
        if event.key == Key::Tab
            && !event.mods.ctrl
            && !event.mods.cmd
            && !event.mods.alt
            && !event.mods.logo
        {
            if count > 0 {
                let groups = &p.group_starts;
                let current = groups.partition_point(|&start| start <= p.selected) - 1;
                let step = if event.mods.shift {
                    groups.len() - 1
                } else {
                    1
                };
                p.selected = groups[(current + step) % groups.len()];
                tx.scroll_key_to(format!("palette-entry-{}", p.results[p.selected]), 0.);
            }
            return true;
        }
        if event.key == Key::Enter
            && (event.mods.shift || count == 0)
            && !p.query.text.trim().is_empty()
        {
            self.search_palette(tx);
            return true;
        }
        if count == 0 {
            return false;
        }
        match event.key {
            Key::Down => p.selected = (p.selected + 1) % count,
            Key::Up => p.selected = (p.selected + count - 1) % count,
            Key::Enter => {
                let action = p.entries[p.results[p.selected]].action;
                self.run_action(action, tx);
                return true;
            }
            _ => return false,
        }
        tx.scroll_into_view(format!("palette-entry-{}", p.results[p.selected]));
        true
    }
}
