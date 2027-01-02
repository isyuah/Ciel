use super::*;

#[derive(Default)]
pub(super) struct Earlier {
    pub(super) hits: Vec<(String, usize)>,
    due: Option<f64>,
    loading: bool,
    failed: bool,
    jump_first: bool,
    cursor: Option<String>,
}

impl Earlier {
    pub(super) fn status(&self) -> &'static str {
        if self.failed {
            "历史查找失败，仅显示已加载内容"
        } else if self.loading || self.due.is_some() {
            "正在查找更早的消息…"
        } else {
            "已查找全部历史消息与回答"
        }
    }
}

pub(super) fn reset(s: &mut State) {
    let q = &mut s.search.local;
    q.query_id += 1;
    q.target = None;
    q.earlier = Earlier::default();
}

pub(super) fn schedule(s: &mut State, tx: &mut Tx, jump_first: bool) {
    reset(s);
    let c = s.current();
    if s.search.local.query.text.is_empty()
        || c.meta.thread.is_none()
        || (!jump_first && c.history.loaded && c.history.cursor.is_none())
    {
        return;
    }
    if !s.rpc.ready {
        s.search.local.earlier.failed = true;
        return;
    }
    if jump_first {
        s.search.local.earlier.jump_first = true;
        request(s);
    } else {
        let due = tx.clock() + 0.22;
        s.search.local.earlier.due = Some(due);
        tx.wake_at(due);
    }
}

pub(super) fn poll(s: &mut State, tx: &Tx) -> bool {
    if s.search
        .local
        .earlier
        .due
        .is_some_and(|due| tx.clock() >= due)
    {
        request(s);
        return true;
    }
    false
}

fn request(s: &mut State) {
    let id = s.sessions.active;
    let q = &mut s.search.local;
    q.earlier.due = None;
    q.earlier.loading = true;
    let params = json!({"threadId":s.sessions[id].meta.thread,"searchTerm":q.query.text,"cursor":q.earlier.cursor,"limit":100});
    let req = Request::Occurrences(id, q.query_id);
    s.request(rpc::Request::Search(req), params);
}

// The server searches case insensitively and reports UTF-16 positions inside each snippet.
fn exact(hit: &Value, query: &str) -> bool {
    let range = &hit["snippetMatchRange"];
    let (Some(start), Some(end), Some(snippet)) = (
        range["start"].as_u64(),
        range["end"].as_u64(),
        hit["snippet"].as_str(),
    ) else {
        return false;
    };
    snippet
        .encode_utf16()
        .skip(start as usize)
        .take(end.saturating_sub(start) as usize)
        .eq(query.encode_utf16())
}

pub(super) fn response(s: &mut State, r: &Value) {
    let q = &mut s.search.local;
    let history = &s.sessions[s.sessions.active].history;
    let earlier = &mut q.earlier;
    earlier.loading = false;
    for hit in r["data"].as_array().into_iter().flatten() {
        let (Some(turn), Some(item)) = (hit["turnId"].as_str(), hit["itemId"].as_str()) else {
            continue;
        };
        if q.case && !exact(hit, &q.query.text) {
            continue;
        }
        let key = format!("{turn}/{item}");
        if earlier.jump_first {
            earlier.jump_first = false;
            q.target = Some((key.clone(), 0));
        }
        // Loaded messages have richer local matches including links and tool output.
        if history.index_of(&key).is_some() {
            continue;
        }
        let ordinal = earlier
            .hits
            .last()
            .filter(|(last, _)| last == &key)
            .map_or(0, |(_, n)| n + 1);
        earlier.hits.push((key, ordinal));
    }
    if let Some(cursor) = r["nextCursor"].as_str() {
        if earlier.cursor.as_deref() == Some(cursor) {
            failed(s);
            return;
        }
        earlier.cursor = Some(cursor.to_owned());
        request(s);
    } else if earlier.jump_first {
        s.toast("未找到可定位的消息");
    }
}

pub(super) fn failed(s: &mut State) {
    s.search.local.earlier = Earlier {
        failed: true,
        ..Earlier::default()
    };
}
