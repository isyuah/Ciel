use super::{
    Content, Fetched,
    local::{self, Location},
    web,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune_markdown::{Event, Options, Parser, TagEnd};
use rune_url::{Url, percent::UNRESERVED, percent_decode_str, utf8_percent_encode};
use serde_json::Value;
use std::{
    io::Read,
    process::Stdio,
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

const API_LIMIT: u64 = 2 * 1024 * 1024;
const ACCEPT: &str = "application/vnd.github+json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Issue(u64),
    Pull(u64),
    Commit(String),
    Blob {
        reference: String,
        path: String,
        location: Option<Location>,
    },
    Repo,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Link {
    pub repo: String,
    pub kind: Kind,
}
fn component(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
fn decode(s: &str) -> Option<String> {
    let value = percent_decode_str(s).decode_utf8().ok()?;
    if value.chars().any(char::is_control)
        || value.contains('\\')
        || value.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    Some(value.into_owned())
}
impl Link {
    pub fn parse(url: &Url) -> Option<Self> {
        if url.host_str() != Some("github.com")
            || url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let parts = url.path().trim_matches('/').split('/').collect::<Vec<_>>();
        let [owner, repo, tail @ ..] = parts.as_slice() else {
            return None;
        };
        if !component(owner) || !component(repo) {
            return None;
        }
        let number = |s: &str| {
            s.parse::<u64>()
                .ok()
                .filter(|&n| n > 0 && !s.starts_with('+'))
        };
        let kind = match tail {
            [] => Kind::Repo,
            ["issues", n] => Kind::Issue(number(n)?),
            ["pull", n] => Kind::Pull(number(n)?),
            ["commit", sha]
                if (7..=40).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Kind::Commit((*sha).into())
            }
            ["blob", reference, rest @ ..] if !rest.is_empty() => Kind::Blob {
                reference: decode(reference)?,
                path: decode(&rest.join("/"))?,
                location: url.fragment().and_then(Location::fragment),
            },
            _ => return None,
        };
        Some(Self {
            repo: format!("{owner}/{repo}"),
            kind,
        })
    }
    fn endpoint(&self) -> String {
        let base = format!("repos/{}", self.repo);
        match &self.kind {
            Kind::Issue(n) => format!("{base}/issues/{n}"),
            Kind::Pull(n) => format!("{base}/pulls/{n}"),
            Kind::Commit(sha) => format!("{base}/commits/{sha}"),
            Kind::Repo => base,
            Kind::Blob {
                reference, path, ..
            } => {
                let path = path
                    .split('/')
                    .map(|s| utf8_percent_encode(s, UNRESERVED).to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                format!(
                    "{base}/contents/{path}?ref={}",
                    utf8_percent_encode(reference, UNRESERVED)
                )
            }
        }
    }
    pub fn suffix(&self) -> String {
        match &self.kind {
            Kind::Issue(n) | Kind::Pull(n) => format!("#{n}"),
            Kind::Commit(sha) => sha[..7].into(),
            Kind::Blob {
                reference, path, ..
            } => format!("{reference}/{path}"),
            Kind::Repo => String::new(),
        }
    }
}

// Drain stdout while the process runs. A blocked API call and an oversized response
// both terminate the child before releasing the preview worker.
fn gh(args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let mut cmd = crate::desktop::environment::command("gh");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .env("GH_HOST", "github.com")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let pipe = child.stdout.take().unwrap();
    let deadline = Instant::now() + timeout;
    let (sender, output) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.take(API_LIMIT + 1).read_to_end(&mut bytes).is_ok()
            && bytes.len() as u64 <= API_LIMIT
        {
            let _ = sender.send(bytes);
        }
    });
    if let Ok(bytes) = output.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        // gh may close stdout before exiting. Keep that wait inside the same deadline.
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success().then_some(bytes),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                _ => break,
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}
fn authenticated() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        gh(
            &["auth", "status", "--hostname", "github.com"],
            Duration::from_secs(3),
        )
        .is_some()
    })
}
fn cli(endpoint: &str) -> Option<Vec<u8>> {
    gh(
        &[
            "api",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            "-H",
            &format!("Accept: {ACCEPT}"),
            endpoint,
        ],
        Duration::from_secs(5),
    )
}
fn rest(endpoint: &str) -> Option<Vec<u8>> {
    let url = Url::parse(&format!("https://api.github.com/{endpoint}")).ok()?;
    web::api(url, ACCEPT, API_LIMIT)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Status {
    Open,
    Merged,
    Closed,
    Draft,
}
pub(super) struct Changes {
    pub additions: u64,
    pub deletions: u64,
    pub files: u64,
}
#[derive(Default)]
pub(super) struct Details {
    pub title: String,
    pub status: Option<Status>,
    pub meta: Vec<String>,
    pub labels: Vec<String>,
    pub changes: Option<Changes>,
    pub summary: String,
    pub lines: Option<Vec<local::Line>>,
}
fn summary(body: &str) -> String {
    let mut plain = String::new();
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(
        &body[..body.floor_char_boundary(16384.min(body.len()))],
        options,
    ) {
        match event {
            Event::Text(text) | Event::Code(text) => plain.push_str(&text),
            Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_) | TagEnd::CodeBlock,
            )
            | Event::SoftBreak
            | Event::HardBreak => plain.push(' '),
            _ => (),
        }
    }
    web::shorten(&plain, 220)
}
fn byline(author: &Value, date: &Value, comments: &Value) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(name) = author.as_str() {
        parts.push(web::shorten(name, 45));
    }
    if let Some(date) = date
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        && let Ok(ms) = date.timestamp_millis().try_into()
        && let Some(local) = crate::timing::local_time(ms)
    {
        parts.push(format!("更新于 {local}"));
    }
    if let Some(count) = comments.as_u64() {
        parts.push(format!("{count} 条评论"));
    }
    parts
}
fn changes(stats: &Value, files: Option<u64>) -> Option<Changes> {
    Some(Changes {
        additions: stats["additions"].as_u64()?,
        deletions: stats["deletions"].as_u64()?,
        files: files?,
    })
}
fn details(link: &Link, bytes: &[u8]) -> Option<Details> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let mut info = Details::default();
    match &link.kind {
        Kind::Issue(_) | Kind::Pull(_) => {
            info.title = web::shorten(v["title"].as_str()?, 150);
            info.status = Some(match v["state"].as_str()? {
                "closed" if v["merged"] == true || v["merged_at"].is_string() => Status::Merged,
                "closed" => Status::Closed,
                "open" if v["draft"] == true => Status::Draft,
                "open" => Status::Open,
                _ => return None,
            });
            info.meta = byline(&v["user"]["login"], &v["updated_at"], &v["comments"]);
            info.labels = v["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item["name"].as_str())
                .take(3)
                .map(|s| web::shorten(s, 22))
                .collect();
            info.summary = summary(v["body"].as_str().unwrap_or_default());
            info.changes = changes(&v, v["changed_files"].as_u64());
        }
        Kind::Commit(_) => {
            let commit = &v["commit"];
            let message = commit["message"].as_str()?;
            let (title, body) = message.split_once('\n').unwrap_or((message, ""));
            info.title = web::shorten(title, 150);
            info.summary = summary(body);
            let author = if v["author"]["login"].is_string() {
                &v["author"]["login"]
            } else {
                &commit["author"]["name"]
            };
            info.meta = byline(author, &commit["author"]["date"], &commit["comment_count"]);
            info.changes = changes(
                &v["stats"],
                v["files"].as_array().map(|files| files.len() as u64),
            );
        }
        Kind::Repo => {
            v["full_name"].as_str()?;
            info.meta = byline(&v["owner"]["login"], &v["updated_at"], &Value::Null);
            info.summary = web::shorten(v["description"].as_str().unwrap_or_default(), 220);
            if let Some(lang) = v["language"].as_str() {
                info.labels.push(web::shorten(lang, 22));
            }
            if let Some(stars) = v["stargazers_count"].as_u64() {
                info.labels.push(format!("★ {stars}"));
            }
        }
        Kind::Blob {
            reference,
            path,
            location,
        } => {
            if v["encoding"] != "base64" {
                return None;
            }
            let encoded = v["content"].as_str()?.replace(['\r', '\n'], "");
            let data = STANDARD.decode(encoded).ok()?;
            info.lines = Some(local::snippet(&data[..], path, *location)?);
            info.title = path.clone();
            info.meta = vec![reference.clone(), local::size(data.len() as u64)];
        }
    }
    Some(info)
}
fn resolve(
    link: &Link,
    logged_in: bool,
    cli: impl FnOnce(&str) -> Option<Vec<u8>>,
    rest: impl FnOnce(&str) -> Option<Vec<u8>>,
    page: impl FnOnce() -> Option<Fetched>,
) -> Option<Fetched> {
    let endpoint = link.endpoint();
    let parse = |bytes: Vec<u8>| details(link, &bytes);
    let cli_result = if logged_in {
        cli(&endpoint).and_then(parse)
    } else {
        None
    };
    let Some(info) = cli_result.or_else(|| rest(&endpoint).and_then(parse)) else {
        return page();
    };
    Some(Fetched {
        content: Content::Github(info),
        image: None,
    })
}
pub(super) fn fetch(link: &Link, url: &Url) -> Option<Fetched> {
    resolve(link, authenticated(), cli, rest, || web::fetch(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn link(path: &str) -> Link {
        Link::parse(&Url::parse(&format!("https://github.com/acme/project{path}")).unwrap())
            .unwrap()
    }
    #[test]
    fn routes_and_encodes_only_valid_github_endpoints() {
        for (path, suffix) in [
            ("/issues/123?x=1", "/issues/123"),
            ("/pull/7", "/pulls/7"),
            ("/commit/123abcd", "/commits/123abcd"),
            ("/", ""),
            (
                "/blob/feat%2Fa/src/a%20b.rs#L10-L20",
                "/contents/src/a%20b.rs?ref=feat%2Fa",
            ),
        ] {
            assert_eq!(link(path).endpoint(), format!("repos/acme/project{suffix}"));
        }
        for invalid in [
            "https://github.com.evil.org/a/b",
            "https://github.com/a/b/issues/0",
            "https://github.com/a/b/commit/notasha",
            "https://github.com/a/b/pull/1/files",
            "https://github.com/a/b/blob/main/..%2Fsecret",
            "https://github.com:9000/a/b",
        ] {
            assert!(Link::parse(&Url::parse(invalid).unwrap()).is_none());
        }
    }
    #[test]
    fn github_tiers_stop_at_first_usable_response() {
        use std::cell::RefCell;
        let link = link("/issues/3");
        let valid = br#"{"title":"Issue","state":"open"}"#;
        for (login, cli_ok, rest_ok, page_ok, expected) in [
            (true, true, true, true, "c"),
            (false, true, true, true, "r"),
            (true, false, true, true, "cr"),
            (true, false, false, true, "crw"),
            (false, false, false, false, "rw"),
        ] {
            let calls = RefCell::new(String::new());
            let result = resolve(
                &link,
                login,
                |_| {
                    calls.borrow_mut().push('c');
                    Some(if cli_ok {
                        valid.to_vec()
                    } else {
                        b"{}".to_vec()
                    })
                },
                |_| {
                    calls.borrow_mut().push('r');
                    rest_ok.then(|| valid.to_vec())
                },
                || {
                    calls.borrow_mut().push('w');
                    page_ok.then(|| Fetched {
                        content: Content::Web(web::Page {
                            site: "GitHub".into(),
                            title: "OG".into(),
                            description: String::new(),
                            url: "https://github.com/acme/project/issues/3".into(),
                            kind: web::PageKind::Web,
                            github_host: true,
                        }),
                        image: None,
                    })
                },
            );
            assert_eq!(calls.into_inner(), expected);
            assert_eq!(result.is_some(), cli_ok && login || rest_ok || page_ok);
            if expected == "crw" {
                assert!(matches!(result.unwrap().content, Content::Web(_)));
            }
        }
    }
    #[test]
    fn pull_request_and_blob_details() {
        let data = json!({
            "title":"Title", "state":"closed", "merged":true,
            "user":{"login":"Alice"}, "comments":5,
            "labels":[{"name":"a"},{"name":"b"},{"name":"c"},{"name":"d"}],
            "body":"**Read** [this](https://example.com)\n\n- Done",
            "additions":14, "deletions":8, "changed_files":3
        });
        let info = details(&link("/pull/42"), data.to_string().as_bytes()).unwrap();
        assert_eq!(info.status, Some(Status::Merged));
        assert_eq!(info.summary, "Read this Done");
        assert_eq!(info.labels.len(), 3);
        assert_eq!(info.changes.unwrap().files, 3);
        let data =
            json!({"encoding":"base64","content":STANDARD.encode("a\nfn main() {}\nend\n")+"\n"});
        let info = details(
            &link("/blob/main/src/a.rs#L2-L3"),
            data.to_string().as_bytes(),
        )
        .unwrap();
        let lines = info.lines.unwrap();
        assert!(!lines[0].selected && lines[1].selected && lines[2].selected);
        assert!(!lines[1].highlights.is_empty());
    }
}
