mod drafts;
mod inbox;
mod search;
mod snooze;
mod view;

use super::*;
use serde_json::json;

fn session(s: &mut State, name: &str) -> ChatId {
    session_at(s, name, 1)
}

fn new_session(s: &mut State, name: &str) -> ChatId {
    session_at(s, name, s.prefs.tasks.first_enabled_at.unwrap() + 1)
}

fn session_at(s: &mut State, name: &str, updated: i64) -> ChatId {
    s.register(&json!({"id":name,"name":name,"cwd":"D:/Ciel","updatedAt":updated}));
    s.sessions.threads[name]
}
