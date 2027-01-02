use crate::ChatId;
use crate::{State, ui};
use rune::{
    AppHandle, El, Key, Tx, row,
    tray::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec},
};

#[derive(Default)]
pub struct Controller {
    pub(super) app: Option<AppHandle<State>>,
    icon: Option<Tray>,
    enabled: bool,
    counts: Option<(usize, usize)>,
    quiet: bool,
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
    Confirm(Interrupt),
    Stopping(f64),
}
enum Interrupt {
    Quit,
    Restart,
    Terminals(ChatId, Vec<u64>),
}

impl Interrupt {
    fn targets(&self) -> Option<&[u64]> {
        match self {
            Self::Terminals(_, ids) => Some(ids),
            _ => None,
        }
    }
    fn affected(&self, s: &State) -> (Vec<String>, Vec<(u64, String)>) {
        let chats = if self.targets().is_some() {
            Vec::new()
        } else {
            s.sessions
                .iter()
                .filter(|c| c.busy())
                .map(|c| c.title())
                .collect()
        };
        let mut terms = s.workbench.live_terminals(self.targets());
        if matches!(self, Self::Restart) {
            terms.retain(|(id, _)| s.workbench.terminal_ref(*id).unwrap().local.is_none());
        }
        (chats, terms)
    }
    fn request(self, s: &mut State, tx: &mut Tx) {
        s.menu = None;
        let (chats, terms) = self.affected(s);
        if chats.is_empty()
            && terms.is_empty()
            && (!matches!(self, Self::Quit) || s.workbench.reader.unsaved().next().is_none())
        {
            self.run(s, tx);
            return;
        }
        s.desktop.tray.exit = Exit::Confirm(self);
        tx.focus("cancel-exit", false);
    }
    fn run(self, s: &mut State, tx: &mut Tx) {
        match self {
            Self::Quit => stop_and_exit(s, tx),
            Self::Restart => s.reconnect(),
            Self::Terminals(chat, ids) => {
                if chat != s.sessions.active {
                    s.toast("会话已切换，请重新选择要关闭的终端");
                    return;
                }
                for id in ids.into_iter().rev() {
                    crate::workbench::close(s, id, tx);
                }
            }
        }
    }
}

pub(crate) fn restart(s: &mut State, tx: &mut Tx) {
    Interrupt::Restart.request(s, tx);
}
pub(crate) fn close_terminals(s: &mut State, ids: Vec<u64>, tx: &mut Tx) {
    Interrupt::Terminals(s.sessions.active, ids).request(s, tx);
}

fn menu(quiet: bool, waiting: usize) -> Vec<TrayItem> {
    vec![
        TrayItem::action("show", "显示 Ciel"),
        TrayItem::action("new", "新聊天"),
        TrayItem::action("waiting", format!("待审批与回答（{waiting}）")).enabled(waiting > 0),
        TrayItem::Separator,
        TrayItem::check("quiet", "免打扰", quiet),
        TrayItem::action("restart", "重启 Codex 服务"),
        TrayItem::Separator,
        TrayItem::action("quit", "退出 Ciel"),
    ]
}
fn waiting(s: &mut State, tx: &mut Tx) {
    let target = s
        .sessions
        .indexed()
        .filter(|(_, c)| c.waiting())
        .max_by_key(|(_, c)| c.meta.updated)
        .map(|(id, _)| id);
    if let Some(id) = target {
        if s.settings {
            s.toggle_settings();
        }
        s.menu = None;
        s.viewer = None;
        s.link_menu = None;
        s.select(id, tx);
        crate::workbench::reveal_conversation(s, tx);
    } else {
        s.toast("暂无待处理请求");
    }
}
fn create(app: AppHandle<State>) -> Result<Tray, rune::tray::TrayError> {
    let icon = TrayIcon::from_png_resized(ui::LOGO, 32)?;
    let spec = TraySpec::new(super::APP_ID, "Ciel", icon)
        .tooltip("Ciel")
        .menu(menu(false, 0));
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
                    s.new_here(tx);
                    tx.focus("prompt", false);
                });
            }
            "quiet" => app.update(|s, tx| {
                s.prefs.desktop.quiet ^= true;
                s.save_prefs();
                tx.request_poll();
            }),
            "waiting" => {
                app.open();
                app.update(waiting);
            }
            "restart" => {
                app.open();
                app.update(restart);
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
                Err(e) => {
                    let label = if cfg!(target_os = "macos") {
                        "菜单栏图标"
                    } else {
                        "系统托盘"
                    };
                    s.notices.report(format!("{label}不可用。{e}"));
                }
            }
        }
    }
    if let Some(icon) = &tray.icon
        && (tray.counts != Some(counts) || tray.quiet != s.prefs.desktop.quiet)
    {
        tray.counts = Some(counts);
        tray.quiet = s.prefs.desktop.quiet;
        icon.set_menu(menu(tray.quiet, counts.1));
        icon.set_tooltip(format!(
            "Ciel（{} 个运行中，{} 个待处理）",
            counts.0, counts.1
        ));
    }
}
fn hide_on_close(prefs: &super::Preferences, available: bool) -> bool {
    !prefs.exit_on_close && (cfg!(target_os = "macos") || (prefs.tray && available))
}
pub fn close(s: &mut State, tx: &mut Tx) {
    let tray = &mut s.desktop.tray;
    let shown = tray.icon.as_ref().and_then(Tray::host_shown) == Some(true);
    if hide_on_close(&s.prefs.desktop, shown)
        && let Some(app) = &tray.app
    {
        if matches!(tray.exit, Exit::Confirm(_)) {
            tray.exit = Exit::Idle;
        }
        s.wallpaper.visibility(false);
        app.hide();
    } else {
        request_exit(s, tx);
    }
}
fn can_exit(s: &State) -> bool {
    counts(s).0 == 0
        && s.workbench.live_terminals(None).is_empty()
        && s.workbench.reader.unsaved().next().is_none()
}

#[cfg(target_os = "macos")]
pub(super) fn quit(s: &mut State, tx: &mut Tx) -> rune::QuitResponse {
    if can_exit(s) || matches!(s.desktop.tray.exit, Exit::Stopping(_)) {
        return rune::QuitResponse::Quit;
    }
    request_exit(s, tx);
    rune::QuitResponse::Defer
}

fn request_exit(s: &mut State, tx: &mut Tx) {
    if matches!(s.desktop.tray.exit, Exit::Stopping(_)) {
        return;
    }
    if can_exit(s) {
        tx.close_window();
        return;
    }
    if let Some(app) = &s.desktop.tray.app {
        app.open();
    }
    Interrupt::Quit.request(s, tx);
}
fn confirm(s: &mut State, tx: &mut Tx) {
    if let Exit::Confirm(action) = std::mem::take(&mut s.desktop.tray.exit) {
        action.run(s, tx);
    }
}
fn stop_and_exit(s: &mut State, tx: &mut Tx) {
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
    if *key == Key::Escape && matches!(s.desktop.tray.exit, Exit::Confirm(_)) {
        s.desktop.tray.exit = Exit::Idle;
    }
    !matches!(key, Key::Tab | Key::Enter)
}
pub fn dialog(s: &State) -> Option<El> {
    let mut panel = ui::floating_panel().w(390.).padding(20.).gap(16.).hit();
    match &s.desktop.tray.exit {
        Exit::Idle => return None,
        Exit::Confirm(action) => {
            let (chats, terms) = action.affected(s);
            let (title, button) = match action {
                Interrupt::Restart => ("重启 Codex 服务？".to_owned(), "中断并重启"),
                Interrupt::Quit => ("退出 Ciel？".to_owned(), "中断并退出"),
                Interrupt::Terminals(_, ids) => {
                    (format!("关闭 {} 个终端标签？", ids.len()), "结束进程并关闭")
                }
            };
            let mut list = rune::col()
                .key("affected")
                .gap(6.)
                .max_h(230.)
                .scroll(rune::ScrollSpec::default());
            if matches!(action, Interrupt::Quit) {
                for (i, path) in s.workbench.reader.unsaved().enumerate() {
                    list = list.child(
                        ui::kv_text("将放弃未保存的修改", path.display().to_string())
                            .key(format!("dirty-{i}")),
                    );
                }
            }
            for (i, name) in chats.iter().enumerate() {
                list = list.child(ui::kv_text("任务", name).key(format!("busy-{i}")));
            }
            for (id, name) in &terms {
                list = list.child(ui::kv_text("终端", name).key(format!("terminal-{id}")));
            }
            panel = panel
                .child(ui::label(title, 16., 600.))
                .child(
                    ui::label(
                        format!(
                            "将中断 {} 个任务，结束 {} 个终端进程。",
                            chats.len(),
                            terms.len()
                        ),
                        13.,
                        470.,
                    )
                    .wrap_anywhere(),
                )
                .child(list)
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
                            ui::danger(button)
                                .key("confirm-exit")
                                .focusable(true)
                                .on_press(confirm),
                        ),
                );
        }
        Exit::Stopping(_) => panel = panel.child(ui::label("正在中断任务…", 15., 550.)),
    }
    Some(ui::dialog_layer().hit().child(panel))
}
#[test]
fn close_and_explicit_exit_protect_busy_threads() {
    let mut s = State::new();
    assert!(hide_on_close(&s.prefs.desktop, true));
    assert_eq!(
        hide_on_close(&s.prefs.desktop, false),
        cfg!(target_os = "macos")
    );
    s.prefs.desktop.tray = false;
    assert_eq!(
        hide_on_close(&s.prefs.desktop, true),
        cfg!(target_os = "macos")
    );
    s.sessions[ChatId(0)].turn_state.id = Some("running".into());
    close(&mut s, &mut Tx::default());
    let mut rt = rune::Runtime::new(
        s,
        |s, _| dialog(s).unwrap_or_else(rune::el),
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

#[test]
fn manual_restart_can_be_cancelled_before_disconnect() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.sessions[ChatId(0)].turn_state.id = Some("running".into());
    restart(&mut s, &mut tx);
    assert!(dialog(&s).is_some());
    assert!(captures(&mut s, &Key::Escape));
    assert!(s.current().busy());
    assert!(!s.desktop.tray.dialog_open());
}
