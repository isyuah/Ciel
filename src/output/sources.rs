use super::*;

pub(super) fn sources(search: &crate::items::Search, item: &Item) -> El {
    let mut panel = col().w_full().gap(5.);
    if !item.body.is_empty() {
        panel = panel.child(
            ui::label(&item.body, 14., 500.)
                .wrap_anywhere()
                .selectable(true),
        );
    }
    if !search.url.is_empty() {
        panel = panel.child(crate::links::link(
            ui::action(&rune_theme_opencode::icons::GLOBE, &search.url, false).h(30.),
            &search.url,
        ));
    }
    for result in &search.results {
        let url = result["url"].as_str().or_else(|| result.as_str());
        let title = result["title"]
            .as_str()
            .or_else(|| result["name"].as_str())
            .or(url)
            .unwrap_or_default();
        let snippet = result["snippet"]
            .as_str()
            .or_else(|| result["description"].as_str())
            .or_else(|| result["summary"].as_str())
            .or_else(|| result["text"].as_str())
            .or_else(|| result["content"].as_str());
        let mut card = col()
            .w_full()
            .radius(8.)
            .padding(9.)
            .gap(3.)
            .fill(Color::WHITE.alpha(0.05))
            .border(0.8, Color::WHITE.alpha(0.08));
        let mut has_content = false;
        if !title.is_empty() {
            card = card.child(ui::label(title, 13., 550.).truncate());
            has_content = true;
        }
        if let Some(snippet) = snippet.filter(|s| !s.is_empty()) {
            card = card.child(
                ui::label(snippet, 12., 450.)
                    .color(ui::muted())
                    .wrap_anywhere(),
            );
            has_content = true;
        }
        if let Some(url) = url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
            if title != url {
                card = card.child(ui::label(url, 12., 450.).color(ui::muted()).truncate());
            }
            panel = panel.child(crate::links::link(card, url));
        } else {
            if let Some(url) = url.filter(|u| !u.is_empty() && *u != title) {
                card = card.child(
                    ui::label(url, 12., 450.)
                        .color(ui::muted())
                        .wrap_anywhere()
                        .selectable(true),
                );
                has_content = true;
            }
            if !has_content {
                let summary = match result {
                    serde_json::Value::String(text) => text.clone(),
                    serde_json::Value::Object(map) => map
                        .iter()
                        .filter_map(|(k, v)| match v {
                            serde_json::Value::String(s) if !s.is_empty() => {
                                Some(format!("{k}: {s}"))
                            }
                            serde_json::Value::Number(n) => Some(format!("{k}: {n}")),
                            serde_json::Value::Bool(b) => Some(format!("{k}: {b}")),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("  "),
                    other => other.to_string(),
                };
                let label_text = if summary.is_empty() {
                    "未知来源".into()
                } else {
                    summary
                };
                card = card.child(
                    ui::label(label_text, 12.5, 480.)
                        .color(ui::muted())
                        .wrap_anywhere()
                        .selectable(true),
                );
            }
            panel = panel.child(card);
        }
    }
    if search.results.is_empty() && search.url.is_empty() {
        panel = panel.child(
            ui::label(
                if item.live() {
                    "正在搜索…"
                } else {
                    "没有返回来源"
                },
                12.,
                450.,
            )
            .color(ui::muted()),
        );
    }
    panel
}
