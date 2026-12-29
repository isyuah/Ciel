use super::{
    Changes, Location, Outcome, Result,
    repo::{self, DIFF, Scratch, command, git, line, run, text},
};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Apply,
    Merge,
    Pick,
    Remove,
}
impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Apply => "应用补丁",
            Self::Merge => "合并分支",
            Self::Pick => "拣选提交",
            Self::Remove => "清理 Worktree",
        }
    }
}
pub(super) struct Comparison {
    pub changes: Changes,
    pub contribution: String,
    pub location: Location,
    pub commits: Vec<(String, String)>,
}

pub(super) fn create(
    location: &Location,
    project: &Path,
    base: &str,
    branch: &str,
    project_id: Option<String>,
) -> Result<Outcome> {
    let root = &location.current.path;
    let base = if base.is_empty() { "HEAD" } else { base };
    let start = line(
        root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let branch = if branch.is_empty() {
        format!("ciel/{nonce:x}")
    } else {
        branch.to_owned()
    };
    if branch.starts_with('-') || branch == "HEAD" {
        return Err("请填写有效的新分支名".into());
    }
    git(root, &["check-ref-format", &format!("refs/heads/{branch}")])?;
    let main = &location.main.path;
    let name = main
        .file_name()
        .ok_or("主工作区缺少目录名")?
        .to_string_lossy();
    let dest = main.with_file_name(format!("{name}.ciel-worktree-{nonce:x}"));
    let relative = line(project, &["rev-parse", "--show-prefix"])?;
    if !relative.is_empty() {
        let tree = format!("{start}:{}", relative.trim_end_matches('/'));
        if line(root, &["cat-file", "-t", &tree])? != "tree" {
            return Err("基准分支中缺少当前项目目录".into());
        }
    }
    run(
        command(root)
            .args(["worktree", "add", "-b", &branch, "--"])
            .arg(&dest)
            .arg(start),
        None,
    )?;
    Ok(Outcome::Created(dest.join(relative), branch, project_id))
}

pub(super) fn compare(location: Location) -> Result<Comparison> {
    location.verify()?;
    if !location.linked() {
        return Err("请在独立 Worktree 中对比".into());
    }
    let root = &location.current.path;
    let main = &location.main.path;
    let tmp = Scratch::new(root)?;
    let theirs = tmp.snapshot(main)?;
    let ours = tmp.snapshot(root)?;
    let base = line(
        root,
        &["merge-base", &location.main.head, &location.current.head],
    )?;
    // Display both actual working trees, but apply only the source's contribution
    // since divergence. Diffing from main for Apply would undo main-only commits.
    let patch = |from: &str| {
        text(run(
            tmp.command(root)
                .args(DIFF)
                .args(["--binary", "--full-index", from, &ours, "--"]),
            None,
        )?)
    };
    let changes = Changes::parse(patch(&theirs)?);
    let contribution = patch(&base)?;
    let range = format!("{}..{}", location.main.head, location.current.head);
    let commits = git(
        root,
        &["log", "--no-merges", "--format=%H%x09%s", &range, "--"],
    )?
    .lines()
    .filter_map(|line| line.split_once('\t'))
    .map(|(id, title)| (id.into(), title.into()))
    .collect();
    Ok(Comparison {
        changes,
        contribution,
        location,
        commits,
    })
}
fn clean(root: &Path, ignored: bool) -> Result<()> {
    let mut cmd = command(root);
    cmd.args([
        "status",
        "--porcelain=v1",
        "--untracked-files=all",
        "--ignore-submodules=none",
        "-z",
    ]);
    if ignored {
        cmd.arg("--ignored=matching");
    }
    if !run(&mut cmd, None)?.is_empty() {
        return Err(format!(
            "{} 还有本地文件变更，请先处理后再操作",
            root.display()
        ));
    }
    Ok(())
}
pub(super) fn execute(
    location: &Location,
    action: Action,
    expected: &str,
    sha: &str,
) -> Result<Outcome> {
    location.verify()?;
    let root = &location.current.path;
    let main = &location.main.path;
    if !location.linked() {
        return Err("请选择独立 Worktree".into());
    }
    if action == Action::Remove {
        clean(root, true)?;
        if location.current.branch.is_empty() {
            git(
                root,
                &[
                    "merge-base",
                    "--is-ancestor",
                    &location.current.head,
                    &location.main.head,
                ],
            )?;
        }
        run(
            command(main).args(["worktree", "remove", "--"]).arg(root),
            None,
        )?;
        return Ok(Outcome::Removed(root.clone(), main.clone()));
    }
    if location.main.branch.is_empty() {
        return Err("请先在主工作区检出目标分支".into());
    }
    clean(main, false)?;
    if action == Action::Apply {
        let latest = compare(location.clone())?;
        if expected.is_empty() || latest.contribution != expected {
            return Err("补丁为空或已变化，请重新对比".into());
        }
        repo::apply(main, expected.as_bytes(), &[], false)?;
    } else {
        let (cmd, args) = if action == Action::Merge {
            clean(root, false)?;
            (
                "merge",
                vec!["--no-edit", "--no-overwrite-ignore", &location.current.head],
            )
        } else {
            if !(4..=64).contains(&sha.len()) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("请选择一个提交或填写 SHA".into());
            }
            git(
                root,
                &["merge-base", "--is-ancestor", sha, &location.current.head],
            )?;
            ("cherry-pick", vec![sha])
        };
        // Never abort an operation started by another client. Check for an existing
        // operation first, and only abort a conflict introduced by our own command.
        for marker in [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-apply",
            "rebase-merge",
            "sequencer",
        ] {
            let path = PathBuf::from(line(
                main,
                &["rev-parse", "--path-format=absolute", "--git-path", marker],
            )?);
            if path.try_exists().map_err(|e| e.to_string())? {
                return Err("请先完成主工作区正在进行的 Git 操作".into());
            }
        }
        if let Err(error) = run(command(main).arg(cmd).args(args), None) {
            let marker = if action == Action::Merge {
                "MERGE_HEAD"
            } else {
                "CHERRY_PICK_HEAD"
            };
            let path = PathBuf::from(line(
                main,
                &["rev-parse", "--path-format=absolute", "--git-path", marker],
            )?);
            if path.try_exists().map_err(|e| e.to_string())? {
                git(main, &[cmd, "--abort"])
                    .map_err(|abort| format!("{error}，中止失败，{abort}"))?;
            }
            return Err(error);
        }
    }
    Ok(Outcome::Done(format!(
        "{}完成 · {}",
        action.name(),
        location.main.name()
    )))
}
