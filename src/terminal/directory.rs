use alacritty_terminal::vte::Perform;
use rune_url::Url;
use std::path::PathBuf;

// Run the original prompt first so that it sees the last command's exit status.
#[cfg(windows)]
pub(super) const PROMPT: &str = r#"
$global:CielOriginalPrompt = $function:prompt
function global:prompt {
    $result = & $global:CielOriginalPrompt
    $path = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath
    $uri = [System.Uri]::new($path).AbsoluteUri.Replace(';', '%3B')
    [Console]::Write(([string][char]27 + ']7;' + $uri + [char]7))
    $result
}
"#;

#[derive(Default)]
pub(super) struct Directory(pub Option<PathBuf>);

impl Perform for Directory {
    fn osc_dispatch(&mut self, params: &[&[u8]], _: bool) {
        let [b"7", parts @ ..] = params else { return };
        let raw = parts.join(&b';');
        let Ok(value) = std::str::from_utf8(&raw) else {
            return;
        };
        let Ok(mut url) = Url::parse(value) else {
            return;
        };
        if url.scheme() != "file" {
            return;
        }
        if let Some(host) = url.host_str().filter(|name| !name.is_empty()) {
            let local = std::env::var(if cfg!(windows) {
                "COMPUTERNAME"
            } else {
                "HOSTNAME"
            });
            if !local.is_ok_and(|name| name.eq_ignore_ascii_case(host)) {
                return;
            }
            if url.set_host(None).is_err() {
                return;
            }
        }
        if let Ok(path) = url.to_file_path()
            && path.is_absolute()
        {
            self.0 = Some(path);
        }
    }
}
