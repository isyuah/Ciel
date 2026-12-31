use super::*;
use std::{fs, io::Read, sync::mpsc, thread, time::Duration};

// One observer for the visible document. Dropping it cancels the wait immediately;
// results from a closed or superseded tab cannot reach its replacement.
pub(super) struct Watch {
    pub id: u64,
    pub updates: mpsc::Receiver<Result<String, String>>,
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

fn load(path: &Path) -> Result<String, String> {
    const LIMIT: u64 = 16 * 1024 * 1024;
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
    let text = match encoding_rs::Encoding::for_bom(&bytes) {
        Some((encoding, skip)) => encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[skip..])
            .map(|s| s.into_owned()),
        None => String::from_utf8(bytes).ok(),
    }
    .filter(|s| !s.contains('\0'))
    .ok_or("二进制文件或不支持的文本编码")?;
    Ok(if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    })
}

pub(super) struct Document {
    pub edit: TextEdit,
    pub layout: rune_kit::CodeLayoutHandle,
    starts: Vec<usize>,
    pub reveal: Option<usize>,
}
impl Document {
    pub fn new(text: String) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let mut edit = TextEdit::new(text);
        edit.set_caret(0);
        Self {
            edit,
            layout: Default::default(),
            starts,
            reveal: None,
        }
    }
    pub fn line(&self, byte: usize) -> usize {
        self.starts.partition_point(|&offset| offset <= byte)
    }
    fn range(&self, first: usize, last: usize) -> std::ops::Range<usize> {
        let start = self.starts[first.min(self.starts.len()) - 1];
        let end = self
            .starts
            .get(last)
            .map_or(self.edit.text.len(), |n| n - 1);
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
            column: (a == b).then(|| self.edit.text[self.starts[start - 1]..a].chars().count() + 1),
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
        let matches = |line: usize| {
            let end = line.checked_add(code.end - code.start)?;
            if end > self.starts.len() {
                return None;
            }
            let text = &self.edit.text[self.range(line, end)];
            (text == code.text).then_some(Location {
                start: line,
                end,
                column: None,
            })
        };
        if let Some(loc) = matches(code.start) {
            return Some(loc);
        }
        if code.text.trim().is_empty() {
            return None;
        }
        let mut hits = self
            .edit
            .text
            .match_indices(&code.text)
            .filter(|(i, _)| *i == 0 || self.edit.text.as_bytes()[i - 1] == b'\n')
            .filter_map(|(i, _)| matches(self.line(i)));
        let only = hits.next()?;
        hits.next().is_none().then_some(only)
    }
}
