use crate::ChatId;
use crate::{
    State,
    attachments::Attachment,
    chat::{Chat, Draft, Options, Outgoing},
    wallpaper::Appearance,
};
use rune::{Mark, MarkRange, TextEdit, Tx, Waker};
use rusqlite::{Connection, params};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

impl Chat {
    fn clear_pending(&mut self) {
        if let Some(edit) = self.outbox.editing.take() {
            self.input.options = edit.options;
        }
        self.input.history_edit = None;
        self.outbox.delivery.clear_failed();
        self.outbox.delivery.clear_echo();
        self.input.draft = Draft::default();
        self.outbox.queue.clear();
    }
    fn scope(&self) -> String {
        if let Some(thread) = &self.meta.thread {
            format!("thread:{thread}")
        } else if self.workspace.loose {
            "loose".into()
        } else {
            format!("project:{}", self.workspace.project.display())
        }
    }
}

type Marks = Vec<(std::ops::Range<usize>, String)>;

fn marks(text: &TextEdit) -> Marks {
    text.pills()
        .map(|(range, id)| (range, id.to_owned()))
        .collect()
}

fn restore_text(body: String, marks: Marks) -> rusqlite::Result<TextEdit> {
    let mut previous = 0;
    let mut spans = Vec::with_capacity(marks.len());
    for (range, id) in marks {
        if range.start < previous
            || range.is_empty()
            || body.get(range.clone()).is_none_or(|s| s.contains('\n'))
            || !crate::references::valid(&id)
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        previous = range.end;
        spans.push(MarkRange::new(range, Mark::Pill(id)));
    }
    let mut text = TextEdit::new(body);
    text.set_marks(spans);
    Ok(text)
}

fn attachment(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    let path = || row.get::<_, String>(1).map(PathBuf::from);
    Ok(match row.get::<_, String>(0)?.as_str() {
        "file" => Attachment::File(path()?),
        "image" => Attachment::Image(path()?),
        "audio" => Attachment::Audio(path()?),
        "clipboard" => {
            let bytes = row.get::<_, Vec<u8>>(2)?.into();
            match row.get::<_, Option<String>>(1)? {
                Some(name) => Attachment::Clipboard { name, bytes },
                None => Attachment::screenshot(bytes),
            }
        }
        _ => return Err(rusqlite::Error::InvalidQuery),
    })
}

fn write_files(
    db: &Connection,
    key: &str,
    message: Option<i64>,
    files: &[Attachment],
) -> rusqlite::Result<()> {
    let mut insert = db.prepare_cached(if message.is_some() {
        "INSERT INTO queued_attachments(scope,position,kind,path,png,message_id) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(scope,message_id,position) DO UPDATE SET kind=excluded.kind,path=excluded.path,png=excluded.png
         WHERE kind<>excluded.kind OR path IS NOT excluded.path OR png IS NOT excluded.png"
    } else {
        "INSERT INTO attachments(scope,position,kind,path,png) VALUES(?1,?2,?3,?4,?5)"
    })?;
    let parameter_count = insert.parameter_count();
    for (position, file) in files.iter().enumerate() {
        let (kind, path, png) = match file {
            Attachment::File(p) => ("file", Some(p.as_path()), None),
            Attachment::Image(p) => ("image", Some(p.as_path()), None),
            Attachment::Audio(p) => ("audio", Some(p.as_path()), None),
            Attachment::Clipboard { name, bytes } => (
                "clipboard",
                Some(std::path::Path::new(name)),
                Some(bytes.as_ref()),
            ),
        };
        let path = path.map(|p| p.to_string_lossy());
        let values = params![key, position as i64, kind, path, png, message];
        insert.execute(&values[..parameter_count])?;
    }
    Ok(())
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

struct Snapshot {
    key: String,
    previous: Option<String>,
    body: String,
    references: Marks,
    quotes: Vec<String>,
    files: Option<Vec<Attachment>>,
    queue: Option<Vec<Queued>>,
    paused: bool,
}
impl Snapshot {
    fn write(&self, db: &Connection) -> rusqlite::Result<()> {
        if let Some(old) = &self.previous {
            db.execute("DELETE FROM drafts WHERE scope=?1", [old])?;
        }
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
            db.execute("DELETE FROM attachments WHERE scope=?1", [&self.key])?;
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

fn encode_error(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

fn decode<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<T> {
    serde_json::from_str(row.get_ref(column)?.as_str()?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

enum Update {
    Save(Snapshot),
    Remove(String, Option<String>),
    Clear,
}
impl Update {
    fn write(&self, db: &mut Connection) -> rusqlite::Result<()> {
        let tx = db.transaction()?;
        match self {
            Self::Save(snapshot) => snapshot.write(&tx)?,
            Self::Remove(key, old) => {
                tx.execute(
                    "DELETE FROM drafts WHERE scope IN (?1, ?2)",
                    params![key, old],
                )?;
            }
            Self::Clear => {
                tx.execute("DELETE FROM drafts", [])?;
            }
        }
        tx.commit()
    }
}

pub struct Store {
    reader: Connection,
    unloaded: HashSet<String>,
    updates: Sender<Update>,
    errors: Receiver<String>,
    worker: thread::JoinHandle<()>,
    due: Option<f64>,
}
impl Store {
    fn open(path: &Path, wake: Waker) -> rusqlite::Result<Self> {
        let mut writer = Connection::open(path)?;
        writer.execute_batch(
            "PRAGMA journal_mode=WAL;
            PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS drafts(scope TEXT PRIMARY KEY, body TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS draft_references(
                scope TEXT NOT NULL REFERENCES drafts(scope) ON DELETE CASCADE,
                start INTEGER NOT NULL, end INTEGER NOT NULL, reference TEXT NOT NULL,
                PRIMARY KEY(scope,start));
            CREATE TABLE IF NOT EXISTS attachments(
                scope TEXT NOT NULL REFERENCES drafts(scope) ON DELETE CASCADE,
                position INTEGER NOT NULL, kind TEXT NOT NULL, path TEXT, png BLOB,
                PRIMARY KEY(scope,position));
            CREATE TABLE IF NOT EXISTS queued_messages(
                scope TEXT NOT NULL REFERENCES drafts(scope) ON DELETE CASCADE,
                message_id INTEGER NOT NULL, position INTEGER NOT NULL,
                body TEXT NOT NULL, marks TEXT NOT NULL, options TEXT NOT NULL,
                steer INTEGER NOT NULL, paused INTEGER NOT NULL,
                PRIMARY KEY(scope,message_id));
            CREATE INDEX IF NOT EXISTS queued_order ON queued_messages(scope,position);
            CREATE TABLE IF NOT EXISTS queued_attachments(
                scope TEXT NOT NULL, message_id INTEGER NOT NULL, position INTEGER NOT NULL,
                kind TEXT NOT NULL, path TEXT, png BLOB,
                PRIMARY KEY(scope,message_id,position),
                FOREIGN KEY(scope,message_id) REFERENCES queued_messages(scope,message_id) ON DELETE CASCADE);",
        )?;
        let migration =
            writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for table in ["drafts", "queued_messages"] {
            let exists: bool = migration.query_row(
                "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name='quotes')",
                [table],
                |r| r.get(0),
            )?;
            if !exists {
                migration.execute(
                    &format!("ALTER TABLE {table} ADD COLUMN quotes TEXT NOT NULL DEFAULT '[]'"),
                    [],
                )?;
            }
        }
        migration.commit()?;
        let reader = Connection::open(path)?;
        let unloaded = reader
            .prepare("SELECT scope FROM drafts")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let (updates, rx) = mpsc::channel::<Update>();
        let (report, errors) = mpsc::channel();
        let worker = thread::spawn(move || {
            for update in rx {
                if let Err(e) = update.write(&mut writer) {
                    if report.send(format!("草稿保存失败，{e}")).is_err() {
                        break;
                    }
                    wake();
                }
            }
        });
        Ok(Self {
            reader,
            unloaded,
            updates,
            errors,
            worker,
            due: None,
        })
    }
    fn read(&mut self, key: &str) -> rusqlite::Result<(Draft, VecDeque<Outgoing>)> {
        let tx = self.reader.transaction()?;
        let (body, quotes) = tx.query_row(
            "SELECT body,quotes FROM drafts WHERE scope=?1",
            [key],
            |r| Ok((r.get(0)?, decode(r, 1)?)),
        )?;
        let marks = tx
            .prepare(
                "SELECT start,end,reference FROM draft_references WHERE scope=?1 ORDER BY start",
            )?
            .query_map([key], |r| {
                let offset = |column| {
                    let value = r.get::<_, i64>(column)?;
                    usize::try_from(value)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
                };
                Ok((offset(0)?..offset(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let text = restore_text(body, marks)?;
        let files = tx
            .prepare("SELECT kind,path,png FROM attachments WHERE scope=?1 ORDER BY position")?
            .query_map([key], attachment)?
            .collect::<rusqlite::Result<_>>()?;
        let mut queue = VecDeque::new();
        {
            let mut messages = tx.prepare(
                "SELECT message_id,body,marks,options,steer,quotes FROM queued_messages WHERE scope=?1 ORDER BY position"
            )?;
            let mut attachments = tx.prepare(
                "SELECT kind,path,png FROM queued_attachments WHERE scope=?1 AND message_id=?2 ORDER BY position"
            )?;
            let mut rows = messages.query([key])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let text = restore_text(row.get(1)?, decode(row, 2)?)?;
                let files = attachments
                    .query_map(params![key, id], attachment)?
                    .collect::<rusqlite::Result<_>>()?;
                queue.push_back(Outgoing {
                    id: u64::try_from(id)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, id))?,
                    draft: Draft {
                        text,
                        files,
                        quotes: decode(row, 5)?,
                    },
                    options: decode(row, 3)?,
                    mode: if row.get(4)? {
                        crate::chat::SendMode::Steer
                    } else {
                        crate::chat::SendMode::Queue
                    },
                });
            }
        }
        tx.commit()?;
        self.unloaded.remove(key);
        Ok((
            Draft {
                text,
                files,
                quotes,
            },
            queue,
        ))
    }
    fn send(&self, update: Update) -> Result<(), String> {
        self.updates
            .send(update)
            .map_err(|_| "无法写入草稿，存储已关闭".to_owned())
    }
    fn finish(self) -> Result<(), String> {
        drop(self.updates);
        self.worker
            .join()
            .map_err(|_| "草稿写入线程异常退出".to_owned())?;
        self.errors.into_iter().next().map_or(Ok(()), Err)
    }
}
impl State {
    pub fn open_drafts(&mut self, waker: Waker) -> Result<(), Box<dyn std::error::Error>> {
        let file = Appearance::file()?.with_file_name("drafts.sqlite3");
        fs::create_dir_all(file.parent().unwrap())?;
        let store = Store::open(&file, waker)?;
        for scope in &store.unloaded {
            if let Some(path) = scope.strip_prefix("project:") {
                let path = PathBuf::from(path);
                self.sessions
                    .workspace(path, crate::chat::WorkspaceKind::Project);
            }
        }
        self.drafts = Some(store);
        self.load_draft(self.sessions.active)?;
        Ok(())
    }
    pub fn load_draft(&mut self, id: ChatId) -> rusqlite::Result<()> {
        let c = &mut self.sessions[id];
        if let Some(store) = &mut self.drafts
            && store.unloaded.contains(&c.scope())
        {
            let (draft, queue) = store.read(&c.scope())?;
            c.input.draft = draft;
            if !queue.is_empty() {
                c.outbox.next_message = queue.iter().map(|m| m.id).max().unwrap();
                c.outbox.queue = queue;
                c.outbox.state.pause();
            }
        }
        Ok(())
    }
    pub fn has_draft(&self, c: &Chat) -> bool {
        !c.saved_draft().empty()
            || !c.outbox.queue.is_empty()
            || self.drafts.as_ref().is_some_and(|store| {
                !store.unloaded.is_empty() && store.unloaded.contains(&c.scope())
            })
    }
    pub fn draft_edited(&mut self, tx: &mut Tx) {
        crate::sidebar::draft_edited(self);
        if self.current().input.history_edit.is_none()
            && self.current().outbox.editing.is_none()
            && let Some(store) = &mut self.drafts
        {
            store.due = Some(tx.clock() + 0.26);
            tx.wake_after(Duration::from_millis(260));
        }
    }
    pub fn poll_drafts(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(store) = &self.drafts else {
            return false;
        };
        if let Ok(err) = store.errors.try_recv() {
            self.notices.report(err);
            return true;
        }
        if let Some(due) = store.due {
            if due > now {
                tx.wake_after(Duration::from_secs_f64(due - now));
            } else {
                self.flush_draft();
            }
        }
        false
    }
    pub fn flush_draft(&mut self) {
        if self
            .drafts
            .as_ref()
            .is_some_and(|store| store.due.is_some())
        {
            self.write_draft(self.sessions.active, false, None);
        }
    }
    pub fn save_draft(&mut self, id: ChatId) {
        if self.sessions[id].meta.thread.is_none() {
            self.nav.invalidate();
        }
        self.write_draft(id, true, None);
    }
    fn write_draft(&mut self, id: ChatId, full: bool, previous: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        if id == self.sessions.active {
            store.due = None;
        }
        let c = &self.sessions[id];
        let key = c.scope();
        if store.unloaded.contains(&key) {
            return;
        }
        let draft = c.saved_draft();
        let update = if draft.empty()
            && c.outbox.queue.is_empty()
            && c.outbox.delivery.unsaved().is_none()
        {
            Update::Remove(key, previous)
        } else {
            Update::Save(Snapshot {
                key,
                previous,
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
        };
        if let Err(error) = store.send(update) {
            self.notices.report(error);
        }
    }
    pub fn remove_drafts(&mut self, id: ChatId) {
        self.nav.invalidate();
        let active = id == self.sessions.active;
        let c = &mut self.sessions[id];
        c.clear_pending();
        if let Some(store) = &mut self.drafts {
            if active {
                store.due = None;
            }
            let key = c.scope();
            store.unloaded.remove(&key);
            if let Err(error) = store.send(Update::Remove(key, None)) {
                self.notices.report(error);
            }
        }
    }
    pub fn clear_drafts(&mut self) {
        self.nav.invalidate();
        for c in self.sessions.iter_mut() {
            c.clear_pending();
        }
        if let Some(store) = &mut self.drafts {
            store.unloaded.clear();
            store.due = None;
            if let Err(error) = store.send(Update::Clear) {
                self.notices.report(error);
            }
        }
    }
    pub fn migrate_thread_draft(&mut self, id: ChatId, thread: String) {
        self.nav.invalidate();
        let previous = self.sessions[id].scope();
        self.sessions[id].meta.thread = Some(thread);
        self.write_draft(id, true, Some(previous));
    }
    pub fn close_drafts(&mut self) {
        self.flush_draft();
        if let Some(store) = self.drafts.take()
            && let Err(err) = store.finish()
        {
            self.notices.report(err);
        }
    }
}

#[test]
fn independent_drafts_follow_new_threads_and_restore_attachments() {
    use std::sync::Arc;
    let file = std::env::temp_dir().join(format!("ciel-{}-drafts.sqlite3", std::process::id()));
    let open = || Store::open(&file, Arc::new(|| {})).unwrap();
    let mut s = State::new();
    s.drafts = Some(open());
    let mut tx = Tx::default();
    s.new_chat(&mut tx);
    let global = s.sessions.active;
    s.sessions[global].input.draft.text.insert("loose");
    s.draft_edited(&mut tx);
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    let project = s.sessions.active;
    s.sessions[project].input.draft.files = vec![
        Attachment::screenshot(vec![1, 2, 3].into()),
        Attachment::Audio("a.wav".into()),
        Attachment::File("manual.md".into()),
    ];
    s.sessions[project]
        .input
        .draft
        .quotes
        .push("一段引用".into());
    s.sessions[project].outbox.queue.push_back(Outgoing {
        id: 1,
        draft: Draft {
            quotes: vec!["排队引用".into()],
            ..Default::default()
        },
        options: Options::default(),
        mode: crate::chat::SendMode::Queue,
    });
    s.save_draft(project);
    let edit = &mut s.sessions[project].input.draft.text;
    edit.insert("检查 ");
    let end = edit.focus;
    crate::references::Reference::file(Path::new("src/中文 文件.rs")).insert(edit, end..end);
    s.draft_edited(&mut tx);
    s.new_chat(&mut tx);
    assert_eq!(s.sessions.active, global);
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    assert_eq!(s.sessions.active, project);
    s.bind_thread(project, "abc".into());
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    let new = s.sessions.active;
    s.sessions[new].input.draft.text.insert("next");
    s.draft_edited(&mut tx);
    s.close_drafts();
    let mut db = open();
    assert_eq!(db.read("loose").unwrap().0.text.text, "loose");
    assert_eq!(db.read("project:work").unwrap().0.text.text, "next");
    let (restored, queue) = db.read("thread:abc").unwrap();
    assert_eq!(restored.quotes, ["一段引用"]);
    assert_eq!(queue[0].draft.quotes, ["排队引用"]);
    assert_eq!(restored.text.text, "检查 @中文 文件.rs");
    let (range, id) = restored.text.pills().next().unwrap();
    assert_eq!(&restored.text.text[range], "@中文 文件.rs");
    assert_eq!(crate::references::copy(id).unwrap(), "@src/中文 文件.rs");
    assert!(
        matches!(&restored.files[0],Attachment::Clipboard{bytes:b,name} if **b==[1,2,3] && name.starts_with("剪贴板图片-"))
    );
    assert_eq!(restored.files[1].name(), "a.wav");
    assert_eq!(restored.files[2].name(), "manual.md");
    db.finish().unwrap();
    fs::remove_file(file).unwrap();
}
