use super::{TaskPreferences, group_key};
use crate::{State, preferences, wallpaper::Appearance};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

// Keep the beta's local task data independent of other Ciel versions writing interface.json.
fn file() -> io::Result<PathBuf> {
    Ok(Appearance::file()?.with_file_name("task-sidebar.json"))
}

pub(super) fn read(file: &Path) -> io::Result<TaskPreferences> {
    let data = match fs::read(file) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(TaskPreferences::default());
        }
        Err(error) => return Err(error),
    };
    let tasks: TaskPreferences = serde_json::from_slice(&data)?;
    let groups: HashSet<_> = tasks.members.values().copied().collect();
    if tasks.sequence == u64::MAX
        || groups.len() != tasks.groups.len()
        || groups
            .iter()
            .any(|id| *id > tasks.sequence || !tasks.groups.contains_key(id))
        || tasks
            .members
            .keys()
            .any(|key| tasks.items.contains_key(key))
        || tasks.items.keys().any(|key| {
            !key.starts_with("thread:")
                && !super::local_scope(key)
                && !key
                    .strip_prefix("group:")
                    .and_then(|id| id.parse().ok())
                    .is_some_and(|id| groups.contains(&id) && group_key(id) == *key)
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "事项与会话的关联无效",
        ));
    }
    Ok(tasks)
}

pub(crate) fn load(s: &mut State) {
    match file().and_then(|path| read(&path)) {
        Ok(tasks) => {
            tasks.restore_drafts(&mut s.sessions);
            s.prefs.tasks = tasks;
            s.nav.tasks.invalidate();
        }
        Err(error) => {
            s.nav.tasks.load_failed = true;
            tracing::error!(stage="task_read",kind=?error.kind(),"读取事项失败");
            s.notices
                .report_from("task_read", format!("无法读取事项，{error}"));
        }
    }
}

pub(crate) fn save(s: &mut State) {
    if cfg!(test) || rune::is_headless() || s.nav.tasks.load_failed {
        return;
    }
    if let Err(error) = file().and_then(|path| preferences::write_json(path, &s.prefs.tasks)) {
        tracing::error!(stage="task_save",kind=?error.kind(),"保存事项失败");
        s.notices
            .report_from("task_save", format!("无法保存事项，{error}"));
    } else {
        s.notices.clear_error_from("task_save");
    }
}
