#[cfg(test)]
use crate::ChatId;
use crate::{State, ui};
use rune::{
    AppHandle, El, Key, Tx, el, row,
    tray::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec},
};

#[derive(Default)]
pub struct Controller {
    pub(super) app: Option<AppHandle<State>>,
    icon: Option<Tray>,
    enabled: bool,
    counts: Option<(usize, usize)>,
    exit: Exit,
}
impl Controller {
    pub fn dialog_open(&self) -> bool {
        !matches!(self.exit, Exit::Idle)
    }
    pub fn visible(&self) -> bool {
        self.app
            .as_ref()
            .is_none_or(|app| app.is_visible() && app.is_minimized() != Some(true))
    }
}
#[derive(Default)]
enum Exit {
    #[default]
    Idle,
    Confirm,
    Stopping(f64),
}
fn create(app: AppHandle<State>) -> Result<Tray, rune::tray::TrayError> {
    let icon = TrayIcon::from_png_resized(ui::LOGO, 32)?;
    let spec = TraySpec::new(super::APP_ID, "Ciel", icon)
        .tooltip("Ciel")
        .menu(vec![
            TrayItem::action("show", "显示 Ciel"),
            TrayItem::action("new", "新建对话"),
            TrayItem::Separator,
            TrayItem::action("quit", "退出 Ciel"),
        ]);
    Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token: Some(token) } => app.activate(token),
        TrayEvent::Activate { .. } => app.open(),
        TrayEvent::Menu(id) => match id.as_str() {
            "show" => app.open(),
            "new" => {
                app.open();
                app.update(|s, tx| {
                    s.settings = false;
                    s.viewer = None;
                    s.link_menu = None;
                    s.menu = None;
                    s.new_chat(tx);
                    tx.focus("prompt", false);
                });
            }
            "quit" => app.update(request_exit),
            _ => (),
        },
        _ => (),
    })
}
fn counts(s: &State) -> (usize, usize) {
    s.sessions.iter().fold((0, 0), |(running, waiting), c| {
        (
            running + usize::from(c.busy()),
            waiting + usize::from(c.waiting()),
        )
    })
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) {
    let counts = counts(s);
    let tray = &mut s.desktop.tray;
    if let Exit::Stopping(due) = tray.exit {
        if counts.0 == 0 || tx.clock() >= due {
            tx.close_window();
        } else {
            tx.wake_at(due);
        }
    }
    let Some(app) = &tray.app else { return };
    if tray.enabled != s.prefs.desktop.tray {
        tray.enabled = s.prefs.desktop.tray;
        tray.counts = None;
        tray.icon = None;
        if tray.enabled {
            match create(app.clone()) {
                Ok(icon) => tray.icon = Some(icon),
                Err(e) => s
                    .notices
                    .report(format!("系统托盘不可用，关闭窗口将退出应用。{e}")),
            }
        }
    }
    if let Some(icon) = &tray.icon
        && tray.counts != Some(counts)
    {
        tray.counts = Some(counts);
        icon.set_tooltip(format!(
            "Ciel · {} 个运行中 · {} 个待处理",
            counts.0, counts.1
        ));
    }
}
fn hide_on_close(prefs: &super::Preferences, available: bool) -> bool {
    prefs.tray && !prefs.exit_on_close && available
}
pub fn close(s: &mut State, tx: &mut Tx) {
    let tray = &mut s.desktop.tray;
    let shown = tray.icon.as_ref().and_then(Tray::host_shown) == Some(true);
    if hide_on_close(&s.prefs.desktop, shown)
        && let Some(app) = &tray.app
    {
        if matches!(tray.exit, Exit::Confirm) {
            tray.exit = Exit::Idle;
        }
        s.wallpaper.visibility(false);
        app.hide();
    } else {
        request_exit(s, tx);
    }
}
fn request_exit(s: &mut State, tx: &mut Tx) {
    if matches!(s.desktop.tray.exit, Exit::Stopping(_)) {
        return;
    }
    if counts(s).0 == 0 {
        tx.close_window();
        return;
    }
    if let Some(app) = &s.desktop.tray.app {
        app.open();
    }
    s.desktop.tray.exit = Exit::Confirm;
    tx.focus("cancel-exit", false);
}
fn confirm(s: &mut State, tx: &mut Tx) {
    for id in s.sessions.ids() {
        if s.sessions[id].busy() {
            s.stop_chat(id);
        }
    }
    // A stalled server must not keep the window alive after an explicit quit.
    s.desktop.tray.exit = Exit::Stopping(tx.clock() + 2.);
    tx.request_poll();
}
pub fn captures(s: &mut State, key: &Key) -> bool {
    if matches!(s.desktop.tray.exit, Exit::Idle) {
        return false;
    }
    if *key == Key::Escape && matches!(s.desktop.tray.exit, Exit::Confirm) {
        s.desktop.tray.exit = Exit::Idle;
    }
    !matches!(key, Key::Tab | Key::Enter)
}
pub fn dialog(s: &State) -> Option<El> {
    let mut panel = ui::floating_panel().w(390.).padding(20.).gap(16.).hit();
    match s.desktop.tray.exit {
        Exit::Idle => return None,
        Exit::Confirm => {
            panel = panel
                .child(
                    ui::label(
                        format!("当前有 {} 个任务正在运行，确认退出并中断？", counts(s).0),
                        15.,
                        550.,
                    )
                    .wrap_anywhere(),
                )
                .child(
                    row()
                        .gap(10.)
                        .child(
                            ui::secondary("取消")
                                .key("cancel-exit")
                                .focusable(true)
                                .on_press(|s: &mut State| s.desktop.tray.exit = Exit::Idle),
                        )
                        .child(
                            ui::danger("中断并退出")
                                .key("confirm-exit")
                                .focusable(true)
                                .on_press(confirm),
                        ),
                );
        }
        Exit::Stopping(_) => panel = panel.child(ui::label("正在中断任务…", 15., 550.)),
    }
    Some(
        el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .center()
            .hit()
            .fill(ui::modal_scrim(false))
            .child(panel),
    )
}
#[test]
fn close_and_explicit_exit_protect_busy_threads() {
    let mut s = State::new();
    assert!(hide_on_close(&s.prefs.desktop, true));
    assert!(!hide_on_close(&s.prefs.desktop, false));
    s.prefs.desktop.tray = false;
    assert!(!hide_on_close(&s.prefs.desktop, true));
    s.sessions[ChatId(0)].turn_state.id = Some("running".into());
    close(&mut s, &mut Tx::default());
    let mut rt = rune::Runtime::new(
        s,
        |s, _| dialog(s).unwrap_or_else(el),
        (840., 590.),
        rune::Env::new(true, 1.),
    );
    rt.click("cancel-exit");
    assert!(dialog(&rt.state).is_none() && rt.state.sessions[ChatId(0)].busy());
    rt.state.prefs.desktop.tray = true;
    rt.state.prefs.desktop.exit_on_close = true;
    assert!(!hide_on_close(&rt.state.prefs.desktop, true));
    request_exit(&mut rt.state, &mut Tx::default());
    assert!(dialog(&rt.state).is_some());
}
