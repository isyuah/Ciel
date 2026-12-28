//! One local Codex App Server, started only on the first real message.
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use rune::Waker;
use serde_json::{Value, json};

pub struct Server {
    child: Child,
    input: ChildStdin,
    pub events: Receiver<io::Result<Value>>,
    pub loaded: HashSet<String>,
}

impl Server {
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
        let input = child.stdin.take().unwrap();
        let (sender, events) = mpsc::sync_channel(512);
        let mut server = Self {
            child,
            input,
            events,
            loaded: HashSet::new(),
        };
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
                drop(sender);
                wake();
            })?;
        server.request("initialize", json!({"clientInfo": {"name": "ciel", "title": "Ciel", "version": env!("CARGO_PKG_VERSION")}}))?;
        Ok(server)
    }

    pub fn send(&mut self, message: Value) -> io::Result<()> {
        writeln!(self.input, "{message}")?;
        self.input.flush()
    }

    // One outstanding request of each kind, with its method as the correlation ID.
    pub fn request(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.send(json!({"method": method, "id": method, "params": params}))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Run {
    pub chat: usize,
    pub turn: Option<String>,
    pub item: Option<String>,
    pub stopping: bool,
}

impl Run {
    pub fn new(chat: usize) -> Self {
        Self {
            chat,
            turn: None,
            item: None,
            stopping: false,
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
                        .request("thread/start", json!({"ephemeral": true}))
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
