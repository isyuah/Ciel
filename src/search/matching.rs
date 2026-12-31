use super::*;

pub(crate) fn matches(body: &str, term: &str, case: bool) -> Vec<std::ops::Range<usize>> {
    if term.is_empty() {
        return vec![];
    }
    if case {
        return body
            .match_indices(term)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    let query = term.to_lowercase();
    let lower = body.to_lowercase();
    let mut result = Vec::new();
    let mut chars = body.char_indices().peekable();
    let mut at = 0;
    for (i, m) in lower.match_indices(&query) {
        while at < i {
            let Some((_, c)) = chars.next() else { break };
            at += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        let start = chars.peek().map_or(body.len(), |v| v.0);
        while at < i + m.len() {
            let Some((_, c)) = chars.next() else { break };
            at += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        let end = chars.peek().map_or(body.len(), |v| v.0);
        if end > start {
            result.push(start..end);
        }
    }
    result
}
pub(super) fn context(body: &str, term: &str) -> String {
    let hit = matches(body, term, false).first().map_or(0, |r| r.start);
    let start = body[..hit]
        .char_indices()
        .rev()
        .nth(11)
        .map_or(0, |(i, _)| i);
    let mut line = String::new();
    if start > 0 {
        line.push('…');
    }
    line.extend(
        body[start..]
            .chars()
            .take(160)
            .map(|c| if c.is_whitespace() { ' ' } else { c }),
    );
    line
}
pub fn excerpt(body: &str, term: &str) -> El {
    let line = context(body, term);
    let spans = matches(&line, term, false);
    label(line, 12., 460.)
        .color(muted())
        .truncate()
        .highlight_texts(|_| {
            spans
                .iter()
                .map(|r| rune::text::TextHighlight::new(r.clone(), Color::srgba(0xf3cc5066)))
                .collect::<Vec<_>>()
        })
}
