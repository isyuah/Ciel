use super::repo::{Result, Tree, git, line};
use std::path::Path;

#[derive(Default)]
pub(super) struct Refs {
    pub local: Vec<String>,
    pub remote: Vec<String>,
    pub upstream: Option<Upstream>,
    pub push_remote: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Upstream {
    pub name: String,
    remote: String,
    target: String,
    pub ahead: usize,
    pub behind: usize,
}
impl Refs {
    pub fn read(tree: &Tree) -> Result<Self> {
        let root = &tree.path;
        let output = git(
            root,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(symref)%00%(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)",
                "refs/heads/",
                "refs/remotes/",
            ],
        )?;
        let mut refs = Self::default();
        let mut tracking = None;
        for record in output.lines() {
            let fields: Vec<_> = record.split('\0').collect();
            let [name, symbol, target, remote, remote_ref] = fields.as_slice() else {
                return Err("无法读取 Git 引用".into());
            };
            if let Some(branch) = name.strip_prefix("refs/heads/") {
                refs.local.push(branch.to_owned());
                if branch == tree.branch && !target.is_empty() {
                    tracking = Some((*target, *remote, *remote_ref));
                }
            } else if symbol.is_empty()
                && let Some(name) = name.strip_prefix("refs/remotes/")
            {
                refs.remote.push(name.to_owned());
            }
        }
        if let Some((name, remote, target)) = tracking
            && (refs
                .remote
                .iter()
                .any(|r| Some(r.as_str()) == name.strip_prefix("refs/remotes/"))
                || remote == ".")
        {
            let range = format!("{}...{name}", tree.head);
            let counts = line(root, &["rev-list", "--left-right", "--count", &range, "--"])?;
            let mut parts = counts.split_whitespace();
            let mut count = || {
                parts
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("无法读取分支差距")
            };
            refs.upstream = Some(Upstream {
                name: name.strip_prefix("refs/remotes/").unwrap_or(name).into(),
                remote: remote.into(),
                target: target.into(),
                ahead: count()?,
                behind: count()?,
            });
        } else if tracking.is_none() && !tree.branch.is_empty() {
            let remotes = git(root, &["remote"])?;
            let names: Vec<_> = remotes.lines().collect();
            refs.push_remote = match names.as_slice() {
                [only] => Some((*only).into()),
                many if many.contains(&"origin") => Some("origin".into()),
                _ => None,
            };
        }
        Ok(refs)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sync {
    Fetch,
    Pull,
    Push,
}
impl Sync {
    pub fn title(self) -> &'static str {
        match self {
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
        }
    }
    pub fn run(
        self,
        tree: &Tree,
        upstream: Option<&Upstream>,
        push_remote: Option<&str>,
    ) -> Result<()> {
        let root = &tree.path;
        match self {
            Self::Fetch => {
                git(root, &["fetch", "--all"])?;
            }
            Self::Pull => {
                let upstream = upstream.ok_or("当前分支未跟踪远端分支")?;
                git(
                    root,
                    &[
                        "pull",
                        "--ff-only",
                        "--no-rebase",
                        "--no-autostash",
                        "--",
                        &upstream.remote,
                        &upstream.target,
                    ],
                )?;
            }
            Self::Push => {
                if tree.branch.is_empty() {
                    return Err("请先检出本地分支".into());
                }
                let branch = format!("refs/heads/{}", tree.branch);
                if let Some(upstream) = upstream {
                    if upstream.remote == "." {
                        return Err("上游是本地分支".into());
                    }
                    git(
                        root,
                        &[
                            "push",
                            "--",
                            &upstream.remote,
                            &format!("{branch}:{}", upstream.target),
                        ],
                    )?;
                } else {
                    let remote = push_remote.ok_or("请先配置推送远端或设置上游分支")?;
                    git(
                        root,
                        &[
                            "push",
                            "--set-upstream",
                            "--",
                            remote,
                            &format!("{branch}:{branch}"),
                        ],
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) enum Branch {
    Create,
    Rename(String),
    Delete(String),
    Track(String),
}
impl Branch {
    pub fn run(&self, root: &Path, name: &str) -> Result<()> {
        if matches!(self, Self::Create | Self::Rename(_)) {
            let checked = line(root, &["check-ref-format", "--branch", name])?;
            if checked != name {
                return Err("请输入完整的本地分支名".into());
            }
        }
        match self {
            Self::Create => git(root, &["switch", "--no-overwrite-ignore", "-c", name])?,
            Self::Rename(old) => git(root, &["branch", "-m", "--", old, name])?,
            Self::Delete(old) => git(root, &["branch", "-d", "--", old])?,
            Self::Track(remote) => git(
                root,
                &[
                    "switch",
                    "--no-overwrite-ignore",
                    "--track",
                    "--",
                    &format!("refs/remotes/{remote}"),
                ],
            )?,
        };
        Ok(())
    }
}

pub(super) struct Log {
    pub entries: Vec<Commit>,
    pub more: bool,
    pub stashes: Vec<Stash>,
    pub start: usize,
}
pub(super) const PAGE: usize = 50;
pub(super) struct Commit {
    pub id: String,
    pub date: String,
    pub author: String,
    pub subject: String,
    pub body: String,
}
#[derive(Clone)]
pub(super) struct Stash {
    pub id: String,
    pub key: String,
    pub title: String,
}
impl Log {
    pub fn read(tree: &Tree, start: usize) -> Result<Self> {
        let root = &tree.path;
        let mut entries = Vec::new();
        if !tree.head.bytes().all(|b| b == b'0') {
            let output = git(
                root,
                &[
                    "log",
                    "--no-show-signature",
                    "-z",
                    "--format=%H%x00%as%x00%an%x00%s%x00%b",
                    &format!("--skip={start}"),
                    &format!("--max-count={}", PAGE + 1),
                    &tree.head,
                    "--",
                ],
            )?;
            let mut fields = output.split_terminator('\0');
            while let Some(id) = fields.next() {
                let mut next = || fields.next().map(str::to_owned).ok_or("提交历史格式错误");
                entries.push(Commit {
                    id: id.into(),
                    date: next()?,
                    author: next()?,
                    subject: next()?,
                    body: next()?,
                });
            }
        }
        let more = entries.len() > PAGE;
        entries.truncate(PAGE);
        let stashes = git(root, &["stash", "list", "--format=%H%x00%gd%x00%s"])?
            .lines()
            .map(|line| {
                let mut fields = line.splitn(3, '\0');
                Ok(Stash {
                    id: fields.next().unwrap().into(),
                    key: fields.next().ok_or("缺少 Stash 引用")?.into(),
                    title: fields.next().ok_or("缺少 Stash 描述")?.into(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            entries,
            more,
            stashes,
            start,
        })
    }
}
pub(super) fn stash(root: &Path, message: &str) -> Result<()> {
    // Git's internal cleanup uses pathspec magic for untracked files. The
    // generic literal path mode would leave those files behind after success.
    let mut args = vec![
        "--no-literal-pathspecs",
        "stash",
        "push",
        "--include-untracked",
    ];
    if !message.is_empty() {
        args.extend(["-m", message]);
    }
    git(root, &args)?;
    Ok(())
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum StashAction {
    Apply,
    Pop,
    Drop,
}
impl StashAction {
    pub fn run(self, root: &Path, stash: &Stash) -> Result<()> {
        let actual = line(
            root,
            &["rev-parse", "--verify", "--end-of-options", &stash.key],
        )?;
        if actual != stash.id {
            return Err("Stash 列表已变化，请刷新后重试".into());
        }
        let cmd = match self {
            Self::Apply => "apply",
            Self::Pop => "pop",
            Self::Drop => "drop",
        };
        git(root, &["stash", cmd, &stash.key])?;
        Ok(())
    }
}
