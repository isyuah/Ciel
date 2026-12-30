use super::*;
use crate::ChatId;
use crate::{
    items::{History, Item, Kind},
    wallpaper::Appearance,
};
use rusqlite::{Connection, params};
use std::{error::Error, fs};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// Only a display transcript reaches this boundary. Raw RPC params, edits and
// answer payloads are never serialized to the journal or the draft store.
struct Record {
    turn: String,
    item: String,
    after: Option<String>,
    body: String,
}
impl Record {
    fn notice(&self) -> Item {
        let mut item = Item::parse(
            &self.turn,
            &json!({"id":format!("ciel-ask/{}",self.item),"type":"agentMessage"}),
            false,
        )
        .unwrap();
        item.kind = Kind::Notice;
        item.title = "已回答".into();
        item.body = self.body.clone();
        item
    }
}

#[derive(Default)]
pub(super) struct Journal(Option<Connection>);
impl Journal {
    fn db(&mut self) -> Result<&Connection> {
        if self.0.is_none() {
            let db = if cfg!(test) || rune::is_headless() {
                Connection::open_in_memory()?
            } else {
                let path = Appearance::file()?.with_file_name("questions.sqlite3");
                fs::create_dir_all(path.parent().unwrap())?;
                Connection::open(path)?
            };
            db.execute_batch(
                "PRAGMA journal_mode=WAL;
                CREATE TABLE IF NOT EXISTS answers(
                    thread TEXT NOT NULL, turn TEXT NOT NULL, item TEXT NOT NULL,
                    after_key TEXT, transcript TEXT NOT NULL,
                    PRIMARY KEY(thread,turn,item));",
            )?;
            self.0 = Some(db);
        }
        Ok(self.0.as_ref().unwrap())
    }
    fn save(&mut self, thread: &str, record: &Record) -> Result<()> {
        self.db()?.execute("INSERT INTO answers(thread,turn,item,after_key,transcript)
            VALUES(?1,?2,?3,?4,?5) ON CONFLICT(thread,turn,item) DO UPDATE SET transcript=excluded.transcript",
            params![thread,record.turn,record.item,record.after,record.body])?;
        Ok(())
    }
    fn load(&mut self, thread: &str) -> Result<Vec<Record>> {
        let mut query = self.db()?.prepare(
            "SELECT turn,item,after_key,transcript FROM answers WHERE thread=?1 ORDER BY rowid",
        )?;
        let rows = query.query_map([thread], |r| {
            Ok(Record {
                turn: r.get(0)?,
                item: r.get(1)?,
                after: r.get(2)?,
                body: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

pub(super) fn record(s: &mut State, p: &Value, body: &str) {
    let (Some(thread), Some(turn), Some(item)) = (
        p["threadId"].as_str(),
        p["turnId"].as_str(),
        p["itemId"].as_str(),
    ) else {
        return;
    };
    let h = &mut s.sessions.current_mut().history;
    let record = Record {
        turn: turn.to_owned(),
        item: item.to_owned(),
        body: body.to_owned(),
        after: h
            .items
            .iter()
            .rev()
            .find(|m| m.turn() == turn && !m.key.starts_with(&format!("{turn}/ciel-ask/")))
            .map(|m| m.key.clone()),
    };
    h.snapshot(record.notice());
    if let Err(e) = s.requests.journal.save(thread, &record) {
        s.toast(format!("回答已发送，保存问答记录失败，{e}"));
    }
}

pub fn restore(s: &mut State, id: ChatId) {
    let c = &mut s.sessions[id];
    let Some(thread) = &c.meta.thread else { return };
    match s.requests.journal.load(thread) {
        Ok(records) if !records.is_empty() => merge(&mut c.history, records),
        Err(e) => s.toast(format!("读取问答记录失败，{e}")),
        _ => (),
    }
}

// Merge only records belonging to loaded turns. A tool anchor can be absent
// from a compacted rollout, in which case keep the answer inside its turn.
fn merge(h: &mut History, records: Vec<Record>) {
    let mut keys = HashMap::new();
    let mut turns = HashMap::new();
    for (i, m) in h.items.iter().enumerate() {
        keys.insert(m.key.as_str(), i);
        turns.insert(m.turn(), i);
    }
    let mut inserts: HashMap<usize, Vec<Item>> = HashMap::new();
    for record in records {
        let Some(&end) = turns.get(record.turn.as_str()) else {
            continue;
        };
        let notice = record.notice();
        if keys.contains_key(notice.key.as_str()) {
            continue;
        }
        let position = record
            .after
            .as_deref()
            .and_then(|key| keys.get(key))
            .copied()
            .unwrap_or(end);
        inserts.entry(position).or_default().push(notice);
    }
    if inserts.is_empty() {
        return;
    }
    let mut items = Vec::with_capacity(h.items.len() + inserts.len());
    for (i, item) in h.items.drain(..).enumerate() {
        items.push(item);
        if let Some(records) = inserts.remove(&i) {
            items.extend(records);
        }
    }
    h.items = items;
    h.prepend(Vec::new());
}
