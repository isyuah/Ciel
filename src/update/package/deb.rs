use super::{Preferences, Progress, Release, download, verified};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::{env, fs, path::PathBuf};

pub struct Prepared {
    pub path: PathBuf,
}

pub fn installed_version() -> Option<Version> {
    cfg!(target_arch = "x86_64").then(|| Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
}

pub fn prepare(
    release: &Release,
    prefs: &Preferences,
    progress: impl Fn(Progress),
) -> Result<Prepared> {
    let current = installed_version().context("此安装包仅支持 amd64")?;
    ensure!(release.version > current, "请重新检查更新");
    release.fresh()?;
    let cache = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| env::home_dir().map(|dir| dir.join(".cache")))
        .context("找不到用户缓存目录")?
        .join("Ciel/updates");
    fs::create_dir_all(&cache)?;
    let path = cache.join(format!("ciel_{}_amd64.deb", release.version));
    if verified(&path, &release.full, None).is_err() {
        let work = tempfile::tempdir_in(&cache)?;
        let staged = work.path().join(&release.full.file);
        download(prefs, &release.version, &release.full, &staged, |p| {
            progress(Progress::Full(p))
        })?;
        progress(Progress::Verifying);
        verified(&staged, &release.full, None)?;
        release.fresh()?;
        fs::rename(staged, &path).context("保存已验证的 Debian 安装包失败")?;
    }
    Ok(Prepared { path })
}
