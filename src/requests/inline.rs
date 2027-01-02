use super::*;

#[derive(Default)]
pub(super) struct Reply {
    selected: HashMap<usize, String>,
    edits: HashMap<usize, TextEdit>,
    sent: bool,
}

fn active(s: &State, i: usize, key: &str) -> bool {
    let c = s.current();
    !c.meta.archived
        && c.history.items.get(i).is_some_and(|m| m.key == key)
        && c.history.prompts.last().is_none_or(|&last| last < i)
}
fn answer<'a>(s: &'a mut State, i: usize, key: &str) -> Option<&'a mut Reply> {
    if !active(s, i, key) {
        return None;
    }
    let reply = s
        .requests
        .replies
        .entry((s.sessions.active, key.to_owned()))
        .or_default();
    (!reply.sent).then_some(reply)
}
fn submit(s: &mut State, i: usize, key: &str, tx: &mut Tx) {
    if !active(s, i, key) {
        return;
    }
    let questions = &s.current().history.items[i].questions;
    let Some(reply) = s.requests.replies.get(&(s.sessions.active, key.to_owned())) else {
        return;
    };
    if reply.sent {
        return;
    }
    let mut lines = vec![];
    for (n, q) in questions.iter().enumerate() {
        let value = reply
            .selected
            .get(&n)
            .map(String::as_str)
            .or_else(|| reply.edits.get(&n).map(|e| e.text.trim()));
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            tx.focus_and_reveal(format!("quick-{i}-{n}"), true);
            s.toast(format!("请先回答第 {} 题", n + 1));
            return;
        };
        lines.push(format!(
            "{}. {}\n{}",
            n + 1,
            q["title"].as_str().unwrap_or_default(),
            value
        ));
    }
    answer(s, i, key).unwrap().sent = true;
    s.send_generated(s.sessions.active, lines.join("\n\n"));
    tx.focus("prompt", false);
    tx.scroll_to_bottom_instant("timeline");
}

pub fn inline(s: &State, i: usize) -> El {
    let item = &s.current().history.items[i];
    if item.questions.is_empty() {
        return el().h(0.);
    }
    let key = &item.key;
    let reply = s.requests.replies.get(&(s.sessions.active, key.clone()));
    if !active(s, i, key) || reply.is_some_and(|r| r.sent) {
        return row()
            .py(4.)
            .center_y()
            .gap(6.)
            .child(ui::badge("已回答", ui::Tone::Success).h(20.).px(7.))
            .child(detail(format!("{} 个问题", item.questions.len())));
    }
    let mut body = col().w_full().gap(5.).py(7.);
    let single = item.questions.len() == 1;
    for (n, q) in item.questions.iter().enumerate() {
        let title = q["title"].as_str().unwrap_or_default();
        body = body.child(ui::label(title, 14., 550.).wrap_anywhere());
        let field_key = format!("quick-{i}-{n}");
        let options = list(&q["options"])
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        if options.is_empty() {
            let empty = TextEdit::new("");
            let edit = reply.and_then(|r| r.edits.get(&n)).unwrap_or(&empty);
            let key = key.clone();
            body = body.child(row().w_full().child(
                input(edit, field_key, "输入回答").on_edit_opt(move |s: &mut State| {
                    Some(
                        answer(s, i, &key)?
                            .edits
                            .entry(n)
                            .or_insert_with(|| TextEdit::new("")),
                    )
                }),
            ));
            continue;
        }
        for (j, label) in options.into_iter().enumerate() {
            let key = key.clone();
            let selected = reply
                .and_then(|r| r.selected.get(&n))
                .is_some_and(|v| v == label);
            let mut option = choice(label, selected);
            if j == 0 {
                option = option.key(field_key.clone());
            }
            let value = label.to_owned();
            body = body.child(option.on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(r) = answer(s, i, &key) {
                    r.selected.insert(n, value.clone());
                    if single {
                        let edit = &mut s.sessions.current_mut().input.draft.text;
                        let end = edit.text.len();
                        edit.set_selection(end, end);
                        if end > 0 && !edit.text.ends_with('\n') {
                            edit.insert("\n");
                        }
                        edit.insert(&value);
                        s.input_changed(tx);
                    }
                    tx.focus("prompt", false);
                }
            }));
        }
    }
    if !single || !list(&item.questions[0]["options"]).any(Value::is_string) {
        let key = key.clone();
        body = body.child(
            row().w_full().justify_end().child(
                ui::primary("发送回答")
                    .key(format!("quick-send-{i}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| submit(s, i, &key, tx)),
            ),
        );
    }
    body
}
