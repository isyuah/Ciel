use super::{Preferences, Progress, Release, download, verified};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::{fs, path::PathBuf};

pub const SUPPORTED: bool = cfg!(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
));

pub struct Prepared {
    pub path: PathBuf,
}

pub fn installed_version() -> Option<Version> {
    SUPPORTED.then(|| Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
}

pub fn prepare(
    release: &Release,
    prefs: &Preferences,
    progress: impl Fn(Progress),
) -> Result<Prepared> {
    let current = installed_version().context("安装包不适用于当前处理器")?;
    ensure!(release.version > current, "请重新检查更新");
    release.fresh()?;
    let cache = crate::paths::cache()?.join("updates");
    fs::create_dir_all(&cache)?;
    #[cfg(target_os = "linux")]
    let path = cache.join(format!("ciel_{}_amd64.deb", release.version));
    #[cfg(target_os = "macos")]
    let path = cache.join(format!("Ciel-{}-macos-arm64.dmg", release.version));
    if verified(&path, &release.full, None).is_err() {
        let work = tempfile::tempdir_in(&cache)?;
        let staged = work.path().join(&release.full.file);
        download(prefs, &release.version, &release.full, &staged, |p| {
            progress(Progress::Full(p))
        })?;
        progress(Progress::Verifying);
        verified(&staged, &release.full, None)?;
        release.fresh()?;
        fs::rename(staged, &path).context("保存已验证的安装包失败")?;
    }
    Ok(Prepared { path })
}
