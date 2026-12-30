use super::*;

const FONT_NAMES: [&str; 4] = ["界面字体", "界面中文回退", "代码字体", "代码中文回退"];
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
        self.panel.fonts = catalog
            .iter()
            .map(|f| f.name())
            .filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter))
            .collect();
        if let Some(p) = &mut self.panel.previews {
            p.show(&self.panel.fonts[..self.panel.fonts.len().min(7)]);
        }
        tx.scroll_to_y("font-list", 0.);
    }
    fn set_font(&mut self, slot: usize, name: &str, tx: &mut Tx) {
        self.prefs.fonts[slot] = name.into();
        self.prefs.apply(tx);
        self.save_prefs();
        self.menu = None;
    }
}
pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    for (i, name) in FONT_NAMES.iter().enumerate() {
        if matches(name) {
            let value = &s.prefs.fonts[i];
            rows.push(field(
                name,
                option(if value.is_empty() {
                    "系统默认"
                } else {
                    value.as_str()
                })
                .key(format!("font-{i}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    match crate::font_preview::Previews::open(s.waker.clone().unwrap()) {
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
                }),
            ));
        }
    }
}
pub(super) fn font_picker(s: &State, slot: usize) -> El {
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
            search(&s.panel.font_search, "font-search", "搜索字体")
                .on_edit(|s: &mut State| &mut s.panel.font_search)
                .on_input_change(State::filter_fonts),
        )
        .child(
            button("系统默认").on_press(move |s: &mut State, tx: &mut Tx| s.set_font(slot, "", tx)),
        )
        .child(
            col()
                .key("font-list")
                .h(224.)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(if s.panel.catalog.is_some() {
                    preview
                } else {
                    label("正在读取字体…", 13., 400.)
                }),
        )
}
