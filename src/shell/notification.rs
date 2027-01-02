use super::*;

#[derive(Default)]
pub(crate) struct Notifications {
    error: Option<AppError>,
    pub(crate) removed: Vec<crate::queue::Removed>,
    pub(crate) toast: Option<(String, Option<f64>)>,
    details_open: bool,
}

struct AppError {
    source: Option<&'static str>,
    message: String,
}

impl Notifications {
    #[track_caller]
    pub(crate) fn report(&mut self, message: impl Into<String>) {
        let message = message.into();
        tracing::error!(location = %std::panic::Location::caller(), error = %message, "客户端操作失败");
        self.details_open = false;
        self.error = Some(AppError {
            source: None,
            message,
        });
    }

    #[track_caller]
    pub(crate) fn report_from(&mut self, source: &'static str, message: impl Into<String>) {
        tracing::error!(location = %std::panic::Location::caller(), source, "操作失败，已显示错误详情");
        self.details_open = false;
        self.error = Some(AppError {
            source: Some(source),
            message: message.into(),
        });
    }

    pub(crate) fn has_error(&self) -> bool {
        self.error.is_some()
    }

    pub(crate) fn clear_error(&mut self) {
        self.error = None;
        self.details_open = false;
    }

    pub(crate) fn clear_error_from(&mut self, source: &str) {
        if self.error.as_ref().and_then(|error| error.source) == Some(source) {
            self.clear_error();
        }
    }

    pub(crate) fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some((_, deadline)) = &mut self.toast else {
            return false;
        };
        let due = *deadline.get_or_insert(now + 3.);
        if now >= due {
            self.toast = None;
            true
        } else {
            tx.wake_at(due);
            false
        }
    }
}

impl State {
    pub(crate) fn toast(&mut self, message: impl Into<String>) {
        self.notices.toast = Some((message.into(), None));
    }
}

fn operation_error(source: &str) -> &str {
    match source {
        "turn/start" => "发送消息失败",
        "turn/steer" => "追加指令失败",
        "turn/interrupt" => "中断生成失败",
        "thread/search/stream" | "thread/searchOccurrences" => "搜索对话失败",
        "thread/list" => "加载会话列表失败",
        "thread/start" => "新建会话失败",
        "thread/resume" | "thread/read" | "thread/turns/list" => "加载会话失败",
        "thread/name/set" => "重命名会话失败",
        "thread/revert" => "回退会话失败",
        "thread/archive" | "thread/unarchive" => "更新归档状态失败",
        "thread/delete" => "删除会话失败",
        "process/spawn" => "启动终端失败",
        "process/kill" => "关闭终端失败",
        "model/list" => "加载模型列表失败",
        _ if source.starts_with("thread/backgroundTerminals/") => "管理后台进程失败",
        _ if source.starts_with("process/") => "终端操作失败",
        _ if source.starts_with("project/") => "项目操作失败",
        _ if source.starts_with("threadSection/") => "会话分组操作失败",
        _ if source.starts_with("thread/") => "会话操作失败",
        _ if source.starts_with("config/") => "配置操作失败",
        _ if source.starts_with("account") => "账户操作失败",
        _ if source.is_ascii() => "Codex 请求失败",
        _ => source,
    }
}

fn headline(notices: &Notifications, offline: bool) -> El {
    let is_error = notices.has_error();
    let message = notices
        .error
        .as_ref()
        .map(|error| error.source.map(operation_error).unwrap_or(&error.message))
        .or_else(|| notices.toast.as_ref().map(|v| v.0.as_str()))
        .unwrap_or(if offline {
            "Codex 已断开连接"
        } else {
            "已移出队列"
        });
    let headline = col().grow(1.).shrink().min_w(0.).gap(4.);
    headline.child(
        row()
            .center_y()
            .gap(6.)
            .children(is_error.then(|| icon(&ic::WARNING, 14.).color(Tone::Danger.ink())))
            .children(
                (!is_error && offline).then(|| icon(&ic::WARNING, 14.).color(Tone::Warning.ink())),
            )
            .child(
                label(message, 13., 520.)
                    .color(if is_error { Tone::Danger.ink() } else { ink() })
                    .grow(1.)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(2),
            ),
    )
}

fn undo_button() -> El {
    secondary("撤销")
        .h(28.)
        .px(10.)
        .key("undo-queued")
        .on_press(|s: &mut State, tx: &mut Tx| {
            crate::queue::undo(s);
            crate::composer::focus_prompt(s, tx)
        })
}

fn offline(s: &State) -> bool {
    !s.rpc.ready && s.rpc.server.is_none() && !rune::is_headless() && !crate::benchmarking()
}

fn restart_button() -> El {
    primary("重启 Codex 服务")
        .h(28.)
        .px(10.)
        .key("restart-codex")
        .on_press(crate::desktop::tray::restart)
}

// A persistent offline notice must leave the first settings row reachable.
pub(crate) fn settings_connection(s: &State) -> Option<El> {
    offline(s).then(|| {
        row()
            .key("settings-offline")
            .w_full()
            .center_y()
            .gap(6.)
            .pb(12.)
            .child(icon(&ic::WARNING, 14.).color(Tone::Warning.ink()))
            .child(label("Codex 已断开连接", 13., 520.).grow(1.))
            .child(restart_button())
    })
}

fn actions(notices: &Notifications, offline: bool, inline_undo: bool) -> El {
    let mut bar = row()
        .key("notification-actions")
        .w_full()
        .center_y()
        .gap(6.)
        .child(headline(notices, offline));
    if inline_undo {
        bar = bar.child(undo_button());
    }
    if offline {
        bar = bar.child(restart_button());
    }
    if notices.has_error() {
        bar = bar.child(
            ghost(if notices.details_open {
                "收起"
            } else {
                "详情"
            })
            .h(28.)
            .px(8.)
            .key("error-details")
            .on_press(|s: &mut State| s.notices.details_open = !s.notices.details_open),
        );
    }

    bar.child(
        icon_button(&ic::CLOSE, "关闭提示")
            .key("close-notification")
            .on_press(|s: &mut State| {
                s.notices.clear_error();
                s.notices.toast = None;
                s.notices.removed.clear();
            }),
    )
}

fn with_details(panel: El, error: &AppError, raw_logs: &str) -> El {
    let message = match error.source {
        Some(source) => format!("{source}\n{}", error.message),
        None => error.message.clone(),
    };
    let detail = if raw_logs.is_empty() {
        message
    } else {
        format!("{message}\n{raw_logs}")
    };
    panel
        .child(divider().key("error-divider"))
        .child(
            inset(col())
                .key("error-detail-box")
                .w_full()
                .padding(6.)
                .child(
                    col()
                        .w_full()
                        .max_h(220.)
                        .scroll(rune::ScrollSpec::default())
                        .child(
                            label(&detail, 12., 450.)
                                .font(TextStyle::new(12., 450.).mono().lh(17.))
                                .color(muted())
                                .px(4.)
                                .py(3.)
                                .wrap_anywhere()
                                .selectable(true),
                        ),
                ),
        )
        .child(
            row()
                .key("error-detail-actions")
                .w_full()
                .child(el().grow(1.))
                .child(secondary("复制详情").h(28.).px(10.).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        tx.copy(detail.clone());
                        s.toast("错误详情已复制");
                    },
                )),
        )
}

pub(super) fn view(s: &State, cx: &Cx<State>) -> Option<El> {
    let notices = &s.notices;
    let offline = !s.settings && offline(s);
    if !notices.has_error() && notices.toast.is_none() && !offline && notices.removed.is_empty() {
        return None;
    }
    let top = TITLEBAR_HEIGHT
        + 9.
        + if s.settings {
            settings::HEADER_HEIGHT
        } else {
            0.
        };
    let mut panel = floating_panel()
        .key("notifications")
        .pin(None, Some(top), Some(16.), None)
        .w(376.)
        .max_w((cx.window_size().0 - 32.).max(1.))
        .max_h((cx.window_size().1 - top - 11.).max(1.))
        .padding(11.)
        .gap(8.)
        .hit();
    if notices.has_error() {
        panel = panel.border(1., Tone::Danger.colors().1);
    }
    let removed = !notices.removed.is_empty();
    let inline_undo = removed && !offline && notices.toast.is_none() && !notices.has_error();
    if removed && !inline_undo {
        panel = panel.child(
            row()
                .key("removed-queued-row")
                .center_y()
                .gap(8.)
                .child(label("已移出队列", 12.5, 510.).color(muted()).grow(1.))
                .child(undo_button()),
        );
    }
    panel = panel.child(actions(notices, offline, inline_undo));
    if notices.details_open
        && let Some(error) = &notices.error
    {
        panel = with_details(panel, error, &s.rpc.logs());
    }
    Some(appear(panel))
}
