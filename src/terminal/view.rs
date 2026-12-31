use super::*;
use alacritty_terminal::{grid::Scroll, term::TermMode, vte::ansi::CursorShape};
use rune::{Color, Cursor, El, Phase, TextStyle, el, grid, text};

pub fn view(term: &Terminal, id: u64, size: f32, scale: f32) -> El {
    let snap = |v: f32| (v * scale).round() / scale;
    let h = snap(size + 6.);
    let font = TextStyle::new(size, 400.)
        .mono()
        .lh(h)
        .features("'liga' 0, 'calt' 0");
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
        .on_secondary_press(move |s: &mut State, _, tx: &mut Tx| {
            if let Some(term) = s.workbench.terminal(id)
                && let Some(text) = term.screen.selection()
            {
                tx.copy(text);
            } else {
                input::read_clipboard(id, tx);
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
            cells =
                cells.grid_caret_color(Color::WHITE.alpha(if term.focused { 0.56 } else { 0.22 }));
        }
        if !term.preedit.is_empty() {
            cells = cells.child(
                text(term.preedit.clone())
                    .font(style)
                    .fill(Color::srgba(0x393939ff))
                    .color(Color::WHITE)
                    .pin(Some(col as f32 * w), Some(row as f32 * h), None, None),
            );
        }
    }
    el().key(format!("terminal-viewport-{id}-{w}-{h}"))
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .min_w(0.)
        .clip_rounded(2.)
        .on_layout_tx(move |s: &mut State, [_, _, width, height], _| {
            if width >= w * 2. && height >= h {
                workbench::resize(
                    s,
                    id,
                    Size {
                        cols: (width / w) as u16,
                        rows: (height / h) as u16,
                    },
                );
            }
        })
        .child(cells.pin(Some(0.), Some(0.), None, None))
}

fn mouse(code: u8, x: f32, y: f32, up: bool) -> String {
    let end = if up { 'm' } else { 'M' };
    format!("\x1b[<{code};{};{}{end}", x as usize + 1, y as usize + 1)
}
