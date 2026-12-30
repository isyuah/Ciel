use super::*;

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
    pub(super) fn build(s: &State) -> Self {
        let mut catalog = Self {
            from_filter: s.nav.query.focused,
            ..Self::default()
        };
        catalog.commands(s);
        catalog.conversations(s);
        catalog.settings();
        catalog.results = (0..catalog.entries.len()).collect();
        catalog
    }
    fn add(
        &mut self,
        action: Action,
        symbol: &'static Icon,
        title: &str,
        hint: &str,
        keywords: &str,
    ) {
        let mut search = format!("{title} {hint} ").to_lowercase();
        let preview_start = search.len();
        search.push_str(&keywords.to_lowercase());
        self.entries.push(Entry {
            action,
            icon: symbol,
            title: title.into(),
            hint: hint.into(),
            search,
            preview_start,
            excerpt: false,
        });
    }
    fn commands(&mut self, s: &State) {
        self.add(
            Action::New,
            &ic::NEW_SESSION,
            "新聊天",
            "",
            "new chat 新对话",
        );
        if !s.current().workspace.loose {
            let dir = &s.current().workspace.project;
            let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
            self.add(
                Action::NewHere,
                &ic::FOLDER,
                "在当前项目中新建聊天",
                &name,
                "new project chat",
            );
        }
        self.add(
            Action::Open,
            &ic::FOLDER_ADD_LEFT,
            "打开项目",
            "",
            "open folder 文件夹",
        );
        if !s.settings && !s.stress {
            self.add(
                Action::Models,
                &ic::MODELS,
                "切换模型与推理强度",
                "",
                "model effort",
            );
        }
        self.add(
            Action::Settings,
            &ic::SETTINGS_GEAR,
            "打开设置",
            "",
            "settings 偏好设置",
        );
        if !s.settings {
            self.add(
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
    }
    fn conversation_commands(&mut self, s: &State) {
        if !s.settings {
            self.add(
                Action::Plan,
                &ic::BRAIN,
                "切换规划模式",
                "Shift+Tab",
                "plan default",
            );
            self.add(
                Action::Search,
                &ic::MAGNIFYING_GLASS,
                "全局搜索",
                "Ctrl+Shift+F",
                "search",
            );
            self.add(
                Action::Find,
                &ic::MAGNIFYING_GLASS,
                "对话内查找",
                "Ctrl+F",
                "find",
            );
            self.add(Action::Diff, &ic::BRANCH, "工作区变更", "", "git diff");
            self.add(
                Action::Plugins,
                &ic::EXTENSIONS,
                "插件与工具",
                "",
                "plugins mcp skills",
            );
            if crate::sidebar::has_collapsible_groups(s) {
                self.add(
                    Action::CollapseGroups,
                    &ic::COLLAPSE,
                    "全部折叠侧边栏分组",
                    "",
                    "collapse fold sidebar 折叠 收起 项目 分组",
                );
                self.add(
                    Action::ExpandGroups,
                    &ic::EXPAND,
                    "全部展开侧边栏分组",
                    "",
                    "expand unfold sidebar 展开 项目 分组",
                );
            }
            if s.current().meta.thread.is_some() {
                self.add(
                    Action::Export,
                    &ic::FILE_DOCUMENT,
                    "导出对话为 Markdown",
                    "",
                    "export",
                );
                self.add(Action::Compact, &ic::COLLAPSE, "压缩上下文", "", "compact");
                self.add(Action::Review, &ic::REVIEW, "代码审查", "", "review");
            }
        }
    }
    fn conversations(&mut self, s: &State) {
        self.conversation_commands(s);
        let mut recent = s
            .sessions
            .indexed()
            .filter(|(_, c)| c.meta.thread.is_some() && !c.meta.deleted)
            .collect::<Vec<_>>();
        recent.sort_by_key(|(_, c)| std::cmp::Reverse(c.meta.updated));
        for (id, chat) in recent {
            let project = crate::sidebar::project_name(s, id);
            self.add(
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
    }
    fn settings(&mut self) {
        for tab in TABS {
            self.add(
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
    }
    pub(super) fn filter(&mut self) {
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
