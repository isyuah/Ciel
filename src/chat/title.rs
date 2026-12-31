use super::Chat;
use rune_url::Url;

impl Chat {
    // A page loaded from the tail (or left after trimming) may start mid-thread.
    fn cached_first_prompt(&self) -> Option<&str> {
        let history = &self.history;
        if !history.loaded || history.cursor.is_some() {
            return None;
        }
        let body = &history.items[*history.prompts.first()?].body;
        (!body.is_empty()).then_some(body)
    }

    pub(crate) fn first_prompt(&self) -> &str {
        self.cached_first_prompt().unwrap_or(&self.meta.preview)
    }

    pub(crate) fn prompt_preview(&self) -> String {
        topic(self.first_prompt(), 280).unwrap_or_default()
    }

    pub fn title(&self) -> String {
        if !self.meta.name.trim().is_empty() {
            return self.meta.name.clone();
        }
        // Prefer the stable preview so opening and evicting a thread do not rename it.
        topic(&self.meta.preview, 44)
            .or_else(|| self.cached_first_prompt().and_then(|text| topic(text, 44)))
            .unwrap_or_else(|| {
                if self.meta.thread.is_some() {
                    "未命名对话".into()
                } else {
                    "新对话".into()
                }
            })
    }
}

fn topic(text: &str, columns: usize) -> Option<String> {
    // Titles are computed while drawing lists. Never scan an entire pasted log.
    let text = text[..text.floor_char_boundary(2048)].trim_start();
    let mut lines = text.lines().map(str::trim);
    if [
        "# Files mentioned by the user:",
        "# Files pasted by the user:",
        "# Context from my IDE setup:",
    ]
    .iter()
    .any(|header| text.starts_with(header))
    {
        lines.find(|line| matches!(*line, "## My request:" | "## My request for Codex:"))?;
    }
    let mut fallback = None;
    for line in lines {
        if line.is_empty() || line.starts_with('>') {
            continue;
        }
        let line = line
            .trim_start_matches('#')
            .strip_prefix(' ')
            .unwrap_or(line);
        // A leading link or skill can be the only subject, or introduce a
        // request on this or the next line. Prefer the explicit request.
        let mut rest = strip_intro(line);
        loop {
            if let Some((name, tail)) = skill(rest) {
                fallback.get_or_insert_with(|| shorten(name, columns));
                rest = strip_intro(tail);
            } else if is_link(rest) {
                let (target, tail) = split_link(rest);
                if let Some(label) = link_label(target) {
                    fallback = Some(shorten(&label, columns));
                }
                rest = strip_intro(tail);
            } else {
                break;
            }
        }
        let sentence = rest.split(['。', '！', '；', '？']).next().unwrap().trim();
        if !sentence.chars().any(char::is_alphanumeric) {
            continue;
        }
        if fallback.is_some()
            && matches!(
                sentence,
                "这个" | "这个项目" | "这个仓库" | "这个链接" | "这个网址"
            )
        {
            continue;
        }
        let title = compact_links(sentence, columns);
        if !title.is_empty() {
            return Some(title);
        }
    }
    fallback
}

fn strip_intro(mut text: &str) -> &str {
    const PREFIXES: &[&str] = &[
        "你好，",
        "您好，",
        "我想让你",
        "我希望你",
        "我想问一下",
        "能不能帮我",
        "可以帮我",
        "能帮我",
        "请帮我",
        "请帮忙",
        "请你",
        "请问一下",
        "请问",
        "麻烦你",
        "麻烦帮我",
        "麻烦帮忙",
        "帮我",
        "帮忙",
        "看一下",
        "看下 ",
        "看看",
        "could you ",
        "can you ",
        "please ",
        "help me ",
    ];
    loop {
        text = text.trim_start_matches(|c: char| c.is_whitespace() || "，,：".contains(c));
        if let Some(task) = text.strip_prefix('请')
            && ["修复", "检查", "分析", "优化", "实现", "解释", "使用"]
                .iter()
                .any(|verb| task.starts_with(verb))
        {
            return task;
        }
        let Some(prefix) = PREFIXES.iter().find(|prefix| {
            text.get(..prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        }) else {
            return text;
        };
        text = &text[prefix.len()..];
    }
}

fn skill(line: &str) -> Option<(&str, &str)> {
    let invocation = line
        .strip_prefix("使用")
        .or_else(|| line.strip_prefix('用'));
    let text = invocation.unwrap_or(line).trim_start();
    if text
        .strip_prefix("[$")
        .is_some_and(|s| s.starts_with(char::is_alphabetic))
    {
        return markdown_link(text);
    }
    let plain = text.strip_prefix('$')?;
    let end = plain
        .find(|c: char| c.is_whitespace() || "，,：".contains(c))
        .unwrap_or(plain.len());
    let name = &plain[..end];
    if !name.starts_with(|c: char| c.is_ascii_lowercase())
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_:".contains(&b))
    {
        return None;
    }
    let (token, tail) = text.split_at(end + 1);
    // A bare $identifier is ambiguous with code. Only discard it as a
    // prefix when its spelling or the following request suggests a skill.
    let tail = tail.trim_start();
    if invocation.is_none()
        && !name.contains(['-', ':'])
        && !tail.is_empty()
        && strip_intro(tail) == tail
    {
        return None;
    }
    Some((token, tail))
}

fn markdown_link(text: &str) -> Option<(&str, &str)> {
    let (caption, target) = text.strip_prefix('[')?.split_once("](")?;
    if caption.is_empty() || caption.contains(['[', ']', '\n']) {
        return None;
    }
    // Server previews may end halfway through the target of a skill link.
    let tail = target.split_once(')').map_or("", |(_, tail)| tail);
    Some((caption, tail))
}

fn is_link(text: &str) -> bool {
    ["https://", "http://", "www."].iter().any(|prefix| {
        text.get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    })
}

fn split_link(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| c.is_whitespace() || "，。！？；、）)>".contains(c))
        .unwrap_or(text.len());
    text.split_at(end)
}

fn link_label(address: &str) -> Option<String> {
    let url = if address.contains("://") {
        Url::parse(address)
    } else {
        Url::parse(&format!("https://{address}"))
    }
    .ok()?;
    let host = url.host_str()?;
    let path = url.path().trim_matches('/');
    if host == "github.com" && path.contains('/') {
        Some(path.trim_end_matches(".git").to_owned())
    } else {
        Some(host.to_owned())
    }
}

fn compact_links(mut text: &str, columns: usize) -> String {
    if !text.contains("://") && !text.contains('.') && !text.contains("](") {
        return shorten(text, columns);
    }
    let mut result = String::new();
    while let Some(ch) = text.chars().next() {
        if ch == '['
            && let Some((caption, tail)) = markdown_link(text)
        {
            if is_link(caption) {
                result.push_str(&link_label(caption).unwrap_or_default());
            } else {
                result.push_str(caption);
            }
            text = tail;
        } else if is_link(text) {
            let (address, tail) = split_link(text);
            result.push_str(&link_label(address).unwrap_or_default());
            text = tail;
        } else {
            result.push(ch);
            text = &text[ch.len_utf8()..];
        }
    }
    shorten(&result, columns)
}

fn shorten(text: &str, columns: usize) -> String {
    // Approximate sidebar width, counting CJK glyphs as two Latin columns.
    let mut title = String::with_capacity(text.len().min(columns * 2));
    let mut width = 0;
    let mut boundary = None;
    for ch in text.trim().chars() {
        let ch = if ch.is_whitespace() { ' ' } else { ch };
        if ch == ' ' && title.ends_with(' ') {
            continue;
        }
        if width >= columns * 2 / 3 && matches!(ch, '，' | ',' | ' ') {
            boundary = Some(title.len());
        }
        width += if ch.is_ascii() { 1 } else { 2 };
        if width > columns {
            if let Some(end) = boundary {
                title.truncate(end);
            }
            title.push('…');
            break;
        }
        title.push(ch);
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_wins_verbatim_and_the_original_request_stays_searchable() {
        let mut chat = Chat::default();
        let request =
            "> 旧问题\n\n[$review](D:/tools/review/SKILL.md) 请帮我看看 登录失败。附上日志";
        chat.meta.preview = request.into();
        assert_eq!(chat.title(), "登录失败");
        chat.meta.name = "请帮我看看 $review https://example.org/p?q=1".into();
        assert_eq!(chat.title(), chat.meta.name);
        assert_eq!(chat.meta.preview, request);
        assert_eq!(chat.first_prompt(), request);
    }

    #[test]
    fn topics_keep_explicit_targets_without_guessing_an_action() {
        let mut chat = Chat::default();
        for (request, expected) in [
            (
                "https://github.com/org/repo/issues/12?src=web#note",
                "org/repo/issues/12",
            ),
            ("看看 https://example.org/a?x=42", "example.org"),
            ("https://github.com/org/repo 帮我看看这个项目", "org/repo"),
            (
                "HTTPS://example.org/a?x=42，麻烦帮我排查登录问题",
                "排查登录问题",
            ),
            (
                "请问 [安装说明](https://example.org/setup) 怎么用",
                "安装说明 怎么用",
            ),
            (
                "https://example.org/a?x=42\n请帮我修复导出异常",
                "修复导出异常",
            ),
            ("$code-review 请问 请求超时的原因", "请求超时的原因"),
            ("使用 $pdf 提取  文档标题", "提取 文档标题"),
            ("检查 [$pdf](D:/tools/pdf/SKILL.md) 配置", "检查 $pdf 配置"),
            ("[$review](D:/tools/review/SKILL.md)", "$review"),
            ("$HOME 为什么为空", "$HOME 为什么为空"),
            ("$name is undefined", "$name is undefined"),
            ("请修复登录异常", "修复登录异常"),
            ("请求失败", "请求失败"),
        ] {
            chat.meta.preview = request.into();
            assert_eq!(chat.title(), expected, "{request}");
        }
    }
}
