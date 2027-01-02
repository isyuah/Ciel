mod feed;
mod package;
#[cfg(test)]
mod tests;
mod view;

use crate::State;
use feed::Release;
use package::{Prepared, Progress};
use rune::{TextEdit, Tx};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
pub use view::{dialog, open, settings, title};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    automatic: bool,
    download: bool,
    preview: bool,
    proxy: bool,
    template: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            automatic: true,
            download: false,
            preview: false,
            proxy: false,
            template: "https://gh-proxy.com/{url}".into(),
        }
    }
}

#[derive(Default)]
pub struct Updater {
    pub open: bool,
    installed: Option<Version>,
    editor: TextEdit,
    next_check: Option<f64>,
    #[cfg(not(target_os = "linux"))]
    restart_when_idle: bool,
    #[cfg(not(target_os = "linux"))]
    idle_since: Option<f64>,
    phase: Phase,
    events: Option<Receiver<Event>>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Latest,
    Failed(String),
    Update(Box<Release>, Install),
}

enum Install {
    Available,
    Downloading(Progress),
    Failed(String),
    Ready(Box<Prepared>),
}

enum Event {
    Checked(Option<Box<Release>>),
    Progress(Progress),
    Prepared(Box<Prepared>),
    Failed(String),
}

impl Updater {
    pub fn setup(&mut self, prefs: &Preferences) {
        self.editor = TextEdit::new(&prefs.template);
        self.installed = package::installed_version();
        self.schedule(prefs, 0.);
    }

    fn schedule(&mut self, prefs: &Preferences, at: f64) {
        self.next_check = (prefs.automatic && self.installed.is_some()).then_some(at);
    }

    #[cfg(not(target_os = "linux"))]
    fn clear_auto_restart(&mut self) {
        self.restart_when_idle = false;
        self.idle_since = None;
    }

    fn fail(&mut self, error: String) {
        #[cfg(not(target_os = "linux"))]
        self.clear_auto_restart();
        match &mut self.phase {
            Phase::Update(release, state) if release.fresh().is_ok() => {
                *state = Install::Failed(error)
            }
            _ => self.phase = Phase::Failed(error),
        }
    }
}

fn start(s: &mut State, download: Option<Release>) {
    let prefs = s.prefs.updates.clone();
    let updater = &mut s.updater;
    let current = updater
        .installed
        .clone()
        .unwrap_or_else(|| Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
    let (send, receive) = mpsc::channel();
    let wake = s.waker.clone().unwrap();
    let worker = thread::Builder::new()
        .name("ciel-update".into())
        .spawn(move || {
            crate::crash::register_thread();
            let emit = |event| {
                if send.send(event).is_ok() {
                    wake();
                }
            };
            let result = match download {
                Some(release) => package::prepare(&release, &prefs, |p| emit(Event::Progress(p)))
                    .map(|file| Event::Prepared(Box::new(file))),
                None => feed::check(&prefs, &current).map(|r| Event::Checked(r.map(Box::new))),
            };
            emit(result.unwrap_or_else(|error| Event::Failed(format!("{error:#}"))));
        });
    match worker {
        Ok(_) => updater.events = Some(receive),
        Err(error) => updater.fail(error.to_string()),
    }
}

fn check(s: &mut State) {
    if s.updater.events.is_some() {
        return;
    }
    #[cfg(not(target_os = "linux"))]
    s.updater.clear_auto_restart();
    s.updater.phase = Phase::Checking;
    start(s, None);
}

fn download(s: &mut State) {
    #[cfg(not(target_os = "linux"))]
    s.updater.clear_auto_restart();
    let Phase::Update(release, install) = &mut s.updater.phase else {
        return;
    };
    let release = release.as_ref().clone();
    *install = Install::Downloading(Progress::Verifying);
    start(s, Some(release));
}

#[cfg(not(target_os = "linux"))]
const IDLE_RESTART_DELAY: f64 = 1.5;

#[cfg(not(target_os = "linux"))]
fn blocked(s: &State) -> bool {
    s.sessions.iter().any(|c| {
        c.busy()
            || c.waiting()
            || c.turn_state.compacting
            || c.meta.status == "active"
            || (!c.outbox.state.paused() && !c.outbox.queue.is_empty())
    }) || s.workbench.running()
        || s.config.writing
        || s.git.writing()
        || s.desktop.tray.dialog_open()
}

#[cfg(not(target_os = "linux"))]
fn toggle_auto_restart(s: &mut State, tx: &mut Tx) {
    if s.updater.restart_when_idle {
        s.updater.clear_auto_restart();
        s.toast("已取消任务结束后自动重启");
        return;
    }
    if !matches!(s.updater.phase, Phase::Update(_, Install::Ready(_))) {
        return;
    }
    if !blocked(s) {
        restart(s, tx);
        return;
    }
    s.updater.restart_when_idle = true;
    s.updater.idle_since = None;
    s.toast("所有进行中任务完成后将自动重启更新");
}

#[cfg(not(target_os = "linux"))]
fn restart(s: &mut State, tx: &mut Tx) {
    if blocked(s) {
        return;
    }
    s.updater.clear_auto_restart();
    let Phase::Update(release, Install::Ready(package)) = &s.updater.phase else {
        return;
    };
    if let Err(error) = release.fresh() {
        s.updater.fail(format!("{error:#}"));
    } else if let Some(server) = &mut s.rpc.server
        && let Err(error) = server.shutdown()
    {
        s.updater.fail(format!("无法停止 Codex 服务，{error}"));
    } else if let Err(error) = package.apply() {
        if s.rpc.server.is_some() {
            s.reconnect();
        }
        s.updater.fail(format!("无法启动更新，{error:#}"));
    } else {
        tx.close_window();
        return;
    }
    s.updater.open = true;
}

fn event(s: &mut State, event: Event) {
    let updater = &mut s.updater;
    match event {
        Event::Checked(None) => updater.phase = Phase::Latest,
        Event::Checked(Some(release)) => {
            updater.phase = Phase::Update(release, Install::Available);
            if s.prefs.updates.download && updater.installed.is_some() {
                download(s);
            }
        }
        Event::Failed(error) => updater.fail(error),
        Event::Progress(progress) => {
            if let Phase::Update(_, state) = &mut updater.phase {
                *state = Install::Downloading(progress);
            }
        }
        Event::Prepared(file) => {
            if let Phase::Update(_, state) = &mut updater.phase {
                *state = Install::Ready(file);
            }
        }
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(due) = s.updater.next_check {
        if due <= now {
            s.updater.next_check = Some(now + 6. * 3600.);
            let pending_restart = !cfg!(target_os = "linux")
                && matches!(s.updater.phase, Phase::Update(_, Install::Ready(_)));
            if !s.updater.open && !pending_restart {
                check(s);
                changed = true;
            }
        }
        tx.wake_at(s.updater.next_check.unwrap());
    }
    while let Some(rx) = &s.updater.events {
        let message = match rx.try_recv() {
            Ok(message) => message,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => Event::Failed("更新任务意外中断".into()),
        };
        if !matches!(message, Event::Progress(_)) {
            s.updater.events = None;
        }
        event(s, message);
        changed = true;
    }
    #[cfg(not(target_os = "linux"))]
    if s.updater.restart_when_idle {
        if !matches!(s.updater.phase, Phase::Update(_, Install::Ready(_))) {
            s.updater.clear_auto_restart();
            changed = true;
        } else if blocked(s) {
            s.updater.idle_since = None;
        } else {
            let since = *s.updater.idle_since.get_or_insert(now);
            let due = since + IDLE_RESTART_DELAY;
            if now >= due {
                restart(s, tx);
                changed = true;
            } else {
                tx.wake_at(due);
            }
        }
    }
    changed
}
