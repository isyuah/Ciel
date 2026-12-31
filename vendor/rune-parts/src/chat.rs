//! Bounded, best-effort parsing for chat. Keep the strict checker for authoring tools.

use crate::check::part_error;
use crate::outline::{hash, indent_of, parse_part};
use crate::{BudgetProfile, Issue, Kids, Node, Part};

pub struct ChatOutline {
    pub nodes: Vec<Node>,
    /// First local repair, for diagnostics. Messages never include user input.
    pub repaired: Option<Issue>,
}

/// Build only the tree that will be rendered. Never descend through a leaf or
/// past the frame budget, even for a deeply indented stream of unknown parts.
pub fn parse_chat_outline(src: &str) -> Result<ChatOutline, Issue> {
    let budget = BudgetProfile::CHAT;
    let mut nodes: Vec<Node> = Vec::new();
    let mut repaired = None;
    let lines = src
        .lines()
        .enumerate()
        .filter(|(_, raw)| !raw.trim().is_empty());
    for (count, (index, raw)) in lines.enumerate() {
        let line = index + 1;
        if count == budget.nodes {
            return Err(Issue {
                line,
                msg: format!("more than {} lines", budget.nodes),
            });
        }
        let mut node = Node {
            part: parse_part(raw),
            line,
            indent: indent_of(raw),
            hash: hash(raw),
            kids: Vec::new(),
        };
        // Follow the last open branch using the actual indent, so tabs and
        // uneven steps still group siblings. Lift misplaced children in order.
        let mut siblings = &mut nodes;
        let mut depth = 0;
        while let Some(parent) = siblings.last() {
            if parent.indent >= node.indent {
                break;
            }
            match parent.spec().unwrap().kids {
                Kids::Any => depth += 1,
                Kids::Only(allowed)
                    if allowed.contains(&node.part.name.as_str()) && !node.part.text.is_empty() =>
                {
                    ()
                }
                _ => {
                    repaired.get_or_insert_with(|| Issue {
                        line,
                        msg: "misplaced child".into(),
                    });
                    break;
                }
            }
            siblings = &mut siblings.last_mut().unwrap().kids;
        }
        let error = match node.spec() {
            None => Some("unknown part".into()),
            Some(spec) if spec.container() && depth >= budget.depth => {
                Some(format!("more than {} nested frames", budget.depth))
            }
            Some(_) => part_error(&node.part),
        };
        if let Some(msg) = error {
            repaired.get_or_insert(Issue { line, msg });
            node.part = Part {
                name: "text".into(),
                text: raw.trim().into(),
                ..Part::default()
            };
        }
        siblings.push(node);
    }
    if nodes.is_empty() {
        return Err(Issue {
            line: 1,
            msg: "empty outline".into(),
        });
    }
    Ok(ChatOutline { nodes, repaired })
}
