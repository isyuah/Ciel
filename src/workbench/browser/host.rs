use anyhow::{Context, Result, bail};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    env, fs,
    net::{Ipv4Addr, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tungstenite::{Message, WebSocket};

fn executable() -> Result<PathBuf> {
    #[cfg(windows)]
    let paths = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(env::var_os)
        .flat_map(|root| {
            [
                "Microsoft/Edge/Application/msedge.exe",
                "Google/Chrome/Application/chrome.exe",
            ]
            .map(|file| PathBuf::from(&root).join(file))
        });
    #[cfg(not(windows))]
    let paths = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .flat_map(|dir| {
            ["chromium", "google-chrome", "chromium-browser"].map(|file| dir.join(file))
        })
        .collect::<Vec<_>>()
        .into_iter();
    paths
        .into_iter()
        .find(|path| path.is_absolute() && path.is_file())
        .context("请先安装 Microsoft Edge 或 Google Chrome")
}

// Only workers hold strong references. Closing the last chat shuts down
// Chromium and drops the temporary profile, even if Ciel stays open.
#[derive(Clone, Default)]
pub(super) struct Pool(Arc<Mutex<Weak<Host>>>);

impl Pool {
    pub fn connect(&self, cancelled: &AtomicBool) -> Result<(Arc<Host>, WebSocket<TcpStream>)> {
        let mut slot = self.0.lock().unwrap();
        if cancelled.load(Ordering::Acquire) {
            bail!("浏览器已关闭")
        }
        let host = if let Some(host) = slot.upgrade() {
            host
        } else {
            let host = Arc::new(Host::start(cancelled)?);
            *slot = Arc::downgrade(&host);
            host
        };
        drop(slot);
        let socket = host.connect()?;
        Ok((host, socket))
    }
}

pub(super) struct Host {
    child: Child,
    profile: TempDir,
    port: u16,
    path: String,
}
impl Host {
    fn start(cancelled: &AtomicBool) -> Result<Self> {
        let profile = tempfile::Builder::new().prefix("ciel-web-").tempdir()?;
        let mut cmd = Command::new(executable()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let child = cmd
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-extensions",
                "--disable-sync",
                "--remote-debugging-port=0",
                "--remote-debugging-address=127.0.0.1",
            ])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("浏览器启动失败")?;
        let mut host = Self {
            child,
            profile,
            port: 0,
            path: String::new(),
        };
        (host.port, host.path) = host.endpoint(cancelled)?;
        Ok(host)
    }
    fn connect(&self) -> Result<WebSocket<TcpStream>> {
        let (port, path) = (self.port, &self.path);
        let tcp = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_secs(3),
        )?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_secs(3)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(3)))?;
        let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), tcp)
            .map_err(|_| anyhow::anyhow!("无法连接内置浏览器"))?;
        ws.get_ref()
            .set_read_timeout(Some(Duration::from_millis(12)))?;
        Ok(ws)
    }
    fn endpoint(&mut self, cancelled: &AtomicBool) -> Result<(u16, String)> {
        let deadline = Instant::now() + Duration::from_secs(12);
        let file = self.profile.path().join("DevToolsActivePort");
        loop {
            if cancelled.load(Ordering::Acquire) {
                bail!("浏览器已关闭")
            }
            if let Ok(text) = fs::read_to_string(&file)
                && let Some((port, path)) = text.trim().split_once('\n')
                && path.starts_with("/devtools/browser/")
            {
                return Ok((port.trim().parse()?, path.into()));
            }
            if self.child.try_wait()?.is_some() {
                bail!("浏览器已提前退出")
            }
            if Instant::now() >= deadline {
                bail!("浏览器启动超时")
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    pub fn close(&mut self, socket: &mut WebSocket<TcpStream>) {
        let _ = socket.send(Message::text(r#"{"id":0,"method":"Browser.close"}"#));
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
