use super::*;

fn add_project_root(_s: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, _| match answer {
            Ok(Some(dir)) => append_project_root(s, dir),
            Err(error) => s.notices.report(error.to_string()),
            Ok(None) => (),
        },
    );
}

pub(in crate::sidebar) fn append_project_root(s: &mut State, dir: PathBuf) {
    let form = &mut s.nav.menu.project;
    if form
        .roots
        .iter()
        .any(|existing| catalog::same_path(existing, &dir))
    {
        s.toast("该目录已在列表中");
        return;
    }
    if form.project_id.is_none() && form.name.text.trim().is_empty() {
        let name = dir
            .file_name()
            .unwrap_or(dir.as_os_str())
            .to_string_lossy()
            .into_owned();
        form.name = TextEdit::new(name);
    }
    form.roots.push(dir);
}

fn save_project_form(s: &mut State) {
    if s.nav.menu.project.name.is_composing() {
        return;
    }
    let name = s.nav.menu.project.name.text.trim().to_owned();
    let roots = s.nav.menu.project.roots.clone();
    let project_id = s.nav.menu.project.project_id.clone();
    if name.is_empty() {
        s.toast("请输入项目名称");
        return;
    }
    if roots.is_empty() {
        s.toast("请至少添加一个工作区目录");
        return;
    }
    s.menu = None;
    if let Some(id) = project_id {
        catalog::update_project(s, id, name, roots);
    } else {
        catalog::create_project(s, name, roots, s.nav.menu.project.draft);
    }
}

pub(super) fn project_form(s: &State) -> El {
    let form = &s.nav.menu.project;
    let editing = form.project_id.is_some();
    let title = if editing {
        "管理工作区目录"
    } else {
        "新建多目录项目"
    };
    let mut roots_col = col().w_full().gap(5.).key("project-roots-list");
    if form.roots.is_empty() {
        roots_col = roots_col.child(
            inset(
                label("尚未添加目录，点击下方按钮添加一个或多个工作区", 12., 480.)
                    .color(muted())
                    .wrap_anywhere(),
            )
            .key("project-roots-empty")
            .w_full()
            .px(10.)
            .py(9.),
        );
    } else {
        for (i, dir) in form.roots.iter().enumerate() {
            let folder = dir
                .file_name()
                .unwrap_or(dir.as_os_str())
                .to_string_lossy()
                .into_owned();
            let full = dir.to_string_lossy().into_owned();
            roots_col = roots_col.child(
                inset(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(icon(&ic::FOLDER, 14.).color(accent()))
                        .child(
                            col()
                                .grow(1.)
                                .shrink()
                                .min_w(0.)
                                .gap(1.)
                                .child(label(folder, 12.5, 550.).truncate())
                                .child(
                                    label(full.clone(), 11.5, 450.)
                                        .color(muted())
                                        .truncate()
                                        .help(full),
                                ),
                        )
                        .child(
                            icon_button(&ic::CLOSE_SMALL, "移除目录")
                                .key(format!("remove-project-root-{i}"))
                                .size(24., 24.)
                                .on_press(move |s: &mut State| {
                                    if i < s.nav.menu.project.roots.len() {
                                        s.nav.menu.project.roots.remove(i);
                                    }
                                }),
                        ),
                )
                .key(format!("project-root-{i}"))
                .w_full()
                .px(9.)
                .py(7.),
            );
        }
    }
    let can_save = !form.name.text.trim().is_empty() && !form.roots.is_empty();
    let mut footer = row().w_full().center_y().gap(6.).key("project-form-footer");
    if form.roots.is_empty() {
        footer = footer.child(
            label("至少保留 1 个目录", 11.5, 480.)
                .key("project-form-hint")
                .color(Color::srgba(0xffd896ff)),
        );
    }
    footer = footer
        .child(rune::el().key("project-form-spacer").grow(1.))
        .child(ghost("取消").key("cancel-project-form").on_press(close))
        .child(
            primary(if editing { "保存" } else { "创建项目" })
                .key("save-project-form")
                .disabled(!can_save)
                .on_press(save_project_form),
        );
    col()
        .w_full()
        .gap(9.)
        .padding(4.)
        .child(
            row()
                .key("project-form-header")
                .w_full()
                .center_y()
                .gap(8.)
                .child(label(title, 14., 620.))
                .child(
                    badge(format!("{} 个目录", form.roots.len()), Tone::Neutral)
                        .h(20.)
                        .px(7.),
                ),
        )
        .child(
            search(&form.name, "project-form-name", "项目名称")
                .on_edit(|s: &mut State| &mut s.nav.menu.project.name)
                .on_submit(|s: &mut State, _: &mut Tx| save_project_form(s)),
        )
        .child(roots_col)
        .child(
            secondary("添加工作区目录…")
                .key("add-project-root")
                .w_full()
                .on_press(add_project_root),
        )
        .child(footer)
}
