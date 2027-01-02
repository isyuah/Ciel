use super::*;

pub(super) struct WorkspaceOption {
    pub(super) key: String,
    name: String,
    is_tree: bool,
    detail: Option<String>,
    pub(super) path: PathBuf,
}

pub(super) fn workspace_options(s: &State) -> Vec<WorkspaceOption> {
    let mut options = Vec::new();
    if matches!(s.nav.menu.page, Page::Workspace) {
        for (index, (root, branch, main, current)) in crate::git::workspaces(s).enumerate() {
            options.push(WorkspaceOption {
                key: format!("workspace-tree-{index}"),
                name: branch.into(),
                is_tree: true,
                detail: Some(if main { "主工作区" } else { "Worktree" }.into()),
                path: if current {
                    s.current().workspace.project.clone()
                } else {
                    root.to_owned()
                },
            });
        }
    }
    let trees = options.len();
    for project in &s.nav.catalog.projects {
        let multi = project.roots.len() > 1;
        let qualifier = s.nav.catalog.qualifiers.get(&project.id);
        for (idx, root) in project.roots.iter().enumerate() {
            if root.path.as_os_str().is_empty()
                || options[..trees]
                    .iter()
                    .any(|tree| catalog::same_path(&tree.path, &root.path))
            {
                continue;
            }
            let detail = if multi {
                Some(
                    root.path
                        .file_name()
                        .unwrap_or(root.path.as_os_str())
                        .to_string_lossy()
                        .into_owned(),
                )
            } else {
                qualifier.cloned()
            };
            options.push(WorkspaceOption {
                key: format!("pick-workspace-{}-{idx}", project.id),
                name: project.name.clone(),
                is_tree: false,
                detail,
                path: root.path.clone(),
            });
        }
    }
    let current = &s.current().workspace.project;
    if matches!(s.nav.menu.page, Page::Workspace)
        && s.current().meta.thread.is_some()
        && !current.as_os_str().is_empty()
        && !options
            .iter()
            .any(|item| catalog::same_path(&item.path, current))
    {
        options.insert(
            0,
            WorkspaceOption {
                key: "workspace-current".into(),
                name: current
                    .file_name()
                    .unwrap_or(current.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
                is_tree: false,
                detail: None,
                path: current.clone(),
            },
        );
    }
    options
}

pub(super) fn filtered_workspaces(s: &State, options: &[WorkspaceOption]) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    options
        .iter()
        .enumerate()
        .filter(|(_, option)| {
            let path = option.path.to_string_lossy();
            let mut fields: Vec<&str> = Vec::with_capacity(3);
            fields.push(&option.name);
            if let Some(detail) = &option.detail {
                fields.push(detail);
            }
            fields.push(&path);
            filter.matches(&fields)
        })
        .map(|(i, _)| i)
        .collect()
}

pub(super) fn choose_workspace(s: &mut State, path: PathBuf, tx: &mut Tx) {
    if matches!(s.nav.menu.page, Page::NewChat) {
        catalog::new_chat(s, path, tx);
    } else if s.current().meta.thread.is_some() {
        let tree = crate::git::workspaces(s).find(|(dir, _, _, _)| catalog::same_path(dir, &path));
        let project = catalog::project_id(s, &path)
            .or_else(|| tree.and_then(|_| s.current().workspace.project_id.clone()));
        let branch = tree
            .map(|(_, name, _, _)| name.to_owned())
            .unwrap_or_default();
        s.change_directory(s.sessions.active, path, project, branch);
    } else {
        s.switch_workspace(path, crate::chat::WorkspaceKind::Project, tx);
    }
}

pub(super) fn workspaces(s: &State) -> El {
    let creating = matches!(s.nav.menu.page, Page::NewChat);
    let c = s.current();
    let active = s.nav.menu.filter.active();
    let options = workspace_options(s);
    let matches = filtered_workspaces(s, &options);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = col().key("workspace-list");
    if creating && !active {
        list = list
            .child(
                command(&ic::NEW_SESSION, "新聊天", State::new_here)
                    .child(rune::el().grow(1.))
                    .child(keycap("Ctrl+N")),
            )
            .child(
                command(&ic::NEW_SESSION, "无项目聊天", State::new_loose)
                    .child(rune::el().grow(1.))
                    .child(keycap("Ctrl+Shift+N")),
            )
            .child(command(
                &ic::FOLDER_ADD_LEFT,
                "选择其他文件夹…",
                open_folder,
            ));
        if let Some(dir) = s.chat_project() {
            list = list.child(command(
                &ic::BRANCH,
                "新建 Worktree 对话",
                move |s, tx| {
                    s.open_workspace(dir.clone(), false);
                    tx.request_poll();
                },
            ));
        }
        list = list.child(divider());
    }
    if !creating && !active && options.iter().any(|option| option.is_tree) {
        list = list
            .child(command(&ic::PLUS_SMALL, "创建新 Worktree…", |s, _| {
                crate::git::create_for_chat(s)
            }))
            .child(divider());
    }
    if matches.is_empty() {
        if active {
            return list.child(type_filter::empty("没有匹配的项目"));
        }
        list = list.child(
            label("暂无已打开的项目", 12., 480.)
                .color(muted())
                .px(11.)
                .py(7.),
        );
    } else {
        for (pos, idx) in matches.into_iter().enumerate() {
            let option = &options[idx];
            let selected = (!c.workspace.loose || c.meta.thread.is_some())
                && catalog::same_path(&c.workspace.project, &option.path);
            let path = option.path.clone();
            let help = path.to_string_lossy().into_owned();
            let mut item = if creating {
                let mut item = action(&ic::FOLDER, &option.name, selected);
                if let Some(detail) = &option.detail {
                    item = item
                        .child(rune::el().grow(1.))
                        .child(label(detail, 11.5, 480.).color(muted()).shrink().truncate());
                }
                item
            } else {
                let mut title = row()
                    .center_y()
                    .gap(7.)
                    .child(label(&option.name, 13., 530.).shrink().truncate());
                if let Some(detail) = &option.detail {
                    title = title.child(badge(detail, Tone::Neutral));
                }
                let mut entry = row()
                    .w_full()
                    .h(53.)
                    .px(10.)
                    .gap(9.)
                    .center_y()
                    .radius(10.)
                    .role("button")
                    .label(&option.name)
                    .focusable(true)
                    .hover_fill(hover())
                    .child(
                        icon(
                            if option.is_tree {
                                &ic::BRANCH
                            } else {
                                &ic::FOLDER
                            },
                            16.,
                        )
                        .color(muted()),
                    )
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(2.)
                            .child(title)
                            .child(label(&help, 11.5, 450.).color(muted()).truncate()),
                    );
                if selected {
                    entry = entry
                        .fill(selected_fill())
                        .child(icon(&ic::CHECK, 16.).color(accent()));
                }
                entry
            }
            .key(option.key.clone())
            .help(help)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                choose_workspace(s, path.clone(), tx);
            });
            if highlighted == Some(pos) {
                item = item.fill(accent().alpha(0.16));
            }
            list = list.child(item);
        }
    }
    if !active && !creating {
        list = list.child(divider());
        if c.meta.thread.is_none() {
            list = list.child(
                action(&ic::NEW_SESSION, "无项目（主目录）", c.workspace.loose)
                    .key("pick-workspace-loose")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        let home = std::env::home_dir()
                            .unwrap_or_else(|| s.current().workspace.project.clone());
                        s.switch_workspace(home, crate::chat::WorkspaceKind::Loose, tx);
                    }),
            );
        }
        list = list.child(
            action(&ic::FOLDER_ADD_LEFT, "选择其他文件夹…", false)
                .key("pick-workspace-browse")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    let draft = s.sessions.active;
                    tx.open_folder(
                        FileDialogOptions::new(),
                        move |s: &mut State, result, tx| match result {
                            Ok(Some(dir)) => catalog::open_project(s, dir, Some(draft), tx),
                            Ok(None) => (),
                            Err(error) => s.notices.report(error.to_string()),
                        },
                    );
                }),
        );
        if c.meta.thread.is_none() {
            list = list.child(
                action(&ic::GRID_PLUS, "新建多目录项目…", false)
                    .key("pick-workspace-new-multi")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let anchor = s.nav.menu.anchor.clone();
                        new_project(s, &anchor, tx);
                        s.nav.menu.project.draft = Some(s.sessions.active);
                    }),
            );
        }
    }
    list
}
