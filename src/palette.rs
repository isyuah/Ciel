use crate::ChatId;
use crate::{Menu, shell::open_folder};
use crate::{State, config::Tab, settings::TABS, ui::*};
use rune::{
    Color, El, Icon, Key, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, icon, row,
    tok::motion,
};
use rune_theme_opencode::icons as ic;

#[derive(Clone, Copy)]
enum Action {
    New,
    NewHere,
    Plan,
    Compact,
    Export,
    Search,
    Find,
    Review,
    Diff,
    Plugins,
    Open,
    Models,
    Sidebar,
    CollapseGroups,
    ExpandGroups,
    Settings,
    Tab(Tab),
    Chat(ChatId),
}
struct Entry {
    action: Action,
    icon: &'static Icon,
    title: String,
    hint: String,
    search: String,
    preview_start: usize,
    excerpt: bool,
}
#[derive(Default)]
pub struct Palette {
    query: TextEdit,
    entries: Vec<Entry>,
    results: Vec<usize>,
    selected: usize,
    from_filter: bool,
}

// Prefer exact phrases, then compact subsequences (e.g. “字体回退” → “字体中文回退”).
fn rank(value: &str, term: &str) -> Option<(u8, usize)> {
    if let Some(start) = value.find(term) {
        return Some((u8::from(start != 0), start));
    }
    let mut chars = value.char_indices();
    let mut first = None;
    let mut end = 0;
    for next in term.chars() {
        end = chars.find(|(_, ch)| *ch == next)?.0;
        first.get_or_insert(end);
    }
    Some((2, end - first.unwrap_or(0)))
}
impl Palette {
    fn build(s: &State) -> Self {
        let mut entries = Vec::new();
        let mut add = |action, symbol, title: &str, hint: &str, keywords: &str| {
            let mut search = format!("{title} {hint} ").to_lowercase();
            let preview_start = search.len();
            search.push_str(&keywords.to_lowercase());
            entries.push(Entry {
                action,
                icon: symbol,
                title: title.into(),
                hint: hint.into(),
                search,
                preview_start,
                excerpt: false,
            });
        };
        add(
            Action::New,
            &ic::NEW_SESSION,
            "新聊天",
            "",
            "new chat 新对话",
        );
        if !s.current().workspace.loose {
            let dir = &s.current().workspace.project;
            let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
            add(
                Action::NewHere,
                &ic::FOLDER,
                "在当前项目中新建聊天",
                &name,
                "new project chat",
            );
        }
        add(
            Action::Open,
            &ic::FOLDER_ADD_LEFT,
            "打开项目",
            "",
            "open folder 文件夹",
        );
        if !s.settings && !s.stress {
            add(
                Action::Models,
                &ic::MODELS,
                "切换模型与推理强度",
                "",
                "model effort",
            );
        }
        add(
            Action::Settings,
            &ic::SETTINGS_GEAR,
            "打开设置",
            "",
            "settings 偏好设置",
        );
        if !s.settings {
            add(
                Action::Sidebar,
                &ic::SIDEBAR,
                if s.sidebar {
                    "收起侧边栏"
                } else {
                    "展开侧边栏"
                },
                "",
                "sidebar 切换侧栏",
            );
        }
        if !s.settings {
            add(
                Action::Plan,
                &ic::BRAIN,
                "切换规划模式",
                "Shift+Tab",
                "plan default",
            );
            add(
                Action::Search,
                &ic::MAGNIFYING_GLASS,
                "全局搜索",
                "Ctrl+Shift+F",
                "search",
            );
            add(
                Action::Find,
                &ic::MAGNIFYING_GLASS,
                "对话内查找",
                "Ctrl+F",
                "find",
            );
            add(Action::Diff, &ic::BRANCH, "工作区变更", "", "git diff");
            add(
                Action::Plugins,
                &ic::EXTENSIONS,
                "插件与工具",
                "",
                "plugins mcp skills",
            );
            if crate::sidebar::has_collapsible_groups(s) {
                add(
                    Action::CollapseGroups,
                    &ic::COLLAPSE,
                    "全部折叠侧边栏分组",
                    "",
                    "collapse fold sidebar 折叠 收起 项目 分组",
                );
                add(
                    Action::ExpandGroups,
                    &ic::EXPAND,
                    "全部展开侧边栏分组",
                    "",
                    "expand unfold sidebar 展开 项目 分组",
                );
            }
            if s.current().meta.thread.is_some() {
                add(
                    Action::Export,
                    &ic::FILE_DOCUMENT,
                    "导出对话为 Markdown",
                    "",
                    "export",
                );
                add(Action::Compact, &ic::COLLAPSE, "压缩上下文", "", "compact");
                add(Action::Review, &ic::REVIEW, "代码审查", "", "review");
            }
        }
        let mut recent = s
            .sessions
            .indexed()
            .filter(|(_, c)| c.meta.thread.is_some() && !c.meta.deleted)
            .collect::<Vec<_>>();
        recent.sort_by_key(|(_, c)| std::cmp::Reverse(c.meta.updated));
        for (id, chat) in recent {
            let project = crate::sidebar::project_name(s, id);
            add(
                Action::Chat(id),
                &ic::SPEECH_BUBBLE,
                &chat.title(),
                if project.is_empty() {
                    "无项目"
                } else {
                    &project
                },
                &chat.meta.preview,
            );
        }
        for tab in TABS {
            add(
                Action::Tab(tab),
                &ic::SLIDERS,
                tab.title(),
                "设置",
                match tab {
                    Tab::Appearance => "壁纸 背景 玻璃 wallpaper appearance",
                    Tab::Fonts => "font",
                    Tab::Input => "快捷键 输入框 composer",
                    Tab::Models => "默认模型 model",
                    Tab::Permissions => "审批 sandbox",
                    Tab::Agent => "agent",
                    Tab::Profile => "头像 昵称 profile",
                    Tab::Account => "账户 配额 登录 account",
                    Tab::Experiments => "实验性功能 feature 开关",
                    Tab::Diagnostics => "诊断 维护 日志 反馈 更新 代理 update proxy",
                },
            );
        }
        Self {
            results: (0..entries.len()).collect(),
            entries,
            from_filter: s.nav.query.focused,
            ..Self::default()
        }
    }
    fn filter(&mut self) {
        let query = self.query.text.trim().to_lowercase();
        let mut matches = self
            .entries
            .iter_mut()
            .enumerate()
            .filter_map(|(index, entry)| {
                let score = rank(&entry.search, &query)?;
                entry.excerpt = matches!(entry.action, Action::Chat(_))
                    && !query.is_empty()
                    && !entry.search[..entry.preview_start].contains(&query)
                    && entry.search[entry.preview_start..].contains(&query);
                Some((score, index))
            })
            .collect::<Vec<_>>();
        matches.sort_unstable();
        self.results = matches.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }
}
impl State {
    pub fn toggle_palette(&mut self, tx: &mut Tx) {
        if self.menu == Some(Menu::Palette) {
            self.close_palette(tx);
            return;
        }
        self.tip = None;
        self.link_menu = None;
        self.palette = Palette::build(self);
        self.menu = Some(Menu::Palette);
        tx.focus("palette-query", false);
        tx.scroll_to_y("palette-list", 0.);
    }
    pub fn close_palette(&mut self, tx: &mut Tx) {
        self.menu = None;
        if self.settings {
            tx.focus("settings-search", false);
        } else if self.palette.from_filter && self.sidebar {
            tx.focus("search-threads", false);
        } else if !self.stress {
            tx.focus("prompt", false);
        }
        self.palette = Palette::default();
    }
    fn run_action(&mut self, action: Action, tx: &mut Tx) {
        self.close_palette(tx);
        match action {
            Action::New => self.new_chat(tx),
            Action::Plan => self.toggle_plan(tx),
            Action::Export => crate::sidebar::export(self, self.sessions.active, tx),
            Action::Compact => self.compact(),
            Action::Search => self.global_search(String::new()),
            Action::Find => crate::search::open(self, tx),
            Action::Diff => self.open_git(self.sessions.active),
            Action::Review => self.open_review(),
            Action::Plugins => self.open_plugins(),
            Action::NewHere => self.new_in(
                self.current().workspace.project.clone(),
                crate::chat::WorkspaceKind::Project,
                tx,
            ),
            Action::Open => open_folder(self, tx),
            Action::Models => self.show_models(tx),
            Action::Sidebar => self.sidebar = !self.sidebar,
            Action::CollapseGroups => crate::sidebar::collapse_all_groups(self, tx),
            Action::ExpandGroups => crate::sidebar::expand_all_groups(self, tx),
            Action::Chat(id) => self.select(id, tx),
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
    fn palette_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let p = &mut self.palette;
        let count = p.results.len();
        if !p.query.is_composing()
            && event.key == Key::Enter
            && (event.mods.shift || count == 0)
            && !p.query.text.trim().is_empty()
        {
            self.search_palette(tx);
            return true;
        }
        if p.query.is_composing() || count == 0 {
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
        tx.scroll_key_to(format!("palette-entry-{}", p.results[p.selected]), 0.5);
        true
    }
}

fn entry(s: &State, index: usize) -> El {
    let p = &s.palette;
    let item = &p.entries[p.results[index]];
    let action = item.action;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label(&item.title, 14., 520.).grow(1.).shrink().truncate());
    if !item.hint.is_empty() {
        header = header.child(
            label(&item.hint, 12., 470.)
                .color(Color::WHITE.alpha(0.63))
                .max_w(155.)
                .truncate(),
        );
    }
    let mut text = col().grow(1.).shrink().gap(3.).child(header);
    if item.excerpt
        && let Action::Chat(id) = action
    {
        text = text.child(
            crate::search::excerpt(&s.sessions[id].meta.preview, p.query.text.trim())
                .key("palette-excerpt"),
        );
    }
    let height = if item.excerpt { 58. } else { 40. };
    let mut line = row()
        .w_full()
        .h(height - 2.)
        .center_y()
        .gap(12.)
        .px(13.)
        .radius(10.)
        .role("button")
        .label(&item.title)
        .motion(motion::SNAPPY)
        .hover_fill(Color::WHITE.alpha(0.1))
        .child(icon(item.icon, 17.).color(muted()))
        .child(text)
        .on_press(move |s: &mut State, tx: &mut Tx| s.run_action(action, tx));
    if p.selected == index {
        line = line
            .fill(Color::WHITE.alpha(0.14))
            .border(0.8, Color::WHITE.alpha(0.18))
            .child(icon(&ic::ENTER, 14.).color(muted()));
    }
    col().w_full().h(height).center_y().child(line)
}
pub fn view(s: &State) -> El {
    let p = &s.palette;
    let input = crate::ui::editor(&p.query, TextStyle::new(16., 500.).lh(24.))
        .key("palette-query")
        .label("搜索命令或对话")
        .single_line()
        .h(46.)
        .py(11.)
        .grow(1.)
        .shrink()
        .color(Color::WHITE)
        .placeholder("搜索命令或对话…", muted())
        .on_edit(|s: &mut State| &mut s.palette.query)
        .on_input_change(|s: &mut State, tx| {
            s.palette.filter();
            tx.scroll_to_y("palette-list", 0.);
        })
        .on_input_key(State::palette_key);
    let header = row()
        .w_full()
        .center_y()
        .px(12.)
        .gap(12.)
        .child(icon(&ic::MAGNIFYING_GLASS, 19.).color(muted()))
        .child(input)
        .child(keycap("Esc").focusable(true).on_press(State::close_palette));
    let mut panel = floating_panel()
        .w_full()
        .max_w(560.)
        .shrink()
        .min_h(0.)
        .radius(20.)
        .padding(8.)
        .gap(5.)
        .hit()
        .child(header)
        .child(el().h(1.).w_full().fill(Color::WHITE.alpha(0.10)));
    let count = p.results.len();
    if count == 0 {
        panel = panel.child(
            el().h(76.)
                .w_full()
                .center()
                .child(label("没有匹配的命令或对话", 14., 470.).color(muted())),
        );
    } else {
        let list = col()
            .w_full()
            .virtual_rows(
                count,
                40.,
                |s: &State, i| format!("palette-entry-{}", s.palette.results[i]).into(),
                entry,
            )
            .virtual_row_heights(|s: &State, i| {
                if s.palette.entries[s.palette.results[i]].excerpt {
                    58.
                } else {
                    40.
                }
            });
        panel = panel.child(
            col()
                .key("palette-list")
                .shrink()
                .min_h(0.)
                .w_full()
                .h(p.results
                    .iter()
                    .take(9)
                    .map(|&id| if p.entries[id].excerpt { 58. } else { 40. })
                    .sum::<f32>()
                    .min(360.))
                .scroll(ScrollSpec::default())
                .child(list),
        );
    }
    if !p.query.text.trim().is_empty() {
        panel = panel.child(divider()).child(
            ghost("在全部对话中搜索")
                .key("palette-full-text")
                .child(keycap("Shift+Enter"))
                .on_press(State::search_palette),
        );
    }
    col()
        .pin(Some(12.), Some(78.), Some(12.), Some(12.))
        .items_center()
        .child(reveal(panel, Side::Bottom))
}

#[test]
fn command_search_jumps_to_a_thread_without_editing_the_draft_or_sidebar_filter() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    crate::timeline::navigation_demo(&mut rt.state);
    rt.frame(0.);
    rt.click("search-threads");
    rt.paste("视频");
    rt.frame(0.02);
    assert!(rt.find("chat-2").is_some());
    assert!(rt.find("chat-1").is_none());
    rt.click("search");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Palette));
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, None);
    rt.click("prompt");
    rt.paste("保留草稿");
    rt.key(Key::Left.into());
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Palette));
    rt.paste("视解码");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.sessions.active, ChatId(2));
    assert_eq!(
        rt.state.sessions[ChatId(0)].input.draft.text.text,
        "保留草稿"
    );
    assert_eq!(rt.state.nav.query.text, "视频");
    rt.click("clear-threads");
    rt.frame(0.02);
    assert!(rt.state.nav.query.text.is_empty());
    assert!(rt.find("chat-1").is_some());
}
#[test]
fn palette_preview_can_open_full_search_with_the_same_query() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    let (server, rx) = crate::codex::Server::in_memory();
    rt.state.rpc.server = Some(server);
    rt.state.rpc.ready = true;
    rt.state.register(
        &serde_json::json!({"id":"a","name":"测试项目","preview":"开头\n这是后续的段落"}),
    );
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("后续");
    rt.frame(0.04);
    assert!(rt.find("palette-excerpt").is_some());
    rt.click("palette-full-text");
    assert!(
        rx.try_iter()
            .any(|v| v["method"] == "thread/search/stream" && v["params"]["searchTerm"] == "后续")
    );
}
