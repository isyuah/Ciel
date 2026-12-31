use super::{Content, Fetched, Source};
use crate::attachments::Attachment;
use rune_kit::syntax::{Highlight, SyntaxSession};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Location {
    pub start: usize,
    pub end: usize,
    pub column: Option<usize>,
}
fn number(s: &str) -> Option<usize> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&n| n > 0)
}
impl Location {
    pub fn fragment(s: &str) -> Option<Self> {
        let lines = s.strip_prefix('L')?;
        let (first, last) = lines.split_once("-L").unwrap_or((lines, lines));
        let start = number(first)?;
        let end = number(last)?;
        (start <= end).then_some(Self {
            start,
            end,
            column: None,
        })
    }
    pub fn editor_suffix(self) -> String {
        match self.column {
            Some(col) => format!(":{}:{col}", self.start),
            None => format!(":{}", self.start),
        }
    }
}
fn suffix(path: &str) -> Option<(&str, usize)> {
    let (prefix, value) = path.rsplit_once(':')?;
    Some((prefix, number(value)?))
}
pub(crate) fn split_location(address: &str) -> (&str, Option<Location>) {
    let fragment = address
        .split_once('#')
        .and_then(|(_, s)| Location::fragment(s));
    let path = address.split(['?', '#']).next().unwrap();
    let Some((prefix, last)) = suffix(path) else {
        return (path, fragment);
    };
    let (path, start, column) = match suffix(prefix) {
        Some((path, line)) => (path, line, Some(last)),
        None => (prefix, last, None),
    };
    (
        path,
        fragment.or(Some(Location {
            start,
            end: start,
            column,
        })),
    )
}

pub(super) struct Line {
    pub number: usize,
    pub selected: bool,
    pub text: String,
    pub highlights: Vec<Highlight>,
}
// Bound both distant line lookups and individual lines in minified files.
const SCAN_LIMIT: u64 = 8 * 1024 * 1024;
const LINE_LIMIT: u64 = 4096;
const LINES: usize = 16;

pub(super) fn snippet(
    reader: impl Read,
    path: &str,
    location: Option<Location>,
) -> Option<Vec<Line>> {
    let start = location.map_or(1, |loc| {
        let padding = LINES.saturating_sub(loc.end - loc.start + 1) / 2;
        loc.start.saturating_sub(padding).max(1)
    });
    let mut input = BufReader::new(reader.take(SCAN_LIMIT));
    let mut buf = Vec::new();
    let mut lines = Vec::new();
    for n in 1..start.saturating_add(LINES) {
        buf.clear();
        if input
            .by_ref()
            .take(LINE_LIMIT)
            .read_until(b'\n', &mut buf)
            .ok()?
            == 0
        {
            break;
        }
        if buf
            .iter()
            .any(|&b| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 12))
        {
            return None;
        }
        let clipped = buf.len() == LINE_LIMIT as usize && !buf.ends_with(b"\n");
        if clipped {
            input.skip_until(b'\n').ok()?;
        }
        let text = match std::str::from_utf8(&buf) {
            Ok(text) => text,
            Err(e) if clipped && e.error_len().is_none() => {
                std::str::from_utf8(&buf[..e.valid_up_to()]).unwrap()
            }
            Err(_) => return None,
        };
        if n < start {
            continue;
        }
        let mut text = text
            .trim_end_matches(['\r', '\n'])
            .trim_start_matches('\u{feff}')
            .replace('\t', "    ");
        if clipped {
            text.push('…')
        }
        lines.push(text);
    }
    if lines.is_empty() || location.is_some_and(|loc| loc.start - start >= lines.len()) {
        return None;
    }
    let mut syntax = SyntaxSession::for_path(path, &lines.join("\n"));
    syntax.flush();
    Some(
        lines
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                let number = start + i;
                Line {
                    number,
                    text,
                    selected: location.is_some_and(|loc| (loc.start..=loc.end).contains(&number)),
                    highlights: syntax.line_highlights(i).unwrap().highlights,
                }
            })
            .collect(),
    )
}

pub(super) struct FileInfo {
    pub path: PathBuf,
    pub directory: bool,
    pub kind: String,
    pub size: Option<String>,
    pub modified: Option<String>,
    pub lines: Option<Vec<Line>>,
}
pub(super) fn size(bytes: u64) -> String {
    const KIB: f64 = 1024.;
    const MIB: f64 = 1024. * 1024.;
    const GIB: f64 = 1024. * 1024. * 1024.;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else if (bytes as f64) < GIB {
        format!("{:.1} MiB", bytes as f64 / MIB)
    } else {
        format!("{:.2} GiB", bytes as f64 / GIB)
    }
}
pub(super) fn fetch(path: &Path, location: Option<Location>) -> Option<Fetched> {
    let path = path.canonicalize().ok()?;
    let meta = fs::metadata(&path).ok()?;
    let directory = meta.is_dir();
    let kind = if directory {
        "文件夹".into()
    } else {
        path.extension().and_then(|s| s.to_str()).map_or_else(
            || "文件".into(),
            |ext| format!("{} 文件", ext.to_uppercase()),
        )
    };
    let file_size = (!directory).then(|| size(meta.len()));
    let modified = meta.modified().ok().map(|time| {
        let dt = chrono::DateTime::<chrono::Local>::from(time);
        format!("修改于 {}", dt.format("%Y-%m-%d %H:%M"))
    });
    let mut image = None;
    let mut lines = None;
    if meta.is_file() {
        if matches!(Attachment::from(path.clone()), Attachment::Image(_)) {
            image = Some(Source::File(path.clone()));
        } else if let Ok(file) = File::open(&path) {
            lines = snippet(file, &path.to_string_lossy(), location);
        }
    }
    Some(Fetched {
        content: Content::File(FileInfo {
            path,
            directory,
            kind,
            size: file_size,
            modified,
            lines,
        }),
        image,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locations_preserve_drives_and_file_urls() {
        for (url, path, suffix, end) in [
            ("src/a.rs:10", "src/a.rs", ":10", 10),
            ("C:/a.rs:10:4", "C:/a.rs", ":10:4", 10),
            ("a.rs#L10", "a.rs", ":10", 10),
            ("file:///C:/a.rs?x#L10-L20", "file:///C:/a.rs", ":10", 20),
        ] {
            let (actual, loc) = split_location(url);
            assert_eq!(actual, path);
            assert_eq!(loc.unwrap().editor_suffix(), suffix);
            assert_eq!(loc.unwrap().end, end);
        }
        for fragment in ["L0", "L4-L3", "L1-L", "section"] {
            assert!(Location::fragment(fragment).is_none());
        }
    }
    #[test]
    fn reads_only_context_and_marks_the_requested_range() {
        let code = "fn main() {}\r\n".repeat(10000);
        let mut data = code.as_bytes();
        let lines = snippet(&mut data, "src/main.rs", Location::fragment("L10-L20")).unwrap();
        assert_eq!(lines.len(), 16);
        assert!(data.len() > code.len() - 16384);
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.selected)
                .map(|l| l.number)
                .collect::<Vec<_>>(),
            (10..=20).collect::<Vec<_>>()
        );
        assert!(!lines[0].highlights.is_empty());
        assert_eq!(snippet(code.as_bytes(), "a.rs", None).unwrap()[0].number, 1);
        assert!(snippet(&b"a\0bc"[..], "file", None).is_none());
        assert!(snippet(&b"abc"[..], "file", Location::fragment("L9")).is_none());
        let long = "字".repeat(5000) + "\ntail";
        let lines = snippet(long.as_bytes(), "a.txt", None).unwrap();
        assert!(lines[0].text.ends_with('…'));
        assert_eq!(lines[1].text, "tail");
    }
}
