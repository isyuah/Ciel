use super::changes::Changes;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) type Result<T> = std::result::Result<T, String>;

pub(super) fn command(root: &Path) -> Command {
    let mut cmd = crate::desktop::environment::command("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(root)
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.quotepath=false",
            "-c",
            "color.ui=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn exit_error(out: &Output) -> String {
    let message = if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    };
    let detail = String::from_utf8_lossy(message);
    let detail = detail.trim();
    if detail.is_empty() {
        format!("Git 退出（{}）", out.status)
    } else {
        format!("Git 退出（{}）：{detail}", out.status)
    }
}

pub(super) fn run(cmd: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>> {
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 Git，{e}"))?;
    let (out, write) = std::thread::scope(|scope| {
        // Drain both pipes while writing. A rejected patch can fill stderr before EOF.
        let writer = input.map(|data| {
            let mut pipe = child.stdin.take().unwrap();
            scope.spawn(move || pipe.write_all(data))
        });
        (child.wait_with_output(), writer.map(|w| w.join().unwrap()))
    });
    let out = out.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(exit_error(&out));
    }
    if let Some(write) = write {
        write.map_err(|e| e.to_string())?;
    }
    Ok(out.stdout)
}

pub(super) fn text(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|e| format!("Git 输出含无效 UTF-8，{e}"))
}

pub(super) fn git(root: &Path, args: &[&str]) -> Result<String> {
    text(run(command(root).args(args), None)?)
}

pub(super) fn line(root: &Path, args: &[&str]) -> Result<String> {
    Ok(git(root, args)?.trim_end_matches(['\n', '\r']).to_owned())
}

pub(super) fn root(cwd: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(line(cwd, &["rev-parse", "--show-toplevel"])?))
}

// Put temporary indexes AND their objects outside the repository. Preflight must
// never change the user's staging area, even for new files and binary patches.
pub(super) struct Scratch {
    dir: PathBuf,
    objects: PathBuf,
    index: PathBuf,
}
impl Scratch {
    pub fn new(root: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let paths = git(
            root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
                "--git-path",
                "index",
            ],
        )?;
        let mut lines = paths.lines();
        let objects = PathBuf::from(lines.next().ok_or("缺少 Git objects 路径")?);
        let index = PathBuf::from(lines.next().ok_or("缺少 Git index 路径")?);
        let dir = loop {
            let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("ciel-git-{}-{nonce}", std::process::id()));
            let builder = &mut fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let tmp = Self {
            dir,
            objects,
            index,
        };
        fs::create_dir(tmp.dir.join("objects")).map_err(|e| e.to_string())?;
        Ok(tmp)
    }
    pub fn command(&self, root: &Path) -> Command {
        let mut cmd = command(root);
        cmd.env("GIT_INDEX_FILE", self.dir.join("index"))
            .env("GIT_OBJECT_DIRECTORY", self.dir.join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.objects)
            .args(["-c", "core.splitIndex=false", "-c", "core.fsmonitor=false"]);
        cmd
    }
    pub fn git(&self, root: &Path, args: &[&str]) -> Result<String> {
        text(run(self.command(root).args(args), None)?)
    }
    pub fn copy_index(&self, root: &Path) -> Result<()> {
        if self.index.try_exists().map_err(|e| e.to_string())? {
            fs::copy(&self.index, self.dir.join("index")).map_err(|e| e.to_string())?;
        } else {
            self.git(root, &["read-tree", "--empty"])?;
        }
        Ok(())
    }

    pub fn with_new_files_if_needed(root: &Path) -> Result<Option<Self>> {
        let names = run(
            command(root).args(["ls-files", "--others", "--exclude-standard", "-z"]),
            None,
        )?;
        if names.is_empty() {
            return Ok(None);
        }
        let tmp = Self::new(root)?;
        tmp.copy_index(root)?;
        run(
            tmp.command(root)
                .args(["add", "-N", "--pathspec-from-file=-", "--pathspec-file-nul"]),
            Some(&names),
        )?;
        Ok(Some(tmp))
    }
    pub fn snapshot(&self, root: &Path) -> Result<String> {
        self.copy_index(root)?;
        if !self
            .git(root, &["ls-files", "--unmerged", "-z"])?
            .is_empty()
        {
            return Err("请先解决工作区合并冲突".into());
        }
        self.git(root, &["add", "-A", "--", "."])?;
        self.tree(root)
    }
    pub fn tree(&self, root: &Path) -> Result<String> {
        Ok(self.git(root, &["write-tree"])?.trim().to_owned())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub(super) const DIFF: [&str; 7] = [
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "-M",
];
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tree {
    pub path: PathBuf,
    pub branch: String,
    pub head: String,
}
impl Tree {
    pub fn name(&self) -> &str {
        if self.branch.is_empty() {
            self.head.get(..8).unwrap_or("HEAD")
        } else {
            &self.branch
        }
    }
}

pub(super) fn trees(root: &Path) -> Result<Vec<Tree>> {
    let output = git(root, &["worktree", "list", "--porcelain", "-z"])?;
    output
        .split("\0\0")
        .filter(|s| !s.is_empty())
        .map(|block| {
            let field = |key: &str| block.split('\0').find_map(|s| s.strip_prefix(key));
            let path = field("worktree ").ok_or("Git 工作区路径缺失")?.into();
            let branch = field("branch refs/heads/").unwrap_or_default().into();
            let head = field("HEAD ").unwrap_or_default().into();
            Ok(Tree { path, branch, head })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Location {
    pub current: Tree,
    pub main: Tree,
}
impl Location {
    pub fn verify(&self) -> Result<()> {
        let list = trees(&self.current.path)?;
        if list.first() != Some(&self.main) || !list.contains(&self.current) {
            return Err("工作区或分支已变化，请刷新后重试".into());
        }
        Ok(())
    }
    pub fn linked(&self) -> bool {
        self.current.path != self.main.path
    }
}

pub(super) struct Repo {
    pub location: Location,
    pub linked: Vec<PathBuf>,
    pub refs: super::operations::Refs,
    pub work: Changes,
    pub staged: Changes,
    pub total: (usize, usize, usize),
}
impl Repo {
    pub fn read(project: &Path) -> Result<Self> {
        let root = root(project)?;
        let trees = trees(&root)?;
        let main = trees.first().ok_or("缺少主工作区")?.clone();
        let current = trees
            .iter()
            .find(|tree| tree.path == root)
            .ok_or("找不到当前 Git 工作区")?
            .clone();
        let linked = trees.into_iter().skip(1).map(|tree| tree.path).collect();
        let refs = super::operations::Refs::read(&current)?;
        let staged = Changes::stat(command(&root).args(DIFF).arg("--cached"))?;
        let tmp = Scratch::with_new_files_if_needed(&root)?;
        let diff_cmd = |tmp: &Option<Scratch>| match tmp {
            Some(scratch) => scratch.command(&root),
            None => command(&root),
        };
        let work = Changes::stat(diff_cmd(&tmp).args(DIFF))?;
        let total = if staged.files.is_empty() {
            work.total()
        } else if work.files.is_empty() {
            staged.total()
        } else {
            let baseline = if current.head.bytes().all(|b| b == b'0') {
                text(run(diff_cmd(&tmp).arg("mktree"), Some(&[]))?)?
                    .trim()
                    .to_owned()
            } else {
                current.head.clone()
            };
            Changes::stat(diff_cmd(&tmp).args(DIFF).arg(baseline))?.total()
        };
        Ok(Self {
            location: Location { current, main },
            linked,
            refs,
            work,
            staged,
            total,
        })
    }
}

pub(super) fn stage(root: &Path, paths: &[String]) -> Result<()> {
    update_index(root, &["add", "-A"], paths)
}

pub(super) fn unstage(root: &Path, paths: &[String]) -> Result<()> {
    let head = command(root)
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .output()
        .map_err(|e| format!("无法启动 Git，{e}"))?;
    match head.status.code() {
        Some(0) => update_index(root, &["restore", "--staged"], paths),
        // Before the first commit there is no tree to restore. Only remove index
        // entries, including files edited again since they were staged.
        Some(1) => update_index(root, &["rm", "--cached", "-rf"], paths),
        _ => Err(exit_error(&head)),
    }
}

fn update_index(root: &Path, args: &[&str], paths: &[String]) -> Result<()> {
    let mut cmd = command(root);
    cmd.args(args).arg("--");
    if paths.is_empty() {
        cmd.arg(".");
    } else {
        cmd.args(paths);
    }
    run(&mut cmd, None)?;
    Ok(())
}

pub(super) fn apply(root: &Path, patch: &[u8], options: &[&str], check_only: bool) -> Result<()> {
    for check in [true, false] {
        let mut cmd = command(root);
        cmd.args(["apply", "--whitespace=nowarn"]).args(options);
        if check {
            cmd.arg("--check");
        }
        run(&mut cmd, Some(patch)).map_err(|e| format!("补丁冲突，{e}"))?;
        if check_only {
            break;
        }
    }
    Ok(())
}

pub(super) fn local_patch(root: &Path, staged: bool, paths: &[String]) -> Result<Vec<u8>> {
    let scratch;
    let mut cmd = if staged {
        let mut cmd = command(root);
        cmd.args(DIFF).arg("--cached");
        cmd
    } else {
        scratch = Scratch::with_new_files_if_needed(root)?;
        let mut cmd = match &scratch {
            Some(tmp) => tmp.command(root),
            None => command(root),
        };
        cmd.args(DIFF);
        cmd
    };
    run(
        cmd.args(["--binary", "--full-index", "--"]).args(paths),
        None,
    )
}

// Apply just the selected text hunk. Keep the raw path headers and line endings,
// excluding unrelated file mode changes and full-file object IDs.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum HunkAction {
    Stage,
    Unstage,
    Discard,
    DiscardStaged,
}
impl HunkAction {
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Stage => &["--cached"],
            Self::Unstage => &["--cached", "--reverse"],
            Self::Discard => &["--reverse"],
            Self::DiscardStaged => &["--reverse", "--index"],
        }
    }
}
pub(super) fn apply_hunk(
    root: &Path,
    action: HunkAction,
    paths: &[String],
    expected: &str,
    hunk: usize,
) -> Result<()> {
    let staged = matches!(action, HunkAction::Unstage | HunkAction::DiscardStaged);
    if local_patch(root, staged, paths)? != expected.as_bytes() {
        return Err("文件内容已变化，请刷新后重新选择变更块".into());
    }
    let header = expected.find("\n--- ").ok_or("此文件不支持按块暂存")? + 1;
    let mut starts = expected
        .match_indices("\n@@ ")
        .map(|(offset, _)| offset + 1)
        .peekable();
    let first = *starts.peek().ok_or("没有可暂存的文本变更")?;
    let start = starts.nth(hunk).ok_or("请选择有效的变更块")?;
    let end = starts.next().unwrap_or(expected.len());
    let patch = format!("{}{}", &expected[header..first], &expected[start..end]);
    apply(root, patch.as_bytes(), action.options(), false)
}

pub(super) fn discard(root: &Path, staged: bool, paths: &[String], expected: &[u8]) -> Result<()> {
    if expected.is_empty() || local_patch(root, staged, paths)? != expected {
        return Err("文件内容已变化，请刷新后重新确认".into());
    }
    let options: &[&str] = if staged {
        &["--reverse", "--index"]
    } else {
        &["--reverse"]
    };
    apply(root, expected, options, false)
}

pub(super) fn commit(root: &Path, message: &str, expected: &Changes, amend: bool) -> Result<()> {
    let staged = Changes::stat(command(root).args(DIFF).arg("--cached"))?;
    if (!amend && staged.files.is_empty()) || &staged != expected {
        return Err("暂存区为空或已变化，请刷新后确认".into());
    }
    let mut cmd = command(root);
    cmd.arg("commit");
    if amend {
        cmd.arg("--amend");
    }
    run(cmd.args(["-F", "-"]), Some(message.as_bytes()))?;
    Ok(())
}

pub(super) fn switch(root: &Path, branch: &str) -> Result<()> {
    git(root, &["switch", "--no-overwrite-ignore", "--", branch])?;
    Ok(())
}
