use super::*;

impl Item {
    pub(super) fn merge_snapshot(&mut self, old: &mut Self) {
        self.revision = old.revision + 1;
        self.expanded = old.expanded;
        self.group_open = old.group_open;
        self.manual_group = old.manual_group;
        self.manual_step = old.manual_step;
        self.long_prompt = old.long_prompt;
        let reuse_body = self.body.is_empty();
        if reuse_body {
            self.body = std::mem::take(&mut old.body);
        }
        if self.changes.is_empty() {
            self.changes = std::mem::take(&mut old.changes);
            if matches!(self.detail, Detail::Patch) {
                self.title = Change::title(&self.changes);
            }
        }
        if self.user_parts.is_empty() {
            self.user_parts = std::mem::take(&mut old.user_parts);
        }
        self.phase = self.phase.or(old.phase);
        self.started_ms = self.started_ms.or(old.started_ms);
        self.completed_ms = self.completed_ms.or(old.completed_ms);
        self.duration_ms = self.duration_ms.or(old.duration_ms);
        if self.questions.is_empty() {
            self.questions = std::mem::take(&mut old.questions);
        }
        if self.kind == Kind::User && self.references.is_empty() && old.body.is_empty() {
            self.references = std::mem::take(&mut old.references);
            self.remote_inputs = std::mem::take(&mut old.remote_inputs);
            self.skills = std::mem::take(&mut old.skills);
        }
        match (&mut self.detail, &mut old.detail) {
            (
                Detail::Reasoning {
                    summary_start,
                    content,
                    ..
                },
                Detail::Reasoning {
                    summary_start: previous_start,
                    content: previous,
                    ..
                },
            ) => {
                if reuse_body {
                    *summary_start = *previous_start;
                }
                if content.is_empty() {
                    *content = std::mem::take(previous);
                }
            }
            (Detail::Command(next), Detail::Command(previous)) => {
                if self.title.is_empty() {
                    self.title = std::mem::take(&mut old.title);
                }
                next.interactions = std::mem::take(&mut previous.interactions);
                next.show_all = previous.show_all;
                if next.cwd.is_empty() {
                    next.cwd = std::mem::take(&mut previous.cwd);
                }
            }
            (
                Detail::Tool { show_input, .. },
                Detail::Tool {
                    show_input: old, ..
                },
            ) => *show_input = *old,
            _ => (),
        }
    }
}
