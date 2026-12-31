use rune_url::{Host, Url};
use std::path::Path;

pub fn web(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port() != Some(0))
    .then_some(url)
}
pub fn local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => {
            let name = domain.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => false,
    }
}
pub fn html(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "htm" | "html" | "xhtml"))
}
pub fn parse(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(url) = web(value) {
        return Some(url.into_string());
    }
    if let Ok(url) = Url::parse(value)
        && url.scheme() == "file"
        && url.host_str().is_none_or(str::is_empty)
    {
        let path = url.to_file_path().ok()?;
        return (html(&path) && path.is_file()).then(|| url.into_string());
    }
    let path = Path::new(value);
    if path.is_absolute() {
        if html(path) && path.is_file() {
            return Url::from_file_path(path).ok().map(Url::into_string);
        }
        return None;
    }
    if value.contains("://")
        || value.contains(char::is_whitespace)
        || value.starts_with(['/', '\\'])
    {
        return None;
    }
    let url = web(&format!("http://{value}"))?;
    if local(&url) {
        Some(url.into_string())
    } else {
        web(&format!("https://{value}")).map(Url::into_string)
    }
}
pub fn public_label(value: &str) -> String {
    value
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .chars()
        .take(512)
        .collect()
}
pub fn detected(output: &str) -> Option<String> {
    output.split_whitespace().rev().find_map(|word| {
        let word = word
            .trim_start_matches(['(', '<', '"', '\''])
            .trim_end_matches([')', '>', '"', '\'', ',', ';', '。']);
        let word = word
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(word);
        let mut url = if word.starts_with("localhost:")
            || (word.starts_with("127.") && word.contains(':'))
            || word.starts_with("0.0.0.0:")
            || word.starts_with("[::1]:")
            || word.starts_with("[::]:")
        {
            web(&format!("http://{word}"))?
        } else if word.starts_with("http://") || word.starts_with("https://") {
            web(word)?
        } else {
            return None;
        };
        if !local(&url) {
            return None;
        }
        match url.host() {
            Some(Host::Ipv4(ip)) if ip.is_unspecified() => url.set_host(Some("127.0.0.1")).ok()?,
            Some(Host::Ipv6(ip)) if ip.is_unspecified() => url.set_host(Some("[::1]")).ok()?,
            _ => (),
        }
        Some(url.into_string())
    })
}
