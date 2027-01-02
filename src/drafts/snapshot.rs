use super::*;

use super::codec::{Marks, encode_error, marks, write_files};
pub(super) enum SaveScope {
    Text,
    Full,
}
struct Queued {
    id: u64,
    body: String,
    references: Marks,
    quotes: Vec<String>,
    files: Vec<Attachment>,
    options: Options,
    steer: bool,
}
impl From<&Outgoing> for Queued {
    fn from(message: &Outgoing) -> Self {
        Self {
            id: message.id,
            body: message.draft.text.text.clone(),
            references: marks(&message.draft.text),
            quotes: message.draft.quotes.clone(),
            files: message.draft.files.clone(),
            options: message.options.clone(),
            steer: message.mode == crate::chat::SendMode::Steer,
        }
    }
}

pub(super) struct Snapshot {
    key: String,
    body: String,
    references: Marks,
    quotes: Vec<String>,
    files: Option<Vec<Attachment>>,
    queue: Option<Vec<Queued>>,
    paused: bool,
}
impl Snapshot {
    fn write(&self, db: &Connection) -> rusqlite::Result<()> {
        let quotes = serde_json::to_string(&self.quotes).map_err(encode_error)?;
        db.execute("INSERT INTO drafts(scope,body,quotes) VALUES(?1,?2,?3) ON CONFLICT(scope) DO UPDATE SET body=excluded.body,quotes=excluded.quotes", params![self.key,self.body,quotes])?;
        db.execute("DELETE FROM draft_references WHERE scope=?1", [&self.key])?;
        let mut insert = db.prepare_cached(
            "INSERT INTO draft_references(scope,start,end,reference) VALUES(?1,?2,?3,?4)",
        )?;
        for (range, reference) in &self.references {
            insert.execute(params![
                self.key,
                range.start as i64,
                range.end as i64,
                reference
            ])?;
        }
        if let Some(files) = &self.files {
            db.execute(
                "DELETE FROM attachments WHERE scope=?1 AND position>=?2",
                params![&self.key, files.len() as i64],
            )?;
            write_files(db, &self.key, None, files)?;
        }
        if let Some(queue) = &self.queue {
            self.write_queue(db, queue)?;
        }
        Ok(())
    }
    fn write_queue(&self, db: &Connection, queue: &[Queued]) -> rusqlite::Result<()> {
        // Keep attachments keyed by message across reorders. Retire only rows missing from
        // this snapshot, so moving a large pasted image never rewrites its blob.
        db.execute(
            "UPDATE queued_messages SET position=-1 WHERE scope=?1",
            [&self.key],
        )?;
        let mut message = db.prepare_cached(
            "INSERT INTO queued_messages(scope,message_id,position,body,marks,options,steer,paused,quotes)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(scope,message_id) DO UPDATE SET position=excluded.position,
             body=excluded.body,marks=excluded.marks,options=excluded.options,
             steer=excluded.steer,paused=excluded.paused,quotes=excluded.quotes",
        )?;
        let mut trim = db.prepare_cached(
            "DELETE FROM queued_attachments WHERE scope=?1 AND message_id=?2 AND position>=?3",
        )?;
        for (position, item) in queue.iter().enumerate() {
            let id = i64::try_from(item.id)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            let references = serde_json::to_string(&item.references).map_err(encode_error)?;
            let options = serde_json::to_string(&item.options).map_err(encode_error)?;
            message.execute(params![
                self.key,
                id,
                position as i64,
                item.body,
                references,
                options,
                item.steer,
                self.paused,
                serde_json::to_string(&item.quotes).map_err(encode_error)?
            ])?;
            trim.execute(params![self.key, id, item.files.len() as i64])?;
            write_files(db, &self.key, Some(id), &item.files)?;
        }
        db.execute(
            "DELETE FROM queued_messages WHERE scope=?1 AND position=-1",
            [&self.key],
        )?;
        Ok(())
    }
}

pub(super) enum Update {
    Save(Snapshot),
    Remove(String),
    Workspace(String, Option<String>),
    Local(LocalSession),
    Bind(String, String),
    Forget(String),
    Tasks(Box<crate::sidebar::TaskPreferences>),
    Clear,
    Trim,
}
impl Update {
    pub(super) fn capture(c: &Chat, key: String, scope: SaveScope) -> Self {
        let full = matches!(scope, SaveScope::Full);
        let draft = c.saved_draft();
        if draft.empty() && c.outbox.queue.is_empty() && c.outbox.delivery.unsaved().is_none() {
            Update::Remove(key)
        } else {
            Update::Save(Snapshot {
                key,
                body: draft.text.text.clone(),
                references: marks(&draft.text),
                quotes: draft.quotes.clone(),
                files: full.then(|| draft.files.clone()),
                queue: full.then(|| {
                    c.outbox
                        .delivery
                        .unsaved()
                        .into_iter()
                        .chain(&c.outbox.queue)
                        .map(Queued::from)
                        .collect()
                }),
                paused: c.outbox.state.paused(),
            })
        }
    }
    fn apply(&self, db: &Connection) -> rusqlite::Result<()> {
        match self {
            Self::Save(snapshot) => snapshot.write(db)?,
            Self::Remove(key) => {
                db.execute("DELETE FROM drafts WHERE scope=?1", [key])?;
            }
            Self::Workspace(key, Some(body)) => {
                db.execute("INSERT INTO workspaces(scope,body) VALUES(?1,?2) ON CONFLICT(scope) DO UPDATE SET body=excluded.body", params![key,body])?;
            }
            Self::Workspace(key, None) => {
                db.execute("DELETE FROM workspaces WHERE scope=?1", [key])?;
            }
            Self::Local(local) => local.write(db)?,
            Self::Bind(old, new) => storage::rekey(db, old, new)?,
            Self::Forget(key) => {
                if let Some(thread) = key.strip_prefix("thread:") {
                    db.execute("DELETE FROM thread_directories WHERE thread=?1", [thread])?;
                }
                db.execute("DELETE FROM drafts WHERE scope=?1", [key])?;
                db.execute("DELETE FROM workspaces WHERE scope=?1", [key])?;
                db.execute("DELETE FROM local_sessions WHERE scope=?1", [key])?;
            }
            Self::Tasks(tasks) => storage::write_tasks(db, tasks)?,
            Self::Clear => {
                db.execute("DELETE FROM drafts", [])?;
            }
            Self::Trim => unreachable!(),
        }
        Ok(())
    }
}

pub(super) fn write(db: &mut Connection, updates: &[Update]) -> rusqlite::Result<()> {
    if matches!(updates, [Update::Trim]) {
        db.execute_batch(
            "PRAGMA shrink_memory; PRAGMA wal_checkpoint(PASSIVE); PRAGMA incremental_vacuum(64);",
        )?;
        return Ok(());
    }
    let tx = db.transaction()?;
    for update in updates {
        update.apply(&tx)?;
    }
    tx.commit()
}
