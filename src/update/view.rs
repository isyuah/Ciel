use super::{Install, Phase, Preferences, Progress, check, download, feed};
#[cfg(not(target_os = "linux"))]
use super::{blocked, restart, toggle_auto_restart};
use crate::{State, ui};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row, tok::motion};
use rune_kit::{Markdown, MarkdownStyle};
use rune_theme_opencode::{icons as ic, kit};

#[cfg(target_os = "linux")]
const READY_LABEL: &str = "查看安装包";
#[cfg(not(target_os = "linux"))]
const READY_LABEL: &str = "重启更新";

pub fn open(s: &mut State) {
    s.menu = None;
    s.updater.open = true;
    if !matches!(s.updater.phase, Phase::Update(..)) {
        check(s);
    }
}

fn close(s: &mut State) {
    s.updater.open = false;
}

fn releases(s: &mut State, tx: &mut Tx) {
    if let Err(error) = tx.open_url(feed::RELEASES) {
        s.notices.report(error.to_string());
    }
}

pub fn title(s: &State, compact: bool) -> Option<El> {
    let Phase::Update(_, install) = &s.updater.phase else {
        return None;
    };
    let (text, tone, spinning, sym) = match install {
        Install::Downloading(Progress::Full(p)) => {
            (format!("下载 {p}%"), ui::Tone::Accent, true, &ic::DOWNLOAD)
        }
        #[cfg(not(target_os = "linux"))]
        Install::Downloading(Progress::Delta(p)) => {
            (format!("下载 {p}%"), ui::Tone::Accent, true, &ic::DOWNLOAD)
        }
        Install::Downloading(_) => ("准备更新".into(), ui::Tone::Accent, true, &ic::DOWNLOAD),
        #[cfg(not(target_os = "linux"))]
        Install::Ready(_) if s.updater.restart_when_idle => {
            ("等待重启".into(), ui::Tone::Warning, true, &ic::REFRESH)
        }
        Install::Ready(_) => (READY_LABEL.into(), ui::Tone::Success, false, &ic::REFRESH),
        Install::Failed(_) => ("更新失败".into(), ui::Tone::Danger, false, &ic::WARNING),
        Install::Available => ("发现更新".into(), ui::Tone::Accent, false, &ic::DOWNLOAD),
    };
    let (bg, stroke, ink) = tone.colors();
    let leading = if spinning {
        icon(&ui::SPINNER, 13.)
            .color(ink)
            .looping(rune::LoopSpec::rotation(0.9))
    } else {
        icon(sym, 13.).color(ink)
    };
    Some(
        row()
            .key("update-title")
            .no_window_drag()
            .h(26.)
            .px(if compact { 7. } else { 10. })
            .gap(6.)
            .center_y()
            .radius(13.)
            .fill(bg)
            .border(0.8, stroke)
            .hover_fill(Color::WHITE.alpha(0.14))
            .role("button")
            .focusable(true)
            .label(text.clone())
            .help(text.clone())
            .press_scale(0.97)
            .motion(motion::SNAPPY)
            .child(leading)
            .children((!compact).then(|| ui::label(text, 12., 560.).color(ink)))
            .on_press(open),
    )
}

fn message(text: impl Into<String>) -> El {
    ui::label(text, 12.5, 460.)
        .color(ui::muted())
        .wrap_anywhere()
}

fn notice_banner(text: impl Into<String>, tone: ui::Tone) -> El {
    let (bg, stroke, ink) = tone.colors();
    row()
        .w_full()
        .px(11.)
        .py(8.)
        .gap(8.)
        .center_y()
        .radius(10.)
        .fill(bg)
        .border(0.8, stroke)
        .child(
            ui::label(text, 12.5, 500.)
                .color(ink)
                .grow(1.)
                .shrink()
                .wrap_anywhere(),
        )
}

mod dialog;
mod settings;

pub use dialog::dialog;
pub use settings::settings;
