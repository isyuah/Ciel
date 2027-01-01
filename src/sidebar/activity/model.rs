use super::Inbox;
use crate::{ChatId, Menu, State, chat::Chat};
use std::{cell::RefCell, cmp::Reverse, collections::HashMap, rc::Rc};

// A thread can be unread while waiting or running. Keep the receipt separate
// from the highest-priority status shown for the whole conversation.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::sidebar) enum Status {
    Idle,
    Read,
    Completed,
    Unread,
    Running,
    Compacting,
    Error,
    Input,
    Approval,
}

impl Status {
    pub(in crate::sidebar) fn of(chat: &Chat) -> Self {
        if chat.waiting() {
            let question = chat
                .turn_state
                .approvals
                .front()
                .map_or(chat.meta.status == "waitingOnUserInput", |request| {
                    request.is_question()
                });
            return if question {
                Self::Input
            } else {
                Self::Approval
            };
        }
        match chat.meta.status.as_str() {
            "systemError" => Self::Error,
            _ if chat.turn_state.failed => Self::Error,
            _ if chat.turn_state.compacting => Self::Compacting,
            _ if chat.busy() || chat.meta.status == "active" => Self::Running,
            _ if chat.meta.unread => Self::Unread,
            _ => Self::Idle,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Agents {
    pub count: usize,
    pub unread: usize,
    pub current: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub id: ChatId,
    pub status: Status,
    pub target: ChatId,
    pub agents: Option<Agents>,
    pub updated: i64,
}

impl Entry {
    pub fn height(&self) -> f32 {
        if self.agents.is_some() { 54. } else { 36. }
    }
}

struct Group {
    parent: Entry,
    children: Vec<Entry>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Version {
    revision: u64,
    current: Option<ChatId>,
    status: Status,
    open: bool,
}

pub(super) struct Snapshot {
    version: Version,
    compacting: Vec<ChatId>,
    groups: Vec<Group>,
    rows: RefCell<Option<Rc<Rows>>>,
    pub count: usize,
    pub priority: Status,
}

pub(super) struct Rows {
    pub version: u64,
    pub entries: Vec<Entry>,
    pub height: f32,
}

fn visible(s: &State, id: ChatId) -> bool {
    let meta = &s.sessions[id].meta;
    !meta.deleted && !meta.archived && !s.nav.deleting(id)
}

// Follow parent links once per path, including idle intermediate agents. A
// temporary self-link also stops cycles in metadata received from the server.
pub(in crate::sidebar) fn root(
    s: &State,
    id: ChatId,
    roots: &mut HashMap<ChatId, ChatId>,
) -> ChatId {
    let mut path = Vec::new();
    let mut node = id;
    let root = loop {
        if let Some(&root) = roots.get(&node) {
            break root;
        }
        let Some(&parent) = s.sessions[node]
            .meta
            .parent
            .as_ref()
            .and_then(|key| s.sessions.threads.get(key))
            .filter(|&&parent| visible(s, parent))
        else {
            break node;
        };
        roots.insert(node, node);
        path.push(node);
        node = parent;
    };
    for id in path {
        roots.insert(id, root);
    }
    root
}

impl Snapshot {
    pub fn get(s: &State) -> Rc<Self> {
        let inbox = &s.nav.inbox;
        let version = Version {
            revision: inbox.revision,
            current: (!s.stress).then_some(s.sessions.active),
            status: Status::of(s.current()),
            open: s.menu == Some(Menu::Activity),
        };
        let mut cache = inbox.cache.borrow_mut();
        if let Some(feed) = cache.as_ref()
            && feed.version == version
            // A background thread/compacted can clear this flag without a
            // status notification. Check only in-flight compactions.
            && feed.compacting.iter().all(|&id| s.sessions[id].turn_state.compacting)
        {
            return feed.clone();
        }
        let previous = cache.as_ref().filter(|f| version.open && f.version.open);
        let feed = Rc::new(Self::build(s, version, previous.map(Rc::as_ref)));
        inbox.layout_changed();
        *cache = Some(feed.clone());
        feed
    }

    fn build(s: &State, version: Version, previous: Option<&Self>) -> Self {
        // Keep old rows in place until dismissal, including children when their
        // group is collapsed. New activities follow their existing siblings.
        let mut positions = HashMap::new();
        if let Some(last) = previous {
            for (i, group) in last.groups.iter().enumerate() {
                positions.insert(group.parent.id, (i, group.parent.status));
                for (j, child) in group.children.iter().enumerate() {
                    positions.insert(child.id, (j, child.status));
                }
            }
        }
        let mut groups = HashMap::<ChatId, Group>::new();
        let mut roots = HashMap::new();
        let mut compacting = Vec::new();
        for (id, chat) in s.sessions.indexed() {
            let status = match Status::of(chat) {
                Status::Idle => match positions.get(&id) {
                    None => continue,
                    Some((_, Status::Unread | Status::Read)) => Status::Read,
                    Some(_) => Status::Completed,
                },
                status => status,
            };
            if !visible(s, id) {
                continue;
            }
            if status == Status::Compacting {
                compacting.push(id);
            }
            let parent = root(s, id, &mut roots);
            let group = groups.entry(parent).or_insert_with(|| Group {
                parent: Entry {
                    id: parent,
                    target: parent,
                    status: Status::of(&s.sessions[parent]),
                    agents: None,
                    updated: chat.meta.updated,
                },
                children: Vec::new(),
            });
            let main = &mut group.parent;
            if status > main.status
                || (status == main.status
                    && main.target != parent
                    && chat.meta.updated > s.sessions[main.target].meta.updated)
            {
                main.status = status;
                main.target = if status >= Status::Unread { id } else { parent };
            }
            main.updated = main.updated.max(chat.meta.updated);
            if parent != id {
                group.children.push(Entry {
                    id,
                    status,
                    target: id,
                    agents: None,
                    updated: chat.meta.updated,
                });
            }
        }

        let order = |e: &Entry| {
            let position = positions.get(&e.id).map_or(usize::MAX, |p| p.0);
            (position, Reverse(e.status), Reverse(e.updated), e.id)
        };
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_unstable_by_key(|group| order(&group.parent));
        let mut count = 0;
        let mut priority = Status::Idle;
        for group in &mut groups {
            if group.parent.status >= Status::Unread {
                count += 1;
                priority = priority.max(group.parent.status);
            }
            group.children.sort_unstable_by_key(order);
            group.parent.agents = Some(Agents {
                count: group.children.len(),
                unread: group
                    .children
                    .iter()
                    .filter(|e| s.sessions[e.id].meta.unread)
                    .count(),
                current: group.children.iter().any(|e| version.current == Some(e.id)),
            });
        }
        Self {
            version,
            compacting,
            groups,
            rows: RefCell::default(),
            count,
            priority,
        }
    }

    // Expanding a group only changes the virtual list, not the session index.
    pub fn rows(&self, inbox: &Inbox) -> Rc<Rows> {
        let version = inbox.layout.get();
        let mut cache = self.rows.borrow_mut();
        if let Some(rows) = cache.as_ref()
            && rows.version == version
        {
            return rows.clone();
        }
        let mut entries = Vec::with_capacity(self.groups.len());
        for group in &self.groups {
            entries.push(group.parent);
            if inbox.expanded.contains(&group.parent.id) {
                entries.extend_from_slice(&group.children);
            }
        }
        let rows = Rc::new(Rows {
            version,
            height: entries.iter().map(Entry::height).sum(),
            entries,
        });
        *cache = Some(rows.clone());
        rows
    }
}
