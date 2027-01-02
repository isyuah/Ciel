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

#[cfg(not(windows))]
pub(super) const ZSH_RC: &str = r#"
export ZDOTDIR="$CIEL_ZDOTDIR"
unset CIEL_ZDOTDIR
[[ -r "$ZDOTDIR/.zshrc" ]] && source "$ZDOTDIR/.zshrc"
autoload -Uz add-zsh-hook
__ciel_pwd() {
    local p=${PWD//\%/%25}
    p=${p//#/%23}
    p=${p//\?/%3F}
    printf '\033]7;file://%s\007' "$p"
}
add-zsh-hook precmd __ciel_pwd
"#;

pub(super) fn bash_prompt() -> String {
    let path = if cfg!(windows) {
        r#"if [[ -n $WSL_DISTRO_NAME ]]; then p=$(wslpath -m "$PWD"); else p=$(cygpath -m "$PWD"); fi; if [[ $p == //* ]]; then p=${p:2}; else p=/$p; fi"#
    } else {
        "p=$PWD"
    };
    format!(
        r#"__ciel_pwd() {{ local p; {path}; p=${{p//%/%25}}; p=${{p//#/%23}}; p=${{p//\?/%3F}}; printf '\033]7;file://%s\007' "$p"; }}; __ciel_pwd"#
    )
}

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
            #[cfg(windows)]
            if host.eq_ignore_ascii_case("wsl.localhost")
                && let Ok(path) = url.to_file_path()
            {
                self.0 = Some(path);
                return;
            }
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
