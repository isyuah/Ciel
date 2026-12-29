use crate::{
    State,
    attachments::Attachment,
    chat::{Chat, Draft},
    wallpaper::Appearance,
};
use rune::{Mark, MarkRange, TextEdit, Tx, Waker};
use rusqlite::{Connection, params};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

impl Chat {
    fn scope(&self) -> String {
        if let Some(thread) = &self.thread {
            format!("thread:{thread}")
        } else if self.loose {
            "loose".into()
        } else {
            format!("project:{}", self.project.display())
        }
    }
}

struct Update {
    key: String,
    previous: Option<String>,
    body: String,
    references: Vec<(std::ops::Range<usize>, String)>,
    files: Option<Vec<Attachment>>,
    empty: bool,
}
impl Update {
    fn write(&self, db: &mut Connection) -> rusqlite::Result<()> {
        let tx = db.transaction()?;
        if let Some(old) = &self.previous {
            tx.execute("DELETE FROM drafts WHERE scope=?1", [old])?;
        }
        if self.empty {
            tx.execute("DELETE FROM drafts WHERE scope=?1", [&self.key])?;
        } else {
            tx.execute("INSERT INTO drafts(scope,body) VALUES(?1,?2) ON CONFLICT(scope) DO UPDATE SET body=excluded.body",params![self.key,self.body])?;
            tx.execute("DELETE FROM draft_references WHERE scope=?1", [&self.key])?;
            if !self.references.is_empty() {
                let mut insert = tx.prepare_cached(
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
            }
            if let Some(files) = &self.files {
                tx.execute("DELETE FROM attachments WHERE scope=?1", [&self.key])?;
                let mut insert = tx.prepare_cached(
                    "INSERT INTO attachments(scope,position,kind,path,png) VALUES(?1,?2,?3,?4,?5)",
                )?;
                for (position, file) in files.iter().enumerate() {
                    let (kind, path, png) = match file {
                        Attachment::File(p) => ("file", Some(p), None),
                        Attachment::Image(p) => ("image", Some(p), None),
                        Attachment::Audio(p) => ("audio", Some(p), None),
                        Attachment::Clipboard(bytes) => ("clipboard", None, Some(bytes.as_ref())),
                    };
                    insert.execute(params![
                        self.key,
                        position as i64,
                        kind,
                        path.map(|p| p.to_string_lossy()),
                        png
                    ])?;
                }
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
                PRIMARY KEY(scope,position));",
        )?;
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
    fn read(&mut self, key: &str) -> rusqlite::Result<Draft> {
        let tx = self.reader.transaction()?;
        let body: String = tx.query_row("SELECT body FROM drafts WHERE scope=?1", [key], |r| {
            r.get(0)
        })?;
        let mut marks = Vec::new();
        let mut last_end = 0;
        for row in tx
            .prepare(
                "SELECT start,end,reference FROM draft_references WHERE scope=?1 ORDER BY start",
            )?
            .query_map([key], |r| {
                let offset = |column| {
                    let value = r.get::<_, i64>(column)?;
                    usize::try_from(value)
                        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
                };
                Ok((offset(0)?..offset(1)?, r.get::<_, String>(2)?))
            })?
        {
            let (range, id) = row?;
            if range.start < last_end
                || range.is_empty()
                || body.get(range.clone()).is_none()
                || crate::references::Reference::decode(&id).is_none()
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            last_end = range.end;
            marks.push(MarkRange::new(range, Mark::Pill(id)));
        }
        let mut text = TextEdit::new(body);
        text.set_marks(marks);
        let files = tx
            .prepare("SELECT kind,path,png FROM attachments WHERE scope=?1 ORDER BY position")?
            .query_map([key], |row| {
                let path = || row.get::<_, String>(1).map(PathBuf::from);
                Ok(match row.get::<_, String>(0)?.as_str() {
                    "file" => Attachment::File(path()?),
                    "image" => Attachment::Image(path()?),
                    "audio" => Attachment::Audio(path()?),
                    "clipboard" => Attachment::Clipboard(row.get::<_, Vec<u8>>(2)?.into()),
                    _ => return Err(rusqlite::Error::InvalidQuery),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        tx.commit()?;
        self.unloaded.remove(key);
        Ok(Draft { text, files })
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
                if !self.chats.iter().any(|c| !c.loose && c.project == path) {
                    self.chats.push(Chat::new(path, false));
                }
            }
        }
        self.drafts = Some(store);
        self.load_draft(self.active)?;
        Ok(())
    }
    pub fn load_draft(&mut self, id: usize) -> rusqlite::Result<()> {
        let c = &mut self.chats[id];
        if let Some(store) = &mut self.drafts
            && store.unloaded.contains(&c.scope())
        {
            c.draft = store.read(&c.scope())?;
        }
        Ok(())
    }
    pub fn has_draft(&self, c: &Chat) -> bool {
        !c.saved_draft().empty()
            || self.drafts.as_ref().is_some_and(|store| {
                !store.unloaded.is_empty() && store.unloaded.contains(&c.scope())
            })
    }
    pub fn draft_edited(&mut self, tx: &mut Tx) {
        if self.current().editing.is_none()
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
            self.error = Some(err);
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
            self.write_draft(self.active, false, None);
        }
    }
    pub fn save_draft(&mut self, id: usize) {
        self.write_draft(id, true, None);
    }
    fn write_draft(&mut self, id: usize, attachments: bool, previous: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        if id == self.active {
            store.due = None;
        }
        let c = &self.chats[id];
        let draft = c.saved_draft();
        let update = Update {
            key: c.scope(),
            previous,
            body: draft.text.text.clone(),
            references: draft
                .text
                .pills()
                .map(|(range, id)| (range, id.to_owned()))
                .collect(),
            files: attachments.then(|| draft.files.clone()),
            empty: draft.empty(),
        };
        if store.updates.send(update).is_err() {
            self.error = Some("无法写入草稿，存储已关闭".into());
        }
    }
    pub fn assign_thread(&mut self, id: usize, thread: String) {
        let previous = self.chats[id].scope();
        self.chats[id].thread = Some(thread);
        self.write_draft(id, true, Some(previous));
    }
    pub fn close_drafts(&mut self) {
        self.flush_draft();
        if let Some(store) = self.drafts.take()
            && let Err(err) = store.finish()
        {
            self.error = Some(err);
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
    let global = s.active;
    s.chats[global].draft.text.insert("loose");
    s.draft_edited(&mut tx);
    s.new_in("work".into(), false, &mut tx);
    let project = s.active;
    s.chats[project].draft.files = vec![
        Attachment::Clipboard(vec![1, 2, 3].into()),
        Attachment::Audio("a.wav".into()),
        Attachment::File("manual.md".into()),
    ];
    s.save_draft(project);
    let edit = &mut s.chats[project].draft.text;
    edit.insert("检查 ");
    let end = edit.focus;
    crate::references::Reference::file(Path::new("src/中文 文件.rs")).insert(edit, end..end);
    s.draft_edited(&mut tx);
    s.new_chat(&mut tx);
    assert_eq!(s.active, global);
    s.new_in("work".into(), false, &mut tx);
    assert_eq!(s.active, project);
    s.assign_thread(project, "abc".into());
    s.new_in("work".into(), false, &mut tx);
    let new = s.active;
    s.chats[new].draft.text.insert("next");
    s.draft_edited(&mut tx);
    s.close_drafts();
    let mut db = open();
    assert_eq!(db.read("loose").unwrap().text.text, "loose");
    assert_eq!(db.read("project:work").unwrap().text.text, "next");
    let restored = db.read("thread:abc").unwrap();
    assert_eq!(restored.text.text, "检查 @中文 文件.rs");
    let (range, id) = restored.text.pills().next().unwrap();
    assert_eq!(&restored.text.text[range], "@中文 文件.rs");
    assert_eq!(crate::references::copy(id).unwrap(), "@src/中文 文件.rs");
    assert!(matches!(&restored.files[0],Attachment::Clipboard(b) if **b==[1,2,3]));
    assert_eq!(restored.files[1].name(), "a.wav");
    assert_eq!(restored.files[2].name(), "manual.md");
    db.finish().unwrap();
    fs::remove_file(file).unwrap();
}
