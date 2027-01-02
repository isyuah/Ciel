use super::*;

pub(super) fn updates(turn: &Value) -> Vec<Value> {
    turn["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["type"] == "fileChange" && i["status"] == "completed")
        .flat_map(|i| i["changes"].as_array().into_iter().flatten())
        .cloned()
        .collect()
}

// Only the drawer builds parsed changes. Discard the joined copies as soon
// as their source changes.
pub(in crate::git) fn rebuild(s: &mut State, id: ChatId) {
    let chat = &mut s.sessions[id];
    let history = &mut s.git.history;
    history.sessions.remove(&id);
    history.live.remove(&id);
    if chat.turn_state.id.is_none() && chat.turn_state.completed.is_none() {
        let latest = chat
            .history
            .items
            .last()
            .map(|item| item.turn())
            .or_else(|| history.aggregates.order(id).next_back());
        chat.turn_state.has_diff = latest.is_some_and(|turn| {
            if chat.turn_directory(turn) != chat.workspace.project {
                return false;
            }
            if let Some(diff) = history.aggregates.get(id, turn) {
                !diff.is_empty()
            } else {
                history
                    .recorded
                    .get(&id)
                    .is_some_and(|turns| turns.contains_key(turn))
            }
        });
    }
    if crate::git::visible(s) && s.git.drawer.id == id {
        ensure_session(s, id);
    }
}

pub(in crate::git) fn ensure_session(s: &mut State, id: ChatId) {
    let history = &mut s.git.history;
    if history.sessions.contains_key(&id) {
        return;
    }
    let c = &s.sessions[id];
    let project = &c.workspace.project;
    let root = s
        .git
        .repo
        .as_ref()
        .filter(|repo| project.starts_with(&repo.location.current.path))
        .map_or(project, |repo| &repo.location.current.path);
    let mut patch = String::new();
    let mut seen = HashSet::new();
    let current = c
        .turn_state
        .id
        .as_deref()
        .or(c.turn_state.completed.as_deref());
    let mut live = 0..0;
    for turn in c
        .history
        .items
        .iter()
        .map(|item| item.turn())
        .chain(history.aggregates.order(id))
        .chain(current)
    {
        if !seen.insert(turn) || c.turn_directory(turn) != project {
            continue;
        }
        let start = patch.len();
        if let Some(diff) = history.aggregates.get(id, turn) {
            if let Err(err) = diff.append_to(&mut patch) {
                s.git.drawer.error = Some(err);
                return;
            }
        } else if let Some(items) = history.recorded.get(&id).and_then(|turns| turns.get(turn)) {
            for item in items {
                if let Ok(src) = change(root, project, item) {
                    patch.push_str(&src);
                }
            }
        }
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
        if current.is_none_or(|t| t == turn) {
            live = start..patch.len();
        }
    }
    history
        .live
        .insert(id, Changes::parse(patch[live].to_owned()));
    history.sessions.insert(id, Changes::parse(patch));
}

pub fn turns(s: &mut State, id: ChatId, r: &Value) {
    for turn in r["data"].as_array().into_iter().flatten() {
        if let Some(t) = turn["id"].as_str()
            && s.git.history.aggregates.get(id, t).is_none()
        {
            let changes = updates(turn);
            let recorded = s.git.history.recorded.entry(id).or_default();
            if changes.is_empty() {
                recorded.remove(t);
            } else {
                recorded.insert(t.into(), changes);
            }
        }
    }
    rebuild(s, id);
}

// Hovering must never materialize a patch or read a spooled diff. Until the
// drawer has built its index, use fileChange metadata from the recent tail.
pub fn cached_change_paths(s: &State, id: ChatId) -> impl Iterator<Item = &str> {
    let history = &s.git.history;
    let session = history.sessions.get(&id);
    let indexed = session
        .into_iter()
        .flat_map(|session| session.files.iter().map(|file| file.path.as_str()));
    let recent = s.sessions[id]
        .history
        .items
        .iter()
        .rev()
        .take(if session.is_some() { 0 } else { 256 })
        .filter(move |item| {
            s.sessions[id].turn_directory(item.turn()) == s.sessions[id].workspace.project
                && !item.changes.is_empty()
                && item.status == "completed"
                && history
                    .aggregates
                    .get(id, item.turn())
                    .is_none_or(|diff| !diff.is_empty())
        })
        .flat_map(|item| &item.changes)
        .map(|change| change.moved_to.as_deref().unwrap_or(&change.path));
    indexed.chain(recent)
}

pub fn history_bytes(s: &State, id: ChatId) -> usize {
    let history = &s.git.history;
    let recorded = history
        .recorded
        .get(&id)
        .into_iter()
        .flat_map(|turns| turns.values())
        .flatten()
        .filter_map(|change| change["diff"].as_str())
        .map(str::len)
        .sum::<usize>();
    recorded
        + history.aggregates.bytes(id)
        + history
            .sessions
            .get(&id)
            .map_or(0, |session| session.patch.capacity())
        + history
            .live
            .get(&id)
            .map_or(0, |live| live.patch.capacity())
}

// Server pages can recreate fileChange items. Keep exact per-turn overrides
// in the shared, byte-limited patch store even while the history is unloaded.
pub fn trim_history(s: &mut State, id: ChatId) {
    let chat = &s.sessions[id];
    let history = &mut s.git.history;
    if chat.history.loaded {
        if let Some(recorded) = history.recorded.get_mut(&id) {
            recorded.retain(|turn, _| chat.history.turns.contains_key(turn));
        }
        rebuild(s, id);
    } else {
        history.recorded.remove(&id);
        history.sessions.remove(&id);
        history.live.remove(&id);
    }
}

pub fn move_history(s: &mut State, old: ChatId, id: ChatId) {
    let h = &mut s.git.history;
    h.aggregates.move_chat(old, id);
    if let Some(recorded) = h.recorded.remove(&old) {
        h.recorded.insert(id, recorded);
    }
    for cache in [&mut h.live, &mut h.sessions] {
        if let Some(changes) = cache.remove(&old) {
            cache.insert(id, changes);
        }
    }
}

pub(super) fn clear(s: &mut State, id: ChatId) {
    s.sessions[id].turn_state.has_diff = false;
    let history = &mut s.git.history;
    history.live.remove(&id);
    history.sessions.remove(&id);
    history.aggregates.remove(id);
    history.recorded.remove(&id);
}
pub(in crate::git) fn notify(s: &mut State, id: ChatId, method: &str, p: &Value) {
    match method {
        "turn/started" => {
            s.sessions[id].turn_state.has_diff = false;
            s.git.history.live.remove(&id);
        }
        "turn/diff/updated" => {
            let (Some(turn), Some(patch)) = (p["turnId"].as_str(), p["diff"].as_str()) else {
                return;
            };
            let chat = &mut s.sessions[id];
            s.git.history.aggregates.replace(id, turn, patch);
            if let Some(recorded) = s.git.history.recorded.get_mut(&id) {
                recorded.remove(turn);
            }
            if chat
                .turn_state
                .id
                .as_deref()
                .or(chat.turn_state.completed.as_deref())
                .is_none_or(|t| t == turn)
            {
                chat.turn_state.has_diff = !patch.is_empty();
            }
            rebuild(s, id);
        }
        "item/completed"
            if p["item"]["type"] == "fileChange" && p["item"]["status"] == "completed" =>
        {
            if let Some(t) = p["turnId"].as_str()
                && s.git.history.aggregates.get(id, t).is_none()
            {
                s.git
                    .history
                    .recorded
                    .entry(id)
                    .or_default()
                    .entry(t.into())
                    .or_default()
                    .extend(
                        p["item"]["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                rebuild(s, id);
            }
        }
        "thread/deleted" => clear(s, id),
        "thread/reverted"
            if s.git
                .history
                .pending
                .as_ref()
                .is_none_or(|(chat, _)| *chat != id) =>
        {
            clear(s, id)
        }
        _ => (),
    }
}
