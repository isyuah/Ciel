use super::*;

pub(super) fn current(root: &Path) -> Result<repo::Tree> {
    repo::trees(root)?
        .into_iter()
        .find(|t| t.path == root)
        .ok_or("工作区已变化".into())
}
// Materialize only the affected paths. A private index lets each inverse patch
// see the result of later turns, then Git produces one atomic working-tree patch.
pub(super) fn capture(tmp: &Scratch, root: &Path, paths: &[String]) -> Result<String> {
    tmp.git(root, &["read-tree", "--empty"])?;
    let mut list = Vec::new();
    for path in paths {
        let path_on_disk = root.join(path);
        match std::fs::symlink_metadata(&path_on_disk) {
            Ok(meta) if meta.is_file() => {
                list.extend_from_slice(path.as_bytes());
                list.push(0);
            }
            Ok(_) => return Err(format!("{path} 不是普通文件，请手动检查")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
    }
    if !list.is_empty() {
        run(
            tmp.command(root).args([
                "add",
                "-A",
                "-f",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ]),
            Some(&list),
        )?;
    }
    tmp.tree(root)
}
#[cfg(test)]
pub(super) fn prepare(project: &Path, sources: Vec<Source>) -> Result<Plan> {
    prepare_roots(
        sources
            .into_iter()
            .map(|src| (project.to_owned(), src))
            .collect(),
    )
}

pub(super) fn prepare_roots(sources: Vec<(PathBuf, Source)>) -> Result<Plan> {
    let mut roots = HashMap::new();
    let mut groups = std::collections::BTreeMap::<PathBuf, Vec<(PathBuf, Source)>>::new();
    for (path, source) in sources {
        if !roots.contains_key(&path) {
            roots.insert(path.clone(), repo::root(&path)?);
        }
        groups
            .entry(roots[&path].clone())
            .or_default()
            .push((path, source));
    }
    let multiple = groups.len() > 1;
    let mut plan = Plan {
        roots: Vec::with_capacity(groups.len()),
        changes: Vec::new(),
    };
    for (root, sources) in groups {
        let (part, mut changes) = prepare_root(root, sources)?;
        if multiple {
            for file in &mut changes {
                file.path = part.root.join(&file.path).display().to_string();
                file.moved_from = file
                    .moved_from
                    .take()
                    .map(|path| part.root.join(path).display().to_string());
            }
        }
        plan.changes.extend(changes);
        plan.roots.push(part);
    }
    Ok(plan)
}

fn prepare_root(
    root: PathBuf,
    sources: Vec<(PathBuf, Source)>,
) -> Result<(RootPlan, Vec<AffectedFile>)> {
    let location = current(&root)?;
    let mut paths = HashSet::new();
    let mut patches = vec![];
    for (project, source) in sources {
        let patch = match source {
            Source::Diff(diff) => {
                let mut patch = String::new();
                diff.append_to(&mut patch)?;
                patch
            }
            Source::Change(v) => change(&root, &project, &v)?,
        };
        let files = diff::parse(&patch);
        if files.is_empty() {
            return Err("无法识别完整的轮次补丁".into());
        }
        for file in files {
            for name in file.old_path.iter().chain(&file.new_path) {
                paths.insert(relative(&root, &root, name)?);
            }
        }
        patches.push(patch);
    }
    let paths: Vec<_> = paths.into_iter().collect();
    let tmp = Scratch::new(&root)?;
    let after = capture(&tmp, &root, &paths)?;
    for patch in patches {
        run(
            tmp.command(&root)
                .args(["apply", "--cached", "--reverse", "--whitespace=nowarn"]),
            Some(patch.as_bytes()),
        )
        .map_err(|e| format!("文件冲突，{e}"))?;
    }
    let before = tmp.tree(&root)?;
    let patch = run(
        tmp.command(&root)
            .args(DIFF)
            .args(["--binary", "--full-index", &after, &before]),
        None,
    )?;
    if !patch.is_empty() {
        repo::apply(&root, &patch, &[], true)?;
    }
    let patch_text = String::from_utf8_lossy(&patch);
    let mut changes: Vec<AffectedFile> = diff::parse(&patch_text)
        .into_iter()
        .filter_map(|file| {
            let (path, moved_from) = match file.status {
                FileStatus::Deleted => (file.old_path?, None),
                FileStatus::Renamed => (file.new_path?, file.old_path),
                _ => (file.new_path.or(file.old_path)?, None),
            };
            Some(AffectedFile {
                path,
                moved_from,
                status: file.status,
            })
        })
        .collect();
    if changes.is_empty() && !patch.is_empty() {
        changes = paths
            .iter()
            .cloned()
            .map(|path| AffectedFile {
                path,
                moved_from: None,
                status: FileStatus::Modified,
            })
            .collect();
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((
        RootPlan {
            root,
            location,
            patch,
            paths,
            after,
            before,
        },
        changes,
    ))
}
