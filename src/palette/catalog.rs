use super::*;
use std::{cmp::Reverse, collections::HashMap};

fn is_shortcut_hint(hint: &str) -> bool {
    !hint.is_empty()
        && (hint.starts_with("Ctrl+")
            || hint.starts_with("Shift+")
            || hint.starts_with("Alt+")
            || hint == "Esc")
}

impl Palette {
    pub(super) fn build(s: &State) -> Self {
        let mut catalog = Self::default();
        catalog.conversations(s);
        catalog.commands(s);
        if !s.settings && !s.stress {
            catalog.workspace(s);
        }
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
        let shortcut = is_shortcut_hint(hint);
        let search =
            query::SearchText::Command(format!("{title} {hint} {keywords}").to_lowercase());
        self.entries.push(Entry {
            action,
            icon: symbol,
            title: title.into(),
            hint: hint.into(),
            shortcut,
            search,
            excerpt: None,
        });
    }
    fn commands(&mut self, s: &State) {
        self.add(
            Action::New,
            &ic::NEW_SESSION,
            "新建无项目聊天",
            "Ctrl+Shift+N",
            "new chat 新对话",
        );
        self.add(
            Action::NewHere,
            &ic::NEW_SESSION,
            if s.chat_project().is_some() {
                "在当前项目中新建聊天"
            } else {
                "新聊天"
            },
            "Ctrl+N",
            "new project chat 新聊天",
        );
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
            "Ctrl+O",
            "open folder 文件夹",
        );
        if !s.settings && !s.stress {
            self.add(
                Action::Models,
                &ic::MODELS,
                "切换模型与推理强度",
                crate::app::shortcuts::bindings::MODEL_KEYS,
                "model effort",
            );
            self.add(
                Action::Run(|s, _| crate::controls::open(s)),
                &ic::SHIELD,
                "切换会话权限",
                "",
                "permissions sandbox 审批",
            );
            self.add(
                Action::Run(State::attach),
                &ic::PLUS,
                "添加附件",
                "",
                "attach 图片 音频 文件",
            );
        }
        self.add(
            Action::Settings,
            &ic::SETTINGS_GEAR,
            "打开设置",
            "Ctrl+,",
            "settings 偏好设置",
        );
        self.add(
            Action::Run(|s, tx| {
                crate::sidebar::set_task_mode(s, usize::from(!s.prefs.tasks.enabled), tx);
            }),
            &ic::CHECKLIST,
            "切换任务 / 经典侧栏",
            if s.prefs.tasks.enabled {
                "当前：任务模式"
            } else {
                "当前：经典模式"
            },
            "sidebar task classic mode 任务 经典 侧栏 侧边栏 切换",
        );
        self.add(
            Action::Run(|s, _| s.menu = Some(Menu::Activity)),
            &ic::STATUS,
            "打开全局活动",
            "运行与等待",
            "activity running waiting 全局 活动 任务 运行中",
        );
        self.add(
            Action::Run(|s, _| crate::update::open(s)),
            &ic::REFRESH,
            "检查更新",
            "",
            "check update",
        );
        if !s.settings {
            self.add(
                Action::Sidebar,
                &ic::SIDEBAR,
                if s.sidebar_visible() {
                    "收起侧边栏"
                } else {
                    "展开侧边栏"
                },
                "Ctrl+B",
                "sidebar 切换侧栏",
            );
        }
    }
    fn workspace(&mut self, s: &State) {
        self.add(
            Action::Run(workbench::toggle),
            &ic::TERMINAL,
            if s.workbench.open(s.sessions.active) {
                "收起终端工作区"
            } else {
                "打开终端工作区"
            },
            "Ctrl+`",
            "terminal workspace 切换 面板",
        );
        self.add(
            Action::Run(workbench::new_terminal),
            &ic::PLUS,
            "新建终端",
            "Ctrl+Shift+`",
            "new terminal shell",
        );
        for profile in crate::terminal::profiles() {
            self.add(
                Action::Launch(profile),
                &ic::TERMINAL,
                &format!("新建 {} 终端", profile.name),
                "终端类型",
                "new terminal shell profile",
            );
        }
        self.add(
            Action::Run(workbench::show_commands),
            &ic::CONSOLE,
            "Agent 命令与后台进程",
            "",
            "agent command output jobs 输出 终端",
        );
        self.add(
            Action::Run(crate::composer::quick_open),
            &ic::OPEN_FILE,
            "快速打开文件",
            "Ctrl+P",
            "quick open file",
        );
        self.add(
            Action::Run(workbench::reader::toggle),
            &ic::FILE_DOCUMENT,
            "切换文件预览面板",
            "",
            "toggle preview reader 工作区",
        );
        self.add(
            Action::Run(workbench::reader::reopen),
            &ic::ARROW_UNDO_DOWN,
            "恢复文件标签",
            "Ctrl+Shift+T",
            "reopen closed file 重新打开关闭的文件",
        );
        if s.prefs.browser.enabled {
            self.add(
                Action::Run(workbench::browser::toggle_panel),
                &ic::GLOBE,
                "切换内置浏览器",
                "",
                "toggle browser web 网页",
            );
            self.add(
                Action::Run(workbench::browser::new_tab),
                &ic::OUTLINE_GLOBE_PLUS,
                "新建网页标签",
                "",
                "new web tab browser 浏览器",
            );
        }
        workbench::tab_commands(s, |command, icon, title, hint, terms| {
            self.add(Action::Workspace(command), icon, title, hint, terms);
        });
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
            for (tab, title, terms) in [
                (hub::Tab::Plugins, "插件与工具", "plugins 插件市场"),
                (hub::Tab::Mcp, "MCP 服务", "servers 工具"),
                (hub::Tab::Skills, "管理 Skills", "skill 技能"),
                (hub::Tab::Hooks, "管理 Hooks", "hook 钩子"),
                (hub::Tab::Memory, "管理记忆", "memory"),
            ] {
                self.add(
                    Action::Hub(tab),
                    &ic::EXTENSIONS,
                    title,
                    "扩展与记忆",
                    terms,
                );
            }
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
                    Action::Run(State::start_rename),
                    &ic::PENCIL_LINE,
                    "重命名会话",
                    "",
                    "rename chat 对话",
                );
                self.add(
                    Action::Run(|s, _| crate::sidebar::toggle_pin(s, s.sessions.active)),
                    &ic::STATUS,
                    if crate::sidebar::pinned(s, s.sessions.active) {
                        "取消置顶对话"
                    } else {
                        "置顶对话"
                    },
                    "",
                    "pin chat 会话",
                );
                if !s.current().history.prompts.is_empty() {
                    self.add(
                        Action::Run(|s, _| {
                            if let Some(&last) = s.current().history.prompts.last() {
                                s.change_history(crate::history_actions::HistoryAction::ForkAt(
                                    last,
                                ));
                            }
                        }),
                        &ic::BRANCH,
                        "创建会话分支",
                        "",
                        "fork chat 对话",
                    );
                    self.add(
                        Action::Run(|s, _| {
                            if let Some(&last) = s.current().history.prompts.last() {
                                s.confirm_revert(last);
                            }
                        }),
                        &ic::RESET,
                        "撤销上一轮…",
                        "",
                        "undo revert 回退",
                    );
                }
                self.add(
                    Action::Export,
                    &ic::FILE_DOCUMENT,
                    "导出对话…",
                    "",
                    "export",
                );
                self.add(Action::Compact, &ic::COLLAPSE, "压缩上下文", "", "compact");
                self.add(Action::Review, &ic::REVIEW, "代码审查", "", "review");
            }
        }
    }
    fn conversations(&mut self, s: &State) {
        let mut tasks = Vec::new();
        let mut membership = HashMap::new();
        crate::sidebar::visit_tasks(s, |group, name, owner, members| {
            let mut projects: Vec<_> = owner.into_iter().map(str::to_owned).collect();
            for &id in members {
                membership.insert(id, name);
                projects.push(crate::sidebar::project_name(s, id));
            }
            projects.sort_unstable();
            projects.dedup();
            tasks.push(Entry {
                action: Action::Task(group),
                icon: &ic::CHECKLIST,
                title: name.into(),
                hint: format!("{} 个会话", members.len()),
                shortcut: false,
                search: query::SearchText::chat(
                    name,
                    &projects.join("\n"),
                    &s.prefs.tasks.task_text(group),
                    "",
                    "",
                ),
                excerpt: None,
            });
        });
        let mut recent = s
            .sessions
            .indexed()
            .filter(|(id, c)| {
                !c.meta.deleted
                    && !s.nav.deleting(*id)
                    && (c.meta.thread.is_some() || s.has_local_session(*id))
            })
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
            let title = if chat.meta.thread.is_none() {
                s.local_title(id)
            } else {
                chat.title()
            };
            let task = membership.get(&id).copied().unwrap_or_default();
            let search = query::SearchText::chat(
                &title,
                &project,
                &chat.meta.preview,
                task,
                &chat.workspace.branch,
            );
            self.entries.push(Entry {
                action: Action::Chat(id),
                icon: &ic::SPEECH_BUBBLE,
                title,
                hint: project,
                shortcut: false,
                search,
                excerpt: None,
            });
        }
        self.entries.extend(tasks);
    }
    fn settings(&mut self) {
        for tab in all_tabs() {
            self.add(
                Action::Tab(tab),
                tab.icon(),
                if tab == Tab::Shortcuts { "查看快捷键" } else { tab.title() },
                "设置",
                match tab {
                    Tab::General => {
                        "托盘 关闭窗口 任务栏 外部编辑器 VS Code Cursor Zed 更新 代理 tray editor update proxy"
                    }
                    Tab::Sessions => {
                        "侧边栏模式 最近排序 任务 待办 悬停预览 跟随 上下文用量 sidebar"
                    }
                    Tab::Notifications => "提示音 事项到期提醒 notification sound",
                    Tab::Browser => "内置浏览器 网页链接 browser localhost",
                    Tab::Appearance => "壁纸 背景 玻璃 强调色 缩放 wallpaper appearance",
                    Tab::Fonts => "font 字体 字号",
                    Tab::Shortcuts => "快捷键 键盘 速查 shortcuts keybindings",
                    Tab::Input => "Enter 双击 Esc 输入框 composer",
                    Tab::Models => "默认模型 推理 model",
                    Tab::Permissions => "审批 沙箱 sandbox",
                    Tab::Agent => "智能体 agent",
                    Tab::Account => "账户 个人资料 头像 昵称 配额 登录 account profile",
                    Tab::Experiments => "实验性功能 feature 开关",
                    Tab::Diagnostics => "诊断 维护 日志 反馈 diagnostics logs",
                },
            );
        }
    }
    pub(super) fn filter(&mut self, active: ChatId) {
        let query = self.query.text.trim().to_lowercase();
        self.results.clear();
        self.selected = 0;
        if query.is_empty() {
            let mut shown_tasks = 0usize;
            for (i, entry) in self.entries.iter_mut().enumerate() {
                entry.excerpt = None;
                let include = match entry.action {
                    Action::Chat(_) => i < self.recent_count,
                    Action::Task(_) => {
                        if shown_tasks < 8 {
                            shown_tasks += 1;
                            true
                        } else {
                            false
                        }
                    }
                    _ => true,
                };
                if include {
                    self.results.push(i);
                }
            }
            self.selected = self
                .entries
                .iter()
                .take(self.recent_count)
                .position(|e| matches!(e.action, Action::Chat(id) if id != active))
                .unwrap_or(0);
        } else {
            let mut matches = self
                .entries
                .iter_mut()
                .enumerate()
                .filter_map(|(index, entry)| {
                    let (score, excerpt) = entry.search.score(&query)?;
                    entry.excerpt = excerpt;
                    Some((entry.action.category(), score, index))
                })
                .collect::<Vec<_>>();
            matches.sort_unstable();
            self.results.extend(matches.into_iter().map(|(_, _, i)| i));
        }
        self.group_starts.clear();
        let mut previous = None;
        for (i, &id) in self.results.iter().enumerate() {
            let category = self.entries[id].action.category();
            if previous != Some(category) {
                self.group_starts.push(i);
                previous = Some(category);
            }
        }
    }
}
