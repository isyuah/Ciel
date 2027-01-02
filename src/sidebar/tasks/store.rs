use super::{TaskPreferences, group_key};
use std::io;

impl TaskPreferences {
    pub(crate) fn decode(data: &[u8]) -> io::Result<Self> {
        let mut tasks: TaskPreferences = serde_json::from_slice(data)?;
        let groups = &tasks.groups;
        if tasks.sequence == u64::MAX
            || groups.keys().any(|&id| id == 0 || id > tasks.sequence)
            || tasks
                .briefs
                .keys()
                .chain(tasks.members.values())
                .chain(&tasks.collapsed)
                .any(|id| !groups.contains_key(id))
            || tasks
                .members
                .keys()
                .any(|key| tasks.items.contains_key(key))
            || tasks.items.keys().any(|key| {
                !key.starts_with("thread:")
                    && !super::local_scope(key)
                    && key != "loose"
                    && !key.starts_with("project:")
                    && !key
                        .strip_prefix("group:")
                        .and_then(|id| id.parse().ok())
                        .is_some_and(|id| groups.contains_key(&id) && group_key(id) == *key)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "事项与会话的关联无效",
            ));
        }
        for &id in groups.keys() {
            tasks.briefs.entry(id).or_default();
        }
        Ok(tasks)
    }

    pub(crate) fn scopes(&self) -> impl Iterator<Item = &str> {
        self.members
            .keys()
            .chain(self.items.keys())
            .map(String::as_str)
    }
}
