use super::*;

use super::codec::{attachment, decode, restore_text};

struct Batch {
    updates: Vec<Update>,
    committed: Option<Sender<()>>,
}

pub struct Store {
    reader: Connection,
    pub(crate) directories: HashMap<String, PathBuf>,
    pub(super) unloaded: HashMap<String, Pending>,
    pub(super) unloaded_workspaces: HashSet<String>,
    updates: Sender<Batch>,
    pending_binds: HashMap<String, Receiver<()>>,
    pub(super) errors: Receiver<String>,
    worker: thread::JoinHandle<()>,
    pub(super) due: Option<f64>,
    pub(super) tasks_due: Option<f64>,
}
type Opened = (Store, crate::sidebar::TaskPreferences, Vec<Chat>);
fn open_writer(
    path: &Path,
) -> anyhow::Result<(Connection, crate::sidebar::TaskPreferences, Vec<Chat>)> {
    let mut writer = Connection::open(path)?;
    writer.execute_batch(
            "PRAGMA journal_mode=WAL;
            PRAGMA foreign_keys=ON;
            PRAGMA cache_size=-512;
            PRAGMA journal_size_limit=1048576;
            PRAGMA auto_vacuum=INCREMENTAL;
            CREATE TABLE IF NOT EXISTS drafts(scope TEXT PRIMARY KEY, body TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS workspaces(scope TEXT PRIMARY KEY, body TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS thread_directories(thread TEXT PRIMARY KEY, cwd TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS turn_directories(
                thread TEXT NOT NULL REFERENCES thread_directories(thread) ON DELETE CASCADE,
                turn TEXT NOT NULL, cwd TEXT NOT NULL, PRIMARY KEY(thread,turn)) WITHOUT ROWID;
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
    let migration = writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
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
    for table in ["attachments", "queued_attachments"] {
        let exists: bool = migration.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name='drawing')",
            [table],
            |r| r.get(0),
        )?;
        if !exists {
            migration.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN drawing TEXT;
                 ALTER TABLE {table} ADD COLUMN original BLOB;"
            ))?;
        }
    }
    let mut tasks = storage::initialize(&migration, path)?;
    if tasks.initialize_history() {
        storage::write_tasks(&migration, &tasks)?;
    }
    let locals = storage::restore(&migration, &tasks)?;
    migration.commit()?;
    Ok((writer, tasks, locals))
}
impl Store {
    pub(super) fn open(path: &Path, wake: Waker) -> anyhow::Result<Opened> {
        let (mut writer, tasks, locals) = open_writer(path)?;
        let reader = Connection::open(path)?;
        if let Err(error) = reader.execute_batch("PRAGMA cache_size=-512;") {
            tracing::warn!(%error, "设置草稿读取缓存上限失败");
        }
        // A queue owns a drafts row even if the composer is empty. Keep the index
        // small and defer loading queued messages and attachments until selection.
        let unloaded = reader
            .prepare(
                "SELECT d.scope, coalesce(q.total, 0),
                        d.quotes <> '[]' OR EXISTS (SELECT 1 FROM attachments WHERE scope=d.scope),
                        CASE WHEN q.total IS NOT NULL THEN d.body END
                 FROM drafts d LEFT JOIN (
                     SELECT scope, count(*) AS total FROM queued_messages GROUP BY scope
                 ) q ON d.scope=q.scope",
            )?
            .query_map([], |r| {
                let total = r.get::<_, i64>(1)?;
                let queued = usize::try_from(total)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, total))?;
                let draft = queued == 0
                    || r.get::<_, bool>(2)?
                    || !r.get::<_, String>(3)?.trim().is_empty();
                Ok((
                    r.get(0)?,
                    Pending {
                        drafts: usize::from(draft),
                        queued,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let unloaded_workspaces = reader
            .prepare("SELECT scope FROM workspaces")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let directories = reader
            .prepare("SELECT thread,cwd FROM thread_directories")?
            .query_map([], |r| {
                Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let (updates, rx) = mpsc::channel::<Batch>();
        let (report, errors) = mpsc::channel();
        let worker = thread::spawn(move || {
            while let Ok(batch) = rx.recv() {
                if let Err(error) = snapshot::write(&mut writer, &batch.updates) {
                    if matches!(batch.updates.as_slice(), [Update::Trim]) {
                        tracing::warn!(stage = "draft_trim", code = ?error.sqlite_error_code(), "草稿数据库维护失败");
                        continue;
                    }
                    // No later snapshot may overtake a rolled-back bind or deletion.
                    tracing::error!(stage = "draft_transaction", code = ?error.sqlite_error_code(), "本地会话事务写入失败");
                    drop(rx);
                    let _ = report.send(format!(
                        "本地会话保存失败，写入已暂停，请检查存储并重启 Ciel。{error}"
                    ));
                    wake();
                    break;
                }
                if let Some(committed) = batch.committed {
                    let _ = committed.send(());
                }
            }
        });
        Ok((
            Self {
                reader,
                directories,
                unloaded,
                unloaded_workspaces,
                updates,
                pending_binds: HashMap::new(),
                errors,
                worker,
                due: None,
                tasks_due: None,
            },
            tasks,
            locals,
        ))
    }
    pub(super) fn turn_directories(
        &self,
        thread: &str,
    ) -> rusqlite::Result<HashMap<String, PathBuf>> {
        self.reader
            .prepare_cached("SELECT turn,cwd FROM turn_directories WHERE thread=?1")?
            .query_map([thread], |r| {
                Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))
            })?
            .collect()
    }

    // The RPC state machine can only publish a new cwd after the local commit succeeds.
    pub(crate) fn save_directory(
        &mut self,
        thread: &str,
        cwd: &Path,
        previous: &Path,
        turns: &[String],
    ) -> rusqlite::Result<()> {
        let tx = self.reader.transaction()?;
        tx.execute(
            "INSERT INTO thread_directories(thread,cwd) VALUES (?1,?2)
             ON CONFLICT(thread) DO UPDATE SET cwd=excluded.cwd",
            params![thread,cwd.to_string_lossy()],
        )?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO turn_directories(thread,turn,cwd) VALUES (?1,?2,?3)",
            )?;
            for turn in turns {
                insert.execute(params![thread, turn, previous.to_string_lossy()])?;
            }
        }
        tx.commit()?;
        self.directories.insert(thread.to_owned(), cwd.to_owned());
        Ok(())
    }

    pub(super) fn read(&mut self, key: &str) -> rusqlite::Result<(Draft, VecDeque<Outgoing>)> {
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
            .prepare("SELECT kind,path,png,drawing,original FROM attachments WHERE scope=?1 ORDER BY position")?
            .query_map([key], attachment)?
            .collect::<rusqlite::Result<_>>()?;
        let mut queue = VecDeque::new();
        {
            let mut messages = tx.prepare(
                "SELECT message_id,body,marks,options,steer,quotes FROM queued_messages WHERE scope=?1 ORDER BY position"
            )?;
            let mut attachments = tx.prepare(
                "SELECT kind,path,png,drawing,original FROM queued_attachments WHERE scope=?1 AND message_id=?2 ORDER BY position"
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
    pub(crate) fn pending_threads(&self) -> impl Iterator<Item = (&str, Pending)> {
        self.unloaded
            .iter()
            .filter_map(|(scope, &pending)| scope.strip_prefix("thread:").map(|id| (id, pending)))
    }
    pub(super) fn read_workspace(&self, key: &str) -> rusqlite::Result<String> {
        self.reader
            .query_row("SELECT body FROM workspaces WHERE scope=?1", [key], |row| {
                row.get(0)
            })
    }
    pub(super) fn wait_for_bind(&mut self, key: &str) -> anyhow::Result<()> {
        if let Some(committed) = self.pending_binds.remove(key) {
            committed
                .recv()
                .map_err(|_| anyhow::anyhow!("本地会话绑定写入失败"))?;
        }
        Ok(())
    }
    pub(super) fn send(&mut self, updates: Vec<Update>) -> Result<(), String> {
        // Only an unopened draft needs to read the new key back from the writer.
        let committed = if let Some(Update::Bind(_, key)) = updates.first()
            && (self.unloaded.contains_key(key) || self.unloaded_workspaces.contains(key))
        {
            let (done, wait) = mpsc::channel();
            self.pending_binds.insert(key.clone(), wait);
            Some(done)
        } else {
            None
        };
        self.updates
            .send(Batch { updates, committed })
            .map_err(|_| "本地会话存储已关闭，请检查运行日志后重启 Ciel".to_owned())
    }
    pub(super) fn trim(&self) {
        if let Err(error) = self.reader.execute_batch("PRAGMA shrink_memory;") {
            tracing::warn!(%error, "释放草稿读取缓存失败");
        }
        let batch = Batch {
            updates: vec![Update::Trim],
            committed: None,
        };
        if self.updates.send(batch).is_err() {
            tracing::warn!("草稿写入线程已关闭，无法执行存储维护");
        }
    }
    pub(super) fn finish(self) -> Result<(), String> {
        drop(self.updates);
        self.worker
            .join()
            .map_err(|_| "草稿写入线程异常退出".to_owned())?;
        self.errors.into_iter().next().map_or(Ok(()), Err)
    }
}
