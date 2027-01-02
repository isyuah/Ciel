use super::parse_token_count_line;
use chrono::{Local, NaiveDate};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Bucket {
    day: NaiveDate,
    model: String,
    project: String,
}
#[derive(Default, Clone, Copy)]
pub(crate) struct Totals {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub dollars: f64,
    pub unpriced: u64,
}
impl Totals {
    pub fn tokens(self) -> u64 {
        self.input + self.output
    }
    fn add(&mut self, other: Self) {
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
        self.dollars += other.dollars;
        self.unpriced += other.unpriced;
    }
    pub fn cost(self) -> String {
        if self.unpriced > 0 && self.unpriced == self.tokens() {
            return "待定价".into();
        }
        let suffix = if self.unpriced > 0 {
            " + 待定价"
        } else {
            ""
        };
        format!("USD {:.4}{suffix}", self.dollars)
    }
    fn price(&mut self, rate: Option<&[f64; 3]>) {
        if let Some([input, cached, output]) = rate {
            self.dollars = (self.input.saturating_sub(self.cached) as f64 * input
                + self.cached as f64 * cached
                + self.output as f64 * output)
                / 1_000_000.;
        } else {
            self.unpriced = self.tokens();
        }
    }
}
#[derive(Default)]
pub(crate) struct Report {
    pub groups: [BTreeMap<String, Totals>; 3],
    pub total: Totals,
}
struct FileStats {
    modified: SystemTime,
    bytes: u64,
    buckets: BTreeMap<Bucket, Totals>,
}
#[derive(Default)]
pub(crate) struct Cache {
    files: HashMap<PathBuf, FileStats>,
    pub skipped: usize,
}
impl Cache {
    pub fn report(&self, prices: &HashMap<String, [f64; 3]>) -> Report {
        let mut report = Report::default();
        for stats in self.files.values() {
            for (key, &usage) in &stats.buckets {
                let mut usage = usage;
                usage.price(prices.get(&key.model));
                report.total.add(usage);
                for (group, name) in report.groups.iter_mut().zip([
                    key.day.to_string(),
                    key.model.clone(),
                    key.project.clone(),
                ]) {
                    group.entry(name).or_default().add(usage);
                }
            }
        }
        report
    }
    pub fn refresh(mut self, root: PathBuf) -> Self {
        let mut next = Self::default();
        let mut dirs = vec![root.join("sessions"), root.join("archived_sessions")];
        while let Some(dir) = dirs.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    tracing::warn!(stage="usage_directory",kind=?error.kind(),"读取会话目录失败");
                    next.skipped += 1;
                    continue;
                }
            };
            for entry in entries {
                let result = (|| -> io::Result<()> {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    let path = entry.path();
                    if kind.is_dir() {
                        dirs.push(path);
                        return Ok(());
                    }
                    if !kind.is_file()
                        || !entry.file_name().to_string_lossy().starts_with("rollout-")
                        || path.extension().is_none_or(|ext| ext != "jsonl")
                    {
                        return Ok(());
                    }
                    let metadata = entry.metadata()?;
                    let modified = metadata.modified()?;
                    let bytes = metadata.len();
                    let stats = match self.files.remove(&path) {
                        Some(stats) if stats.modified == modified && stats.bytes == bytes => stats,
                        _ => FileStats {
                            modified,
                            bytes,
                            buckets: scan(&path)?,
                        },
                    };
                    next.files.insert(path, stats);
                    Ok(())
                })();
                if let Err(error) = result {
                    tracing::warn!(stage="rollout_usage",kind=?error.kind(),"读取会话用量失败");
                    next.skipped += 1;
                }
            }
        }
        next
    }
}

#[derive(Deserialize)]
struct Event<'a> {
    timestamp: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    payload: Context,
}
#[derive(Deserialize)]
struct Context {
    #[serde(rename = "type")]
    kind: Option<String>,
    model: Option<String>,
    model_provider: Option<String>,
    cwd: Option<String>,
}
fn scan(path: &Path) -> io::Result<BTreeMap<Bucket, Totals>> {
    let mut reader = BufReader::with_capacity(super::CHUNK_SIZE, fs::File::open(path)?);
    let mut buffer = vec![];
    let mut buckets = BTreeMap::<Bucket, Totals>::new();
    let mut provider = "未知供应商".to_owned();
    let mut model = "未知模型".to_owned();
    let mut project = "无项目".to_owned();
    let mut last_total = None;
    loop {
        buffer.clear();
        // Attachment and tool records can be much larger than a usage event.
        if reader
            .by_ref()
            .take(2 * 1024 * 1024)
            .read_until(b'\n', &mut buffer)?
            == 0
        {
            break;
        }
        if !buffer.ends_with(b"\n") && buffer.len() == 2 * 1024 * 1024 {
            reader.skip_until(b'\n')?;
            continue;
        }
        let Ok(line) = std::str::from_utf8(&buffer) else {
            continue;
        };
        let prefix = &line[..line.floor_char_boundary(512)];
        if !["\"session_meta\"", "\"turn_context\"", "\"token_count\""]
            .iter()
            .any(|needle| prefix.contains(needle))
        {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Event<'_>>(line) else {
            continue;
        };
        if matches!(event.kind, "session_meta" | "turn_context") {
            if let Some(name) = event.payload.model_provider {
                provider = name;
            }
            if let Some(name) = event.payload.model {
                model = name;
            }
            if let Some(cwd) = event.payload.cwd {
                project = cwd;
            }
            continue;
        }
        if event.payload.kind.as_deref() != Some("token_count") {
            continue;
        }
        let Some(usage) = parse_token_count_line(line) else {
            continue;
        };
        // Rate limit snapshots may repeat the previous call's last_token_usage.
        if let Some(total) = usage.total.total
            && last_total.replace(total) == Some(total)
        {
            continue;
        }
        let Ok(time) = chrono::DateTime::parse_from_rfc3339(event.timestamp) else {
            continue;
        };
        let key = Bucket {
            day: time.with_timezone(&Local).date_naive(),
            model: format!("{provider} / {model}"),
            project: project.clone(),
        };
        let last = usage.last;
        let input = last.input.unwrap_or_default();
        buckets.entry(key).or_default().add(Totals {
            input,
            cached: last.cached.unwrap_or_default().min(input),
            output: last.output.unwrap_or_default(),
            ..Default::default()
        });
    }
    Ok(buckets)
}

#[test]
fn repeated_snapshots_and_cache_hits_are_counted_once() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("archived_sessions");
    fs::create_dir(&dir).unwrap();
    let line = r#"{"timestamp":"2026-08-08T12:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100,"output_tokens":20,"cached_input_tokens":80,"total_tokens":120},"total_token_usage":{"total_tokens":200}}}}"#;
    fs::write(dir.join("rollout-test.jsonl"),format!("{}\n{line}\n{line}\n",r#"{"timestamp":"2026-08-08T12:00:00Z","type":"turn_context","payload":{"model_provider":"local","model":"demo","cwd":"proj"}}"#)).unwrap();
    let cache = Cache::default().refresh(root.path().to_owned());
    assert_eq!(cache.skipped, 0);
    assert_eq!(cache.report(&HashMap::new()).total.unpriced, 120);
    let report = cache.report(&HashMap::from([("local / demo".to_owned(), [2., 1., 5.])]));
    assert_eq!(report.groups[2]["proj"].tokens(), 120);
    assert!((report.total.dollars - 0.00022).abs() < 1e-10);
}
