use super::*;
use crate::history_actions::HistoryAction;

#[derive(Clone, Copy)]
pub(super) enum Command {
    Attach,
    File,
    Skill,
    Model,
    Permissions,
    Compact,
    New,
    Plan,
    Review,
    Diff,
    Fork,
    Rename,
    Undo,
    Status,
    Mcp,
    Export,
    Clear,
}
impl Command {
    pub(super) fn info(self) -> (&'static rune::Icon, &'static str, &'static str) {
        match self {
            Self::Attach => (&ic::PLUS, "attach", "添加图片、音频或文件"),
            Self::File => (&ic::FILE_DOCUMENT, "file", "引用项目文件"),
            Self::Skill => (&ic::POST_SKILL, "skill", "调用 Skill"),
            Self::Model => (&ic::MODELS, "model", "选择模型与推理强度"),
            Self::Permissions => (&ic::SHIELD, "permissions", "选择权限"),
            Self::Compact => (&ic::COLLAPSE, "compact", "压缩上下文"),
            Self::Plan => (&ic::OUTLINE_BRAIN, "plan", "切换规划模式"),
            Self::Review => (&ic::REVIEW, "review", "启动代码审查"),
            Self::Diff => (&ic::OUTLINE_LIST_CHANGELOG, "diff", "查看 Git 变更"),
            Self::Fork => (&ic::BRANCH, "fork", "从当前进度创建分支"),
            Self::Rename => (&ic::PENCIL_LINE, "rename", "重命名会话"),
            Self::Undo => (&ic::RESET, "undo", "回退上一轮"),
            Self::Status => (&ic::STATUS, "status", "账号、配额与会话信息"),
            Self::Mcp => (&ic::EXTENSIONS, "mcp", "查看 MCP 服务状态"),
            Self::Export => (&ic::DOWNLOAD, "export", "导出会话为 Markdown"),
            Self::Clear => (&ic::NEW_SESSION, "clear", "在当前项目新建空白会话"),
            Self::New => (&ic::NEW_SESSION, "new", "新聊天"),
        }
    }
}
impl State {
    pub(super) fn choose(&mut self, index: usize, tx: &mut Tx) {
        self.draft_edited(tx);
        tx.focus("prompt", false);
        self.suggest.recall = None;
        let token = self.suggest.token.take();
        let choice = self.suggest.choices[index].clone();
        self.menu = None;
        suggestions::stop(self);
        let edit = &mut self.sessions.current_mut().input.draft.text;
        let command = match choice {
            Choice::Diff | Choice::Thread(_) | Choice::Clipboard => {
                context::begin(self, choice, token.unwrap(), tx);
                return;
            }
            Choice::Reference { reference, .. } | Choice::Folder(reference, _) => {
                let (a, b) = edit.range();
                reference.insert(edit, token.unwrap_or(a..b));
                tx.follow_edge();
                return;
            }
            Choice::Command(command) => command,
        };
        if let Some(range) = &token {
            edit.set_selection(range.start, range.end);
        }
        if matches!(command, Command::File | Command::Skill) {
            let (trigger, menu) = if matches!(command, Command::File) {
                ("@", Menu::Files)
            } else {
                ("$", Menu::Skills)
            };
            edit.insert(trigger);
            let end = edit.focus;
            self.suggestions(menu, Some(end - 1..end), String::new());
            return;
        }
        if token.is_some() {
            edit.insert("");
        }
        match command {
            Command::Attach => self.attach(tx),
            Command::Model => self.show_models(tx),
            Command::Permissions => crate::controls::open(self),
            Command::Compact => self.compact(),
            Command::New => self.new_here(tx),
            Command::Plan => self.toggle_plan(tx),
            Command::Review => self.open_review(),
            Command::Diff => self.open_git(self.sessions.active),
            Command::Fork | Command::Undo => {
                if let Some(&last) = self.current().history.prompts.last() {
                    if matches!(command, Command::Fork) {
                        self.change_history(HistoryAction::ForkAt(last));
                    } else {
                        self.confirm_revert(last);
                    }
                } else {
                    self.toast("当前会话还没有可操作的轮次");
                }
            }
            Command::Rename => self.start_rename(tx),
            Command::Status => self.open_account(),
            Command::Mcp => self.open_hub(),
            Command::Export => crate::sidebar::export(self, self.sessions.active, tx),
            Command::Clear => self.new_in(
                self.current().workspace.project.clone(),
                crate::chat::WorkspaceKind::from_loose(self.current().workspace.loose),
                tx,
            ),
            Command::File | Command::Skill => unreachable!(),
        }
    }
}
