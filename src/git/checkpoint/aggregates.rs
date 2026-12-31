//! Retain the server's exact replacement for each turn, including an empty diff.
//! Individual fileChange items cannot reproduce edits made by shell commands.
use crate::ChatId;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex, Weak, mpsc},
};

const BUDGET: usize = 8 * 1024 * 1024;

enum Body {
    Text(Arc<str>),
    Stored {
        segment: Arc<Mutex<File>>,
        offset: u64,
    },
}

type Pending = Weak<Mutex<Body>>;

#[derive(Clone)]
pub(super) struct Patch {
    serial: u64,
    len: usize,
    body: Arc<Mutex<Body>>,
}

impl Patch {
    pub fn new(serial: u64, text: &str) -> Self {
        Self {
            serial,
            len: text.len(),
            body: Arc::new(Mutex::new(Body::Text(text.into()))),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn append_to(&self, out: &mut String) -> Result<(), String> {
        match &*self.body.lock().unwrap() {
            Body::Text(text) => out.push_str(text),
            Body::Stored { segment, offset } => {
                let start = out.len();
                let mut file = segment.lock().unwrap();
                file.seek(SeekFrom::Start(*offset))
                    .and_then(|_| (&mut *file).take(self.len as u64).read_to_string(out))
                    .map_err(|err| format!("无法读取轮次补丁，{err}"))?;
                if out.len() - start != self.len {
                    return Err("临时轮次补丁不完整".into());
                }
            }
        }
        Ok(())
    }
}

// Share a segment across small turns. Only live patches keep its anonymous
// file open, so replacing a large diff or clearing a chat can reclaim it.
#[derive(Default)]
struct Spool {
    segment: Weak<Mutex<File>>,
    end: usize,
}

impl Spool {
    fn spill(&mut self, body: &Mutex<Body>) -> io::Result<()> {
        let text = match &*body.lock().unwrap() {
            Body::Text(text) => text.clone(),
            Body::Stored { .. } => unreachable!(),
        };
        let segment = match self.segment.upgrade() {
            Some(file) if self.end + text.len() <= BUDGET => file,
            _ => {
                let file = Arc::new(Mutex::new(tempfile::tempfile()?));
                self.segment = Arc::downgrade(&file);
                self.end = 0;
                file
            }
        };
        let offset = self.end as u64;
        {
            let mut file = segment.lock().unwrap();
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(text.as_bytes())?;
        }
        self.end += text.len();
        *body.lock().unwrap() = Body::Stored { segment, offset };
        Ok(())
    }
}

fn writer() -> io::Result<mpsc::SyncSender<Vec<Pending>>> {
    // Bound work in flight. Superseded patches are skipped before doing any I/O.
    let (tx, rx) = mpsc::sync_channel::<Vec<Pending>>(2);
    std::thread::Builder::new()
        .name("ciel-git-patches".into())
        .spawn(move || {
            crate::crash::register_thread();
            let mut spool = Spool::default();
            for pending in rx.into_iter().flatten() {
                if let Some(body) = pending.upgrade()
                    && let Err(err) = spool.spill(&body)
                {
                    tracing::warn!(error = %err, "轮次补丁暂存失败，保留内存副本");
                }
            }
        })?;
    Ok(tx)
}

#[derive(Default)]
struct Turns {
    order: Vec<Arc<str>>,
    patches: HashMap<Arc<str>, Patch>,
}

#[derive(Default)]
pub(super) struct Aggregates {
    chats: HashMap<ChatId, Turns>,
    serial: u64,
    bytes: usize,
    recent: BTreeMap<u64, (usize, Pending)>,
    writer: Option<mpsc::SyncSender<Vec<Pending>>>,
}

impl Aggregates {
    pub fn get(&self, id: ChatId, turn: &str) -> Option<&Patch> {
        self.chats.get(&id)?.patches.get(turn)
    }

    pub fn order(&self, id: ChatId) -> impl DoubleEndedIterator<Item = &str> {
        self.chats
            .get(&id)
            .into_iter()
            .flat_map(|chat| chat.order.iter().map(AsRef::as_ref))
    }

    pub fn bytes(&self, id: ChatId) -> usize {
        self.chats
            .get(&id)
            .into_iter()
            .flat_map(|chat| chat.patches.values())
            .filter(|patch| matches!(*patch.body.lock().unwrap(), Body::Text(_)))
            .map(|patch| patch.len)
            .sum()
    }

    pub fn replace(&mut self, id: ChatId, turn: &str, text: &str) {
        self.serial += 1;
        let patch = Patch::new(self.serial, text);
        if !patch.is_empty() {
            self.bytes += patch.len;
            self.recent
                .insert(patch.serial, (patch.len, Arc::downgrade(&patch.body)));
        }
        let chat = self.chats.entry(id).or_default();
        let turn: Arc<str> = turn.into();
        if let Some(old) = chat.patches.insert(turn.clone(), patch) {
            self.forget(&old);
        } else {
            chat.order.push(turn);
        }
        if let Err(err) = self.trim() {
            tracing::warn!(error = %err, "无法暂存轮次补丁");
        }
    }

    fn trim(&mut self) -> io::Result<()> {
        if self.bytes <= BUDGET {
            return Ok(());
        }
        if self.writer.is_none() {
            self.writer = Some(writer()?);
        }
        let mut batch = Vec::new();
        while self.bytes > BUDGET {
            let (_, (len, pending)) = self.recent.pop_first().unwrap();
            self.bytes -= len;
            batch.push(pending);
        }
        if self.writer.as_ref().unwrap().send(batch).is_err() {
            self.writer = None;
            return Err(io::Error::other("补丁写入线程已退出"));
        }
        Ok(())
    }

    fn forget(&mut self, patch: &Patch) {
        if self.recent.remove(&patch.serial).is_some() {
            self.bytes -= patch.len;
        }
    }

    pub fn remove(&mut self, id: ChatId) {
        if let Some(chat) = self.chats.remove(&id) {
            for patch in chat.patches.values() {
                self.forget(patch);
            }
        }
    }

    pub fn move_chat(&mut self, old: ChatId, id: ChatId) {
        if let Some(chat) = self.chats.remove(&old) {
            self.remove(id);
            self.chats.insert(id, chat);
        }
    }
}

#[test]
fn older_turns_can_be_read_repeatedly_in_any_order() {
    let mut spool = Spool::default();
    let first = Patch::new(1, "旧补丁");
    let next = Patch::new(2, "new");
    spool.spill(&first.body).unwrap();
    spool.spill(&next.body).unwrap();
    let mut text = String::new();
    next.append_to(&mut text).unwrap();
    first.append_to(&mut text).unwrap();
    next.append_to(&mut text).unwrap();
    assert_eq!(text, "new旧补丁new");
}
