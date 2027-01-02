use super::{
    Preferences,
    feed::{self, Asset, Release},
};
use anyhow::{Result, ensure};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

#[cfg(target_os = "linux")]
mod deb;
#[cfg(target_os = "linux")]
pub use deb::{Prepared, installed_version, prepare};
#[cfg(not(target_os = "linux"))]
mod velopack;
#[cfg(all(test, windows))]
pub use velopack::installation;
#[cfg(not(target_os = "linux"))]
pub use velopack::{Prepared, installed_version, prepare};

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
    #[cfg(not(target_os = "linux"))]
    Delta(u8),
    #[cfg(not(target_os = "linux"))]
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

#[test]
fn cached_packages_must_match_a_signed_size_and_hash() {
    use std::fs;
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
