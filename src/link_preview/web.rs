use super::{Content, Failure, Fetched, Source, local};
use encoding_rs::{Encoding, UTF_8};
use html5gum::{DefaultEmitter, IoReader, Token, Tokenizer};
use rune_url::{Host, Url, percent_decode_str};
use std::{
    io::Read,
    net::IpAddr,
    time::{Duration, Instant},
};
use ureq::{
    Agent, Body,
    config::Config,
    http::{Response, Uri},
    tls::{TlsConfig, TlsProvider},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

const HEAD_LIMIT: u64 = 128 * 1024;
const IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const REDIRECTS: usize = 3;
const BLOCKED_PRIVATE_MSG: &str = "private address blocked";

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_loopback()
                && !ip.is_private()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    ip.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                )
        }
        // Only globally routed unicast, excluding transition and documentation networks.
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}
fn allowed(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return false;
    }
    match url.host() {
        Some(Host::Domain(name)) => {
            let host = name.trim_end_matches('.');
            !host.is_empty()
                && host != "localhost"
                && !host.ends_with(".localhost")
                && !host.ends_with(".local")
        }
        Some(Host::Ipv4(ip)) => public(ip.into()),
        Some(Host::Ipv6(ip)) => public(ip.into()),
        None => false,
    }
}
pub(super) fn is_allowed(url: &Url) -> bool {
    allowed(url)
}
// Filter direct socket candidates, so the connector cannot perform a second DNS lookup.
// When an explicit environment proxy is configured, allow resolving the proxy's own address
// while keeping `allowed(&url)` and direct (`NO_PROXY`) target checks intact.
#[derive(Debug)]
struct PublicResolver;
impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if config.proxy().is_some_and(|proxy| proxy.uri() == uri) {
            return Ok(addresses);
        }
        if addresses.iter().any(|addr| !public(addr.ip())) {
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                BLOCKED_PRIVATE_MSG,
            )));
        }
        Ok(addresses)
    }
}
fn next_redirect(base: &Url, location: &str, followed: usize) -> Result<Url, Failure> {
    if followed >= REDIRECTS {
        return Err(Failure::TooManyRedirects);
    }
    let next = base.join(location).map_err(|_| Failure::Unavailable)?;
    if !allowed(&next) {
        return Err(Failure::BlockedPrivate);
    }
    Ok(next)
}
fn header<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}
fn build_agent(proxy: Option<ureq::Proxy>) -> Agent {
    let config = Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .build(),
        )
        .proxy(proxy)
        .max_redirects(0)
        .timeout_resolve(Some(Duration::from_secs(3)))
        .timeout_connect(Some(Duration::from_secs(3)))
        .build();
    Agent::with_parts(config, DefaultConnector::default(), PublicResolver)
}
fn shared_agent() -> &'static Agent {
    static AGENT: std::sync::OnceLock<Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| build_agent(ureq::Proxy::try_from_env()))
}
fn classify_error(err: ureq::Error) -> Failure {
    match err {
        ureq::Error::StatusCode(code) => Failure::HttpStatus(code),
        ureq::Error::Timeout(_) => Failure::Timeout,
        ureq::Error::TooManyRedirects | ureq::Error::RedirectFailed => Failure::TooManyRedirects,
        ureq::Error::Tls(_) | ureq::Error::NativeTls(_) | ureq::Error::Der(_) => Failure::Tls,
        ureq::Error::Io(io_err)
            if io_err.kind() == std::io::ErrorKind::PermissionDenied
                && io_err.to_string() == BLOCKED_PRIVATE_MSG =>
        {
            Failure::BlockedPrivate
        }
        ureq::Error::Io(io_err) if io_err.kind() == std::io::ErrorKind::TimedOut => {
            Failure::Timeout
        }
        ureq::Error::BodyExceedsLimit(_) | ureq::Error::LargeResponseHeader(..) => {
            Failure::UnsupportedContent
        }
        _ => Failure::Network,
    }
}

fn get_with(
    agent: &Agent,
    mut url: Url,
    accept: &str,
    deadline: Instant,
) -> Result<(Url, Response<Body>), Failure> {
    if !allowed(&url) {
        return Err(Failure::BlockedPrivate);
    }
    for followed in 0..=REDIRECTS {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(Failure::Timeout)?;
        url.set_fragment(None);
        let response = agent
            .get(url.as_str())
            .config()
            .timeout_global(Some(remaining))
            .build()
            .header(
                "User-Agent",
                concat!("Ciel/", env!("CARGO_PKG_VERSION"), " (Link Preview)"),
            )
            .header("Accept", accept)
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(classify_error)?;
        if response.status().is_success() {
            return Ok((url, response));
        }
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(Failure::HttpStatus(response.status().as_u16()));
        }
        let location = header(&response, "location").ok_or(Failure::Unavailable)?;
        url = next_redirect(&url, location, followed)?;
    }
    Err(Failure::TooManyRedirects)
}
fn length(response: &Response<Body>) -> Option<u64> {
    header(response, "content-length")?.parse().ok()
}
fn mime(response: &Response<Body>) -> String {
    header(response, "content-type")
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap()
        .trim()
        .to_ascii_lowercase()
}
fn bounded(reader: impl Read, length: Option<u64>, limit: u64) -> Option<Vec<u8>> {
    if length.is_some_and(|n| n > limit) {
        return None;
    }
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit && !bytes.is_empty()).then_some(bytes)
}
pub(super) fn api(url: Url, accept: &str, limit: u64) -> Option<Vec<u8>> {
    let (_, response) = get_with(shared_agent(), url, accept, Instant::now() + TIMEOUT).ok()?;
    let len = length(&response);
    bounded(response.into_body().into_reader(), len, limit)
}
fn image(response: Response<Body>) -> Option<Vec<u8>> {
    if !mime(&response).starts_with("image/") {
        return None;
    }
    let len = length(&response);
    bounded(response.into_body().into_reader(), len, IMAGE_LIMIT)
}
fn charset(content_type: &str) -> Option<&'static Encoding> {
    content_type.split(';').skip(1).find_map(|param| {
        let (key, value) = param.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("charset") {
            return None;
        }
        Encoding::for_label(value.trim().trim_matches(['\'', '"']).as_bytes())
    })
}
#[derive(Default)]
struct Head {
    titles: [String; 3],
    descriptions: [String; 3],
    site: String,
    cover: String,
    encoding: Option<&'static Encoding>,
}
fn parse_head(reader: impl Read) -> Option<Head> {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let mut head = Head::default();
    let mut in_title = false;
    let input = IoReader::new_with_buffer_size::<2048>(reader);
    for token in Tokenizer::new_with_emitter(input, emitter) {
        match token.ok()? {
            Token::EndTag(tag) if tag.name == b"head" => break,
            Token::StartTag(tag) if tag.name == b"body" => break,
            Token::StartTag(tag) if tag.name == b"title" => in_title = head.titles[2].is_empty(),
            Token::EndTag(tag) if tag.name == b"title" => in_title = false,
            Token::String(bytes) if in_title => {
                head.titles[2].push_str(&String::from_utf8_lossy(&bytes))
            }
            Token::StartTag(tag) if tag.name == b"meta" => {
                let attr = |key: &[u8]| tag.attributes.get(key).map(|v| String::from_utf8_lossy(v));
                if head.encoding.is_none() {
                    head.encoding = attr(b"charset")
                        .and_then(|name| Encoding::for_label(name.as_bytes()))
                        .or_else(|| charset(&attr(b"content")?));
                }
                let Some(key) = attr(b"property").or_else(|| attr(b"name")) else {
                    continue;
                };
                let Some(value) = attr(b"content") else {
                    continue;
                };
                let field = match key.trim().to_ascii_lowercase().as_str() {
                    "og:title" => &mut head.titles[0],
                    "twitter:title" => &mut head.titles[1],
                    "og:description" => &mut head.descriptions[0],
                    "twitter:description" => &mut head.descriptions[1],
                    "description" => &mut head.descriptions[2],
                    "og:site_name" => &mut head.site,
                    "og:image" => &mut head.cover,
                    _ => continue,
                };
                if field.is_empty() {
                    *field = value.trim().into()
                }
            }
            _ => (),
        }
    }
    Some(head)
}
// Keep the bounded prefix for a second pass only when a page declares a legacy charset.
struct Prefix<R> {
    reader: R,
    bytes: Vec<u8>,
}
impl<R: Read> Read for Prefix<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.reader.read(buf)?;
        self.bytes.extend_from_slice(&buf[..n]);
        Ok(n)
    }
}
fn head(reader: impl Read, content_type: &str) -> Option<Head> {
    let mut prefix = Prefix {
        reader: reader.take(HEAD_LIMIT),
        bytes: Vec::new(),
    };
    let head = parse_head(&mut prefix)?;
    let encoding = Encoding::for_bom(&prefix.bytes)
        .map(|(enc, _)| enc)
        .or_else(|| charset(content_type))
        .or(head.encoding)
        .unwrap_or(UTF_8);
    if encoding == UTF_8 {
        return Some(head);
    }
    let (text, _, _) = encoding.decode(&prefix.bytes);
    parse_head(text.as_bytes())
}
pub(super) fn shorten(s: &str, limit: usize) -> String {
    let mut text = s
        .split_whitespace()
        .take(limit)
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((at, _)) = text.char_indices().nth(limit) {
        text.truncate(at);
        text.push('…');
    }
    text
}
fn first(values: [String; 3], limit: usize) -> String {
    values
        .iter()
        .find(|v| !v.trim().is_empty())
        .map(|v| shorten(v, limit))
        .unwrap_or_default()
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PageKind {
    Web,
    File {
        kind_label: String,
        size: Option<String>,
    },
}

pub(super) struct Page {
    pub site: String,
    pub title: String,
    pub description: String,
    pub url: String,
    pub kind: PageKind,
    pub github_host: bool,
}

fn sanitize_filename(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(['"', '\''])
        .rsplit(['/', '\\'])
        .next()?
        .trim();
    if trimmed.is_empty() || matches!(trimmed, "." | "..") || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(shorten(trimmed, 120))
}

fn content_disposition_filename(header_value: &str) -> Option<String> {
    let mut extended = None;
    let mut plain = None;
    for part in header_value.split(';').skip(1) {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key == "filename*" {
            let encoded = value
                .split_once("''")
                .map_or(value, |(_, rest)| rest)
                .trim_matches(['"', '\'']);
            if let Ok(decoded) = percent_decode_str(encoded).decode_utf8() {
                extended = sanitize_filename(&decoded);
            }
        } else if key == "filename" && plain.is_none() {
            let cleaned = value.trim_matches(['"', '\'']);
            let decoded = percent_decode_str(cleaned)
                .decode_utf8()
                .map_or_else(|_| cleaned.to_owned(), |s| s.into_owned());
            plain = sanitize_filename(&decoded);
        }
    }
    extended.or(plain)
}

fn query_disposition_filename(url: &Url) -> Option<String> {
    let query = url.query()?;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case("response-content-disposition") {
            let value = value.replace('+', " ");
            let decoded = percent_decode_str(&value).decode_utf8().ok()?;
            if let Some(name) = content_disposition_filename(&decoded) {
                return Some(name);
            }
        }
    }
    None
}

fn path_filename(url: &Url) -> Option<String> {
    let segment = url.path().trim_end_matches('/').rsplit('/').next()?;
    let decoded = percent_decode_str(segment).decode_utf8().ok()?;
    sanitize_filename(&decoded)
}

fn resolve_filename(response: &Response<Body>, original: &Url, resolved: &Url) -> String {
    header(response, "content-disposition")
        .and_then(content_disposition_filename)
        .or_else(|| query_disposition_filename(resolved))
        .or_else(|| query_disposition_filename(original))
        .or_else(|| path_filename(original))
        .or_else(|| path_filename(resolved))
        .unwrap_or_else(|| "下载文件".into())
}

fn friendly_file_kind(mime: &str, filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    for (suffix, label) in [
        (".tar.gz", "TAR.GZ 压缩包"),
        (".tar.xz", "TAR.XZ 压缩包"),
        (".tar.zst", "TAR.ZST 压缩包"),
        (".tar.bz2", "TAR.BZ2 压缩包"),
    ] {
        if lower.ends_with(suffix) {
            return label.into();
        }
    }
    if let Some((_, ext)) = filename.rsplit_once('.')
        && (1..=10).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return match ext.to_ascii_lowercase().as_str() {
            "exe" | "msi" => "Windows 安装包".into(),
            "dmg" | "pkg" => "macOS 安装包".into(),
            "appimage" | "deb" | "rpm" => "Linux 安装包".into(),
            "zip" | "7z" | "rar" | "gz" | "xz" | "zst" => {
                format!("{} 压缩包", ext.to_ascii_uppercase())
            }
            "pdf" => "PDF 文档".into(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" => {
                format!("{} 图片", ext.to_ascii_uppercase())
            }
            "mp4" | "webm" | "mov" | "mkv" => format!("{} 视频", ext.to_ascii_uppercase()),
            "mp3" | "wav" | "ogg" | "flac" | "m4a" | "opus" => {
                format!("{} 音频", ext.to_ascii_uppercase())
            }
            other => format!("{} 文件", other.to_ascii_uppercase()),
        };
    }
    match mime {
        "application/octet-stream" => "二进制文件".into(),
        "application/pdf" => "PDF 文档".into(),
        "application/zip" => "ZIP 压缩包".into(),
        "application/json" => "JSON 文件".into(),
        "text/plain" => "纯文本".into(),
        _ if mime.starts_with("image/") => {
            let sub = mime.trim_start_matches("image/").to_ascii_uppercase();
            format!("{sub} 图片")
        }
        _ => mime.to_owned(),
    }
}

fn is_github_host(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "github.com"
            || host.ends_with(".github.com")
            || host.ends_with(".githubusercontent.com")
    })
}

fn clean_display_url(url: &Url) -> String {
    let mut clean = url.clone();
    if clean.query().is_some_and(|q| q.len() > 80) {
        clean.set_query(None);
    }
    clean.to_string()
}

fn fetch_with(agent: &Agent, original: &Url) -> Result<Fetched, Failure> {
    let deadline = Instant::now() + TIMEOUT;
    let (resolved, response) = get_with(
        agent,
        original.clone(),
        "text/html,application/xhtml+xml,image/*;q=0.9,*/*;q=0.5",
        deadline,
    )?;
    let kind = mime(&response);
    let mut picture = None;
    if matches!(kind.as_str(), "text/html" | "application/xhtml+xml") {
        let mut site = resolved
            .host_str()
            .ok_or(Failure::UnsupportedContent)?
            .to_owned();
        let content_type = header(&response, "content-type")
            .unwrap_or("text/html")
            .to_owned();
        let head = head(response.into_body().into_reader(), &content_type)
            .ok_or(Failure::UnsupportedContent)?;
        let title = first(head.titles, 150);
        let description = first(head.descriptions, 200);
        if !head.site.is_empty() {
            site = shorten(&head.site, 64);
        }
        if !head.cover.is_empty()
            && let Ok(cover) = resolved.join(&head.cover)
            && let Ok((_, response)) = get_with(agent, cover, "image/*", deadline)
        {
            picture = image(response);
        }
        return Ok(Fetched {
            content: Content::Web(Page {
                site,
                title,
                description,
                url: clean_display_url(&resolved),
                kind: PageKind::Web,
                github_host: is_github_host(&resolved),
            }),
            image: picture.map(Source::Bytes),
        });
    }
    let filename = resolve_filename(&response, original, &resolved);
    let mut len = length(&response);
    if kind.starts_with("image/") {
        picture = image(response);
        if let Some(bytes) = &picture {
            len = Some(bytes.len() as u64);
        }
    }
    let site = original
        .host_str()
        .or_else(|| resolved.host_str())
        .ok_or(Failure::UnsupportedContent)?
        .to_owned();
    let kind_label = friendly_file_kind(&kind, &filename);
    Ok(Fetched {
        content: Content::Web(Page {
            site,
            title: filename,
            description: String::new(),
            url: clean_display_url(original),
            kind: PageKind::File {
                kind_label,
                size: len.map(local::size),
            },
            github_host: is_github_host(original) || is_github_host(&resolved),
        }),
        image: picture.map(Source::Bytes),
    })
}

pub(super) fn fetch_result(original: &Url) -> Result<Fetched, Failure> {
    fetch_with(shared_agent(), original)
}

pub(super) fn fetch(original: &Url) -> Option<Fetched> {
    fetch_result(original).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_http_destinations_and_redirects() {
        let base = Url::parse("https://example.com/a/b").unwrap();
        assert!(allowed(&base));
        assert_eq!(
            next_redirect(&base, "../next", REDIRECTS - 1)
                .unwrap()
                .as_str(),
            "https://example.com/next"
        );
        for url in [
            "file:///tmp/a",
            "ftp://example.com/x",
            "javascript:bad",
            "https://user@example.com",
            "http://localhost./",
            "http://abc.localhost",
            "http://127.10.0.1",
            "http://127.1",
            "http://2130706433",
            "http://0x7f000001",
            "http://0.0.0.0",
            "http://10.1.2.3",
            "http://172.31.0.1",
            "http://192.168.1.1",
            "http://169.254.169.254",
            "http://100.64.0.1",
            "http://[::1]",
            "http://[::ffff:127.0.0.1]",
            "http://[fd00::42]",
            "http://[fe80::1]",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap()), "{url}");
            assert_eq!(
                next_redirect(&base, url, 0),
                Err(Failure::BlockedPrivate),
                "{url}"
            );
        }
        assert_eq!(
            next_redirect(&base, "//127.0.0.1/x", 1),
            Err(Failure::BlockedPrivate)
        );
        assert!(public("2606:4700:4700::1111".parse().unwrap()));
        assert!(public("8.8.8.8".parse().unwrap()));
    }
    #[test]
    fn head_stream_priorities_entities_and_early_stop() {
        let html = r#"<HEAD><title>fallback</title><!-- <meta property=og:title content=wrong> -->
            <script>let test = '</head>';</script>
            <META name=twitter:title content=twitter><meta name='description' content='last'>
            <meta content='A &amp; B &#x1f600;' property='og:title'><meta name=twitter:description content='second'>
            <meta property=og:description content='&quot;first&quot; &copy;'>
            <meta property='og:site_name' content='Site'><meta property='og:image' content='../a.png'>
            </HeAd>"#.to_owned() + &"x".repeat(200000);
        let mut stream = html.as_bytes();
        let h = head(&mut stream, "text/html").unwrap();
        assert_eq!(first(h.titles, 100), "A & B 😀");
        assert_eq!(first(h.descriptions, 100), "\"first\" ©");
        assert_eq!(h.site, "Site");
        assert_eq!(h.cover, "../a.png");
        assert!(html.len() - stream.len() <= 2048);
    }
    #[test]
    fn head_limits_and_fallbacks() {
        let data = "<title>Hi &lt;x&gt;</title><meta name=description content=ok>".to_owned()
            + &" ".repeat(200000)
            + "<meta property=og:title content=late>";
        let mut stream = data.as_bytes();
        let h = head(&mut stream, "").unwrap();
        assert_eq!(data.len() - stream.len(), HEAD_LIMIT as usize);
        assert_eq!(first(h.titles, 100), "Hi <x>");
        assert_eq!(first(h.descriptions, 100), "ok");
        let html =
            b"<meta charset=windows-1252><meta name=twitter:title content='caf\xe9 &amp; tea'>\
            <meta name=twitter:description content=second>";
        let h = head(html.as_slice(), "").unwrap();
        assert_eq!(first(h.titles, 100), "café & tea");
        assert_eq!(first(h.descriptions, 100), "second");
    }
    #[test]
    fn image_decode_requires_an_image_response_and_preserves_source_size() {
        let response = |mime: &str| {
            Response::builder()
                .header("content-type", mime)
                .body(Body::builder().data(crate::ui::LOGO))
                .unwrap()
        };
        assert!(image(response("application/octet-stream")).is_none());
        let data = image(response("IMAGE/PNG; charset=binary")).unwrap();
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let local = local::fetch(std::path::Path::new("assets/ciel.png"), None)
            .unwrap()
            .decode(&cache);
        let remote = Fetched {
            content: Content::Web(Page {
                site: "example.com".into(),
                title: "a.png".into(),
                description: String::new(),
                url: "https://example.com/a.png".into(),
                kind: PageKind::File {
                    kind_label: "PNG 图片".into(),
                    size: None,
                },
                github_host: false,
            }),
            image: Some(Source::Bytes(data)),
        }
        .decode(&cache);
        let local = local.image.as_ref().unwrap();
        let remote = remote.image.as_ref().unwrap();
        local.wait().unwrap();
        remote.wait().unwrap();
        assert_eq!(
            local.intrinsic_size().unwrap(),
            remote.intrinsic_size().unwrap()
        );
        assert!(remote.size().unwrap().iter().all(|&v| v <= 512));
    }
    #[test]
    fn rejects_oversize_streams_even_without_a_length() {
        let mut body = &b"123456789"[..];
        assert!(bounded(&mut body, Some(9), 5).is_none());
        assert_eq!(body.len(), 9);
        assert!(bounded(&mut body, None, 5).is_none());
        assert_eq!(body, b"789");
        assert_eq!(bounded(body, None, 3).unwrap(), b"789");
    }

    #[test]
    fn resolves_real_filename_and_friendly_kind_across_cdn_redirects() {
        let original = Url::parse(
            "https://github.com/isyuah/Ciel/releases/download/v0.2.0/Ciel-0.2.0-win-x64-Setup.exe",
        )
        .unwrap();
        let cdn_with_query = Url::parse(
            "https://release-assets.githubusercontent.com/github-production-release-asset-123/ef679c83-a313-4a52-8f54-e4d88a212504?response-content-disposition=attachment%3B%20filename%3DCiel-0.2.0-Setup.exe&sig=abc",
        )
        .unwrap();
        let cdn_plain = Url::parse(
            "https://release-assets.githubusercontent.com/github-production-release-asset-123/ef679c83-a313-4a52-8f54-e4d88a212504",
        )
        .unwrap();
        let resp_utf8 = Response::builder()
            .header(
                "content-disposition",
                "attachment; filename=\"fallback.exe\"; filename*=UTF-8''Ciel-%E5%AE%89%E8%A3%85%E5%8C%85.exe",
            )
            .body(Body::builder().data(b""))
            .unwrap();
        assert_eq!(
            resolve_filename(&resp_utf8, &original, &cdn_plain),
            "Ciel-安装包.exe"
        );
        let resp_empty = Response::builder().body(Body::builder().data(b"")).unwrap();
        assert_eq!(
            resolve_filename(&resp_empty, &original, &cdn_with_query),
            "Ciel-0.2.0-Setup.exe"
        );
        assert_eq!(
            resolve_filename(&resp_empty, &original, &cdn_plain),
            "Ciel-0.2.0-win-x64-Setup.exe"
        );
        assert_eq!(
            friendly_file_kind("application/octet-stream", "Ciel-0.2.0-win-x64-Setup.exe"),
            "Windows 安装包"
        );
        assert_eq!(
            friendly_file_kind("application/octet-stream", "archive.tar.gz"),
            "TAR.GZ 压缩包"
        );
        assert_eq!(
            friendly_file_kind("application/octet-stream", "noext"),
            "二进制文件"
        );
    }

    #[test]
    fn proxy_allows_public_targets_while_blocking_private_urls_and_direct_private_dns() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
            },
            thread,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_thread = hits.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            hits_thread.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 0 {
                if line == "\r\n" || line == "\n" {
                    break;
                }
                line.clear();
            }
            let body = "<html><head><title>Proxy Page</title><meta name=\"description\" content=\"Via proxy\"></head></html>";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let proxy = ureq::Proxy::new(&format!("http://{addr}")).unwrap();
        let proxied_agent = build_agent(Some(proxy));

        // Private targets are still blocked before ever touching the configured proxy.
        let blocked = fetch_with(
            &proxied_agent,
            &Url::parse("http://127.0.0.1:8080/secret").unwrap(),
        );
        assert!(matches!(blocked, Err(Failure::BlockedPrivate)));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Public targets succeed through the local proxy.
        let fetched = fetch_with(
            &proxied_agent,
            &Url::parse("http://example.com/proxied").unwrap(),
        )
        .expect("public url should succeed via configured proxy");
        server.join().unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        match fetched.content {
            Content::Web(page) => {
                assert_eq!(page.title, "Proxy Page");
                assert_eq!(page.description, "Via proxy");
                assert_eq!(page.site, "example.com");
            }
            _ => panic!("expected web page"),
        }

        // Without a proxy, PublicResolver still blocks direct resolution to private IPs.
        let direct_config = Agent::config_builder().proxy(None).build();
        let uri: Uri = "http://127.0.0.1:80/".parse().unwrap();
        let err = PublicResolver
            .resolve(&uri, &direct_config, NextTimeout::default())
            .unwrap_err();
        assert_eq!(classify_error(err), Failure::BlockedPrivate);
    }

    #[test]
    fn classifies_http_timeout_tls_and_redirect_failures() {
        assert_eq!(
            classify_error(ureq::Error::StatusCode(401)),
            Failure::HttpStatus(401)
        );
        assert_eq!(
            classify_error(ureq::Error::StatusCode(404)),
            Failure::HttpStatus(404)
        );
        assert_eq!(
            classify_error(ureq::Error::StatusCode(502)),
            Failure::HttpStatus(502)
        );
        assert_eq!(
            classify_error(ureq::Error::Timeout(ureq::Timeout::Global)),
            Failure::Timeout
        );
        assert_eq!(
            classify_error(ureq::Error::Tls("cert")),
            Failure::Tls
        );
        assert_eq!(
            classify_error(ureq::Error::TooManyRedirects),
            Failure::TooManyRedirects
        );
        assert_eq!(
            classify_error(ureq::Error::HostNotFound),
            Failure::Network
        );
        let base = Url::parse("https://example.com/a").unwrap();
        assert_eq!(
            next_redirect(&base, "/loop", REDIRECTS),
            Err(Failure::TooManyRedirects)
        );
        assert_eq!(
            next_redirect(&base, "http://127.0.0.1/admin", 0),
            Err(Failure::BlockedPrivate)
        );
    }
}
