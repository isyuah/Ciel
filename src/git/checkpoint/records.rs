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
pub(in crate::git) fn rebuild(s: &mut State, id: ChatId) {
    let c = &s.sessions[id];
    let project = &c.workspace.project;
    let root = s
        .git
        .repo
        .as_ref()
        .filter(|repo| project.starts_with(&repo.location.current.path))
        .map_or(project, |repo| &repo.location.current.path);
    let history = &mut s.git.history;
    let mut patch = String::new();
    let mut latest = 0;
    let mut seen = HashSet::new();
    for turn in c
        .history
        .items
        .iter()
        .map(|item| item.turn())
        .chain(
            history
                .order
                .get(&id)
                .into_iter()
                .flatten()
                .map(String::as_str),
        )
        .chain(c.turn_state.completed.as_deref())
        .chain(c.turn_state.id.as_deref())
    {
        if !seen.insert(turn) {
            continue;
        }
        latest = patch.len();
        let key = (id, turn.to_owned());
        if let Some(diff) = history.aggregates.get(&key) {
            patch.push_str(diff);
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
    }
    if c.turn_state.id.is_none() && c.turn_state.completed.is_none() {
        history
            .live
            .insert(id, Changes::parse(patch[latest..].to_owned()));
        s.sessions[id].turn_state.has_diff = latest < patch.len();
    } else if let Some(turn) = c.turn_state.completed.as_ref()
        && c.turn_state.id.is_none()
        && !history.live.contains_key(&id)
        && let Some(diff) = history.aggregates.get(&(id, turn.clone()))
    {
        history.live.insert(id, Changes::parse(diff.to_string()));
    }
    history.sessions.insert(id, Changes::parse(patch));
    history.sessions_dirty.remove(&id);
}
pub(in crate::git) fn ensure_session(s: &mut State, id: ChatId) {
    if s.git.history.sessions_dirty.contains(&id) {
        rebuild(s, id);
    }
}
fn mark_session_dirty(s: &mut State, id: ChatId) {
    if s.menu == Some(Menu::Git) && s.git.drawer.id == id {
        rebuild(s, id);
    } else {
        s.git.history.sessions_dirty.insert(id);
    }
}
pub fn turns(s: &mut State, id: ChatId, r: &Value) {
    for turn in r["data"].as_array().into_iter().flatten() {
        if let Some(t) = turn["id"].as_str() {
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
const AGGREGATE_BUDGET: usize = 8 * 1024 * 1024;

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
    let aggregates = history
        .order
        .get(&id)
        .into_iter()
        .flatten()
        .filter_map(|turn| history.aggregates.get(&(id, turn.clone())))
        .map(|diff| diff.len())
        .sum::<usize>();
    recorded
        + aggregates
        + history
            .sessions
            .get(&id)
            .map_or(0, |session| session.patch.capacity())
        + history
            .live
            .get(&id)
            .map_or(0, |live| live.patch.capacity())
}

// Server pages recreate recorded changes. Keep live aggregates within budget:
// checkpoint rollback prefers them and falls back to server `turns/list` if evicted.
pub fn trim_history(s: &mut State, id: ChatId) {
    let active = s.sessions.active;
    let chat = &s.sessions[id];
    let history = &mut s.git.history;
    if chat.history.loaded {
        if let Some(recorded) = history.recorded.get_mut(&id) {
            recorded.retain(|turn, _| chat.history.turns.contains_key(turn));
        }
        mark_session_dirty(s, id);
    } else {
        history.recorded.remove(&id);
        history.sessions.remove(&id);
        history.sessions_dirty.remove(&id);
        history.live.remove(&id);
        let total_aggregates: usize = history.aggregates.values().map(|v| v.len()).sum();
        if id != active && total_aggregates > AGGREGATE_BUDGET {
            if let Some(turns) = history.order.remove(&id) {
                for turn in turns {
                    history.aggregates.remove(&(id, turn));
                }
            }
        }
    }
}

pub fn move_history(s: &mut State, old: ChatId, id: ChatId) {
    let h = &mut s.git.history;
    if let Some(turns) = h.order.remove(&old) {
        for turn in &turns {
            let patch = h.aggregates.remove(&(old, turn.clone())).unwrap();
            h.aggregates.insert((id, turn.clone()), patch);
        }
        h.order.insert(id, turns);
    }
    if let Some(recorded) = h.recorded.remove(&old) {
        h.recorded.insert(id, recorded);
    }
    if h.sessions_dirty.remove(&old) {
        h.sessions_dirty.insert(id);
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
    history.order.remove(&id);
    history.sessions.remove(&id);
    history.sessions_dirty.remove(&id);
    history.aggregates.retain(|(chat, _), _| *chat != id);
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
            if !s.git.history.aggregates.contains_key(&(id, turn.into())) {
                s.git.history.order.entry(id).or_default().push(turn.into());
            }
            s.git
                .history
                .aggregates
                .insert((id, turn.into()), patch.into());
            if chat
                .turn_state
                .id
                .as_deref()
                .or(chat.turn_state.completed.as_deref())
                .is_none_or(|t| t == turn)
            {
                chat.turn_state.has_diff = !patch.is_empty();
                s.git.history.live.insert(id, Changes::parse(patch.into()));
            }
            mark_session_dirty(s, id);
        }
        "item/completed"
            if p["item"]["type"] == "fileChange" && p["item"]["status"] == "completed" =>
        {
            if let Some(t) = p["turnId"].as_str() {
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
                let live_unknown = s.sessions[id].turn_state.id.is_none()
                    && s.sessions[id].turn_state.completed.is_none();
                if live_unknown {
                    rebuild(s, id);
                } else {
                    mark_session_dirty(s, id);
                }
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
