use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<VecDeque<String>>>);
impl Logs {
    fn push(&self, line: &str) {
        let line = crate::logging::stderr(line).to_owned();
        let mut logs = self.0.lock().unwrap();
        if logs.len() == 200 {
            logs.pop_front();
        }
        logs.push_back(line);
    }
    #[cfg(test)]
    pub fn push_test(&self, line: &str) {
        self.push(line);
    }
    pub fn text(&self) -> String {
        self.0
            .lock()
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

use crate::preferences::Preferences;
use rune::Waker;
use serde_json::{Value, json};

pub struct Server {
    child: Option<Child>,
    logs: Logs,
    input: mpsc::Sender<Value>,
    pub events: Receiver<io::Result<Value>>,
    #[cfg(test)]
    _test_events: Option<mpsc::Sender<io::Result<Value>>>,
}

impl Server {
    #[cfg(test)]
    pub fn in_memory() -> (Self, Receiver<Value>) {
        let (input, requests) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        (
            Self {
                child: None,
                logs: Logs::default(),
                _test_events: Some(sender),
                input,
                events,
            },
            requests,
        )
    }

    pub fn start(wake: Waker, prefs: &Preferences, logs: Logs) -> io::Result<Self> {
        // Resolve explicit relative paths before changing cwd, but keep PATH lookup for "codex".
        let program = Path::new(&prefs.codex);
        let mut command = if program.is_relative() && program.components().count() > 1 {
            crate::desktop::environment::command(std::path::absolute(program)?)
        } else {
            crate::desktop::environment::command(program)
        };
        // Velopack replaces the entire current directory. Descendants can outlive Ciel.
        let home = std::env::home_dir().ok_or_else(|| io::Error::other("找不到用户主目录"))?;
        command.current_dir(home);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        if prefs.disable_plugin_suggestions {
            command.args(["-c", "features.tool_suggest=false"]);
        }
        let mut child = command
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        tracing::info!(server_pid = child.id(), "Codex 服务已启动");
        let stderr = child.stderr.take().unwrap();
        let output = child.stdout.take().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let (sender, events) = mpsc::sync_channel(512);
        let (input, writes) = mpsc::channel();
        let mut server = Self {
            child: Some(child),
            logs: logs.clone(),
            #[cfg(test)]
            _test_events: None,
            input,
            events,
        };
        thread::Builder::new()
            .name("codex-stderr".into())
            .spawn(move || {
                crate::crash::register_thread();
                let mut reader = BufReader::new(stderr);
                let mut buf = Vec::with_capacity(512);
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) => break,
                        Ok(_) => {
                            if buf.last() == Some(&b'\n') {
                                buf.pop();
                            }
                            logs.push(String::from_utf8_lossy(&buf).trim_end());
                            if buf.capacity() > 64 * 1024 {
                                buf.shrink_to(8 * 1024);
                            }
                        }
                        Err(e) => {
                            logs.push(&format!("ERROR 读取 Codex 标准错误失败，{e}"));
                            break;
                        }
                    }
                }
            })?;
        let errors = sender.clone();
        let notify = wake.clone();
        thread::Builder::new()
            .name("codex-input".into())
            .spawn(move || {
                crate::crash::register_thread();
                for message in writes {
                    if let Err(error) = writeln!(stdin, "{message}").and_then(|_| stdin.flush()) {
                        tracing::error!(%error, "写入 Codex 请求失败");
                        let _ = errors.send(Err(error));
                        notify();
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("codex-events".into())
            .spawn(move || {
                crate::crash::register_thread();
                let mut reader = BufReader::new(output);
                let mut line = String::with_capacity(4096);
                loop {
                    line.clear();
                    let event = match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => serde_json::from_str(line.trim_end_matches(['\r', '\n']))
                            .map_err(io::Error::from),
                        Err(err) => Err(err),
                    };
                    if line.capacity() > 64 * 1024 {
                        line.shrink_to(8 * 1024);
                    }
                    if sender.send(event).is_err() {
                        return;
                    }
                    wake();
                }
                let _ = sender.send(Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "本地进程已退出",
                )));
                wake();
            })?;
        server.request("initialize", json!({"capabilities":{"experimentalApi":true,"requiredHumanApproval":true,"requestAttestation":false,"extensions":{"openai/form":{}}},"clientInfo": {"name": "ciel", "title": "Ciel", "version": env!("CARGO_PKG_VERSION")}}))?;
        Ok(server)
    }

    pub fn send(&mut self, message: Value) -> io::Result<()> {
        self.input
            .send(message)
            .map_err(|_| io::Error::other("Codex 写入通道已关闭"))
    }

    pub fn request(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send(json!({"method": method, "id": method, "params": params}))
    }

    pub fn shutdown(&mut self) -> io::Result<()> {
        let Some(child) = self.child.as_mut() else {
            return Ok(());
        };
        child.kill()?;
        // On Windows termination is asynchronous. Keep the handle for a retry on failure.
        let deadline = Instant::now() + Duration::from_secs(2);
        while child.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "等待 Codex 进程退出超时",
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }
        tracing::info!(server_pid = child.id(), "Codex 服务已停止");
        self.child = None;
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            self.logs.push(&format!("无法停止 Codex 服务，{error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Duration};

    #[cfg(windows)]
    #[test]
    fn server_uses_home_and_exits_before_its_owner_is_dropped() {
        let dir = tempfile::tempdir_in(".").unwrap();
        let script = Path::new(dir.path().file_name().unwrap()).join("server.cmd");
        std::fs::write(
            &script,
            concat!(
                "@echo off\r\n",
                "if /i not \"%CD%\"==\"%USERPROFILE%\" exit /b 1\r\n",
                "set /p init=\r\n",
                "echo {\"ready\":true}\r\n",
                "set /p next=\r\n",
            ),
        )
        .unwrap();
        let prefs = Preferences {
            codex: script.to_str().unwrap().to_owned(),
            ..Default::default()
        };
        let mut server = Server::start(Arc::new(|| {}), &prefs, Logs::default()).unwrap();
        let timeout = Duration::from_secs(5);
        let ready = server.events.recv_timeout(timeout).unwrap().unwrap();
        assert_eq!(ready, json!({"ready": true}));
        server.shutdown().unwrap();
        let closed = server.events.recv_timeout(timeout).unwrap().unwrap_err();
        assert_eq!(closed.kind(), io::ErrorKind::UnexpectedEof);
        server.shutdown().unwrap();
    }

    #[test]
    fn ring_retains_recent_redacted_lines() {
        let logs = Logs::default();
        for i in 0..210 {
            logs.push(&i.to_string())
        }
        logs.push("password field should be hidden");
        let text = logs.text();
        assert_eq!(text.lines().count(), 200);
        assert!(text.starts_with("11\n"));
        assert!(!text.contains("field should be hidden"));
    }

    #[test]
    fn logs_limit_unicode_and_redact_the_whole_message_across_chunk_boundaries() {
        let logs = Logs::default();
        let text = "界".repeat(4096);
        logs.push(&format!("{text}尾"));
        logs.push(&format!("{}ReQuEsTUsErInPuT", "a".repeat(16 * 1024 - 4)));
        logs.push("request failed\nAuThOrIzAtIoN: synthetic-marker");
        let response = r#"{"access_token":"synthetic-marker"}"#;
        logs.push(&format!("request failed: {response:?}"));
        assert_eq!(
            logs.text(),
            format!("{text}\n[已隐藏敏感日志]\n[已隐藏敏感日志]\n[已隐藏敏感日志]")
        );
    }

    #[test]
    #[ignore = "Requires the installed Codex CLI"]
    fn local_server_handshake() {
        let mut server =
            Server::start(Arc::new(|| {}), &Preferences::default(), Logs::default()).unwrap();
        let mut initialized = false;
        loop {
            let message = server
                .events
                .recv_timeout(Duration::from_secs(15))
                .unwrap()
                .unwrap();
            match message["id"].as_str() {
                Some("initialize") => {
                    assert!(message["result"].is_object());
                    server.send(json!({"method":"initialized"})).unwrap();
                    server
                        .request("thread/start", json!({"ephemeral": true,"developerInstructions":crate::parts::instructions("test", crate::preferences::Generative::Ciel)}))
                        .unwrap();
                    initialized = true;
                }
                Some("thread/start") => {
                    assert!(initialized && message["result"]["thread"]["id"].is_string());
                    break;
                }
                _ => (),
            }
        }
    }
}
