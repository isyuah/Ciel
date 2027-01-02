use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::OnceLock};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg(windows)]
pub enum Shell {
    Pwsh,
    WindowsPs,
    Cmd,
    GitBash,
    Wsl,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg(not(windows))]
pub enum Shell {
    Login,
    Bash,
    Zsh,
    Fish,
    Sh,
}

pub struct Profile {
    pub shell: Shell,
    pub name: String,
    program: PathBuf,
    args: &'static [&'static str],
}

impl super::Terminal {
    pub fn env(&mut self) -> std::io::Result<std::collections::BTreeMap<&'static str, String>> {
        let mut env = std::collections::BTreeMap::from([
            ("TERM", "xterm-256color".to_owned()),
            ("COLORTERM", "truecolor".to_owned()),
        ]);
        #[cfg(target_os = "macos")]
        env.insert(
            "PATH",
            crate::desktop::environment::mac::path()
                .to_string_lossy()
                .into_owned(),
        );
        let executable = self.profile.program.file_stem().and_then(|s| s.to_str());
        if executable == Some("bash") {
            env.insert("PROMPT_COMMAND", super::directory::bash_prompt());
        }
        #[cfg(not(windows))]
        if executable == Some("sh") {
            env.insert(
                "PS1",
                r#"$(printf '\033]7;file://%s\007' "$PWD")$ "#.to_owned(),
            );
        }
        #[cfg(not(windows))]
        if executable == Some("zsh") {
            let dir = tempfile::tempdir()?;
            std::fs::write(dir.path().join(".zshrc"), super::directory::ZSH_RC)?;
            let original = std::env::var("ZDOTDIR")
                .or_else(|_| std::env::var("HOME"))
                .map_err(std::io::Error::other)?;
            env.insert("CIEL_ZDOTDIR", original);
            env.insert("ZDOTDIR", dir.path().to_string_lossy().into_owned());
            self.shell_dir = Some(dir);
        }
        Ok(env)
    }
}
impl Profile {
    pub fn command(&self) -> Vec<String> {
        #[cfg(windows)]
        if self.shell == Shell::Wsl {
            return vec![
                self.program.to_string_lossy().into_owned(),
                "--exec".into(),
                "env".into(),
                format!("PROMPT_COMMAND={}", super::directory::bash_prompt()),
                "bash".into(),
                "-i".into(),
            ];
        }
        #[cfg(not(windows))]
        if self.program.file_stem().is_some_and(|s| s == "fish") {
            return vec![self.program.to_string_lossy().into_owned(), "-i".into(), "-C".into(), r#"function __ciel_pwd --on-event fish_prompt; printf '\e]7;file://%s\a' (string replace -a '%2F' / (string escape --style=url -- $PWD)); end"#.into()];
        }
        std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.args.iter().map(|arg| arg.to_string()))
            .collect()
    }
}

pub fn profiles() -> &'static [Profile] {
    static PROFILES: OnceLock<Vec<Profile>> = OnceLock::new();
    PROFILES.get_or_init(discover)
}

fn discover() -> Vec<Profile> {
    #[cfg(target_os = "macos")]
    let path = crate::desktop::environment::mac::path();
    #[cfg(not(target_os = "macos"))]
    let path = std::env::var_os("PATH").unwrap_or_default();
    let find = |name: &str| {
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|file| file.is_file())
    };
    let mut profiles = Vec::<Profile>::new();
    let mut add = |shell, name: &str, program: PathBuf, args: &'static [&'static str]| {
        if program.is_file() && !profiles.iter().any(|p| p.program == program) {
            profiles.push(Profile {
                shell,
                name: name.to_owned(),
                program,
                args,
            });
        }
    };
    #[cfg(windows)]
    {
        const PS: &[&str] = &["-NoLogo", "-NoExit", "-Command", super::directory::PROMPT];
        let system =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into()))
                .join("System32");
        if let Some(path) = find("pwsh.exe") {
            add(Shell::Pwsh, "PowerShell", path, PS);
        }
        add(
            Shell::WindowsPs,
            "Windows PowerShell",
            system.join("WindowsPowerShell/v1.0/powershell.exe"),
            PS,
        );
        add(Shell::Cmd, "CMD", system.join("cmd.exe"), &[]);
        let git = find("git.exe")
            .and_then(|file| file.parent()?.parent().map(|dir| dir.join("bin/bash.exe")))
            .filter(|p| p.is_file())
            .or_else(|| {
                std::env::var_os("ProgramFiles")
                    .map(|base| PathBuf::from(base).join("Git/bin/bash.exe"))
            });
        if let Some(path) = git {
            add(Shell::GitBash, "Git Bash", path, &["--login", "-i"]);
        }
        add(Shell::Wsl, "WSL", system.join("wsl.exe"), &[]);
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        let login = Some(crate::desktop::environment::mac::shell());
        #[cfg(target_os = "linux")]
        let login = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        if let Some(path) = login {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            add(Shell::Login, &name, path, &["-i"]);
        }
        for (shell, name) in [
            (Shell::Bash, "bash"),
            (Shell::Zsh, "zsh"),
            (Shell::Fish, "fish"),
        ] {
            if let Some(path) = find(name) {
                add(shell, name, path, &["-i"]);
            }
        }
        add(Shell::Sh, "sh", PathBuf::from("/bin/sh"), &["-i"]);
    }
    profiles
}
