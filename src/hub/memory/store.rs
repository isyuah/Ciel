use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::{Path, PathBuf};

pub(super) const PAGE: usize = 25;
#[derive(Clone)]
pub(super) struct Record {
    pub path: PathBuf,
    pub version: &'static str,
    pub thread: String,
    pub generated: i64,
    pub title: String,
    pub raw: String,
    pub summary: String,
}
#[derive(Default)]
pub(super) struct Page {
    pub records: Vec<Record>,
    pub mode: Option<String>,
    pub next: bool,
}

fn read(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
}

pub(super) fn load(
    root: &Path,
    thread: Option<&str>,
    query: &str,
    offset: usize,
) -> anyhow::Result<Page> {
    let mut page = Page::default();
    let state = root.join("state_5.sqlite");
    if let Some(thread) = thread
        && state.try_exists()?
    {
        page.mode = read(&state)?
            .query_row(
                "SELECT memory_mode FROM threads WHERE id=?1",
                [thread],
                |row| row.get(0),
            )
            .optional()?;
    }
    let mut sources = vec![];
    for (version, file) in [("V2", "memories_v2_1.sqlite"), ("V1", "memories_1.sqlite")] {
        let path = root.join(file);
        if path.try_exists()? {
            sources.push((version, path));
        }
    }
    let Some((_, primary)) = sources.first() else {
        return Ok(page);
    };
    let db = read(primary)?;
    let union = if let Some((_, secondary)) = sources.get(1) {
        let uri = rune_url::Url::from_file_path(secondary)
            .map_err(|_| anyhow::anyhow!("记忆数据库路径无效"))?;
        db.execute(
            "ATTACH DATABASE ?1 AS secondary",
            [format!("{uri}?mode=ro")],
        )?;
        "UNION ALL SELECT 1,thread_id,generated_at,rollout_slug,raw_memory,rollout_summary FROM secondary.stage1_outputs"
    } else {
        ""
    };
    let mut stmt=db.prepare(&format!("SELECT source,thread_id,generated_at,coalesce(rollout_slug,''),raw_memory,rollout_summary FROM (
            SELECT 0 AS source,thread_id,generated_at,rollout_slug,raw_memory,rollout_summary FROM main.stage1_outputs
            {union})
            WHERE ?1='' OR instr(lower(thread_id),lower(?1)) OR instr(lower(rollout_slug),lower(?1))
            OR instr(lower(raw_memory),lower(?1)) OR instr(lower(rollout_summary),lower(?1))
            ORDER BY generated_at DESC,thread_id,source LIMIT ?2 OFFSET ?3"))?;
    let records = stmt.query_map(
        params![query, (PAGE + 1) as i64, i64::try_from(offset)?],
        |row| {
            let (version, path) = &sources[row.get::<_, u8>(0)? as usize];
            Ok(Record {
                path: path.clone(),
                version,
                thread: row.get(1)?,
                generated: row.get(2)?,
                title: row.get(3)?,
                raw: row.get(4)?,
                summary: row.get(5)?,
            })
        },
    )?;
    page.records = records.collect::<rusqlite::Result<_>>()?;
    page.next = page.records.len() > PAGE;
    page.records.truncate(PAGE);
    Ok(page)
}

pub(super) fn delete(record: &Record) -> anyhow::Result<()> {
    let db = Connection::open_with_flags(&record.path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let count=db.execute("DELETE FROM stage1_outputs WHERE thread_id=?1 AND generated_at=?2 AND raw_memory=?3 AND rollout_summary=?4",
        params![record.thread,record.generated,record.raw,record.summary])?;
    anyhow::ensure!(count == 1, "记忆已变更，请刷新后重试");
    Ok(())
}

#[test]
fn deletion_checks_original_record_and_keeps_other_versions() {
    let root = tempfile::tempdir().unwrap();
    for file in ["memories_1.sqlite", "memories_v2_1.sqlite"] {
        Connection::open(root.path().join(file)).unwrap().execute_batch("CREATE TABLE stage1_outputs(thread_id TEXT PRIMARY KEY,generated_at INTEGER,rollout_slug TEXT,raw_memory TEXT,rollout_summary TEXT); INSERT INTO stage1_outputs VALUES('a',1,NULL,'你好','test'),('b',2,'other','hi','more');").unwrap();
    }
    let page = load(root.path(), None, "你好", 0).unwrap();
    assert_eq!(page.records.len(), 2);
    let mut record = page.records[0].clone();
    record.raw.clear();
    assert!(delete(&record).is_err());
    delete(&page.records[0]).unwrap();
    assert_eq!(load(root.path(), None, "", 0).unwrap().records.len(), 3);
}
