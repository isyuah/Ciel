use super::*;

pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Permission => crate::controls::menu(s),
        _ => suggestions_view(s, m),
    }
}

fn suggestions_view(s: &State, menu: Menu) -> El {
    let choices = &s.suggest.choices;
    let mut panel = popup("composer", Side::Top, Align::Start, 480.).padding(7.);
    if let Some(hint) = suggestions::hint(s, menu) {
        panel = panel.child(
            label(hint, 13., 500.)
                .color(muted())
                .padding(8.)
                .wrap_anywhere(),
        );
    }
    if choices.is_empty() {
        return panel;
    }
    let rows = col().w_full().virtual_rows(
        choices.len(),
        37.,
        |_: &State, i| format!("suggest-{i}").into(),
        |s: &State, i| {
            let thread;
            let (symbol, name, description) = match &s.suggest.choices[i] {
                Choice::Folder(reference, path) => {
                    (&ic::FOLDER, reference.name.clone(), path.as_str())
                }
                Choice::Clipboard => (&ic::COPY, "@clipboard".into(), "剪贴板文本"),
                Choice::Diff => (&ic::BRANCH, "@diff".into(), "当前 Git 变更"),
                Choice::Thread(id) => {
                    let c = &s.sessions[*id];
                    thread = format!("最近 8 轮 · {}", c.workspace.project.display());
                    (&ic::SPEECH_BUBBLE, c.title(), thread.as_str())
                }
                Choice::Command(command) => {
                    let (symbol, name, description) = command.info();
                    (symbol, format!("/{name}"), description)
                }
                Choice::Reference(reference, description) => {
                    let symbol = match reference.kind {
                        references::Kind::Skill => &ic::POST_SKILL,
                        references::Kind::Mention => &ic::FILE_DOCUMENT,
                    };
                    (symbol, reference.name.clone(), description.as_str())
                }
            };
            let picked = i == s.suggest.picked;
            let mut entry = row()
                .w_full()
                .h(35.)
                .center_y()
                .px(10.)
                .gap(10.)
                .radius(9.)
                .role("button")
                .label(&name)
                .help(format!("{name}  {description}"))
                .hover_fill(Color::WHITE.alpha(0.09))
                .motion(rune::tok::motion::SNAPPY)
                .child(icon(symbol, 16.).color(muted()))
                .child(label(name, 14., 570.).max_w(199.).truncate())
                .child(
                    label(description, 13., 450.)
                        .color(muted())
                        .grow(1.)
                        .shrink()
                        .truncate(),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| s.choose(i, tx));
            if picked {
                entry = entry
                    .fill(Color::WHITE.alpha(0.15))
                    .child(icon(&ic::ENTER, 14.).color(muted()));
            }
            col().w_full().h(37.).center_y().child(entry)
        },
    );
    panel = panel.child(
        col()
            .w_full()
            .h(37. * choices.len().min(7) as f32)
            .key("suggestions")
            .scroll(ScrollSpec::default())
            .child(rows),
    );
    panel
}
