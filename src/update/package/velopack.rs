use super::feed::Delta;
use super::{Preferences, Progress, Release, download, feed, verified};
use ::velopack::{
    UpdateManager, VelopackAsset,
    locator::{self, LocationContext, VelopackLocator},
    sources::NoneSource,
};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::{
    fs::{self, File},
    path::Path,
    process::Command,
};

pub fn installation() -> Result<VelopackLocator> {
    let app = locator::auto_locate_app_manifest(LocationContext::FromCurrentExe)?;
    ensure!(
        app.get_manifest_id() == feed::ID
            && !app.get_is_portable()
            && cfg!(all(windows, target_arch = "x86_64")),
        "需要 Windows x64 安装版"
    );
    Ok(app)
}

// Keep the verified package read-only until Update.exe takes over after exit.
pub struct Prepared {
    _file: File,
    asset: VelopackAsset,
}

impl Prepared {
    #[cfg(test)]
    pub fn dummy() -> Self {
        Self {
            _file: tempfile::tempfile().unwrap(),
            asset: VelopackAsset::default(),
        }
    }

    pub fn apply(&self) -> Result<()> {
        let manager = UpdateManager::new(NoneSource {}, None, None)?;
        manager.wait_exit_then_apply_updates(
            &self.asset,
            false, // Show Velopack's file-in-use prompts and installation errors.
            true,
            std::iter::empty::<&str>(),
        )?;
        Ok(())
    }
}

pub fn installed_version() -> Option<Version> {
    installation().ok().map(|app| app.get_manifest_version())
}

fn patch(
    app: &VelopackLocator,
    prefs: &Preferences,
    version: &Version,
    delta: &Delta,
    dir: &Path,
    progress: &impl Fn(Progress),
) -> Result<()> {
    let base = app.get_packages_dir().join(&delta.base.file);
    let _base = verified(&base, &delta.base, delta.previous_rebuilt.as_ref())?;
    let patch = dir.join(&delta.patch.file);
    download(prefs, version, &delta.patch, &patch, |p| {
        progress(Progress::Delta(p))
    })?;
    let _delta = verified(&patch, &delta.patch, None)?;
    progress(Progress::Patching);
    let rebuilt = dir.join(&delta.rebuilt.file);
    let mut command = Command::new(app.get_update_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let result = command
        .args(["patch", "--old"])
        .arg(base)
        .arg("--delta")
        .arg(patch)
        .arg("--output")
        .arg(&rebuilt)
        .output()?;
    ensure!(result.status.success(), "合并增量包失败");
    verified(&rebuilt, &delta.rebuilt, None)?;
    Ok(())
}

pub fn prepare(
    release: &Release,
    prefs: &Preferences,
    progress: impl Fn(Progress),
) -> Result<Prepared> {
    let app = installation()?;
    let current = app.get_manifest_version();
    ensure!(release.version > current, "请重新检查更新");
    release.fresh()?;
    let _lock = app.try_get_exclusive_lock()?;
    let packages = app.get_packages_dir();
    let target = packages.join(&release.full.file);
    let alternate = release.delta.as_ref().map(|delta| &delta.rebuilt);
    let file = match verified(&target, &release.full, alternate) {
        Ok(file) => file,
        Err(_) => {
            let work = tempfile::tempdir_in(&packages)?;
            let rebuilt = release.delta.as_ref().is_some_and(|delta| {
                delta.from == current
                    && delta.patch.size < release.full.size
                    && patch(&app, prefs, &release.version, delta, work.path(), &progress).is_ok()
            });
            let staged = if rebuilt {
                work.path().join(&release.full.file)
            } else {
                let path = work.path().join("download.partial");
                download(prefs, &release.version, &release.full, &path, |p| {
                    progress(Progress::Full(p))
                })?;
                progress(Progress::Verifying);
                verified(&path, &release.full, None)?;
                path
            };
            if target.exists() {
                fs::remove_file(&target).context("无法替换损坏的缓存更新包")?;
            }
            fs::rename(staged, &target).context("保存已验证更新包失败")?;
            verified(&target, &release.full, alternate)?
        }
    };
    Ok(Prepared {
        _file: file,
        asset: VelopackAsset {
            FileName: release.full.file.clone(),
            ..Default::default()
        },
    })
}
