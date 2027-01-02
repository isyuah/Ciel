mod chime;
pub(crate) mod environment;
mod feedback;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
mod placement;
mod preferences;
mod startup;
pub mod tray;

use crate::ChatId;
use crate::State;
use feedback::Feedback;
use rune::{App, Tx, WindowHandle, WindowPlacement};
use rune_notify::Identity;
use serde_json::Value;

pub use preferences::Preferences;
pub(crate) use preferences::{general, notifications};

#[cfg(unix)]
pub const APP_ID: &str = "dev.ciel.Ciel";
#[cfg(windows)]
pub const APP_ID: &str = "dev.ciel.desktop";
pub(crate) const REVEAL_PATH_LABEL: &str = if cfg!(target_os = "macos") {
    "在访达中显示"
} else if cfg!(windows) {
    "在资源管理器中显示"
} else {
    "在文件夹中显示"
};
#[cfg(windows)]
const NOTIFICATION_SCHEME: &str = "ciel-desktop";
const SAVE_DELAY: f64 = 0.6;

#[derive(Default)]
pub struct Desktop {
    pub tray: tray::Controller,
    window: Option<WindowHandle>,
    pub(crate) focused: Option<bool>,
    feedback: Feedback,
    startup: startup::Startup,
    open: Option<String>,
    workspace: Option<Workspace>,
    save_at: Option<f64>,
}

// Keep one copy of the workspace in interface.json. The RPC layer owns
// last_thread, including the interval before the startup selection resolves.
struct Workspace {
    width: f32,
    thread: Option<String>,
}

// Rune handles activation. Keep the writer lock even when an unresponsive
// primary cannot acknowledge Rune's pipe handoff.
fn writer_lock(path: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    use std::fs::{File, TryLockError};
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}
pub fn claim() -> std::io::Result<Option<std::fs::File>> {
    #[cfg(windows)]
    rune::url_schemes([NOTIFICATION_SCHEME]);
    if !rune::single_instance(APP_ID) {
        return Ok(None);
    }
    let path = crate::paths::data()?.join("instance.lock");
    std::fs::create_dir_all(path.parent().unwrap())?;
    writer_lock(&path)
}
#[test]
fn writer_lock_excludes_another_launch_until_drop() {
    let path = std::env::temp_dir().join(format!("ciel-{}.lock", std::process::id()));
    let lock = writer_lock(&path).unwrap().unwrap();
    assert!(writer_lock(&path).unwrap().is_none());
    drop(lock);
    assert!(writer_lock(&path).unwrap().is_some());
    std::fs::remove_file(path).unwrap();
}

pub fn wallpaper_arg(args: &[String]) -> Option<std::path::PathBuf> {
    let arg = args.first()?;
    #[cfg(windows)]
    if arg
        .split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(NOTIFICATION_SCHEME))
    {
        return None;
    }
    Some(arg.into())
}

#[cfg(windows)]
fn notification_url(s: &mut State, url: &str, tx: &mut Tx) {
    let Some(click) = rune_notify::click_from_url_with_scheme(url, NOTIFICATION_SCHEME) else {
        return;
    };
    handle_click(s, click.get("threadId"), click.get("draftReminder"), tx);
}

fn handle_click(s: &mut State, thread: Option<&str>, reminder: Option<&str>, tx: &mut Tx) {
    if let Some(thread) =
        thread.filter(|id| !id.trim().is_empty() && !id.chars().any(char::is_control))
    {
        s.desktop.open = Some(thread.to_owned());
        tx.request_poll();
    } else if let Some(order) = reminder.and_then(|id| id.parse().ok()) {
        crate::sidebar::open_draft_reminder(s, order, tx);
    }
}

#[cfg(windows)]
fn notification_icon() -> std::io::Result<std::path::PathBuf> {
    let path = crate::paths::data()?.join("ciel.png");
    if std::fs::read(&path).as_deref().ok() != Some(crate::ui::LOGO) {
        let temp = path.with_extension("png.tmp");
        std::fs::write(&temp, crate::ui::LOGO)?;
        std::fs::rename(temp, &path)?;
    }
    Ok(path)
}

pub fn app(mut app: App<State>) -> App<State> {
    if cfg!(test) || rune::is_headless() {
        return app;
    }
    // Apply both before native window creation. State::setup reports read errors in the UI.
    if let Ok(prefs) = crate::preferences::Preferences::read() {
        app = app.color_scheme(prefs.theme.native());
        if let Some(frame) = prefs.desktop.frame.and_then(placement::Frame::placement) {
            app = app.window_placement(frame);
        }
    }
    #[cfg(target_os = "macos")]
    let app = app.on_quit_request(tray::quit);
    let handle = app.handle();
    let identity = Identity::new(APP_ID, "Ciel");
    #[cfg(target_os = "linux")]
    let identity = identity.icon_name(APP_ID);
    #[cfg(windows)]
    let identity = {
        app = app.on_open_url(notification_url);
        let identity = identity.activation(NOTIFICATION_SCHEME);
        match notification_icon() {
            Ok(path) => identity.icon(path),
            Err(error) => {
                handle.update(move |s, _| s.toast(format!("无法保存通知图标，{error}")));
                identity
            }
        }
    };
    if let Err(error) = rune_notify::register(&identity) {
        handle.update(move |s, _| s.toast(format!("无法注册桌面通知，{error}")));
    }
    let reopen = handle.clone();
    let clicks = handle.clone();
    rune_notify::on_click(move |click| {
        let thread = click.get("threadId").map(str::to_owned);
        let reminder = click.get("draftReminder").map(str::to_owned);
        if let Some(token) = click.activation_token() {
            clicks.activate(token);
        } else {
            clicks.open();
        }
        clicks.update(move |s, tx| {
            handle_click(s, thread.as_deref(), reminder.as_deref(), tx);
        });
    });
    app.on_open_args(move |_, _, _| reopen.open())
        .on_ready(move |window| {
            #[cfg(feature = "memory-profile")]
            crate::memory_profile::attach(window);
            let window = window.clone();
            let app = handle.clone();
            handle.update(move |s, tx| {
                s.desktop.tray.app = Some(app);
                s.desktop.window = Some(window);
                tx.request_poll();
            });
        })
        .on_focus(|s, focused, tx| {
            s.desktop.focused = Some(focused);
            tx.request_poll();
        })
        .on_placement(|s, p, tx| {
            if capture(s, p) {
                schedule(s, tx);
            }
            false
        })
}

fn capture(s: &mut State, p: WindowPlacement) -> bool {
    let saved = &mut s.prefs.desktop.frame;
    let next = placement::Frame::capture(p, *saved);
    let changed = next != *saved;
    *saved = next;
    changed
}

fn schedule(s: &mut State, tx: &mut Tx) {
    let due = tx.clock() + SAVE_DELAY;
    s.desktop.save_at = Some(due);
    tx.wake_at(due);
}

fn workspace(s: &mut State, tx: &mut Tx) -> bool {
    let mut redraw = false;
    if s.desktop.workspace.is_none() {
        redraw = s.sidebar != s.prefs.desktop.sidebar;
        s.sidebar = s.prefs.desktop.sidebar;
    }
    if sync_workspace(s) {
        schedule(s, tx);
    }
    if s.desktop.save_at.is_some_and(|due| tx.clock() >= due) {
        s.desktop.save_at = None;
        s.save_prefs();
        redraw |= s.notices.has_error();
    }
    redraw
}

fn sync_workspace(s: &mut State) -> bool {
    let width = crate::sidebar::width(s);
    let thread = &s.prefs.last_thread;
    let previous = s.desktop.workspace.get_or_insert_with(|| Workspace {
        width,
        thread: thread.clone(),
    });
    if previous.width == width && &previous.thread == thread && s.prefs.desktop.sidebar == s.sidebar
    {
        return false;
    }
    previous.width = width;
    previous.thread.clone_from(thread);
    s.prefs.desktop.sidebar = s.sidebar;
    true
}

pub fn close(s: &mut State) {
    if cfg!(test) || rune::is_headless() {
        return;
    }
    if let Some(window) = s.desktop.window.take() {
        if let Some(p) = window.placement() {
            capture(s, p);
        }
        window.set_taskbar(Default::default());
    }
    if s.desktop.workspace.is_some() {
        s.prefs.desktop.sidebar = s.sidebar;
    }
    s.desktop.save_at = None;
    s.save_prefs();
    s.desktop.feedback.clear();
}

pub(crate) fn task_reminder(s: &mut State, field: &str, id: &str, title: &str, tx: &Tx) {
    if cfg!(test)
        || rune::is_headless()
        || s.prefs.desktop.quiet
        || !s.prefs.desktop.notify_reminder
    {
        return;
    }
    let sound = s.desktop.feedback.chime.system_sound(
        s.prefs.desktop.sound,
        s.prefs.desktop.volume,
        tx.clock(),
    );
    let notice = rune_notify::Notification::new(format!("ciel-reminder-{id}"), "事项提醒")
        .info(field, id)
        .body(title.chars().take(80).collect::<String>())
        .sound(sound);
    if !rune_notify::post(&notice) {
        tracing::warn!(stage = "task_reminder", "系统未能显示事项提醒");
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    if !matches!(
        method,
        "turn/started"
            | "turn/completed"
            | "error"
            | "thread/status/changed"
            | "serverRequest/resolved"
    ) {
        return;
    }
    let Some(thread) = p["threadId"].as_str() else {
        return;
    };
    let Some(&id) = s.sessions.threads.get(thread) else {
        return;
    };
    let chat = &s.sessions[id];
    if chat.meta.deleted || chat.meta.archived {
        return;
    }
    s.desktop.feedback.event(thread, chat, method, p);
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if cfg!(test) || rune::is_headless() {
        return false;
    }
    tray::poll(s, tx);
    let mut changed = workspace(s, tx) | startup::poll(s);
    if let Err(reason) = s.desktop.feedback.chime.poll(
        s.prefs.desktop.sound && !s.prefs.desktop.quiet,
        s.prefs.desktop.volume,
        s.waker.as_ref().unwrap(),
    ) {
        s.toast(reason);
        changed = true;
    }
    if open_clicked(s) {
        tx.request_poll();
        changed = true;
    }
    if let Some(window) = &s.desktop.window {
        let focused = s.desktop.focused.unwrap_or_else(rune_notify::app_focused);
        let visible = visible_chat(s, focused, window.is_minimized() == Some(true));
        s.desktop
            .feedback
            .update(&s.sessions, visible, &s.prefs.desktop, window, tx);
    }
    changed
}

fn open_clicked(s: &mut State) -> bool {
    let Some(thread) = s.desktop.open.take() else {
        return false;
    };
    if !s.rpc.ready && !s.sessions.threads.contains_key(&thread) {
        s.desktop.open = Some(thread);
        return false;
    }
    s.viewer = None;
    s.open_thread(&thread);
    true
}

fn visible_chat(s: &State, focused: bool, minimized: bool) -> Option<ChatId> {
    (focused
        && !minimized
        && !s.settings
        && s.active_task().is_none()
        && s.viewer.is_none()
        && s.desktop.tray.visible())
    .then_some(s.sessions.active)
}

pub fn visible_active_chat(s: &State) -> Option<ChatId> {
    let focused = match s.desktop.focused {
        Some(focused) => focused,
        None if s.desktop.window.is_some() => rune_notify::app_focused(),
        None => true,
    };
    let minimized = s
        .desktop
        .window
        .as_ref()
        .is_some_and(|window| window.is_minimized() == Some(true));
    visible_chat(s, focused, minimized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_notification_links_open_the_requested_thread_and_preserve_wallpaper() {
        let mut s = State::new();
        let mut tx = Tx::default();
        let url = "ciel-desktop://notification/ciel-1-Complete-thread?threadId=thread%2D1";
        assert_eq!(wallpaper_arg(&[url.into()]), None);
        assert_eq!(
            wallpaper_arg(&["image.png".into()]),
            Some("image.png".into())
        );
        for invalid in [
            "other://notification/n?threadId=x",
            "ciel-desktop://other/n?threadId=x",
            "ciel-desktop://notification/n?threadId=",
        ] {
            notification_url(&mut s, invalid, &mut tx);
        }
        assert!(!tx.request_poll);
        notification_url(&mut s, url, &mut tx);
        assert!(tx.request_poll);
        assert!(!open_clicked(&mut s));
        s.rpc.ready = true;
        s.sessions.threads.insert("thread-1".into(), ChatId(0));
        assert!(open_clicked(&mut s));
        assert_eq!(
            s.sessions.open.take(),
            Some((s.sessions.active, "thread-1".into()))
        );
        assert!(!open_clicked(&mut s));
        notification_url(&mut s, url, &mut tx);
        assert!(open_clicked(&mut s));
    }

    #[test]
    fn a_click_supersedes_startup_restore_and_is_consumed_once() {
        let mut s = State::new();
        s.prefs.last_thread = Some("old".into());
        s.desktop.open = Some("clicked".into());
        assert!(!open_clicked(&mut s));
        s.sessions.open = Some((s.sessions.active, "old".into()));
        s.sessions.threads.insert("clicked".into(), ChatId(0));
        s.rpc.ready = true;
        assert!(open_clicked(&mut s));
        assert_eq!(
            s.sessions.open.take(),
            Some((s.sessions.active, "clicked".into()))
        );
        assert!(!open_clicked(&mut s));
    }

    #[test]
    fn startup_keeps_the_unresolved_selection_and_workspace_changes_are_coalesced() {
        let mut s = State::new();
        s.prefs.last_thread = Some("restoring".into());
        s.sidebar = s.prefs.desktop.sidebar;
        assert!(!sync_workspace(&mut s));
        assert_eq!(s.prefs.last_thread.as_deref(), Some("restoring"));
        s.sidebar = false;
        assert!(sync_workspace(&mut s));
        assert!(!s.prefs.desktop.sidebar);
        s.prefs.sidebar_width = 358.;
        assert!(sync_workspace(&mut s));
        s.prefs.last_thread = Some("next".into());
        assert!(sync_workspace(&mut s));
        assert!(!sync_workspace(&mut s));
    }

    #[test]
    fn only_the_visible_foreground_conversation_is_silent() {
        let mut s = State::new();
        assert_eq!(visible_chat(&s, true, false), Some(s.sessions.active));
        assert_eq!(visible_chat(&s, false, false), None);
        assert_eq!(visible_chat(&s, true, true), None);
        s.settings = true;
        assert_eq!(visible_chat(&s, true, false), None);
    }
}
