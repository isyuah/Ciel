use super::{Entry, RECENT_LIMIT, Shared, message};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const TAIL_BYTES: u64 = 512 * 1024;
const CURRENT: &str = "ciel.jsonl";
const PREVIOUS: &str = "ciel.prev.jsonl";

struct Output {
    file: File,
    bytes: u64,
}

impl Output {
    fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        // Windows append-only handles cannot truncate a torn record. This worker owns the file.
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(dir.join(CURRENT))?;
        let mut bytes = file.metadata()?.len();
        // A shutdown in the middle of a write may leave an incomplete final record.
        if bytes > 0 {
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                let start = bytes.saturating_sub(TAIL_BYTES);
                file.seek(SeekFrom::Start(start))?;
                let mut tail = Vec::new();
                file.read_to_end(&mut tail)?;
                bytes = tail
                    .iter()
                    .rposition(|&b| b == b'\n')
                    .map_or(0, |i| start + i as u64 + 1);
                file.set_len(bytes)?;
            }
        }
        file.seek(SeekFrom::End(0))?;
        Ok(Self { file, bytes })
    }
}

fn append(dir: &Path, output: &mut Option<Output>, entry: &Entry) -> io::Result<()> {
    let mut line = entry.json();
    line.push('\n');
    let len = line.len() as u64;
    if output.is_none() {
        *output = Some(Output::open(dir)?);
    }
    if output.as_ref().unwrap().bytes + len > MAX_BYTES {
        *output = None;
        fs::rename(dir.join(CURRENT), dir.join(PREVIOUS))?;
        *output = Some(Output::open(dir)?);
    }
    let out = output.as_mut().unwrap();
    out.file.write_all(line.as_bytes())?;
    out.bytes += len;
    Ok(())
}

fn restore(dir: &Path, history: &Shared) -> io::Result<()> {
    let mut rows = Vec::new();
    for name in [CURRENT, PREVIOUS] {
        let mut file = match File::open(dir.join(name)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let start = file.metadata()?.len().saturating_sub(TAIL_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut tail)?;
        // Ignore a partial line at either end of the bounded read.
        for line in tail.rsplit(|&b| b == b'\n').skip(1) {
            if let Some(entry) = Entry::restore(line) {
                rows.push(entry);
                if rows.len() == RECENT_LIMIT {
                    break;
                }
            }
        }
        if rows.len() == RECENT_LIMIT {
            break;
        }
    }
    let mut recent = history.lock().unwrap();
    for entry in rows.into_iter().rev() {
        recent.push(entry);
    }
    Ok(())
}

pub(super) fn run(path: io::Result<PathBuf>, receiver: Receiver<Option<Entry>>, history: Shared) {
    crate::crash::register_thread();
    let mut output = None;
    let directory = match path {
        Ok(dir) => {
            if let Err(e) = restore(&dir, &history) {
                history.lock().unwrap().error = Some(message(&e.to_string()).into());
            }
            Some(dir)
        }
        Err(e) => {
            history.lock().unwrap().error = Some(message(&e.to_string()).into());
            None
        }
    };
    while let Ok(Some(entry)) = receiver.recv() {
        let result = directory
            .as_ref()
            .map(|dir| append(dir, &mut output, &entry));
        let wake = {
            let mut recent = history.lock().unwrap();
            if let Some(Err(error)) = result {
                output = None;
                recent.error = Some(message(&error.to_string()).into());
            }
            recent.push(entry);
            recent.wake.take()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}
