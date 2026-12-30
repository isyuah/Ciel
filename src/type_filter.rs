use crate::{State, ui};
use rune::{Color, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;

#[derive(Default)]
pub struct TypeFilter {
    pub query: TextEdit,
    pub cursor: usize,
}

impl TypeFilter {
    pub fn reset(&mut self) {
        self.query = TextEdit::new("");
        self.cursor = 0;
    }

    pub fn active(&self) -> bool {
        !self.query.text.is_empty() || self.query.is_composing()
    }

    pub fn is_composing(&self) -> bool {
        self.query.is_composing()
    }

    pub fn clear(&mut self) -> bool {
        if !self.active() {
            return false;
        }
        self.reset();
        true
    }

    pub fn matches(&self, haystacks: &[&str]) -> bool {
        let query = self.query.text.trim();
        if query.is_empty() {
            return true;
        }
        let lowered: Vec<String> = haystacks.iter().map(|s| s.to_lowercase()).collect();
        query.split_whitespace().all(|token| {
            let needle = token.to_lowercase();
            lowered.iter().any(|text| text.contains(&needle))
        })
    }

    pub fn step(&mut self, delta: isize, len: usize) {
        if len == 0 {
            self.cursor = 0;
            return;
        }
        let cur = self.cursor.min(len - 1) as isize;
        self.cursor = (cur + delta).rem_euclid(len as isize) as usize;
    }

    pub fn highlighted(&self, len: usize) -> Option<usize> {
        (self.active() && len > 0).then(|| self.cursor.min(len - 1))
    }
}

pub fn handle_key(
    filter: &mut TypeFilter,
    key: &KeyEvent,
    len: usize,
    on_move: impl FnOnce(usize),
    on_pick: impl FnOnce(usize),
) -> bool {
    if filter.is_composing() || !filter.active() || len == 0 {
        return false;
    }
    match key.key {
        Key::Down => {
            filter.step(1, len);
            on_move(filter.cursor);
            true
        }
        Key::Up => {
            filter.step(-1, len);
            on_move(filter.cursor);
            true
        }
        Key::Enter => {
            let idx = filter.cursor.min(len - 1);
            on_pick(idx);
            true
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn bar(
    filter: &TypeFilter,
    key: &'static str,
    placeholder: &'static str,
    matched: usize,
    total: usize,
    edit: impl Fn(&mut State) -> &mut TextEdit + 'static,
    on_change: impl Fn(&mut State, &mut Tx) + 'static,
    on_key: impl Fn(&mut State, &KeyEvent, &mut Tx) -> bool + 'static,
    on_clear: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let active = filter.active();
    let input = ui::editor(&filter.query, TextStyle::new(13., 480.).lh(18.))
        .key(key)
        .label(placeholder)
        .placeholder(
            if active { placeholder } else { "" },
            if active {
                ui::muted()
            } else {
                Color::TRANSPARENT
            },
        )
        .single_line()
        .color(if active {
            Color::WHITE
        } else {
            Color::TRANSPARENT
        })
        .on_edit(edit)
        .on_input_change(on_change)
        .on_input_key(on_key);
    let bar_key = format!("{key}-bar");
    if !active {
        return row()
            .key(bar_key)
            .absolute(0., 0.)
            .size(1., 1.)
            .opacity(0.002)
            .child(input.size(1., 1.));
    }
    let container = row()
        .key(bar_key)
        .w_full()
        .h(32.)
        .mb(2.)
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(9.);
    let container = if ui::is_solid() {
        container
            .fill(Color::srgba(0x121212ff))
            .border(1., Color::WHITE.alpha(0.11))
    } else {
        container
            .fill(Color::BLACK.alpha(0.24))
            .border(0.8, Color::WHITE.alpha(0.10))
    };
    container
        .child(
            icon(&ic::MAGNIFYING_GLASS, 13.5)
                .key(format!("{key}-icon"))
                .color(ui::muted()),
        )
        .child(input.grow(1.).shrink().min_w(0.).py(5.))
        .child(
            ui::label(format!("{matched}/{total}"), 11.5, 520.)
                .key(format!("{key}-count"))
                .color(ui::muted()),
        )
        .child(
            row()
                .key(format!("{key}-clear"))
                .size(20., 20.)
                .radius(6.)
                .center()
                .role("button")
                .label("清空筛选")
                .focusable(false)
                .hover_fill(Color::WHITE.alpha(0.14))
                .press_scale(0.92)
                .motion(motion::SNAPPY)
                .child(icon(&ic::CLOSE_SMALL, 12.).color(ui::muted()))
                .on_press(on_clear),
        )
}

pub fn empty(text: &str) -> El {
    col()
        .w_full()
        .py(14.)
        .px(10.)
        .center()
        .child(ui::label(text, 12.5, 480.).color(ui::muted()))
}

#[cfg(test)]
mod tests {
    use crate::{Menu, sidebar};
    use rune::Key;
    use serde_json::json;

    #[test]
    fn move_to_project_stays_clean_by_default_and_filters_as_you_type() {
        let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
        let (server, rx) = crate::codex::Server::in_memory();
        rt.state.rpc.server = Some(server);
        rt.state.rpc.ready = true;
        rt.state.register(&json!({"id":"t-1","name":"测试会话"}));
        let chat_id = rt.state.chats.len() - 1;
        rt.update(|s, _| {
            sidebar::response(
                s,
                sidebar::Request::Projects(0),
                &json!({"data":[
                    {"id":"p-alpha","name":"Alpha Engine","roots":[{"path":"E:/Proj/Alpha"}]},
                    {"id":"p-beta","name":"Beta Docs","roots":[{"path":"E:/Proj/Beta"}]},
                    {"id":"p-ciel","name":"Ciel Desktop","roots":[{"path":"E:/Proj/Ciel-ui"}]}
                ]}),
            );
            s.active = chat_id;
            sidebar::context(s, chat_id);
        });
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::Sidebar));
        rt.click("move-to-project");
        rt.frame(0.05);

        // Default state: no visible search bar icon/count, all 3 projects shown.
        assert!(rt.find("sidebar-menu-filter-icon").is_none());
        assert!(rt.find("move-project-p-alpha").is_some());
        assert!(rt.find("move-project-p-beta").is_some());
        assert!(rt.find("move-project-p-ciel").is_some());

        // Start typing directly without clicking any search input.
        rt.paste("ciel");
        rt.frame(0.05);
        assert!(
            rt.find("sidebar-menu-filter-icon").is_some(),
            "typing must reveal the filter bar"
        );
        assert!(rt.find("move-project-p-alpha").is_none());
        assert!(rt.find("move-project-p-beta").is_none());
        assert!(rt.find("move-project-p-ciel").is_some());

        // First Escape clears filter and keeps the menu open.
        rt.key(Key::Escape.into());
        rt.frame(0.05);
        assert_eq!(rt.state.menu, Some(Menu::Sidebar));
        assert!(rt.find("sidebar-menu-filter-icon").is_none());
        assert!(rt.find("move-project-p-alpha").is_some());

        // Type again and hit Enter to assign project.
        rt.paste("beta");
        rt.frame(0.05);
        assert!(rt.find("move-project-p-beta").is_some());
        assert!(rt.find("move-project-p-alpha").is_none());
        rt.key(Key::Enter.into());
        rt.frame(0.05);
        assert_eq!(rt.state.menu, None);
        assert!(
            rx.try_iter().any(|v| {
                v["method"] == "thread/metadata/update" && v["params"]["projectId"] == "p-beta"
            }),
            "Enter must assign the highlighted filtered project"
        );
    }
}
