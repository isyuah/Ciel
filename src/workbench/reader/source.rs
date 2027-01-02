use super::*;
use std::{
    cell::{RefCell, RefMut},
    fs,
    io::Read,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

// One observer for the visible document. Dropping it cancels the wait immediately;
// results from a closed or superseded tab cannot reach its replacement.
pub(super) struct Watch {
    pub id: u64,
    pub updates: mpsc::Receiver<Result<Loaded, String>>,
    _stop: mpsc::Sender<()>,
}
impl Watch {
    pub fn start(id: u64, path: PathBuf, wake: Option<rune::Waker>) -> std::io::Result<Self> {
        let (send, updates) = mpsc::sync_channel(1);
        let (stop, cancel) = mpsc::channel();
        thread::Builder::new()
            .name("ciel-preview".into())
            .spawn(move || {
                crate::crash::register_thread();
                let mut previous = None;
                loop {
                    let stamp = fs::metadata(&path)
                        .and_then(|meta| Ok((meta.modified()?, meta.len())))
                        .map_err(|e| e.kind());
                    if previous.as_ref() != Some(&stamp) {
                        let result = load(&path);
                        if send.send(result).is_err() {
                            break;
                        }
                        if let Some(wake) = &wake {
                            wake();
                        }
                        previous = Some(stamp);
                    }
                    if !matches!(
                        cancel.recv_timeout(Duration::from_millis(750)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            id,
            updates,
            _stop: stop,
        })
    }
}

// Build the line index on the file watcher thread. Even after decoding a
// 16 MiB UTF-16 file to UTF-8, every offset fits in a u32.
pub(super) struct Loaded {
    pub text: String,
    starts: Vec<u32>,
    pub version: Version,
    pub image: Option<Arc<[u8]>>,
}
impl Loaded {
    pub fn new(text: String) -> Self {
        Self {
            starts: line_index(&text),
            version: Version::of(text.as_bytes()),
            text,
            image: None,
        }
    }
}
fn line_index(text: &str) -> Vec<u32> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| (i + 1) as u32))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Version([u8; 32]);
impl Version {
    fn of(bytes: &[u8]) -> Self {
        use sha2::Digest;
        Self(sha2::Sha256::digest(bytes).into())
    }
}

const LIMIT: u64 = 16 * 1024 * 1024;
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开文件失败，{e}"))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("请选择普通文件".into());
    }
    let mut bytes = Vec::new();
    if meta.len() <= LIMIT {
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("读取失败，{e}"))?;
    }
    if meta.len() > LIMIT || bytes.len() as u64 > LIMIT {
        return Err("文件超过 16 MiB，请在外部编辑器中打开".into());
    }
    Ok(bytes)
}

pub(super) fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn load(path: &Path) -> Result<Loaded, String> {
    let bytes = read(path)?;
    if matches!(
        extension(path).as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "bmp"
            | "gif"
            | "ico"
            | "avif"
            | "apng"
            | "tiff"
            | "tif"
            | "svgz"
    ) {
        return Ok(Loaded {
            image: Some(bytes.into()),
            ..Loaded::new(String::new())
        });
    }
    let version = Version::of(&bytes);
    let text = decode(&bytes)?;
    let text = if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.into_owned()
    };
    Ok(Loaded {
        starts: line_index(&text),
        text,
        version,
        image: None,
    })
}
fn decode(bytes: &[u8]) -> Result<std::borrow::Cow<'_, str>, String> {
    match encoding_rs::Encoding::for_bom(bytes) {
        Some((encoding, skip)) => {
            encoding.decode_without_bom_handling_and_without_replacement(&bytes[skip..])
        }
        None => std::str::from_utf8(bytes)
            .ok()
            .map(std::borrow::Cow::Borrowed),
    }
    .filter(|s| !s.contains('\0'))
    .ok_or_else(|| "二进制文件或不支持的文本编码".into())
}

pub(super) fn save(path: &Path, version: Version, text: &str) -> Result<Version, String> {
    use std::io::Write;
    const CONFLICT: &str = "磁盘文件已变更，已保留编辑内容";
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let raw = read(&path)?;
    if Version::of(&raw) != version {
        return Err(CONFLICT.into());
    }
    let original = decode(&raw)?;
    let eol = if original.contains("\r\n") {
        "\r\n"
    } else if original.contains('\r') {
        "\r"
    } else {
        "\n"
    };
    let text = text.replace('\n', eol);
    let (enc, skip) = encoding_rs::Encoding::for_bom(&raw).unwrap_or((encoding_rs::UTF_8, 0));
    let mut bytes = raw[..skip].to_vec();
    if enc == encoding_rs::UTF_8 {
        bytes.extend_from_slice(text.as_bytes());
    } else if enc == encoding_rs::UTF_16LE {
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    } else {
        bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    }
    if bytes.len() as u64 > LIMIT || text.contains('\0') {
        return Err("文本包含空字符或编码后超过 16 MiB".into());
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let perms = path.metadata().map_err(|e| e.to_string())?.permissions();
    if perms.readonly() {
        return Err("文件为只读".into());
    }
    tmp.write_all(&bytes)
        .and_then(|_| tmp.as_file().set_permissions(perms))
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if read(&path)? != raw {
        return Err(CONFLICT.into());
    }
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(Version::of(&bytes))
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Position {
    row: usize,
    byte_column: usize,
}

pub(super) struct Document {
    pub edit: TextEdit,
    pub version: Version,
    pub layout: rune_kit::CodeLayoutHandle,
    starts: Vec<u32>,
    pub reveal: Option<usize>,
    comments: RefCell<Vec<CachedComment>>,
}

pub(super) struct CachedComment {
    pub offset: usize,
    pub key: Arc<str>,
    pub comment: Option<(String, Option<Location>)>,
}

impl Document {
    pub fn new(
        Loaded {
            text,
            starts,
            version,
            ..
        }: Loaded,
    ) -> Self {
        let mut edit = TextEdit::new(text);
        edit.set_caret(0);
        Self {
            edit,
            version,
            layout: Default::default(),
            starts,
            reveal: None,
            comments: Default::default(),
        }
    }
    pub fn reindex(&mut self) {
        self.starts = line_index(&self.edit.text);
        self.clear_comments();
        self.reveal = None;
    }
    pub fn lines(&self) -> usize {
        self.starts.len()
    }
    pub fn clear_comments(&mut self) {
        self.comments.get_mut().clear();
    }
    pub fn comments(&self, draft: &TextEdit, path: &Path) -> RefMut<'_, Vec<CachedComment>> {
        // Replacing a pill can change its payload without changing the label
        // or TextEdit's content revision. Cache by the actual pill identity.
        let mut entries = self.comments.borrow_mut();
        let mut used = 0;
        for (range, key) in draft.pills().filter(|(_, key)| key.starts_with("code:")) {
            if let Some(entry) = entries.get_mut(used).filter(|e| &*e.key == key) {
                entry.offset = range.start;
            } else {
                entries.truncate(used);
                let comment = Code::decode(key)
                    .filter(|code| code.path == path && !code.comment.is_empty())
                    .map(|code| {
                        let location = self.locate(&code);
                        (code.comment, location)
                    });
                entries.push(CachedComment {
                    offset: range.start,
                    key: key.into(),
                    comment,
                });
            }
            used += 1;
        }
        entries.truncate(used);
        entries
    }
    pub fn line(&self, byte: usize) -> usize {
        self.starts
            .partition_point(|&offset| offset as usize <= byte)
    }
    pub fn selection(&self) -> [Position; 2] {
        [self.edit.anchor, self.edit.focus].map(|byte| {
            let row = self.line(byte) - 1;
            Position {
                row,
                byte_column: byte - self.starts[row] as usize,
            }
        })
    }
    pub fn restore_selection(&mut self, selection: [Position; 2]) {
        // The file may have changed while closed. Keep both ends on UTF-8 boundaries.
        let [anchor, focus] = selection.map(|pos| {
            let line = pos.row.min(self.starts.len() - 1) + 1;
            let range = self.range(line, line);
            let offset = range.start + pos.byte_column.min(range.len());
            self.edit.text.floor_char_boundary(offset)
        });
        self.edit.set_selection(anchor, focus);
    }
    fn range(&self, first: usize, last: usize) -> std::ops::Range<usize> {
        let start = self.starts[first.min(self.starts.len()) - 1] as usize;
        let end = self
            .starts
            .get(last)
            .map_or(self.edit.text.len(), |&n| n as usize - 1);
        start..end
    }
    pub fn jump(&mut self, location: Location) {
        let range = self.range(location.start, location.end);
        if let Some(column) = location.column {
            let offset = self.edit.text[range.clone()]
                .char_indices()
                .nth(column - 1)
                .map_or(range.end, |(index, _)| range.start + index);
            self.edit.set_caret(offset);
            self.reveal = Some(offset);
        } else {
            self.edit.set_selection(range.start, range.end);
            self.reveal = Some(range.start);
        }
    }
    pub fn location(&self) -> Location {
        let (a, b) = self.edit.range();
        let start = self.line(a);
        let end = self.line(b.saturating_sub(1).max(a));
        Location {
            start,
            end,
            column: (a == b).then(|| {
                self.edit.text[self.starts[start - 1] as usize..a]
                    .chars()
                    .count()
                    + 1
            }),
        }
    }
    pub fn snippet(&self, path: PathBuf, full_lines: bool) -> Code {
        let Location { start, end, .. } = self.location();
        let (a, b) = self.edit.range();
        let range = if full_lines || a == b {
            self.range(start, end)
        } else {
            a..b
        };
        Code {
            path,
            start,
            end,
            source: Source::File,
            text: self.edit.text[range].to_owned(),
            comment: String::new(),
        }
    }
    // Reattach only when the original location still matches or there is one
    // unambiguous match. An edited/deleted snippet keeps its original snapshot.
    pub fn locate(&self, code: &Code) -> Option<Location> {
        if code.source == Source::Before {
            return None;
        }
        self.locate_lines(code.start, code.end, &code.text)
    }
    pub fn restore(&mut self, old: &Self) {
        let (a, b) = old.edit.range();
        let start = old.line(a);
        let end = old.line(b.saturating_sub(1).max(a));
        let range = old.range(start, end);
        let text = &old.edit.text[range.clone()];
        if let Some(loc) = self.locate_lines(start, end, text) {
            let next = self.starts[loc.start - 1] as usize;
            let remap = |byte: usize| (next + (byte - range.start)).min(self.edit.text.len());
            self.reveal = (old.reveal == Some(a)).then(|| remap(a));
            self.edit
                .set_selection(remap(old.edit.anchor), remap(old.edit.focus));
        } else {
            // An edited block has no reliable selection. Keep the caret near
            // the old line, on a valid UTF-8 boundary.
            let line = old.line(old.edit.focus);
            let column = old.edit.focus - old.starts[line - 1] as usize;
            let row = self.range(line, line);
            let offset = (row.start + column).min(row.end);
            self.edit
                .set_caret(self.edit.text.floor_char_boundary(offset));
        }
    }
    fn locate_lines(&self, start: usize, end: usize, snippet: &str) -> Option<Location> {
        let span = end - start;
        let matches = |line: usize| {
            let end = line.checked_add(span)?;
            if end > self.starts.len() {
                return None;
            }
            let text = &self.edit.text[self.range(line, end)];
            (text == snippet).then_some(Location {
                start: line,
                end,
                column: None,
            })
        };
        if let Some(loc) = matches(start) {
            return Some(loc);
        }
        if snippet.trim().is_empty() {
            return None;
        }
        // Include both boundaries so a partial line cannot hide a valid match.
        // The first and last occurrence also detect overlapping multi-line blocks.
        let text = &self.edit.text;
        let needle = format!("\n{snippet}\n");
        let first = matches(1);
        let last = self
            .starts
            .len()
            .checked_sub(span)
            .filter(|&line| line > 1)
            .and_then(matches);
        let middle = text.find(&needle);
        if middle != text.rfind(&needle) {
            return None;
        }
        let mut hits = first
            .into_iter()
            .chain(middle.and_then(|i| matches(self.line(i + 1))))
            .chain(last);
        let only = hits.next()?;
        hits.next().is_none().then_some(only)
    }
}
