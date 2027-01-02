use std::{ffi::OsStr, process::Command};

pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = command;
        command.env("PATH", mac::path());
        command
    };
    command
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use std::{
        env,
        ffi::{OsStr, OsString},
        io::{self, Read, Seek},
        os::unix::ffi::OsStringExt,
        path::PathBuf,
        process::{Command, Stdio},
        sync::OnceLock,
        time::{Duration, Instant},
    };

    pub fn shell() -> PathBuf {
        env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file())
            .unwrap_or_else(|| PathBuf::from("/bin/zsh"))
    }

    // Finder doesn't inherit the terminal's PATH. Load interactive startup files (nvm, fnm)
    // once, in the home directory. Only import PATH, never the rest of the shell environment.
    fn login_path() -> io::Result<OsString> {
        let mut output = tempfile::tempfile()?;
        let mut child = Command::new(shell())
            .args([
                "-ilc",
                "/usr/bin/printf 'CIEL_PATH='; exec /usr/bin/printenv PATH",
            ])
            .current_dir(env::home_dir().ok_or_else(|| io::Error::other("找不到用户主目录"))?)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(io::Error::other(status.to_string()));
                }
                break;
            }
            if Instant::now() >= deadline {
                child.kill()?;
                child.wait()?;
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        output.rewind()?;
        let mut bytes = Vec::new();
        output.take(65536).read_to_end(&mut bytes)?;
        if bytes.pop() != Some(b'\n') || bytes.contains(&0) {
            return Err(io::Error::other("登录 Shell 返回了无效的 PATH"));
        }
        let marker = b"CIEL_PATH=";
        let start = bytes
            .windows(marker.len())
            .rposition(|w| w == marker)
            .ok_or_else(|| io::Error::other("登录 Shell 未返回 PATH"))?;
        Ok(OsString::from_vec(bytes.split_off(start + marker.len())))
    }

    pub fn path() -> &'static OsStr {
        static PATH: OnceLock<OsString> = OnceLock::new();
        PATH.get_or_init(|| {
            let inherited = env::var_os("PATH").unwrap_or_default();
            let login = login_path().unwrap_or_else(|error| {
                tracing::warn!(stage = "login_shell", %error, "无法读取登录 Shell 路径，使用系统和 Homebrew 路径");
                OsString::new()
            });
            let mut dirs = Vec::new();
            for dir in env::split_paths(&login).chain(env::split_paths(&inherited))
                .chain([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")])
            {
                if dir.is_absolute() && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
            env::join_paths(dirs).expect("PATH entries came from split_paths")
        })
    }
}
