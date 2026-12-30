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
        panel = panel.child(crate::links::link(ui::button(&search.url), &search.url));
    }
    for result in &search.results {
        let url = result["url"].as_str().or_else(|| result.as_str());
        let title = result["title"].as_str().or(url).unwrap_or_default();
        let mut card = col()
            .w_full()
            .radius(8.)
            .padding(9.)
            .gap(3.)
            .fill(Color::WHITE.alpha(0.06));
        if !title.is_empty() {
            card = card.child(ui::label(title, 13., 550.).truncate());
        }
        if let Some(snippet) = result["snippet"].as_str() {
            card = card.child(
                ui::label(snippet, 12., 450.)
                    .color(ui::muted())
                    .wrap_anywhere(),
            );
        }
        if let Some(url) = url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
            if title != url {
                card = card.child(ui::label(url, 12., 450.).color(ui::muted()).truncate());
            }
            panel = panel.child(crate::links::link(card, url));
        } else {
            panel = panel.child(
                ui::label(format!("{result:#}"), 13., 450.)
                    .wrap_anywhere()
                    .selectable(true),
            );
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
