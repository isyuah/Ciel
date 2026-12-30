use super::*;

fn images(blocks: &[Block], groups: &mut Vec<Vec<UserPart>>) {
    let mut current = Vec::new();
    for block in blocks {
        if let Block::Image { src, .. } = block {
            current.push(
                crate::items::image_part(src).unwrap_or_else(|| UserPart::ImageUrl(src.clone())),
            );
            continue;
        }
        if !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        match block {
            Block::Quote(inner) => images(inner, groups),
            Block::List { items, .. } => {
                for item in items {
                    images(item, groups);
                }
            }
            _ => (),
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
}

pub(super) fn galleries(s: &State, i: usize, markdown: Markdown, body: &str) -> Markdown {
    if !body.contains("![") {
        return markdown;
    }
    let mut groups = vec![];
    images(&rune_kit::markdown::parse_cached(body), &mut groups);
    if groups.iter().all(|g| g.len() == 1) {
        return markdown;
    }
    // Keep one Markdown document so fence IDs, references and text selection stay intact.
    let mut cards = Vec::new();
    for (n, group) in groups.iter_mut().enumerate() {
        for part in group.iter_mut() {
            if let UserPart::Image(path) = part {
                *path = s.current().workspace.project.join(&*path);
            }
        }
        let key = format!(
            "inline-{}-{}-{n}",
            s.sessions.active,
            s.current().history.items[i].key
        );
        cards.push(crate::media::gallery(s, group, &key, Gallery::Inline(i)).py(5.));
        cards.extend((1..group.len()).map(|_| el().h(0.)));
    }
    let index = std::cell::Cell::new(0usize);
    markdown.image_fallback(move |_, _| {
        let i = index.get();
        index.set(i + 1);
        cards.get(i).cloned()
    })
}

pub(super) fn formulas(body: &str) -> Vec<String> {
    fn inline(e: &rune_kit::markdown::Inline, out: &mut Vec<String>) {
        for &(a, b, style) in &e.spans {
            if style == rune_kit::markdown::Style::Math {
                out.push(e.text[a as usize..b as usize].to_owned());
            }
        }
    }
    if !math::may_have_math(body) {
        return vec![];
    }
    let mut out = vec![];
    let blocks = rune_kit::markdown::parse_cached(body);
    let rendered = rune_kit::markdown::Rendered::new(body);
    for (block, range) in blocks.iter().zip(rendered.block_sources()) {
        match block {
            Block::Code(code) => {
                let src = body[range.clone()].trim();
                if src.starts_with("$$") || src.starts_with("\\[") || math::may_have_math_fence(src)
                {
                    out.push(code.trim().to_owned());
                }
            }
            Block::Heading(_, value) | Block::Para(value) => inline(value, &mut out),
            Block::Table(table) => {
                for cell in table.head.iter().chain(table.rows.iter().flatten()) {
                    inline(cell, &mut out);
                }
            }
            _ => (),
        }
    }
    out
}
pub(super) fn style(s: &State) -> MarkdownStyle {
    let font = s.prefs.font_size;
    let code = s.prefs.code_size;
    let kit = kit(true);
    let solid = ui::is_solid();
    MarkdownStyle::from_kit(kit)
        .body_font(TextStyle::new(font, 450.0).lh(font * 1.64))
        .code_block_font(TextStyle::new(code, 450.).mono().lh(code + 8.))
        .inline_code_font(code / font, 480.)
        .table_body(
            if solid {
                Color::srgba(0x131313ff)
            } else {
                Color::BLACK.alpha(0.23)
            },
            9.,
            &[],
        )
        .table_cell_padding(11., 7.)
        .table_header_pad(11., 8.)
        .table_font(TextStyle::new(font, 450.).lh(font + 8.))
        .image_margin(0., 0.)
        .heading_font(2, TextStyle::new(font + 5., 620.0).lh(font + 15.))
        .heading_font(3, TextStyle::new(font + 2., 600.0).lh(font + 11.))
        .table_full_width(true)
        .table_header_fill(Color::WHITE.alpha(0.10))
        .table_header_text(Color::WHITE)
        .table_rules(Color::WHITE.alpha(0.14))
        .text(Color::WHITE)
        .muted(ui::muted())
        .inline_code_bg(Color::WHITE.alpha(0.12))
        .code_block(Color::TRANSPARENT, Color::TRANSPARENT)
        .diagram_surface(
            if solid {
                Color::srgba(0x141414ff)
            } else {
                Color::srgba(0x48484869)
            },
            if solid {
                Color::WHITE.alpha(0.09)
            } else {
                Color::TRANSPARENT
            },
            Color::WHITE.alpha(0.14),
        )
        .diagram(
            if solid {
                Color::srgba(0x282828ff)
            } else {
                Color::srgba(0x404040e5)
            },
            Color::WHITE.alpha(0.45),
            ui::accent(),
        )
        .diagram_hover(ui::accent(), true)
        .code_block_radius(12.0)
}
