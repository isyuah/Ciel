use super::*;
use crate::ChatId;

fn activity(kind: Activity) -> (&'static rune::Icon, &'static str) {
    match kind {
        Activity::Edit => (&ic::PENCIL_LINE, "编辑"),
        Activity::Read => (&ic::FILE_DOCUMENT, "读取"),
        Activity::Command => (&ic::TERMINAL, "命令"),
        Activity::Image => (&ic::OUTLINE_PHOTO, "图像"),
        Activity::Search => (&ic::MAGNIFYING_GLASS, "搜索"),
        Activity::Think => (&ic::OUTLINE_BRAIN, "思考"),
        Activity::Agent => (&ic::BRANCH, "协作"),
        Activity::Tool => (&ic::EXTENSIONS, "工具"),
    }
}

pub(super) fn progress(kind: Activity, text: &str) -> El {
    row()
        .center_y()
        .shrink()
        .min_w(0.)
        .gap(8.)
        .child(rune::icon(activity(kind).0, 16.).color(ui::muted()))
        .child(ui::label(text, 14., 540.).shrink().truncate())
        .looping(rune::LoopSpec::opacity(1.85, 0., 0.64, 1.).fps(30.))
}

pub(super) fn summary(s: &State, items: &[Item]) -> (String, El) {
    let mut counts = std::collections::BTreeMap::new();
    for item in items {
        if crate::hub::integrations::call(item).is_none()
            && let Kind::Work(kind) = item.kind
        {
            *counts.entry(kind).or_insert(0usize) += 1;
        }
    }
    let mut files = std::collections::HashSet::new();
    let (mut added, mut removed) = (0, 0);
    for change in items.iter().flat_map(|m| &m.changes) {
        files.insert(&change.path);
        let (a, d) = change.counts();
        added += a;
        removed += d;
    }
    let mut labels = Vec::with_capacity(counts.len());
    let mut line = row().center_y().shrink().min_w(0.).gap(10.).scroll_x();
    line = crate::hub::integrations::badges(s, items, &mut labels, line);
    for (kind, count) in counts {
        let (symbol, name) = activity(kind);
        let mut chip = row()
            .h(27.)
            .center_y()
            .gap(5.)
            .help_delay(0.22)
            .child(rune::icon(symbol, 16.).color(ui::muted()));
        let label = if kind == Activity::Edit && !files.is_empty() {
            let file = if files.len() == 1 {
                files
                    .iter()
                    .next()
                    .unwrap()
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap()
                    .to_owned()
            } else {
                format!("{} 个文件", files.len())
            };
            chip = chip
                .child(ui::label(&file, 13., 540.).color(ui::muted()))
                .child(ui::label(format!("+{added}"), 12.5, 580.).color(ui::Tone::Success.ink()))
                .child(ui::label(format!("−{removed}"), 12.5, 580.).color(ui::Tone::Danger.ink()));
            format!("{name} {file}  +{added} −{removed}")
        } else {
            let value = count.to_string();
            chip = chip.child(ui::label(&value, 13., 540.).color(ui::muted()));
            format!("{name} {value}")
        };
        line = line.child(chip.help(label.clone()));
        labels.push(label);
    }
    (labels.join("，"), line)
}

pub(super) fn work(s: &State, id: ChatId, r: Row, width: f32) -> El {
    match r {
        Row::Gallery(start, end) => message::gallery(s, start, end),
        Row::Message(i) => message::message_row(s, id, i, width),
        Row::PlanHeader(i) => crate::plan::header(s, id, i),
        Row::PlanFooter(i) => crate::plan::footer(s, i),
        Row::End(_) => rune::el().h(1.).sticky_top(0.),
        Row::Group(i, _) | Row::Detail(i) => section(s, id, r, i),
        Row::Agents(start, end) => {
            crate::agents::panel(s, &s.sessions[id].history.items[start..end])
        }
        Row::Output(i) => {
            let h = &s.sessions[id].history;
            let item = &h.items[i];
            let content = if item.changes.is_empty() {
                let copies = s.copies.message(format!("{id}/{}", item.key));
                let detail_flag = match &item.detail {
                    Detail::Command(cmd) => cmd.show_all,
                    Detail::Tool { show_input, .. } => *show_input,
                    _ => false,
                };
                memo(
                    format!("output-{id}-{}-{i}", h.generation()),
                    (
                        item.revision(),
                        detail_flag,
                        s.prefs.font_size.to_bits(),
                        s.prefs.code_size.to_bits(),
                        ui::theme_key(s),
                        s.search.local.highlight_key(),
                        &copies,
                    ),
                    || crate::output::view(s, id, i),
                )
            } else {
                crate::output::view(s, id, i)
            };
            col()
                .w_full()
                .key(format!("detail-{i}"))
                .sticky_top_showing(0.)
                .pl(46.)
                .pr(8.)
                .py(6.)
                .child(content)
        }
    }
}
fn activity_title(item: &Item) -> String {
    if matches!(item.detail, Detail::Command(_)) {
        format!("运行  {}", item.title)
    } else {
        item.activity_text().to_owned()
    }
}

fn section(s: &State, id: ChatId, r: Row, i: usize) -> El {
    let h = &s.sessions[id].history;
    let item = &h.items[i];
    let group = matches!(r, Row::Group(..));
    let open = if group {
        item.group_open
    } else {
        item.expanded
    };
    let (name, content) = if let Row::Group(_, end) = r {
        let steps = &h.items[i..end];
        let current = steps.iter().rev().find(|step| {
            step.live() && s.sessions[id].turn_state.id.as_deref() == Some(step.turn())
        });
        if item.kind == Kind::Work(Activity::Agent) {
            crate::agents::summary(s, steps)
        } else if steps
            .iter()
            .any(|m| crate::hub::integrations::call(m).is_some())
        {
            summary(s, steps)
        } else if let Some(step) = current
            && let Kind::Work(kind) = step.kind
        {
            let title = activity_title(step);
            let content = progress(kind, &title);
            (title, content)
        } else if end == h.items.len()
            && s.sessions[id].turn_state.id.as_deref() == Some(item.turn())
        {
            let title = steps
                .last()
                .and_then(Item::thought_title)
                .unwrap_or("正在思考…");
            (title.into(), progress(Activity::Think, title))
        } else {
            summary(s, steps)
        }
    } else {
        let title = activity_title(item);
        let content = ui::label(&title, 13., 470.)
            .color(ui::pair(0xcacacaff, 0x545454ff))
            .shrink()
            .truncate();
        (title, content)
    };
    let symbol = if open {
        &ic::CHEVRON_DOWN
    } else {
        &ic::CHEVRON_RIGHT
    };
    let color = if group {
        ui::muted()
    } else {
        ui::pair(0xcacacaff, 0x545454ff)
    };
    let mut caption = row()
        .w_full()
        .h(33.)
        .center_y()
        .gap(7.)
        .pl(if group { 6. } else { 25. })
        .child(rune::icon(symbol, 14.).color(color))
        .children(
            (!group)
                .then(|| crate::hub::integrations::call_icon(s, item))
                .flatten(),
        )
        .child(content);
    if let Row::Group(_, end) = r {
        let steps = &h.items[i..end];
        if steps.iter().any(Item::failed) {
            caption = caption.child(ui::badge("失败", ui::Tone::Danger));
        }
        let duration = steps
            .iter()
            .filter_map(|item| item.duration_ms)
            .reduce(u64::saturating_add);
        if let Some(ms) = duration {
            caption = caption.child(
                ui::label(crate::output::duration(ms), 12., 470.)
                    .color(ui::muted())
                    .help("步骤累计耗时"),
            );
        }
    } else {
        caption = caption.child(crate::output::badge(item));
    }
    let mut bar = rune::el()
        .w_full()
        .h(33.)
        .role("button")
        .label(name)
        .focusable(true)
        .hover_brightness(if ui::is_dark() { 1.32 } else { 0.8 })
        .motion(rune::tok::motion::SNAPPY)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            toggle_row(s, id, r, tx);
        });
    if !group || open {
        bar = bar.sticky_top(0.);
    }
    bar.child(caption)
}
