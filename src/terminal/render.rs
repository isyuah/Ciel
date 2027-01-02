use super::Screen;
use alacritty_terminal::{
    index::{Column, Line, Point},
    selection::SelectionRange,
    term::{cell::Flags, color::Colors},
    vte::ansi::{Color as Ansi, NamedColor, Rgb},
};
use rune::{Color, GridRow, Span, TextStyle};
use std::rc::Rc;

const DARK_ANSI: [u32; 16] = [
    0x161616, 0xee7373, 0x76ca88, 0xeac16a, 0x79a7f4, 0xcd93e4, 0x65c9cb, 0xd4d4d4, 0x858585,
    0xff9797, 0x9ee6a9, 0xffda8c, 0x9cc4ff, 0xe3b0fa, 0x8de8e5, 0xffffff,
];

const LIGHT_ANSI: [u32; 16] = [
    0x202020, 0xab2330, 0x176335, 0x795600, 0x164ea5, 0x703893, 0x006271, 0x555555, 0x696969,
    0xc42130, 0x087435, 0x865b00, 0x195ad0, 0x8c329a, 0x007179, 0x454545,
];

pub(super) fn indexed(colors: &Colors, index: usize) -> Rgb {
    if index < alacritty_terminal::term::color::COUNT
        && let Some(rgb) = colors[index]
    {
        return rgb;
    }
    let dark = crate::ui::is_dark();
    let ansi = if dark { &DARK_ANSI } else { &LIGHT_ANSI };
    let color = match index {
        0..=15 => ansi[index],
        16..=231 => {
            let n = index - 16;
            let levels = [0, 95, 135, 175, 215, 255];
            return Rgb {
                r: levels[n / 36],
                g: levels[n / 6 % 6],
                b: levels[n % 6],
            };
        }
        232..=255 => {
            let value = (8 + (index - 232) * 10) as u8;
            return Rgb {
                r: value,
                g: value,
                b: value,
            };
        }
        257 => {
            if dark {
                0x111111
            } else {
                0xf5f5f5
            }
        }
        259..=266 => ansi[index - 259],
        267 => {
            if dark {
                0xffffff
            } else {
                0x101010
            }
        }
        268 => {
            if dark {
                0x999999
            } else {
                0x686868
            }
        }
        _ => {
            if dark {
                0xdddddd
            } else {
                0x202020
            }
        }
    };
    let [_, r, g, b] = color.to_be_bytes();
    Rgb { r, g, b }
}
fn color(colors: &Colors, value: Ansi) -> Color {
    let rgb = match value {
        Ansi::Spec(rgb) => rgb,
        Ansi::Named(name) => indexed(colors, name as usize),
        Ansi::Indexed(i) => indexed(colors, i as usize),
    };
    Color::srgba_u8(rgb.r, rgb.g, rgb.b, 255)
}

#[derive(Default)]
pub(super) struct Rows {
    pub rows: Vec<Option<Rc<GridRow>>>,
    style: Option<TextStyle>,
    dark: bool,
    pub width: f32,
    pub height: f32,
    selection: Option<SelectionRange>,
    offset: usize,
}

impl Screen {
    pub(super) fn rows(&self, style: TextStyle, width: f32) -> Vec<Rc<GridRow>> {
        let mut cache = self.cache.borrow_mut();
        let content = self.term.renderable_content();
        let dark = crate::ui::is_dark();
        if cache.dark != dark
            || cache.style != Some(style)
            || cache.selection != content.selection
            || cache.offset != content.display_offset
        {
            cache.rows.clear();
            cache.dark = dark;
            cache.style = Some(style);
            cache.width = width;
            cache.height = style.line_height;
            cache.selection = content.selection;
            cache.offset = content.display_offset;
        }
        cache.rows.resize(self.size.rows as usize, None);
        cache
            .rows
            .iter_mut()
            .enumerate()
            .map(|(row, slot)| {
                slot.get_or_insert_with(|| {
                    Rc::new(self.row(
                        Line(row as i32 - content.display_offset as i32),
                        style,
                        content.selection,
                    ))
                })
                .clone()
            })
            .collect()
    }
    fn row(&self, line: Line, style: TextStyle, selection: Option<SelectionRange>) -> GridRow {
        let mut text = String::with_capacity(self.size.cols as usize);
        let mut spans: Vec<Span> = Vec::new();
        let mut fills: Vec<(u16, u16, Color)> = Vec::new();
        let mut pinned = Vec::new();
        let colors = self.term.colors();
        let mut wraps = false;
        let mut matches = self.find.as_ref().map(|f| f.row(line));
        for col in 0..self.size.cols {
            let point = Point::new(line, Column(col as usize));
            let cell = &self.term.grid()[point];
            let flags = cell.flags;
            wraps |= flags.contains(Flags::WRAPLINE);
            let (fg, bg) = if flags.contains(Flags::INVERSE) {
                (cell.bg, cell.fg)
            } else {
                (cell.fg, cell.bg)
            };
            let mut ink = color(colors, fg);
            if flags.contains(Flags::DIM) {
                ink = ink.alpha(0.65);
            }
            let selected = selection.is_some_and(|range| range.contains(point));
            let hit = matches.as_mut().and_then(|m| m.color(point));
            if selected
                || hit.is_some()
                || bg != Ansi::Named(NamedColor::Background)
                || colors[NamedColor::Background].is_some()
            {
                let fill = if selected {
                    ink = crate::ui::ink();
                    crate::ui::pair(0x555555ff, 0xc6dcffff)
                } else if let Some(bg) = hit {
                    ink = crate::ui::ink();
                    bg
                } else {
                    color(colors, bg)
                };
                if let Some((_, end, last)) = fills.last_mut()
                    && *end == col
                    && *last == fill
                {
                    *end += 1;
                } else {
                    fills.push((col, col + 1, fill));
                }
            }
            if flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN,
            ) || cell.c.is_control()
            {
                text.push(' ');
                continue;
            }
            let mut span = Span::new(text.len(), text.len() + 1).color(ink);
            if flags.contains(Flags::BOLD) {
                span = span.bold();
            }
            if flags.contains(Flags::ITALIC) {
                span = span.italic();
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                span.underline = Some(ink);
            }
            if !cell.c.is_ascii() || cell.zerowidth().is_some() {
                let mut glyph = cell.c.to_string();
                if let Some(marks) = cell.zerowidth() {
                    glyph.extend(marks);
                }
                let width = if flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                let font = TextStyle {
                    weight: span.weight.unwrap_or(style.weight),
                    italic: span.italic,
                    ..style
                };
                pinned.push((col, width, glyph, font, ink));
                text.push(' ');
            } else {
                text.push(cell.c);
                if let Some(last) = spans.last_mut()
                    && last.end == span.start
                    && last.color == span.color
                    && last.weight == span.weight
                    && last.italic == span.italic
                    && last.underline == span.underline
                {
                    last.end = span.end;
                } else {
                    spans.push(span);
                }
            }
        }
        let mut row = GridRow::new(text, spans, style)
            .byte_order(true)
            .wraps(wraps);
        for (col, width, glyph, font, ink) in pinned {
            row = row.cell(col, width, glyph, font, ink);
        }
        for (start, end, bg) in fills {
            row = row.fill(start, end, bg);
        }
        row
    }
}

#[test]
fn theme_switch_recolors_cached_cells_and_preserves_truecolor() {
    let mut rt = crate::app().headless_runtime((960., 720.), rune::Env::new(true, 1.));
    let mut screen = Screen::new();
    screen.feed("字\x1b[31m红\x1b[38;2;12;34;56m色".as_bytes());
    let style = TextStyle::new(13., 450.).mono().lh(19.);
    rt.frame(0.);
    let dark = screen.rows(style, 8.);
    rt.update(|s, _| s.prefs.theme = crate::preferences::ThemeMode::Light);
    rt.frame(0.05);
    let light = screen.rows(style, 8.);
    for i in [0, 1] {
        assert!(light[0].cells[i].color.contrast(Color::WHITE) >= 4.5);
        assert!(dark[0].cells[i].color.contrast(Color::BLACK) >= 4.5);
        assert_ne!(dark[0].cells[i].color, light[0].cells[i].color);
    }
    for rows in [dark, light] {
        assert_eq!(rows[0].cells[2].color, Color::srgb_u8(12, 34, 56));
    }
}
