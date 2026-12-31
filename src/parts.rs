use crate::{preferences::Generative, ui};
use rune::{Color, El};
use rune_parts::{
    Issue, parse_chat_outline,
    view::{PartsTheme, Plain, outline},
};

const SKILL: &str = include_str!("../skills/rune-ui/SKILL.md");

pub fn instructions(existing: &str, mode: Generative) -> String {
    let existing = format!(
        "{existing}\n\nThe following display preference supersedes earlier Ciel display preferences for this conversation."
    );
    match mode {
        Generative::Off => {
            return format!(
                "{existing}\n\nUse ordinary Markdown and Mermaid for inline explanations. Disable generative UI, ui outlines, and inline visualize artifacts for this chat."
            );
        }
        Generative::Codex => {
            return format!(
                "{existing}\n\nFor inline interactive visualizations, use the Codex desktop visualize skill and its native HTML artifact format. Follow the skill for creation and emit its inline visualize marker. Use Markdown when the skill is unavailable. Disable Rune Parts and ui outlines."
            );
        }
        Generative::Ciel => (),
    }
    let body = SKILL
        .lines()
        .skip(1)
        .skip_while(|l| *l != "---")
        .skip(1)
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{existing}\n\n<skill name=\"rune-ui\">\n{}\n</skill>",
        body.trim()
    )
}

fn report_issue(source: &str, issue: &Issue, fallback: bool) {
    use std::{
        cell::RefCell,
        collections::VecDeque,
        hash::{DefaultHasher, Hash, Hasher},
    };
    // Rebuilding the same Markdown block during resize must not flood the journal.
    thread_local! {
        static REPORTED: RefCell<VecDeque<u64>> = const { RefCell::new(VecDeque::new()) };
    }
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    let key = hasher.finish();
    REPORTED.with_borrow_mut(|recent| {
        if recent.contains(&key) {
            return;
        }
        if recent.len() == 64 {
            recent.pop_front();
        }
        recent.push_back(key);
        tracing::warn!(line = issue.line, reason = %issue.msg, fallback, "Rune Parts 格式异常");
    });
}

pub fn render(source: &str, width: f32, fallback: El) -> El {
    let parsed = match parse_chat_outline(source) {
        Ok(parsed) => parsed,
        Err(issue) => {
            report_issue(source, &issue, true);
            return fallback;
        }
    };
    if let Some(issue) = &parsed.repaired {
        report_issue(source, issue, false);
    }
    let theme = PartsTheme {
        text: Color::WHITE,
        muted: ui::muted(),
        faint: ui::muted().alpha(0.75),
        ring: Color::WHITE.alpha(0.18),
        bg: if ui::is_solid() {
            Color::srgba(0x1b1b1bff)
        } else {
            Color::BLACK.alpha(0.33)
        },
        bubble: Color::WHITE.alpha(0.12),
        done: Color::srgba(0x81ead0ff),
        risk: Color::srgba(0xff9ca8ff),
        proposal: Color::srgba(0xffd996ff),
        working: Color::srgba(0xb7b8ffff),
        accent: ui::accent(),
    };
    ui::code_surface().padding(12.).radius(15.).child(outline(
        &parsed.nodes,
        width - 24.,
        &theme,
        &Plain,
    ))
}
#[test]
fn skill_examples_match_the_bundled_renderer() {
    use rune_parts::BudgetProfile;

    let prompt = instructions("original", Generative::Ciel);
    assert!(prompt.starts_with("original"));
    assert!(rune_parts::check(&prompt, &BudgetProfile::CHAT).is_empty());
    assert!(
        rune_parts::parse_note(&prompt, false)
            .iter()
            .any(|b| matches!(b, rune_parts::Block::Ui { open: false, .. }))
    );
}

#[test]
fn chat_outline_bounds_frames_and_lines_without_truncating_text() {
    let mut source = String::new();
    for level in 0..12 {
        source.push_str(&format!("{}box {level}\n", "  ".repeat(level)));
    }
    let long = "word ".repeat(40);
    source.push_str(&format!("{}text {long}\n", "  ".repeat(12)));
    let parsed = parse_chat_outline(&source).unwrap();
    assert!(parsed.repaired.is_none());
    let mut branch = &parsed.nodes;
    for _ in 0..12 {
        branch = &branch[0].kids;
    }
    assert_eq!(branch[0].part.text, long.trim());

    source.push_str(&format!(
        "{}box Too deep\n{}item Still here",
        "  ".repeat(12),
        "  ".repeat(13)
    ));
    let parsed = parse_chat_outline(&source).unwrap();
    assert_eq!(parsed.repaired.unwrap().line, 14);
    assert!(rune_parts::to_plain(&parsed.nodes).contains("Still here"));

    let mut lines = "text a\n\n".repeat(256);
    assert_eq!(parse_chat_outline(&lines).unwrap().nodes.len(), 256);
    lines.push_str("text b");
    assert_eq!(parse_chat_outline(&lines).err().unwrap().line, 513);
}

#[test]
fn chat_outline_recovers_bad_lines_and_keeps_children_in_order() {
    let source = "box 状态\n\t标题 {tone} 原文 · 详情\n    kv 键：值\n  toggle 缺少状态\n   item 内容\n  say 小明：你好\n    tools 读取\n    text 继续\n  kv 不完整";
    let parsed = parse_chat_outline(source).unwrap();
    assert_eq!(parsed.repaired.unwrap().line, 2);
    let kids = &parsed.nodes[0].kids;
    assert_eq!(kids[0].part.text, "标题 {tone} 原文 · 详情");
    assert_eq!(kids[1].part.key, "键");
    assert_eq!(kids[1].part.text, "值");
    assert_eq!(kids[2].part.text, "toggle 缺少状态");
    assert_eq!(kids[3].part.name, "item");
    assert_eq!(kids[4].part.key, "小明");
    assert_eq!(kids[4].kids[0].part.text, "读取");
    assert_eq!(kids[5].part.text, "继续");
    assert_eq!(kids[6].part.text, "kv 不完整");
}
