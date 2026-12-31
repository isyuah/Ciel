use super::*;

#[derive(Clone, Copy, Default)]
struct Theme {
    light: bool,
}
impl Theme {
    fn added(self) -> Color {
        Color::srgba(if self.light { 0xe6f5e9ff } else { 0x174132ff })
    }
    fn removed(self) -> Color {
        Color::srgba(if self.light { 0xfce8e5ff } else { 0x512b34ff })
    }
    fn paper(self) -> Color {
        Color::srgba(if self.light { 0xfbfbfcff } else { 0x151515f5 })
    }
    fn look(self, size: f32) -> DiffLook {
        DiffLook::from_kit(kit(!self.light))
            .bg(self.paper())
            .added(
                self.added(),
                self.added(),
                Color::srgba(if self.light { 0xbfe8c8ff } else { 0x246948ff }),
            )
            .removed(
                self.removed(),
                self.removed(),
                Color::srgba(if self.light { 0xffc9c2ff } else { 0x803545ff }),
            )
            .code_font(TextStyle::new(size, 450.).mono().lh(size + 9.))
    }
}

impl Change {
    fn file(&self) -> Option<FileDiff> {
        let src = &self.source;
        // Codex sends whole contents for additions/deletions and unified hunks for updates.
        let mut file = match self.status {
            FileStatus::Added => FileDiff::from_texts(&self.path, "", src),
            FileStatus::Deleted => FileDiff::from_texts(&self.path, src, ""),
            _ if src.is_empty() => FileDiff::from_texts(&self.path, "", ""),
            _ => {
                let patch = if src.starts_with("@@ ") {
                    format!("--- a/file\n+++ b/file\n{src}")
                } else {
                    src.clone()
                };
                let file = diff::parse(&patch).into_iter().next()?;
                if file.hunks.is_empty() && !file.binary {
                    return None;
                }
                file
            }
        };
        file.old_path = (self.status != FileStatus::Added).then(|| self.path.clone());
        file.new_path = (self.status != FileStatus::Deleted)
            .then(|| self.moved_to.as_ref().unwrap_or(&self.path).clone());
        file.status = self.status;
        Some(file)
    }

    pub(super) fn state(&self) -> &DiffState {
        self.view
            .get_or_init(|| Box::new(DiffState::new(self.file().into_iter().collect())))
    }

    fn state_mut(&mut self) -> &mut DiffState {
        let _ = self.state();
        self.view.get_mut().unwrap()
    }
}

// Unstructured Markdown patches may contain fragments with no file or hunk headers.
pub fn fragment(source: &str) -> El {
    fragment_with(source, Theme::default(), 13.)
}
fn fragment_with(source: &str, theme: Theme, size: f32) -> El {
    let mut body = col()
        .w_full()
        .selection_group(true)
        .fill(theme.paper())
        .py(6.);
    for line in source.lines() {
        let (fill, ink) =
            if line.starts_with("@@") || line.starts_with("--- ") || line.starts_with("+++ ") {
                (
                    theme.paper(),
                    Color::srgba(if theme.light { 0x626267ff } else { 0xabb7ceff }),
                )
            } else if line.starts_with('+') {
                (
                    theme.added(),
                    Color::srgba(if theme.light { 0x176634ff } else { 0xa1efbdff }),
                )
            } else if line.starts_with('-') {
                (
                    theme.removed(),
                    Color::srgba(if theme.light { 0x9a302aff } else { 0xffb6b2ff }),
                )
            } else {
                (
                    theme.paper(),
                    Color::srgba(if theme.light { 0x29292cff } else { 0xe1e2e6ff }),
                )
            };
        body = body.child(
            text(line.to_owned())
                .font(TextStyle::new(size, 450.).mono().lh(size + 9.))
                .w_full()
                .min_h(22.)
                .px(12.)
                .wrap_anywhere()
                .selectable(true)
                .color(ink)
                .fill(fill),
        );
    }
    body.clip_rounded(10.)
}

pub(super) fn patch(s: &State, chat: ChatId, item: usize, index: usize, copies: &Copies) -> El {
    let message = &s.sessions[chat].history.items[item];
    let change = &message.changes[index];
    let state = change.state();
    let path = match &change.moved_to {
        Some(target) => format!("{} → {target}", change.path),
        None => change.path.clone(),
    };
    let label = match change.status {
        FileStatus::Added => "新增",
        FileStatus::Deleted => "删除",
        FileStatus::Renamed => "移动",
        _ => "修改",
    };
    let target = change.moved_to.as_deref().unwrap_or(&change.path);
    let path_button = crate::links::link(
        ui::label(&path, 13., 550.).shrink().truncate().help(path),
        target,
    );
    let mut header = row()
        .w_full()
        .center_y()
        .h(36.)
        .pl(12.)
        .pr(6.)
        .gap(8.)
        .child(ui::label(label, 12., 500.).color(ui::muted()))
        .child(path_button);
    let body = if let Some(file) = state.files().first() {
        header = header
            .child(
                ui::label(format!("+{}", file.additions()), 13., 600.)
                    .color(Color::srgba(0x7beba1ff)),
            )
            .child(
                ui::label(format!("−{}", file.deletions()), 13., 600.)
                    .color(Color::srgba(0xff9991ff)),
            );
        let split = state.mode() == DiffMode::Split;
        header = header.child(
            ui::button(if split { "统一" } else { "并排" })
                .focusable(true)
                .h(26.)
                .on_press(move |s: &mut State| {
                    let change = &mut s.sessions[chat].history.items[item].changes[index];
                    change.state_mut().set_mode(if split {
                        DiffMode::Unified
                    } else {
                        DiffMode::Split
                    });
                }),
        );
        let look = Theme {
            light: change.light,
        }
        .look(s.prefs.code_size);
        let mut height = 0.0_f32;
        for row in 0..state.row_count() {
            height += match state.row_meta(row).unwrap().kind {
                DiffRowKind::FileHeader => 0.,
                DiffRowKind::FileNote => 40.,
                DiffRowKind::Gap(_) => 32.,
                DiffRowKind::Line => s.prefs.code_size + 9.,
            };
            if height >= 364. {
                break;
            }
        }
        let height = height.clamp(36., 364.);
        DiffView::new(
            move |s: &State| s.sessions[chat].history.items[item].changes[index].state(),
            move |s: &mut State| s.sessions[chat].history.items[item].changes[index].state_mut(),
        )
        .key(format!("diff-{chat}-{}-{index}", message.key))
        .on_comment(move |s: &mut State, range, tx| {
            let change = &s.sessions[chat].history.items[item].changes[index];
            let name = if range.start.side == rune_kit::diff::Side::Old {
                &change.path
            } else {
                change.moved_to.as_ref().unwrap_or(&change.path)
            };
            let path = s.sessions[chat].workspace.project.join(name);
            match crate::workbench::reader::diff_code(change.state(), range, path) {
                Ok(code) => crate::workbench::reader::annotate_diff(s, code, tx),
                Err(error) => s.toast(error),
            }
        })
        .look(look)
        .header_height(0.)
        .scroll_bar(true)
        .fold_row(FoldRow::LineInfo)
        .labels(|label| match label {
            DiffLabel::UnmodifiedLines(n) | DiffLabel::UnchangedLines(n) => {
                Some(format!("{n} 行未修改"))
            }
            DiffLabel::MovedWithoutChanges => Some("仅移动文件".into()),
            DiffLabel::EmptyFile => Some("空文件".into()),
            DiffLabel::BinaryFile => Some("二进制文件".into()),
            _ => None,
        })
        .build(s, kit(!change.light))
        .w_full()
        .h(height)
        .clip_rounded(10.)
    } else {
        fragment_with(
            &change.source,
            Theme {
                light: change.light,
            },
            s.prefs.code_size,
        )
    };
    header = header.child(
        ui::button(if change.light { "深色" } else { "浅色" })
            .h(26.)
            .focusable(true)
            .on_press(move |s: &mut State| {
                let light = &mut s.sessions[chat].history.items[item].changes[index].light;
                *light = !*light;
            }),
    );
    let copy = copies.button(Part::Patch(index), "复制更改", move |s| {
        let change = &s.sessions[chat].history.items[item].changes[index];
        change
            .state()
            .files()
            .first()
            .map_or_else(|| change.source.clone(), FileDiff::patch)
    });
    ui::code_surface()
        .child(header.child(rune::el().grow(1.)).child(copy.size(28., 28.)))
        .child(body)
}
