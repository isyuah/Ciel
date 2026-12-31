use super::{Tx, directory::Directory, render};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, Osc52, TermDamage},
    vte::{Parser, ansi::Processor},
};
use std::{cell::RefCell, rc::Rc, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}
impl Default for Size {
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}
impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.cols.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}

#[derive(Clone, Default)]
pub(super) struct Events(Rc<RefCell<Vec<Event>>>);
impl EventListener for Events {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_) | Event::ColorRequest(..) | Event::TextAreaSizeRequest(_)
        ) {
            self.0.borrow_mut().push(event);
        }
    }
}

pub struct Screen {
    pub(crate) find: Option<super::find::GridFind>,
    pub(crate) service: std::cell::OnceCell<Option<String>>,
    pub size: Size,
    pub(super) term: Term<Events>,
    parser: Processor,
    directory_parser: Parser,
    directory: Directory,
    events: Events,
    pub(super) cache: RefCell<render::Rows>,
}
impl Screen {
    pub fn term_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|s| !s.is_empty())
    }
    pub fn scrolled(&self) -> bool {
        self.term.grid().display_offset() != 0
    }
    pub fn new() -> Self {
        let size = Size::default();
        let events = Events::default();
        let config = Config {
            scrolling_history: 5000,
            osc52: Osc52::Disabled,
            ..Default::default()
        };
        let term = Term::new(config, &size, events.clone());
        Self {
            size,
            find: None,
            term,
            events,
            parser: Processor::default(),
            directory_parser: Parser::new(),
            directory: Directory::default(),
            cache: Default::default(),
            service: Default::default(),
        }
    }
    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.term.resize(size);
        self.mark_find_dirty();
        self.invalidate();
    }
    fn invalidate(&mut self) {
        self.service.take();
        self.cache.get_mut().rows.clear();
    }
    pub fn directory(&self) -> Option<&std::path::Path> {
        self.directory.0.as_deref()
    }
    pub fn feed(&mut self, bytes: &[u8]) -> String {
        self.directory_parser.advance(&mut self.directory, bytes);
        self.parser.advance(&mut self.term, bytes);
        self.update()
    }
    pub fn flush_sync(&mut self, tx: &mut Tx) -> Option<String> {
        let deadline = self.parser.sync_timeout().sync_timeout()?;
        if let Some(delay) = deadline.checked_duration_since(Instant::now()) {
            tx.wake_after(delay);
            return None;
        }
        self.parser.stop_sync(&mut self.term);
        Some(self.update())
    }
    fn update(&mut self) -> String {
        self.mark_find_dirty();
        self.service.take();
        let cache = self.cache.get_mut();
        match self.term.damage() {
            TermDamage::Full => cache.rows.clear(),
            TermDamage::Partial(lines) => {
                for line in lines {
                    if let Some(row) = cache.rows.get_mut(line.line) {
                        *row = None;
                    }
                }
            }
        }
        self.term.reset_damage();
        let mut reply = String::new();
        for event in self.events.0.borrow_mut().drain(..) {
            match event {
                Event::PtyWrite(text) => reply.push_str(&text),
                Event::ColorRequest(index, format) => {
                    reply.push_str(&format(render::indexed(self.term.colors(), index)))
                }
                Event::TextAreaSizeRequest(format) => reply.push_str(&format(WindowSize {
                    num_cols: self.size.cols,
                    num_lines: self.size.rows,
                    cell_width: cache.width as u16,
                    cell_height: cache.height as u16,
                })),
                _ => unreachable!(),
            }
        }
        reply
    }
    pub fn scroll(&mut self, scroll: Scroll) {
        let old = self.term.grid().display_offset();
        self.term.scroll_display(scroll);
        if old != self.term.grid().display_offset() {
            self.invalidate();
        }
    }
    pub fn start_input(&mut self) {
        if self.term.selection.take().is_some() {
            self.invalidate();
        }
        self.scroll(Scroll::Bottom);
    }
    pub fn select(&mut self, x: f32, y: f32, clicks: Option<u32>) {
        let point = Point::new(
            Line(
                (y.floor() as i32).clamp(0, i32::from(self.size.rows) - 1)
                    - self.term.grid().display_offset() as i32,
            ),
            Column((x as usize).min(self.size.columns() - 1)),
        );
        let side = if x.fract() >= 0.5 || x >= self.size.cols as f32 {
            Side::Right
        } else {
            Side::Left
        };
        if let Some(count) = clicks {
            let kind = match count {
                1 => SelectionType::Simple,
                2 => SelectionType::Semantic,
                _ => SelectionType::Lines,
            };
            self.term.selection = Some(Selection::new(kind, point, side));
        } else if let Some(selection) = &mut self.term.selection {
            selection.update(point, side);
        }
        self.invalidate();
    }
    pub fn selection(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }
    pub fn output(&self) -> String {
        self.selection().unwrap_or_else(|| {
            let offset = self.term.grid().display_offset() as i32;
            self.term
                .bounds_to_string(
                    Point::new(Line(-offset), Column(0)),
                    Point::new(
                        Line(self.term.bottommost_line().0 - offset),
                        self.term.last_column(),
                    ),
                )
                .trim_end()
                .to_owned()
        })
    }
}
