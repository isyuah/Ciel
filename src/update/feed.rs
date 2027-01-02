use super::Preferences;
use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signature, VerifyingKey, pkcs8::DecodePublicKey};
use rune_url::Url;
use semver::Version;
use serde::Deserialize;
use std::{io::Read, time::Duration};
use ureq::{
    Agent, Body,
    tls::{TlsConfig, TlsProvider},
};

pub const RELEASES: &str = "https://github.com/isyuah/Ciel/releases";
pub const ID: &str = "CielApp";
#[cfg(target_os = "macos")]
pub const PLATFORM: &str = "macos-arm64";
#[cfg(target_os = "macos")]
const MANIFEST: &str = "latest-macos-arm64-dmg.json";
#[cfg(target_os = "macos")]
pub const INSTALLER: &str = "Ciel-macos-arm64.dmg";
#[cfg(target_os = "linux")]
pub const INSTALLER: &str = "ciel_amd64.deb";
#[cfg(target_os = "linux")]
pub const PLATFORM: &str = "linux-amd64";
#[cfg(windows)]
pub const PLATFORM: &str = "win-x64";
#[cfg(target_os = "linux")]
const MANIFEST: &str = "latest-linux-amd64-deb.json";
#[cfg(windows)]
const MANIFEST: &str = "latest.json";
const KEY: &str = include_str!("../../assets/update-public.pem");
const MANIFEST_LIMIT: u64 = 256 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl Asset {
    fn validate(&self, expected: &str) -> Result<()> {
        ensure!(self.file == expected, "更新包文件名无效");
        ensure!((1..=2_147_483_648).contains(&self.size), "更新包大小无效");
        ensure!(
            self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "更新包 SHA-256 无效"
        );
        Ok(())
    }
}

#[cfg(windows)]
#[derive(Clone, Debug, Deserialize)]
pub struct Delta {
    pub from: Version,
    pub base: Asset,
    pub previous_rebuilt: Option<Asset>,
    pub patch: Asset,
    pub rebuilt: Asset,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    app: String,
    platform: String,
    channel: String,
    expires: i64,
    pub version: Version,
    pub notes: String,
    pub full: Asset,
    #[cfg(windows)]
    pub delta: Option<Delta>,
    #[cfg(unix)]
    delta: Option<serde::de::IgnoredAny>,
}

impl Release {
    pub fn fresh(&self) -> Result<()> {
        ensure!(
            self.expires > chrono::Utc::now().timestamp(),
            "更新清单已过期，请检查系统时间或重新检查更新"
        );
        Ok(())
    }

    pub(super) fn verify(
        bytes: &[u8],
        signature: &[u8],
        key: &VerifyingKey,
        preview: bool,
    ) -> Result<Self> {
        let signature = Signature::from_slice(signature).context("更新清单签名格式错误")?;
        key.verify_strict(bytes, &signature)
            .context("更新清单签名验证失败")?;
        let release: Self = serde_json::from_slice(bytes).context("更新清单格式错误")?;
        ensure!(
            release.app == ID && release.platform == PLATFORM,
            "更新清单不适用于此应用或平台"
        );
        let channel = if preview { "preview" } else { "stable" };
        ensure!(
            release.channel == channel
                && release.version.pre.is_empty() != preview
                && release.version.build.is_empty(),
            "版本号或发布通道不匹配"
        );
        release.validate_assets()?;
        Ok(release)
    }

    #[cfg(unix)]
    fn validate_assets(&self) -> Result<()> {
        ensure!(super::package::SUPPORTED, "安装包不适用于当前处理器");
        ensure!(self.delta.is_none(), "此平台不支持增量更新");
        self.full.validate(INSTALLER)
    }

    #[cfg(windows)]
    fn validate_assets(&self) -> Result<()> {
        let name = |version: &Version, kind: &str| format!("{ID}-{version}-{kind}.nupkg");
        self.full.validate(&name(&self.version, "full"))?;
        if let Some(delta) = &self.delta {
            ensure!(
                delta.from < self.version && delta.from.build.is_empty(),
                "增量更新的起始版本无效"
            );
            delta.base.validate(&name(&delta.from, "full"))?;
            if let Some(previous) = &delta.previous_rebuilt {
                previous.validate(&name(&delta.from, "full"))?;
            }
            delta.patch.validate(&name(&self.version, "delta"))?;
            delta.rebuilt.validate(&name(&self.version, "full"))?;
        }
        Ok(())
    }
}

pub fn proxy_url(template: &str, url: &str) -> Result<String> {
    let (prefix, suffix) = template
        .split_once("{url}")
        .context("代理模板需要包含 {url}")?;
    let base = Url::parse(prefix).map_err(|_| anyhow::anyhow!("请填写完整的 HTTPS 代理地址"))?;
    ensure!(
        prefix.starts_with("https://") && prefix[8..].contains('/'),
        "请在代理域名后添加 / 和 {{url}}"
    );
    ensure!(
        base.scheme() == "https"
            && base.host().is_some()
            && base.username().is_empty()
            && base.password().is_none()
            && base.fragment().is_none()
            && !suffix.contains("{url}")
            && !template.chars().any(char::is_whitespace),
        "请使用 HTTPS 代理地址并保留一个 {url}"
    );
    let address = format!("{prefix}{url}{suffix}");
    address
        .parse::<ureq::http::Uri>()
        .context("代理模板格式无效")?;
    Ok(address)
}

fn fetch(prefs: &Preferences, url: &str, seconds: u64) -> Result<Body> {
    let address = if prefs.proxy {
        proxy_url(&prefs.template, url)?
    } else {
        url.to_owned()
    };
    let agent: Agent = Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .build(),
        )
        .https_only(true)
        .max_redirects(6)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let response = agent
        .get(&address)
        .header("User-Agent", concat!("Ciel/", env!("CARGO_PKG_VERSION")))
        .header("Accept-Encoding", "identity")
        .call()?;
    ensure!(
        response.status().as_u16() == 200,
        "更新服务器返回 {}",
        response.status()
    );
    Ok(response.into_body())
}

fn manifest(prefs: &Preferences, preview: bool) -> Result<Option<Release>> {
    let path = if preview {
        "download/preview"
    } else {
        "latest/download"
    };
    let url = format!("{RELEASES}/{path}/{MANIFEST}");
    let mut body = match fetch(prefs, &url, 25) {
        Ok(body) => body,
        Err(error)
            if matches!(
                error.downcast_ref::<ureq::Error>(),
                Some(ureq::Error::StatusCode(404))
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let bytes = body.with_config().limit(MANIFEST_LIMIT).read_to_vec()?;
    let signature = fetch(prefs, &format!("{url}.sig"), 25)?
        .with_config()
        .limit(64)
        .read_to_vec()?;
    let key = VerifyingKey::from_public_key_pem(KEY).context("无法读取内置更新公钥")?;
    Ok(Some(Release::verify(&bytes, &signature, &key, preview)?))
}

pub fn check(prefs: &Preferences, current: &Version) -> Result<Option<Release>> {
    let stable = manifest(prefs, false)?;
    let preview = if prefs.preview {
        manifest(prefs, true)?
    } else {
        None
    };
    let newest = stable
        .into_iter()
        .chain(preview)
        .max_by(|a, b| a.version.cmp(&b.version))
        .context("未找到更新清单，请检查下载源或前往 GitHub 查看发布记录")?;
    if newest.version <= *current {
        return Ok(None);
    }
    newest.fresh()?;
    Ok(Some(newest))
}

pub fn package(prefs: &Preferences, version: &Version, asset: &Asset) -> Result<impl Read> {
    let url = format!("{RELEASES}/download/v{version}/{}", asset.file);
    Ok(fetch(prefs, &url, 900)?.into_reader().take(asset.size + 1))
}
