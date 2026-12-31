use super::*;

impl History {
    fn lookup_index(&mut self, turn: &str, id: &str) -> Option<usize> {
        self.scratch_key.clear();
        self.scratch_key.reserve(turn.len() + 1 + id.len());
        self.scratch_key.push_str(turn);
        self.scratch_key.push('/');
        self.scratch_key.push_str(id);
        self.index.get(&self.scratch_key).copied()
    }
    pub fn patch_updated(&mut self, turn: &str, id: &str, changes: &Value) {
        if let Some(i) = self.lookup_index(turn, id)
            && self.items[i].live()
        {
            self.items[i].changes = Change::list(changes);
            self.items[i].title = Change::title(&self.items[i].changes);
            self.items[i].revision += 1;
        }
    }
    pub fn delta(&mut self, turn: &str, id: &str, text: &str) {
        if let Some(i) = self.lookup_index(turn, id)
            && self.items[i].live()
        {
            let item = &mut self.items[i];
            if let Detail::Command(cmd) = &mut item.detail
                && let Some(log) = cmd.log.get_mut()
            {
                log.push(text);
                cmd.service.take();
            }
            item.body.push_str(text);
            item.revision += 1;
        }
    }
    pub fn progress(&mut self, turn: &str, id: &str, event: &Value) {
        let Some(i) = self.lookup_index(turn, id) else {
            return;
        };
        let item = &mut self.items[i];
        let Some(progress) = &mut item.live else {
            return;
        };
        item.revision += 1;
        if let Some(message) = event["message"]
            .as_str()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            *progress = Progress::Tool(message.to_owned());
        } else if let Some(index) = event["summaryIndex"].as_u64() {
            let current = match progress {
                Progress::Summary { index, .. } => Some(*index),
                _ => None,
            };
            if current.is_some_and(|previous| index < previous) {
                return;
            }
            if current != Some(index) {
                if !item.body.is_empty() && index > 0 {
                    item.body.push_str("\n\n");
                }
                *progress = Progress::Summary {
                    index,
                    start: if index == 0 { 0 } else { item.body.len() },
                };
            }
            if let Some(delta) = event["delta"].as_str() {
                item.body.push_str(delta);
                // Keep the previous section's title until the new one has visible text.
                if let Progress::Summary { start, .. } = progress
                    && let Detail::Reasoning { summary_start, .. } = &mut item.detail
                    && *summary_start != *start
                    && heading(&item.body[*start..]).is_some()
                {
                    *summary_start = *start;
                }
            }
        }
    }
    pub fn finish_turn(&mut self, turn: &str) {
        if self
            .followed
            .as_ref()
            .and_then(|key| self.index.get(key))
            .is_some_and(|&i| self.items[i].turn() == turn)
        {
            self.follow(None);
        }
        for item in self
            .items
            .iter_mut()
            .rev()
            .filter(|item| item.live() && item.turn() == turn)
        {
            item.live = None;
            if item.body.capacity() - item.body.len() > 64 * 1024 {
                item.body.shrink_to_fit();
            }
            if matches!(item.status.as_str(), "inProgress" | "running") {
                item.status = "interrupted".into();
            }
            item.revision += 1;
        }
    }
    pub fn event(&mut self, method: &str, p: &Value, auto_expand: bool) -> Option<&Item> {
        let turn = p["turnId"].as_str().unwrap_or_default();
        match method {
            "item/started" | "item/completed" => {
                let started = method == "item/started";
                let item = Item::parse(turn, &p["item"], started)?;
                let i = self.snapshot(item);
                self.items[i].timing(p);
                self.turns
                    .entry(turn.to_owned())
                    .or_default()
                    .observe(&self.items[i]);
                if auto_expand && started {
                    self.follow(matches!(self.items[i].kind, Kind::Work(_)).then_some(i));
                }
                return Some(&self.items[i]);
            }
            "turn/started" | "turn/completed" => {
                if let Some(key) = p["turn"]["id"].as_str() {
                    self.turns.entry(key.into()).or_default().update(&p["turn"]);
                }
            }
            "item/fileChange/patchUpdated" => {
                if let Some(item) = p["itemId"].as_str() {
                    self.patch_updated(turn, item, &p["changes"]);
                }
            }
            "item/reasoning/summaryPartAdded"
            | "item/reasoning/summaryTextDelta"
            | "item/mcpToolCall/progress" => {
                if let Some(item) = p["itemId"].as_str() {
                    self.progress(turn, item, p);
                }
            }
            "item/agentMessage/delta"
            | "item/commandExecution/outputDelta"
            | "item/plan/delta"
            | "item/fileChange/outputDelta" => {
                if let (Some(item), Some(text)) = (p["itemId"].as_str(), p["delta"].as_str()) {
                    self.delta(turn, item, text);
                }
            }

            _ => self.auxiliary_event(method, p, auto_expand),
        }
        None
    }
    fn auxiliary_event(&mut self, method: &str, p: &Value, auto_expand: bool) {
        let turn = p["turnId"].as_str().unwrap_or_default();
        match method {
            "thread/compacted" => {
                if !self
                    .items
                    .iter()
                    .rev()
                    .any(|item| item.turn() == turn && matches!(item.detail, Detail::Compaction))
                {
                    let mut item = Item::new(format!("{turn}/compacted"), false);
                    item.detail = Detail::Compaction;
                    item.title = "压缩上下文".into();
                    self.snapshot(item);
                }
            }
            "hook/started" | "hook/completed" => {
                let run = &p["run"];
                let Some(id) = run["id"].as_str() else { return };
                let mut item = Item::new(format!("{turn}/hook-{id}"), method == "hook/started");
                item.title = format!("Hook · {}", run["eventName"].as_str().unwrap_or_default());
                item.detail = Detail::Hook;
                item.status = run["status"].as_str().unwrap_or_default().into();
                item.duration_ms = run["durationMs"].as_u64();
                let entries = text_list(&run["entries"], "text");
                item.body = [run["statusMessage"].as_str().unwrap_or_default(), &entries]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let i = self.snapshot(item);
                if auto_expand
                    && method == "hook/started"
                    && matches!(self.items[i].kind, Kind::Work(_))
                {
                    self.follow(Some(i));
                }
            }
            "item/commandExecution/terminalInteraction" | "item/reasoning/textDelta" => {
                let Some(id) = p["itemId"].as_str() else {
                    return;
                };
                let Some(i) = self.lookup_index(turn, id) else {
                    return;
                };
                let item = &mut self.items[i];
                if !item.live() {
                    return;
                }
                match &mut item.detail {
                    Detail::Command(cmd) => {
                        if let (Some(pid), Some(input)) =
                            (p["processId"].as_str(), p["stdin"].as_str())
                        {
                            cmd.interactions.push((pid.into(), input.into()));
                        }
                    }
                    Detail::Reasoning {
                        content,
                        last_index,
                        ..
                    } => {
                        let (Some(index), Some(text)) =
                            (p["contentIndex"].as_u64(), p["delta"].as_str())
                        else {
                            return;
                        };
                        if last_index.is_some_and(|prev| index < prev) {
                            return;
                        }
                        if *last_index != Some(index) && !content.is_empty() {
                            content.push_str("\n\n");
                        }
                        content.push_str(text);
                        *last_index = Some(index);
                    }
                    _ => return,
                }
                item.revision += 1;
            }
            _ => (),
        }
    }
}
