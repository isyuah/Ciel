use super::{TaskPreferences, group_key};
use std::{collections::HashSet, io};

impl TaskPreferences {
    pub(crate) fn decode(data: &[u8]) -> io::Result<Self> {
        let tasks: TaskPreferences = serde_json::from_slice(data)?;
        let groups: HashSet<_> = tasks.members.values().copied().collect();
        if tasks.sequence == u64::MAX
            || groups.len() != tasks.groups.len()
            || tasks.briefs.keys().any(|id| !groups.contains(id))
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
                    && key != "loose"
                    && !key.starts_with("project:")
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

    pub(crate) fn scopes(&self) -> impl Iterator<Item = &str> {
        self.members
            .keys()
            .chain(self.items.keys())
            .map(String::as_str)
    }
}
