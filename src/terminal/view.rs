use super::*;
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    term::TermMode,
    vte::ansi::CursorShape,
};
use rune::{Cursor, El, Phase, TextStyle, el, grid, text};

pub fn view(term: &Terminal, id: u64, font: TextStyle, scale: f32) -> El {
    let snap = |v: f32| (v * scale).round() / scale;
    let h = snap(font.size + 6.);
    let font = font.lh(h);
    let advance = rune::text::advance("0", font);
    let w = snap(advance).max(1.);
    let style = font.tracking(w - advance);
    let screen = &term.screen;
    let mut cells = grid(screen.size.cols, w, h, screen.rows(style, w))
        .key(FOCUS)
        .focusable(true)
        .role("textbox")
        .label("交互式终端")
        .cursor(Cursor::Text)
        .ime_cursor()
        .ime_purpose(rune::ImePurpose::Terminal)
        .on_focus_change(move |s: &mut State, focused, _| {
            if let Some(term) = s.workbench.terminal(id) {
                term.focused = focused;
                if !focused {
                    term.preedit.clear();
                }
                if term.screen.term.mode().contains(TermMode::FOCUS_IN_OUT) {
                    workbench::write(s, id, if focused { "\x1b[I" } else { "\x1b[O" }.into());
                }
            }
        })
        .on_drag(move |s: &mut State, d, tx| {
            tx.focus(FOCUS, false);
            let Some(term) = s.workbench.terminal(id) else {
                return;
            };
            let x = d.x / w;
            let y = d.y / h;
            let mode = *term.screen.term.mode();
            if d.press_mods.ctrl || d.press_mods.cmd {
                if d.phase == Phase::Up
                    && !d.cancelled()
                    && d.dx.abs() < w
                    && d.dy.abs() < h
                    && let Some(address) = term.screen.address_at(x as usize, y as usize)
                {
                    match crate::links::Target::resolve(&address, term.cwd()) {
                        Ok(crate::links::Target::Web(url)) => crate::links::open(s, &url, tx),
                        Ok(crate::links::Target::Local(path)) if path.exists() => {
                            let location = crate::link_preview::local::split_location(&address).1;
                            crate::links::open_local(s, path, location, tx);
                        }
                        _ => s.toast("未找到可打开的路径或网址"),
                    }
                }
                return;
            }
            if !d.press_mods.shift
                && mode.intersects(TermMode::MOUSE_MODE)
                && mode.contains(TermMode::SGR_MOUSE)
            {
                let code = match d.phase {
                    Phase::Down => 0,
                    Phase::Up => 0,
                    _ if mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG) => 32,
                    _ => return,
                };
                workbench::write(s, id, mouse(code, x, y, d.phase == Phase::Up));
            } else {
                if d.phase != Phase::Up && (d.y < 0. || d.y > d.h) {
                    term.screen
                        .scroll(Scroll::Delta(if d.y < 0. { 1 } else { -1 }));
                }
                term.screen
                    .select(x, y, (d.phase == Phase::Down).then_some(d.clicks));
            }
        })
        .on_secondary_press(move |s: &mut State, p, _| {
            if let Some(term) = s.workbench.terminal(id) {
                term.menu_point = [p.x, p.y];
                s.menu = Some(crate::Menu::Terminal(id));
            }
        })
        .on_wheel(move |s: &mut State, event, _| {
            let Some(term) = s.workbench.terminal(id) else {
                return false;
            };
            term.wheel += event.dy / h;
            let lines = term.wheel.trunc() as i32;
            term.wheel -= lines as f32;
            if lines == 0 {
                return true;
            }
            let mode = *term.screen.term.mode();
            let count = lines.unsigned_abs().min(100) as usize;
            if !event.mods.shift
                && mode.intersects(TermMode::MOUSE_MODE)
                && mode.contains(TermMode::SGR_MOUSE)
            {
                workbench::write(
                    s,
                    id,
                    mouse(
                        if lines > 0 { 64 } else { 65 },
                        event.x / w,
                        event.y / h,
                        false,
                    )
                    .repeat(count),
                );
            } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                let seq = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                    (true, true) => "\x1bOA",
                    (false, true) => "\x1bOB",
                    (true, false) => "\x1b[A",
                    (false, false) => "\x1b[B",
                };
                workbench::write(s, id, seq.repeat(count));
            } else {
                term.screen.scroll(Scroll::Delta(lines));
            }
            true
        });
    let content = screen.term.renderable_content();
    let cursor = content.cursor;
    let row = cursor.point.line.0 as usize + content.display_offset;
    let col = cursor.point.column.0 as u16;
    if row < screen.size.rows as usize && !matches!(term.status, Status::Finished(_)) {
        cells = cells.grid_caret(col, row as u16);
        if cursor.shape != CursorShape::Hidden {
            cells = cells.grid_caret_color(crate::ui::ink().alpha(if term.focused {
                0.56
            } else {
                0.22
            }));
        }
        if !term.preedit.is_empty() {
            cells = cells.child(
                text(term.preedit.clone())
                    .font(style)
                    .fill(crate::ui::pair(0x393939ff, 0xe5e5e5ff))
                    .color(crate::ui::ink())
                    .pin(Some(col as f32 * w), Some(row as f32 * h), None, None),
            );
        }
    }
    let mut viewport = el()
        .key(format!("terminal-viewport-{id}-{w}-{h}"))
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .min_w(0.)
        .clip_rounded(2.)
        .on_layout_tx(move |s: &mut State, [_, _, width, height], _| {
            if width >= w * 2. + 9. && height >= h {
                workbench::resize(
                    s,
                    id,
                    Size {
                        cols: ((width - 9.) / w) as u16,
                        rows: (height / h) as u16,
                    },
                );
            }
        })
        .child(cells.pin(Some(0.), Some(0.), None, None));
    let history = screen.term.grid().history_size() as f32;
    if history > 0. {
        let rows = f32::from(screen.size.rows);
        let height = rows * h;
        let thumb = (height * rows / (rows + history)).max(18.).min(height);
        let offset = content.display_offset as f32;
        let travel = height - thumb;
        viewport = viewport.child(
            el().key("terminal-scrollbar")
                .w(9.)
                .h(height)
                .pin(None, Some(0.), Some(0.), None)
                .cursor(Cursor::Pointer)
                .child(
                    el().w(6.)
                        .h(thumb)
                        .radius(3.)
                        .fill(crate::ui::muted().alpha(0.6))
                        .pin(Some(1.), Some(travel * (1. - offset / history)), None, None),
                )
                .on_drag(move |s: &mut State, d, _| {
                    let Some(term) = s.workbench.terminal(id) else {
                        return;
                    };
                    if d.phase == Phase::Down {
                        let top = travel * (1. - offset / history);
                        d.data = if (top..=top + thumb).contains(&d.y) {
                            d.y - top
                        } else {
                            thumb / 2.
                        };
                    }
                    let next = (1. - ((d.y - d.data) / travel.max(1.)).clamp(0., 1.)) * history;
                    let delta =
                        next.round() as i32 - term.screen.term.grid().display_offset() as i32;
                    term.screen.scroll(Scroll::Delta(delta));
                }),
        );
    }
    viewport
}

pub fn context_menu(s: &State, id: u64) -> El {
    use crate::ui::*;
    use rune_theme_opencode::icons as ic;
    let Some(term) = s.workbench.terminal_ref(id) else {
        return el();
    };
    let [x, y] = term.menu_point;
    floating_panel()
        .w(188.)
        .padding(6.)
        .anchored_rect_fit([x, y, 0., 0.], rune::Side::Bottom, rune::Align::Start, 3.)
        .child(
            action(
                &ic::COPY,
                if term.screen.term_selection() {
                    "复制选区"
                } else {
                    "复制当前屏幕"
                },
                false,
            )
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                if let Some(term) = s.workbench.terminal(id) {
                    tx.copy(term.screen.output());
                }
            }),
        )
        .child(
            action(&ic::FILE_DOCUMENT, "粘贴", false)
                .disabled(matches!(term.status, Status::Finished(_)))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    input::read_clipboard(id, tx);
                }),
        )
        .child(action(&ic::FOLDER, "打开当前目录", false).on_press(
            move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                if let Some(term) = s.workbench.terminal(id)
                    && let Err(error) = tx.open_path(term.cwd())
                {
                    s.notices.report(error.to_string());
                }
            },
        ))
        .child(divider())
        .child(action(&ic::PLUS, "在此新建终端", false).on_press(
            move |s: &mut State, tx: &mut Tx| {
                if let Some(term) = s.workbench.terminal(id) {
                    let cwd = term.cwd().to_owned();
                    workbench::new_terminal_in(s, cwd, tx);
                }
            },
        ))
}

fn mouse(code: u8, x: f32, y: f32, up: bool) -> String {
    let end = if up { 'm' } else { 'M' };
    format!("\x1b[<{code};{};{}{end}", x as usize + 1, y as usize + 1)
}
