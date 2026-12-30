use super::{El, bar, choice, column, note};
use crate::{
    State,
    config::{Op, Scope, agents, create_config, select},
};
pub fn scope_bar(s: &State) -> El {
    let c = &s.config;
    let project = c.scope == Scope::Project;
    let mut line = bar()
        .child(
            choice("全局用户配置", !project)
                .key("scope-user")
                .disabled(c.writing)
                .on_press(|s: &mut State| select(s, Scope::User)),
        )
        .child(
            choice("当前项目", project)
                .key("scope-project")
                .disabled(c.writing || s.current().workspace.loose)
                .on_press(|s: &mut State| select(s, Scope::Project)),
        )
        .child(rune::el().grow(1.));
    if !s.current().workspace.loose {
        line = line.child(
            crate::ui::secondary("打开或创建 AGENTS.md")
                .h(29.)
                .px(11.)
                .key("open-agents")
                .on_press(agents),
        );
    }
    let mut panel = column().child(line);
    if project && let Some(root) = &c.project_root {
        panel = panel.child(note(
            root.join(".codex")
                .join("config.toml")
                .display()
                .to_string(),
        ));
    }
    if let Err(reason) = c.can_edit(s) {
        panel = panel.child(note(reason));
        if c.can_create_project_config(s) {
            panel = panel.child(
                crate::ui::secondary("创建或重新读取 .codex/config.toml")
                    .h(29.)
                    .px(11.)
                    .on_press(create_config),
            );
        }
    }
    if let Some(error) = c.requests.error(if project {
        Op::ProjectRead
    } else {
        Op::UserRead
    }) {
        panel = panel.child(note(error));
    }
    panel
}
