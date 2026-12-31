use crate::{preferences::Generative, ui};
use rune::{Color, El};
use rune_parts::{
    BudgetProfile, check_outline, parse_outline,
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

fn report_fallback(source: &str, line: usize, reason: &str) {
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
        // Unknown part names may contain arbitrary assistant output.
        let reason = if reason.starts_with("unknown part") {
            "未知组件"
        } else {
            reason
        };
        tracing::warn!(line, reason, "Rune Parts 校验失败，显示源码");
    });
}

pub fn render(source: &str, width: f32, fallback: El) -> El {
    let budget = BudgetProfile::CHAT;
    if let Some((index, _)) = source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .nth(budget.nodes)
    {
        report_fallback(source, index + 1, "超过聊天界面节点上限");
        return fallback;
    }
    if let Some(issue) = check_outline(source, &budget).first() {
        report_fallback(source, issue.line, &issue.msg);
        return fallback;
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
        &parse_outline(source),
        width - 24.,
        &theme,
        &Plain,
    ))
}
#[test]
fn skill_examples_match_the_bundled_renderer() {
    let prompt = instructions("original", Generative::Ciel);
    assert!(prompt.starts_with("original"));
    assert!(rune_parts::check(&prompt, &BudgetProfile::CHAT).is_empty());
    assert!(
        rune_parts::parse_note(&prompt, false)
            .iter()
            .any(|b| matches!(b, rune_parts::Block::Ui { open: false, .. }))
    );
}
