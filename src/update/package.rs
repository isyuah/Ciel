use super::{
    Preferences,
    feed::{self, Asset, Delta, Release},
};
use anyhow::{Context, Result, ensure};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Command,
};
use velopack::{
    UpdateManager, VelopackAsset,
    locator::{self, LocationContext, VelopackLocator},
    sources::NoneSource,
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

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(text, "{b:02x}").unwrap();
    }
    text
}

fn verified(path: &Path, full: &Asset, alternate: Option<&Asset>) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let mut file = options.open(path)?;
    let size = file.metadata()?.len();
    let candidates = [Some(full), alternate];
    ensure!(
        candidates.iter().flatten().any(|a| a.size == size),
        "更新包长度不匹配"
    );
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let digest = hex(&hash.finalize());
    ensure!(
        candidates
            .into_iter()
            .flatten()
            .any(|a| a.size == size && digest.eq_ignore_ascii_case(&a.sha256)),
        "更新包 SHA-256 校验失败"
    );
    Ok(file)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Full(u8),
    Delta(u8),
    Patching,
    Verifying,
}

fn download(
    prefs: &Preferences,
    version: &Version,
    asset: &Asset,
    path: &Path,
    mut progress: impl FnMut(u8),
) -> Result<()> {
    progress(0);
    let mut reader = feed::package(prefs, version, asset)?;
    let mut file = File::create_new(path)?;
    let mut buffer = [0; 64 * 1024];
    let mut total = 0;
    let mut percent = 0;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= asset.size, "更新包超出预期大小");
        file.write_all(&buffer[..count])?;
        let next = (total * 100 / asset.size) as u8;
        if next != percent {
            percent = next;
            progress(next);
        }
    }
    file.sync_all()?;
    Ok(())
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

#[test]
fn cached_packages_must_match_a_signed_size_and_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cached.nupkg");
    let asset = |data: &[u8]| Asset {
        file: String::new(),
        size: data.len() as u64,
        sha256: hex(&Sha256::digest(data)),
    };
    let full = asset(b"full");
    let rebuilt = asset(b"rebuilt");
    for bad in [b"fake".as_slice(), b"full-extra", b"rebuild"] {
        fs::write(&path, bad).unwrap();
        assert!(verified(&path, &full, Some(&rebuilt)).is_err());
    }
    fs::write(&path, b"rebuilt").unwrap();
    assert!(verified(&path, &full, Some(&rebuilt)).is_ok());
    assert!(verified(&path, &full, None).is_err());
}
