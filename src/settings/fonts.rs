use super::*;
use crate::font_preview::{Previews, TERMINAL_ICONS};
use crate::preferences::DEFAULT_CODE_SIZE;

const TERMINAL_FONT: usize = 4;
const FONT_NAMES: [&str; 6] = [
    "界面字体",
    "界面中文回退",
    "代码字体",
    "代码中文回退",
    "终端字体",
    "终端中文回退",
];

fn default_name(slot: usize) -> &'static str {
    if slot >= TERMINAL_FONT {
        "跟随代码"
    } else {
        "系统默认"
    }
}

impl State {
    pub fn poll_font_previews(&mut self, tx: &mut Tx) -> bool {
        if !matches!(self.menu, Some(Menu::Font(_))) {
            if self.panel.previews.take().is_some() {
                self.panel.catalog = None;
                self.panel.fonts = Vec::new();
                tx.request_cold_trim();
            }
            return false;
        }
        if let Some(catalog) = self.panel.previews.as_ref().and_then(|p| p.poll_catalog()) {
            self.panel.catalog = Some(catalog);
            self.filter_fonts(tx);
            return true;
        }
        self.panel
            .previews
            .as_mut()
            .is_some_and(|p| p.poll(self.cache.as_ref().unwrap()))
    }

    fn filter_fonts(&mut self, tx: &mut Tx) {
        let Some(catalog) = self.panel.catalog else {
            return;
        };
        let filter = self.panel.font_search.text.to_lowercase();
        let monospace = self.menu == Some(Menu::Font(TERMINAL_FONT));
        self.panel.fonts = catalog
            .iter()
            .filter(|f| !monospace || f.monospace())
            .map(|f| f.name())
            .filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter))
            .collect();
        if let Some(p) = &mut self.panel.previews {
            p.show(&self.panel.fonts[..self.panel.fonts.len().min(7)]);
        }
        tx.scroll_to_y("font-list", 0.);
    }
    fn set_font(&mut self, slot: usize, name: &str, tx: &mut Tx) {
        if slot >= TERMINAL_FONT {
            self.prefs.terminal_fonts[slot - TERMINAL_FONT] = name.into();
        } else {
            self.prefs.fonts[slot] = name.into();
        }
        self.prefs.apply(tx);
        self.save_prefs();
        self.menu = None;
    }
}
pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let values = s.prefs.fonts.iter().chain(&s.prefs.terminal_fonts);
    let show_size = matches("终端字号");
    let mut show_preview = show_size;
    for (i, (name, value)) in FONT_NAMES.into_iter().zip(values).enumerate() {
        if matches(name) || (i == TERMINAL_FONT && matches("等宽字体 Nerd Font Mono NerdFont"))
        {
            show_preview |= i >= TERMINAL_FONT;
            let current = if value.is_empty() {
                default_name(i)
            } else {
                value
            };
            let picker = secondary(current)
                .max_w(280.)
                .help(current.to_owned())
                .key(format!("font-{i}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    match Previews::open(s.waker.clone().unwrap(), i == TERMINAL_FONT) {
                        Ok(previews) => s.panel.previews = Some(previews),
                        Err(e) => {
                            s.notices.report(format!("字体预览启动失败，{e}"));
                            return;
                        }
                    }
                    s.menu = Some(Menu::Font(i));
                    s.panel.font_search = TextEdit::new("");
                    s.panel.catalog = None;
                    s.panel.fonts.clear();
                    tx.focus("font-search", false);
                });
            rows.push(field(name, picker).key(format!("font-setting-{i}")));
        }
    }
    if show_preview {
        let mut font = s.prefs.terminal_font();
        if let Some(size) = s.panel.terminal_size_preview {
            font.size = size;
        }
        if show_size {
            rows.push(terminal_size(s, font.size));
        }
        rows.push(terminal_preview(font));
    }
}

fn terminal_preview(font: TextStyle) -> El {
    let [folder, branch, prompt] = TERMINAL_ICONS;
    let sample = format!("{folder} ~/Ciel  {branch} main  {prompt} echo '0O 1Il 你好'");
    code_surface()
        .key("terminal-font-preview")
        .padding(12.)
        .gap(6.)
        .child(
            rune::text(sample)
                .font(font.lh(font.size + 6.))
                .color(Color::WHITE)
                .wrap_anywhere(),
        )
        .child(
            label("图标缺失或错位时，可选用 Nerd Font Mono。", 12., 400.)
                .color(muted().alpha(0.72))
                .wrap_anywhere(),
        )
}

fn terminal_size(s: &State, size: f32) -> El {
    let percent = size * 100. / DEFAULT_CODE_SIZE;
    let follow = if s.prefs.terminal_size.is_none() {
        label("跟随代码", 13., 500.)
            .key("terminal-size-inherited")
            .color(muted())
    } else {
        secondary("恢复跟随")
            .key("terminal-size-follow")
            .help("使用代码字号")
            .on_press(|s: &mut State| {
                s.prefs.terminal_size = None;
                s.save_prefs();
            })
    };
    column()
        .key("terminal-font-size")
        .gap(5.)
        .child(field(
            "终端字号",
            row()
                .center_y()
                .gap(8.)
                .child(label(format!("{percent:.0}%"), 13., 530.).color(accent()))
                .child(follow),
        ))
        .child(
            Slider::new("terminal-size", percent)
                .range(70.0..=200.)
                .step(5.)
                .label("终端字号")
                .hide_label()
                .fill()
                .on_cancel(|s: &mut State| s.panel.terminal_size_preview = None)
                .on_change(|s: &mut State, value, done| {
                    let size = DEFAULT_CODE_SIZE * value / 100.;
                    if done {
                        s.panel.terminal_size_preview = None;
                        s.prefs.terminal_size = Some(size);
                        s.save_prefs();
                    } else {
                        s.panel.terminal_size_preview = Some(size);
                    }
                })
                .build(kit(true))
                .w_full(),
        )
}

pub(super) fn font_picker(s: &State, slot: usize) -> El {
    let placeholder = if slot == TERMINAL_FONT {
        "搜索等宽字体"
    } else {
        "搜索字体"
    };
    let preview = col()
        .key("font-rows")
        .w_full()
        .virtual_rows(
            s.panel.fonts.len(),
            42.,
            |s: &State, i| format!("face-{}", s.panel.fonts[i]).into(),
            move |s: &State, i| {
                let name = s.panel.fonts[i];
                row()
                    .w_full()
                    .h(42.)
                    .px(8.)
                    .center_y()
                    .gap(9.)
                    .radius(8.)
                    .hover_fill(Color::WHITE.alpha(0.13))
                    .motion(rune::tok::motion::SNAPPY)
                    .child(label(name, 13., 500.).grow(1.).shrink().truncate())
                    .children(s.panel.previews.as_ref().map(|p| p.sample(name)))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.set_font(slot, name, tx))
            },
        )
        .on_visible_rows(|s: &mut State, range| {
            if let Some(p) = &mut s.panel.previews
                && let Some(names) = s.panel.fonts.get(range)
            {
                p.show(names);
            }
            false
        });
    popup(&format!("font-{slot}"), Side::Bottom, Align::End, 372.)
        .child(
            search(&s.panel.font_search, "font-search", placeholder)
                .on_edit(|s: &mut State| &mut s.panel.font_search)
                .on_input_change(State::filter_fonts),
        )
        .child(
            ghost(default_name(slot))
                .key("font-default")
                .on_press(move |s: &mut State, tx: &mut Tx| s.set_font(slot, "", tx)),
        )
        .child(
            col()
                .key("font-list")
                .h(224.)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(if s.panel.catalog.is_none() {
                    label("正在读取字体…", 13., 400.)
                } else if s.panel.fonts.is_empty() {
                    label("没有匹配的字体", 13., 400.).color(muted())
                } else {
                    preview
                }),
        )
}
