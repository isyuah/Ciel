use super::*;

pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Permission => crate::controls::menu(s),
        _ => suggestions_view(s, m),
    }
}

fn suggestions_view(s: &State, menu: Menu) -> El {
    let choices = &s.suggest.choices;
    let quick = menu == Menu::QuickOpen;
    let mut panel = if quick {
        floating_panel()
            .w_full()
            .max_w(600.)
            .shrink()
            .min_h(0.)
            .padding(9.)
            .gap(6.)
            .hit()
            .child(
                search(
                    &s.suggest.quick,
                    "quick-search",
                    "按文件名搜索，支持 路径:行号:列号",
                )
                .on_edit(|s: &mut State| &mut s.suggest.quick)
                .on_input_change(filter_files)
                .on_input_key(quick_key),
            )
    } else {
        popup("composer", Side::Top, Align::Start, 480.).padding(7.)
    };
    if let Some(hint) = suggestions::hint(s, menu) {
        panel = panel.child(
            label(hint, 13., 500.)
                .color(muted())
                .padding(8.)
                .wrap_anywhere(),
        );
    }
    if choices.is_empty() {
        return layer(panel, quick);
    }
    let rows = col().w_full().virtual_rows(
        choices.len(),
        37.,
        |_: &State, i| format!("suggest-{i}").into(),
        |s: &State, i| {
            let thread;
            let (symbol, name, tag, description) = match &s.suggest.choices[i] {
                Choice::Folder(reference, path) => {
                    (&ic::FOLDER, reference.name.clone(), None, path.as_str())
                }
                Choice::Clipboard => (&ic::COPY, "@clipboard".into(), None, "剪贴板文本"),
                Choice::Diff => (&ic::BRANCH, "@diff".into(), None, "当前 Git 变更"),
                Choice::Thread(id) => {
                    let c = &s.sessions[*id];
                    thread = c.workspace.project.display().to_string();
                    (
                        &ic::SPEECH_BUBBLE,
                        c.title(),
                        Some("最近 8 轮"),
                        thread.as_str(),
                    )
                }
                Choice::Command(command) => {
                    let (symbol, name, description) = command.info();
                    (symbol, format!("/{name}"), None, description)
                }
                Choice::Reference {
                    reference,
                    source,
                    description,
                } => {
                    let symbol = match reference.kind {
                        references::Kind::Skill => &ic::POST_SKILL,
                        references::Kind::Mention => &ic::FILE_DOCUMENT,
                    };
                    (
                        symbol,
                        reference.name.clone(),
                        source.as_deref(),
                        description.as_str(),
                    )
                }
            };
            let help_text = match tag {
                Some(source) if !description.is_empty() => {
                    format!("{name} ({source})  {description}")
                }
                Some(source) => format!("{name} ({source})"),
                None if !description.is_empty() => format!("{name}  {description}"),
                None => name.clone(),
            };
            let picked = i == s.suggest.picked;
            let mut entry = row()
                .w_full()
                .h(35.)
                .center_y()
                .px(10.)
                .gap(8.)
                .radius(9.)
                .role("button")
                .label(&name)
                .help(help_text)
                .hover_fill(Color::WHITE.alpha(0.09))
                .motion(rune::tok::motion::SNAPPY)
                .child(icon(symbol, 16.).color(muted()))
                .child(label(name, 14., 570.).max_w(199.).truncate())
                .children(tag.map(|source| {
                    badge(source, Tone::Neutral)
                        .h(19.)
                        .px(6.)
                        .max_w(135.)
                        .shrink()
                }))
                .child(
                    label(description, 13., 450.)
                        .color(muted())
                        .grow(1.)
                        .shrink()
                        .truncate(),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if s.menu == Some(Menu::QuickOpen) {
                        open_choice(s, i, tx)
                    } else {
                        s.choose(i, tx)
                    }
                });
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
    layer(panel, quick)
}

fn layer(panel: El, quick: bool) -> El {
    if quick {
        panel_layer(col())
            .pin(Some(12.), Some(76.), Some(12.), Some(12.))
            .items_center()
            .child(reveal(panel, Side::Bottom))
    } else {
        panel
    }
}

pub fn quick_open(s: &mut State, tx: &mut Tx) {
    if s.settings {
        s.toggle_settings();
    }
    s.tip = None;
    s.link_menu = None;
    s.suggest.quick = TextEdit::default();
    filter_files(s, tx);
    tx.focus("quick-search", false);
}
fn filter_files(s: &mut State, tx: &mut Tx) {
    let (query, _) = crate::link_preview::local::split_location(s.suggest.quick.text.trim());
    s.suggestions(Menu::QuickOpen, None, query.to_owned());
    tx.scroll_to_y("suggestions", 0.);
}
fn open_choice(s: &mut State, i: usize, tx: &mut Tx) {
    let Choice::Reference { reference, .. } = &s.suggest.choices[i] else {
        unreachable!()
    };
    let (_, location) = crate::link_preview::local::split_location(s.suggest.quick.text.trim());
    let path = reference.path.clone().into();
    suggestions::stop(s);
    s.menu = None;
    crate::links::open_local(s, path, location, tx);
}
fn quick_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.suggest.quick.is_composing() {
        return false;
    }
    let n = s.suggest.choices.len();
    let i = s.suggest.picked;
    match event.key {
        Key::Up if n > 0 => s.suggest.picked = (i + n - 1) % n,
        Key::Down if n > 0 => s.suggest.picked = (i + 1) % n,
        Key::Enter if n > 0 => {
            open_choice(s, i, tx);
            return true;
        }
        Key::Enter if !s.suggest.quick.text.is_empty() => {
            let address = s.suggest.quick.text.trim().to_owned();
            if let Ok(crate::links::Target::Local(path)) =
                crate::links::Target::resolve(&address, &s.current().workspace.project)
                && path.is_file()
            {
                suggestions::stop(s);
                s.menu = None;
                let location = crate::link_preview::local::split_location(&address).1;
                crate::links::open_local(s, path, location, tx);
            }
            return true;
        }
        _ => return false,
    }
    tx.scroll_into_view(format!("suggest-{}", s.suggest.picked));
    true
}
