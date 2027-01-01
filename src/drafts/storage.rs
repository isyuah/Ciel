use super::*;
use crate::{chat::WorkspaceKind, sidebar::TaskPreferences};
use rusqlite::OptionalExtension;

pub(super) fn fresh_scope() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("无法生成本地会话 ID");
    format!("draft:{:032x}", u128::from_be_bytes(bytes))
}

pub(super) struct LocalSession {
    pub scope: String,
    pub project: PathBuf,
    pub loose: bool,
}

impl LocalSession {
    pub fn capture(c: &Chat) -> Self {
        Self {
            scope: c.scope(),
            project: c.workspace.project.clone(),
            loose: c.workspace.loose,
        }
    }

    pub fn write(&self, db: &Connection) -> rusqlite::Result<()> {
        db.execute(
            "INSERT INTO local_sessions(scope,project,loose) VALUES(?1,?2,?3)
            ON CONFLICT(scope) DO UPDATE SET project=excluded.project, loose=excluded.loose
            WHERE project<>excluded.project OR loose<>excluded.loose",
            params![self.scope, self.project.to_string_lossy(), self.loose],
        )?;
        Ok(())
    }
}

pub(super) fn write_tasks(db: &Connection, tasks: &TaskPreferences) -> rusqlite::Result<()> {
    let data = serde_json::to_vec(tasks).map_err(codec::encode_error)?;
    db.execute(
        "INSERT INTO task_sidebar(id,body) VALUES(1,?1)
        ON CONFLICT(id) DO UPDATE SET body=excluded.body",
        [data],
    )?;
    Ok(())
}

pub(super) fn initialize(db: &Connection, file: &Path) -> anyhow::Result<TaskPreferences> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS local_sessions(
        scope TEXT PRIMARY KEY, project TEXT NOT NULL, loose INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS task_sidebar(id INTEGER PRIMARY KEY CHECK(id=1), body BLOB NOT NULL);")?;
    if let Some(data) = db
        .query_row("SELECT body FROM task_sidebar WHERE id=1", [], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .optional()?
    {
        return Ok(TaskPreferences::decode(&data)?);
    }
    // The singleton row is the migration marker. Import the old file and rekey all
    // child tables before the same transaction commits, including workspace-only slots.
    let mut tasks = match fs::read(file.with_file_name("task-sidebar.json")) {
        Ok(data) => TaskPreferences::decode(&data)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => TaskPreferences::default(),
        Err(e) => return Err(e.into()),
    };
    let mut scopes = db
        .prepare("SELECT scope FROM drafts UNION SELECT scope FROM workspaces")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    scopes.extend(tasks.scopes().map(str::to_owned));
    for old in scopes {
        let project = if old == "loose" {
            std::env::home_dir().ok_or_else(|| anyhow::anyhow!("无法读取主目录"))?
        } else if let Some(path) = old.strip_prefix("project:") {
            PathBuf::from(path)
        } else {
            continue;
        };
        let local = LocalSession {
            scope: fresh_scope(),
            project,
            loose: old == "loose",
        };
        local.write(db)?;
        rekey(db, &old, &local.scope)?;
        tasks.remap(&old, &local.scope);
    }
    write_tasks(db, &tasks)?;
    Ok(tasks)
}

pub(super) fn rekey(db: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA defer_foreign_keys=ON;")?;
    for table in [
        "drafts",
        "draft_references",
        "attachments",
        "queued_messages",
        "queued_attachments",
        "workspaces",
    ] {
        db.prepare_cached(&format!("UPDATE {table} SET scope=?1 WHERE scope=?2"))?
            .execute(params![new, old])?;
    }
    db.execute("DELETE FROM local_sessions WHERE scope=?1", [old])?;
    Ok(())
}

pub(super) fn restore(db: &Connection, tasks: &TaskPreferences) -> rusqlite::Result<Vec<Chat>> {
    let mut statement = db.prepare("SELECT l.scope, l.project, l.loose, d.scope IS NOT NULL,
        w.scope IS NOT NULL, substr(d.body, 1, 160),
        (SELECT path FROM attachments a WHERE a.scope=l.scope ORDER BY position LIMIT 1),
        (SELECT substr(body,1,160) FROM queued_messages q WHERE q.scope=l.scope ORDER BY position LIMIT 1),
        CASE WHEN json_valid(d.quotes) THEN substr(json_extract(d.quotes, '$[0]'),1,160) END
        FROM local_sessions l LEFT JOIN drafts d ON d.scope=l.scope LEFT JOIN workspaces w ON w.scope=l.scope ORDER BY l.rowid")?;
    let mut rows = statement.query([])?;
    let mut chats = Vec::new();
    let mut unused = Vec::new();
    while let Some(row) = rows.next()? {
        let scope: String = row.get(0)?;
        let project: String = row.get(1)?;
        let loose = row.get(2)?;
        let has_draft: bool = row.get(3)?;
        let workspace: bool = row.get(4)?;
        if !has_draft && !workspace && !tasks.contains(&scope) {
            unused.push(scope);
            continue;
        }
        let mut chat = Chat::new(project.into(), WorkspaceKind::from_loose(loose));
        chat.local_id = std::cell::OnceCell::from(scope);
        let body: Option<String> = row.get(5)?;
        let path: Option<String> = row.get(6)?;
        let queued: Option<String> = row.get(7)?;
        let quote: Option<String> = row.get(8)?;
        chat.meta.preview = body
            .filter(|text| !text.trim().is_empty())
            .or(quote)
            .or_else(|| {
                path.and_then(|path| {
                    Path::new(&path)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
            })
            .or(queued)
            .unwrap_or_default();
        chats.push(chat);
    }
    for key in unused {
        db.execute("DELETE FROM local_sessions WHERE scope=?1", [key])?;
    }
    Ok(chats)
}
