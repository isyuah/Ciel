use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(super) struct Listing {
    pub exists: bool,
    pub children: Vec<PathBuf>,
}

pub(super) enum Reply {
    Listed(Listing),
    Open(PathBuf),
}

pub(super) fn resolve(path: PathBuf, open: bool) -> io::Result<Reply> {
    let exists = match fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => true,
        Ok(_) => return Err(io::Error::other("该路径已被文件占用")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if open {
        if !exists {
            fs::create_dir_all(&path)?;
        }
        return Ok(Reply::Open(path));
    }
    let children = if exists {
        children(&path, "")?
    } else if let Some((parent, name)) = path.parent().zip(path.file_name()) {
        match children(parent, &name.to_string_lossy().to_lowercase()) {
            // Nested project paths can be created in one operation.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            result => result?,
        }
    } else {
        return Err(io::Error::other("找不到该目录"));
    };
    Ok(Reply::Listed(Listing { exists, children }))
}

fn children(base: &Path, prefix: &str) -> io::Result<Vec<PathBuf>> {
    let mut children = Vec::new();
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        if !prefix.is_empty()
            && !entry
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .starts_with(prefix)
        {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()) {
            children.push(entry.path());
        }
    }
    children.sort_by_cached_key(|p| p.file_name().unwrap().to_string_lossy().to_lowercase());
    Ok(children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_only_lists_matching_folders_and_creation_preserves_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Client");
        let file = root.path().join("cloud");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(root.path().join("server")).unwrap();
        fs::write(&file, "content").unwrap();
        let Reply::Listed(listing) = resolve(root.path().join("cl"), false).unwrap() else {
            panic!()
        };
        assert!(!listing.exists);
        assert_eq!(listing.children, [folder]);
        assert!(resolve(file.clone(), true).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "content");
    }
}
