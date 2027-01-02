use std::{env, io, path::PathBuf};

fn home() -> io::Result<PathBuf> {
    env::home_dir().ok_or_else(|| io::Error::other("找不到用户主目录"))
}

#[cfg(target_os = "linux")]
fn xdg(key: &str, default: &str) -> io::Result<PathBuf> {
    match env::var_os(key)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
    {
        Some(dir) => Ok(dir),
        None => Ok(home()?.join(default)),
    }
}

pub fn benchmark_data() -> Option<PathBuf> {
    if !crate::benchmarking() {
        return None;
    }
    env::var_os("CIEL_BENCH_DIR").map(PathBuf::from)
}

pub fn data() -> io::Result<PathBuf> {
    if let Some(dir) = benchmark_data() {
        return Ok(dir);
    }
    #[cfg(windows)]
    let root = match env::var_os("LOCALAPPDATA") {
        Some(dir) => PathBuf::from(dir),
        None => home()?.join(".config"),
    };
    #[cfg(target_os = "linux")]
    let root = xdg("XDG_CONFIG_HOME", ".config")?;
    #[cfg(target_os = "macos")]
    let root = home()?.join("Library/Application Support");
    Ok(root.join("Ciel"))
}

#[cfg(unix)]
pub fn cache() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let root = xdg("XDG_CACHE_HOME", ".cache")?;
    #[cfg(target_os = "macos")]
    let root = home()?.join("Library/Caches");
    Ok(root.join("Ciel"))
}

pub fn logs() -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    return Ok(home()?.join("Library/Logs/Ciel"));
    #[cfg(not(target_os = "macos"))]
    Ok(data()?.join("logs"))
}
