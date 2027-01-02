use super::{Profile, Size};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread,
};

enum Control {
    Write(String),
    Resize(Size),
    Stop,
    Exited(std::io::Result<portable_pty::ExitStatus>),
}

enum Event {
    Data(Vec<u8>),
    Finished(String),
}

pub(crate) struct Local {
    control: Sender<Control>,
    events: Receiver<Event>,
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
    }
}

impl Local {
    pub fn start(
        profile: &'static Profile,
        cwd: PathBuf,
        env: std::collections::BTreeMap<&'static str, String>,
        size: Size,
        wake: rune::Waker,
    ) -> std::io::Result<Self> {
        let (control, commands) = mpsc::channel();
        let (output, events) = mpsc::sync_channel(32);
        let signal = control.clone();
        thread::Builder::new()
            .name("ciel-pty".into())
            .spawn(move || {
                let mut cmd = CommandBuilder::from_argv(
                    profile.command().into_iter().map(Into::into).collect(),
                );
                cmd.cwd(cwd);
                for (key, value) in env {
                    cmd.env(key, value);
                }
                let message = match run(cmd, size, commands, signal, &output, &wake) {
                    Ok(code) => format!("已退出，退出码 {code}"),
                    Err(error) => {
                        tracing::warn!(stage="local_pty", %error, "终端进程失败");
                        format!("本地终端失败，{error}")
                    }
                };
                if output.send(Event::Finished(message)).is_ok() {
                    wake();
                }
            })?;
        Ok(Self { control, events })
    }
    pub fn write(&self, text: String) {
        let _ = self.control.send(Control::Write(text));
    }
    pub fn resize(&self, size: Size) {
        let _ = self.control.send(Control::Resize(size));
    }
}

fn dimensions(size: Size) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        ..Default::default()
    }
}

fn run(
    cmd: CommandBuilder,
    size: Size,
    commands: Receiver<Control>,
    signal: Sender<Control>,
    output: &SyncSender<Event>,
    wake: &rune::Waker,
) -> anyhow::Result<u32> {
    let pair = native_pty_system().openpty(dimensions(size))?;
    let mut reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let mut killer = child.clone_killer();
    thread::scope(|scope| {
        scope.spawn(move || {
            let _ = signal.send(Control::Exited(child.wait()));
        });
        scope.spawn(move || {
            let mut buffer = [0; 16384];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if output.send(Event::Data(buffer[..n].to_vec())).is_err() {
                            break;
                        }
                        wake();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break, // ConPTY closes its output pipe when the console exits.
                }
            }
        });
        // Keep blocking writes off the control loop so closing a stalled shell still works.
        let (input, writes) = mpsc::channel::<String>();
        scope.spawn(move || {
            let mut writer = writer;
            for text in writes {
                if let Err(error) = writer.write_all(text.as_bytes()) {
                    tracing::warn!(stage="pty_write", %error, "终端输入失败");
                    break;
                }
            }
        });
        let master = pair.master;
        loop {
            match commands.recv()? {
                Control::Write(text) => {
                    let _ = input.send(text);
                }
                Control::Resize(size) => {
                    if let Err(error) = master.resize(dimensions(size)) {
                        tracing::warn!(stage="pty_resize", %error, "终端尺寸更新失败");
                    }
                }
                Control::Stop => {
                    if let Err(error) = killer.kill() {
                        tracing::warn!(stage="pty_close", %error, "终端关闭失败");
                    }
                    break Ok(0);
                }
                Control::Exited(status) => break Ok(status?.exit_code()),
            }
        }
    })
}

impl super::Terminal {
    pub fn poll_local(&mut self, tx: &mut rune::Tx) -> bool {
        let Some(local) = &self.local else {
            return false;
        };
        let mut changed = false;
        for _ in 0..16 {
            match local.events.try_recv() {
                Ok(Event::Data(data)) => {
                    changed = true;
                    let reply = self.screen.feed(&data);
                    if !reply.is_empty() {
                        local.write(reply);
                    }
                }
                Ok(Event::Finished(message)) => {
                    self.local = None;
                    self.finish(message);
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.local = None;
                    self.finish("本地终端连接中断".into());
                    return true;
                }
            }
        }
        tx.wake_after(std::time::Duration::ZERO);
        changed
    }
}
