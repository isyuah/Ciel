use super::Screen;
use crate::workbench::find::Query;
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    term::cell::{Flags, LineLength},
};
use rune::Color;
use std::ops::RangeInclusive;

#[derive(Default)]
pub(crate) struct GridFind {
    pub query: Query,
    dirty: bool,
    hits: Vec<RangeInclusive<Point>>,
}

impl GridFind {
    pub(super) fn row(&self, line: Line) -> RowMatches<'_> {
        let index = self.hits.partition_point(|hit| hit.end().line < line);
        RowMatches { find: self, index }
    }
}

pub(super) struct RowMatches<'a> {
    find: &'a GridFind,
    index: usize,
}
impl RowMatches<'_> {
    pub(super) fn color(&mut self, point: Point) -> Option<Color> {
        while self
            .find
            .hits
            .get(self.index)
            .is_some_and(|hit| *hit.end() < point)
        {
            self.index += 1;
        }
        self.find
            .hits
            .get(self.index)
            .filter(|hit| hit.contains(&point))?;
        Some(if self.index == self.find.query.pos {
            crate::ui::pair(0xa34c11ff, 0xffb960ff)
        } else {
            crate::ui::pair(0x675122ff, 0xffeb99ff)
        })
    }
}

fn append_line(
    row: &alacritty_terminal::grid::Row<alacritty_terminal::term::cell::Cell>,
    line: Line,
    text: &mut String,
    cells: &mut Vec<(usize, Point, Point)>,
) {
    for col in 0..row.line_length().0 {
        let cell = &row[Column(col)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let end = col + usize::from(cell.flags.contains(Flags::WIDE_CHAR));
        cells.push((
            text.len(),
            Point::new(line, Column(col)),
            Point::new(line, Column(end)),
        ));
        if cell.flags.contains(Flags::HIDDEN) || cell.c.is_control() {
            text.push(' ');
        } else {
            text.push(cell.c);
            if let Some(marks) = cell.zerowidth() {
                text.extend(marks);
            }
        }
    }
}

impl Screen {
    pub(super) fn address_at(&self, x: usize, y: usize) -> Option<String> {
        let grid = self.term.grid();
        let line = Line(y as i32 - grid.display_offset() as i32);
        if line > grid.bottommost_line() || x >= grid.columns() {
            return None;
        }
        let point = Point::new(line, Column(x));
        let wrapped = |line: Line| {
            grid[line][grid.last_column()]
                .flags
                .contains(Flags::WRAPLINE)
        };
        let mut first = line;
        while first > grid.topmost_line() && wrapped(first - 1) {
            first -= 1;
        }
        let mut text = String::new();
        let mut cells = Vec::new();
        for n in first.0..=grid.bottommost_line().0 {
            append_line(&grid[Line(n)], Line(n), &mut text, &mut cells);
            if !wrapped(Line(n)) {
                break;
            }
        }
        let byte = cells
            .iter()
            .find(|(_, start, end)| *start <= point && point <= *end)?
            .0;
        static TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r#"["'][^"']+["'](?::\d+){0,2}|[^\s"'<>`]+"#).unwrap()
        });
        let token = TOKEN
            .find_iter(&text)
            .find(|m| m.range().contains(&byte))?
            .as_str();
        let token = token
            .trim_start_matches(['(', '[', '{'])
            .trim_end_matches(['.', ',', ';', ':', '}', ']']);
        let token = if token.ends_with(')') && !token.contains('(') {
            &token[..token.len() - 1]
        } else {
            token
        };
        Some(token.replace(['"', '\''], ""))
    }

    pub(super) fn mark_find_dirty(&mut self) {
        if let Some(find) = &mut self.find
            && !find.query.input.text.is_empty()
        {
            find.dirty = true;
        }
    }
    pub(crate) fn clear_find(&mut self) {
        self.find = None;
        self.cache.get_mut().rows.clear();
    }
    pub(crate) fn refresh_find(&mut self, reset: bool) -> bool {
        let Some(find) = &mut self.find else {
            return false;
        };
        if !reset && !find.dirty {
            return false;
        }
        find.dirty = false;
        find.hits.clear();
        let query = &mut find.query;
        if !query.input.text.is_empty() {
            let grid = self.term.grid();
            let mut text = String::new();
            let mut cells = Vec::new();
            // Map bytes back to physical cells, joining only soft-wrapped lines.
            for n in grid.topmost_line().0..=grid.bottommost_line().0 {
                let line = Line(n);
                let row = &grid[line];
                append_line(row, line, &mut text, &mut cells);
                if row[grid.last_column()].flags.contains(Flags::WRAPLINE)
                    && line != grid.bottommost_line()
                {
                    continue;
                }
                for span in crate::search::matches(&text, &query.input.text, query.case) {
                    let start = cells.partition_point(|(byte, ..)| *byte <= span.start) - 1;
                    let end = cells.partition_point(|(byte, ..)| *byte < span.end) - 1;
                    find.hits.push(cells[start].1..=cells[end].2);
                }
                cells.clear();
                text.clear();
            }
        }
        let initial = query.count == 0 || reset;
        query.update(find.hits.len(), reset);
        self.cache.get_mut().rows.clear();
        if initial {
            self.reveal_find();
        }
        true
    }
    pub(crate) fn reveal_find(&mut self) {
        self.cache.get_mut().rows.clear();
        let find = self.find.as_ref().unwrap();
        if let Some(hit) = find.hits.get(find.query.pos) {
            let offset = i32::from(self.size.rows) / 2 - hit.start().line.0;
            self.scroll(Scroll::Delta(
                offset - self.term.grid().display_offset() as i32,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_keep_wide_cells_wraps_and_source_locations() {
        let mut screen = Screen::new();
        screen.resize(super::super::Size { cols: 16, rows: 4 });
        screen.feed("路径 src/main.rs:23:7\r\n(https://example.org/page)".as_bytes());
        assert_eq!(screen.address_at(1, 1).as_deref(), Some("src/main.rs:23:7"));
        assert_eq!(
            screen.address_at(3, 3).as_deref(),
            Some("https://example.org/page")
        );
    }
    #[test]
    fn matches_wide_and_wrapped_cells_in_scrollback() {
        let mut screen = Screen::new();
        screen.resize(crate::terminal::Size { cols: 8, rows: 3 });
        screen.feed(
            "12345中A文
end
中A
文
"
            .as_bytes(),
        );
        let find = screen.find.get_or_insert_default();
        find.query.input = rune::TextEdit::new("中a文");
        screen.refresh_find(true);
        let hits = &screen.find.as_ref().unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start().column, Column(5));
        assert_eq!(hits[0].end().column, Column(1));
        assert!(screen.scrolled());
        screen.feed("中a文".as_bytes());
        screen.refresh_find(false);
        assert_eq!(screen.find.as_ref().unwrap().hits.len(), 2);
    }
}
