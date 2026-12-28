use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use rune::Waker;
use serde_json::{Value, json};

pub struct Server {
    child: Option<Child>,
    input: mpsc::Sender<Value>,
    pub events: Receiver<io::Result<Value>>,
}

impl Server {
    #[cfg(test)]
    pub fn in_memory() -> (Self, Receiver<Value>) {
        let (input, requests) = mpsc::channel();
        let (_, events) = mpsc::channel();
        (
            Self {
                child: None,
                input,
                events,
            },
            requests,
        )
    }

    pub fn start(wake: Waker) -> io::Result<Self> {
        let mut command = Command::new("codex");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = child.stdout.take().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let (sender, events) = mpsc::sync_channel(512);
        let (input, writes) = mpsc::channel();
        let mut server = Self {
            child: Some(child),
            input,
            events,
        };
        let errors = sender.clone();
        let notify = wake.clone();
        thread::Builder::new()
            .name("codex-input".into())
            .spawn(move || {
                for message in writes {
                    if let Err(error) = writeln!(stdin, "{message}").and_then(|_| stdin.flush()) {
                        let _ = errors.send(Err(error));
                        notify();
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("codex-events".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let event =
                        line.and_then(|line| serde_json::from_str(&line).map_err(io::Error::from));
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
        server.request("initialize", json!({"clientInfo": {"name": "ciel", "title": "Ciel", "version": env!("CARGO_PKG_VERSION")}}))?;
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
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Duration};

    #[test]
    #[ignore = "Requires the installed Codex CLI"]
    fn local_server_handshake() {
        let mut server = Server::start(Arc::new(|| {})).unwrap();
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
