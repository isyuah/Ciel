use super::*;
use std::cmp::Reverse;

impl Palette {
    pub(super) fn build(s: &State) -> Self {
        let mut catalog = Self::default();
        catalog.conversations(s);
        catalog.commands(s);
        catalog.conversation_commands(s);
        catalog.settings();
        catalog.filter(s.sessions.active);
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
        let search = match action {
            Action::Chat(_) => query::SearchText::chat(title, hint, keywords),
            _ => query::SearchText::Command(format!("{title} {hint} {keywords}").to_lowercase()),
        };
        self.entries.push(Entry {
            action,
            icon: symbol,
            title: title.into(),
            hint: hint.into(),
            search,
            excerpt: None,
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
            Action::NewProject,
            &ic::FOLDER_ADD_LEFT,
            "新建项目",
            "选择或创建目录",
            "new project create folder 默认目录 路径 文件夹",
        );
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
                "search 全文搜索 全文检索",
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
        let mut recent = s
            .sessions
            .indexed()
            .filter(|(id, c)| c.meta.thread.is_some() && !c.meta.deleted && !s.nav.deleting(*id))
            .map(|(id, c)| {
                let visit = s.visit_order(id);
                let search_only = c.meta.archived || (c.meta.subagent && visit.is_none());
                (search_only, Reverse(visit), Reverse(c.meta.updated), id)
            })
            .collect::<Vec<_>>();
        recent.sort_unstable();
        self.recent_count = recent
            .partition_point(|(search_only, ..)| !search_only)
            .min(8);
        for (_, _, _, id) in recent {
            let chat = &s.sessions[id];
            let project = crate::sidebar::project_name(s, id);
            self.add(
                Action::Chat(id),
                &ic::SPEECH_BUBBLE,
                &chat.title(),
                &project,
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
    pub(super) fn filter(&mut self, active: ChatId) {
        let query = self.query.text.trim().to_lowercase();
        if query.is_empty() {
            for entry in &mut self.entries {
                entry.excerpt = None;
            }
            self.results = (0..self.recent_count).collect();
            if self.results.is_empty() {
                self.results.extend(
                    self.entries
                        .iter()
                        .enumerate()
                        .filter_map(|(i, e)| (!matches!(e.action, Action::Chat(_))).then_some(i)),
                );
            }
            self.selected = self
                .entries
                .iter()
                .take(self.recent_count)
                .position(|e| matches!(e.action, Action::Chat(id) if id != active))
                .unwrap_or(0);
            return;
        }
        let mut matches = self
            .entries
            .iter_mut()
            .enumerate()
            .filter_map(|(index, entry)| {
                let (score, excerpt) = entry.search.score(&query)?;
                entry.excerpt = excerpt;
                let command = !matches!(entry.action, Action::Chat(_));
                Some((command, score, index))
            })
            .collect::<Vec<_>>();
        matches.sort_unstable();
        self.results = matches.into_iter().map(|(_, _, i)| i).collect();
        self.selected = 0;
    }
}
