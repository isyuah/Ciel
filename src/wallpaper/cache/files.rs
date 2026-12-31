use super::super::Appearance;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const PROFILE_VERSION: &str = "v1-1080p-h264-noaudio";
const MAX_CACHE_FILES: usize = 6;
const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;

pub(super) fn cache_dir() -> io::Result<PathBuf> {
    Ok(Appearance::file()?.with_file_name("wallpaper-cache"))
}

fn cache_key(source: &Path) -> io::Result<String> {
    let meta = fs::metadata(source)?;
    let len = meta.len();
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let canonical = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(PROFILE_VERSION.as_bytes());
    hasher.update([0]);
    hasher.update(canonical.to_string_lossy().as_bytes());
    hasher.update([0]);
    hasher.update(len.to_le_bytes());
    hasher.update(modified.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

pub(super) fn cache_path_in(dir: &Path, source: &Path) -> io::Result<PathBuf> {
    Ok(dir.join(format!("{}.mp4", cache_key(source)?)))
}

fn remove_cached(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "删除视频缓存文件失败");
    }
}

pub(super) fn lookup(target: &Path) -> bool {
    let Ok(meta) = fs::metadata(target) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if meta.len() == 0 || meta.len() > MAX_CACHE_BYTES {
        remove_cached(target);
        return false;
    }
    // Persist recency across app restarts before the player opens the file.
    if let Err(error) = fs::File::options()
        .write(true)
        .open(target)
        .and_then(|file| file.set_modified(SystemTime::now()))
    {
        tracing::debug!(%error, "无法更新视频缓存使用时间");
    }
    true
}

pub(super) fn publish(tmp: tempfile::TempPath, target: &Path) -> io::Result<()> {
    let len = fs::metadata(&tmp)?.len();
    if len == 0 || len > MAX_CACHE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "视频缓存为空或超过磁盘预算",
        ));
    }
    // Never remove a valid file published by another instance.
    if let Err(err) = tmp.persist_noclobber(target)
        && !(err.error.kind() == io::ErrorKind::AlreadyExists && lookup(target))
    {
        return Err(err.error);
    }
    prune_dir(
        target.parent().unwrap(),
        target,
        MAX_CACHE_FILES,
        MAX_CACHE_BYTES,
    );
    Ok(())
}

/// Enforces `MAX_CACHE_FILES` and `MAX_CACHE_BYTES` in `dir`, keeping `keep` and removing oldest
/// cached `.mp4` files as well as stale `.tmp.mp4` artifacts.
fn prune_dir(dir: &Path, keep: &Path, max_files: usize, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut cached: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        if name.ends_with(".tmp.mp4") {
            if now.duration_since(modified).unwrap_or_default() > Duration::from_secs(3600) {
                remove_cached(&path);
            }
            continue;
        }
        if !name.ends_with(".mp4") {
            continue;
        }
        cached.push((path, meta.len(), modified));
    }
    // Sort pinned target first, then newest first so we keep recent files and evict from the tail.
    cached.sort_by(|a, b| {
        let a_pin = a.0 == keep;
        let b_pin = b.0 == keep;
        b_pin.cmp(&a_pin).then_with(|| b.2.cmp(&a.2))
    });
    let mut kept_files = 0usize;
    let mut kept_bytes = 0u64;
    for (path, len, _) in cached {
        if kept_files < max_files && kept_bytes.saturating_add(len) <= max_bytes {
            kept_files += 1;
            kept_bytes = kept_bytes.saturating_add(len);
        } else {
            remove_cached(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_deterministic_and_sensitive_to_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("clip.mp4");
        fs::write(&file, b"first-version").unwrap();
        let k1 = cache_path_in(dir.path(), &file).unwrap();
        let k2 = cache_path_in(dir.path(), &file).unwrap();
        assert_eq!(k1, k2);
        fs::write(&file, b"second-version-longer").unwrap();
        let k3 = cache_path_in(dir.path(), &file).unwrap();
        assert_ne!(k1, k3);
    }

    #[test]
    fn prune_dir_enforces_file_and_byte_caps_while_preserving_active_target() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("keep.mp4");
        fs::write(&keep, vec![1u8; 64]).unwrap();
        let mut others = Vec::new();
        for i in 0..4 {
            let p = dir.path().join(format!("old-{i}.mp4"));
            fs::write(&p, vec![2u8; 64]).unwrap();
            others.push(p);
        }
        prune_dir(dir.path(), &keep, 2, 128);
        assert!(keep.exists());
        let remaining = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .count();
        assert!(remaining <= 2);
    }

    #[test]
    fn hits_refresh_recency_and_oversized_publications_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let recent = dir.path().join("recent.mp4");
        let old = dir.path().join("old.mp4");
        let fresh = dir.path().join("fresh.mp4");
        for path in [&recent, &old, &fresh] {
            fs::write(path, [1; 5]).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(100))
                .unwrap();
        }
        assert!(lookup(&recent));
        prune_dir(dir.path(), &fresh, 2, 10);
        assert!(recent.exists() && fresh.exists() && !old.exists());
        let tmp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        tmp.as_file().set_len(MAX_CACHE_BYTES + 1).unwrap();
        assert!(publish(tmp.into_temp_path(), &old).is_err());
        assert!(!old.exists());
    }
}
