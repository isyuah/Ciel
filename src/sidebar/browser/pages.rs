use super::{Group, Scope};
use crate::{
    State,
    sidebar::{Request, receipts, send},
};
use serde_json::{Value, json};
use std::cmp::Reverse;

// Project pagination and the global history have independent server cursors.
// A reply belongs to the browser that opened it, even after docking.
#[derive(Default)]
pub(in crate::sidebar) struct Pages {
    cursor: Option<String>,
    pending: Option<u64>,
    retry: bool,
}

impl Pages {
    pub(in crate::sidebar) fn more(&self) -> bool {
        self.pending.is_some() || self.cursor.is_some() || self.retry
    }

    pub(in crate::sidebar) fn can_prefetch(&self) -> bool {
        self.cursor.is_some() && self.pending.is_none() && !self.retry
    }

    pub(in crate::sidebar) fn label(&self) -> &'static str {
        if self.pending.is_some() {
            "正在加载…"
        } else if self.retry {
            "重试加载会话"
        } else {
            "加载更多会话"
        }
    }
}

fn params() -> Value {
    json!({"limit":80,"sortKey":"recency_at","modelProviders":[],"archived":false,
        "sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]})
}

pub(in crate::sidebar) fn load(s: &mut State) {
    let Some(browser) = &mut s.nav.browser else {
        return;
    };
    if browser.pages.pending.is_some() {
        return;
    }
    let mut p = params();
    match &browser.scope {
        Scope::Group(Group::Project(key)) => p["projectId"] = json!(key),
        Scope::Loose => p["projectId"] = Value::Null,
        // The section sync already walks every page, including server pins.
        Scope::Pinned | Scope::Group(Group::Section(_)) => return,
    }
    let ticket = s.rpc.serial + 1;
    p["cursor"] = json!(browser.pages.cursor);
    if browser.pages.retry {
        s.notices
            .clear_error_from(Request::ProjectThreads(ticket).method());
    }
    browser.pages.pending = Some(ticket);
    browser.pages.retry = false;
    s.nav.invalidate();
    send(s, Request::ProjectThreads(ticket), p);
}

pub(in crate::sidebar) fn restore_tasks(s: &mut State) {
    let drafts = s
        .drafts
        .iter()
        .filter(|_| s.prefs.tasks.enabled)
        .flat_map(|store| store.pending_threads())
        .map(|(thread, _)| thread);
    let mut ids: Vec<_> = s
        .prefs
        .tasks
        .restore_threads()
        .chain(drafts)
        .filter(|id| !s.sessions.threads.contains_key(*id))
        .map(str::to_owned)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for chunk in ids.chunks(80) {
        let mut p = params();
        p["includedThreadIds"] = json!(chunk);
        send(s, Request::Visited, p);
    }
}

pub(in crate::sidebar) fn restore_visits(s: &mut State) {
    if s.prefs.visits.is_empty() {
        return;
    }
    // A recently read older chat can be missing from the server's first page.
    let mut ids: Vec<_> = s.prefs.visits.iter().collect();
    ids.sort_unstable_by_key(|(_, time)| Reverse(**time));
    let mut p = params();
    p["includedThreadIds"] =
        Value::Array(ids.into_iter().take(80).map(|(id, _)| json!(id)).collect());
    send(s, Request::Visited, p);
}

pub(in crate::sidebar) fn response(
    s: &mut State,
    ticket: Option<u64>,
    r: &Value,
) -> Result<(), String> {
    if let Some(ticket) = ticket
        && !s
            .nav
            .browser
            .as_ref()
            .is_some_and(|b| b.pages.pending == Some(ticket))
    {
        return Ok(());
    }
    let cursor = ticket.and_then(|_| s.nav.browser.as_ref().unwrap().pages.cursor.as_deref());
    let (data, next) = crate::rpc::thread_page(r, cursor)?;
    for thread in data {
        s.register(thread);
    }
    receipts(s, &r["readStates"]);
    if ticket.is_some() {
        let pages = &mut s.nav.browser.as_mut().unwrap().pages;
        pages.pending = None;
        pages.cursor = next;
    }
    Ok(())
}

pub(in crate::sidebar) fn failed(s: &mut State, ticket: u64) -> bool {
    if let Some(browser) = &mut s.nav.browser
        && browser.pages.pending == Some(ticket)
    {
        browser.pages.pending = None;
        browser.pages.retry = true;
        return true;
    }
    false
}
