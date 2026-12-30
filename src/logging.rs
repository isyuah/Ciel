const MAX_CHARS: usize = 4096;
const SENSITIVE: &[&str] = &[
    "api_key",
    "api-key",
    "apikey",
    "sk-",
    "authorization:",
    "authorization\"",
    r#"authorization\""#, // JSON embedded in a Debug-formatted error
    "bearer ",
    "bearer\t",
    "token=",
    "token =",
    "token:",
    "token\"",
    r#"token\""#,
    "token'",
    "password",
    "secret",
    "requestuserinput",
    "answers",
];

// Scan the whole message before truncating, without copying a large panic payload.
pub fn message(text: &str) -> &str {
    let mut rest = text;
    loop {
        let end = rest.floor_char_boundary(16 * 1024);
        let lower = rest[..end].to_ascii_lowercase();
        if SENSITIVE.iter().any(|marker| lower.contains(marker)) {
            return "[已隐藏敏感日志]";
        }
        if end == rest.len() {
            break;
        }
        // A marker can straddle two chunks.
        let overlap = SENSITIVE.iter().map(|s| s.len()).max().unwrap_or_default();
        rest = &rest[rest.floor_char_boundary(end - overlap)..];
    }
    let end = text
        .char_indices()
        .nth(MAX_CHARS)
        .map_or(text.len(), |(i, _)| i);
    &text[..end]
}
