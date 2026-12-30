use super::*;

pub(super) fn relative(root: &Path, project: &Path, name: &str) -> Result<String> {
    let path = project.join(name);
    let rel = if let Ok(rel) = path.strip_prefix(root) {
        rel.to_path_buf()
    } else {
        // Git can expand a Windows short path or drop its verbatim prefix.
        // Resolve only the directories: a deleted file may no longer exist.
        let outside = |_| format!("补丁路径超出仓库，{name}");
        let suffix = path.strip_prefix(project).map_err(outside)?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let project = project.canonicalize().map_err(|e| e.to_string())?;
        project.strip_prefix(root).map_err(outside)?.join(suffix)
    };
    if rel.as_os_str().is_empty()
        || rel.components().any(|p| {
            !matches!(p, Component::Normal(_)) || p.as_os_str().eq_ignore_ascii_case(".git")
        })
    {
        return Err(format!("无效的补丁路径，{name}"));
    }
    Ok(rel
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/"))
}
pub(super) fn change(root: &Path, project: &Path, v: &Value) -> Result<String> {
    let src = v["diff"].as_str().ok_or("文件补丁缺少内容")?;
    let path = relative(root, project, v["path"].as_str().ok_or("文件补丁缺少路径")?)?;
    let moved = v["kind"]["move_path"]
        .as_str()
        .map(|p| relative(root, project, p))
        .transpose()?;
    let (mut file, status) = match v["kind"]["type"].as_str() {
        Some("add") => (FileDiff::from_texts(&path, "", src), FileStatus::Added),
        Some("delete") => (FileDiff::from_texts(&path, src, ""), FileStatus::Deleted),
        Some("update") => {
            let file = if src.is_empty() && moved.is_some() {
                FileDiff::from_texts(&path, "", "")
            } else {
                let patch = if src.starts_with("@@ ") {
                    format!("--- a/file\n+++ b/file\n{src}")
                } else {
                    src.to_owned()
                };
                let mut files = diff::parse(&patch);
                if files.len() != 1 || files[0].hunks.is_empty() {
                    return Err(format!("{path} 的修改缺少完整补丁"));
                }
                files.pop().unwrap()
            };
            (
                file,
                if moved.is_some() {
                    FileStatus::Renamed
                } else {
                    FileStatus::Modified
                },
            )
        }
        _ => return Err("未知文件修改类型".into()),
    };
    file.status = status;
    file.old_path = (status != FileStatus::Added).then(|| path.clone());
    file.new_path = (status != FileStatus::Deleted).then_some(moved.unwrap_or(path));
    Ok(file.patch())
}
