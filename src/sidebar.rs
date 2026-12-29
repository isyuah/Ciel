use crate::{State, rpc::Request, tooltip::Tip, ui::*};
use rune::{
    Align, Color, El, ScrollSpec, Side, SurfaceFit, TextEdit, Tx, col, el, icon, row, tok::motion,
};
use rune_theme_opencode::icons as ic;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
};

#[derive(Default)]
pub struct Navigation {
    pub query: TextEdit,
    activity: bool,
    closed: HashSet<PathBuf>,
    expanded: HashSet<usize>,
    folds: HashMap<PathBuf, Fold>,
}
const ROW: f32 = 36.;
struct Fold {
    start: f64,
    from: f32,
    to: f32,
    progress: f32,
}
impl Navigation {
    fn toggle(&mut self, path: &PathBuf, tx: &mut Tx) {
        let opening = self.closed.remove(path);
        if !opening {
            self.closed.insert(path.clone());
        }
        let to = if opening { 1. } else { 0. };
        let from = self.folds.get(path).map_or(1. - to, |f| f.progress);
        self.folds.insert(
            path.clone(),
            Fold {
                start: tx.clock(),
                from,
                to,
                progress: from,
            },
        );
        tx.request_poll();
    }
    pub fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.folds.is_empty() {
            return false;
        }
        self.folds.retain(|_, fold| {
            let t = ((now - fold.start) as f32 / 0.24).clamp(0., 1.);
            fold.progress = fold.from + (fold.to - fold.from) * t * t * (3. - 2. * t);
            t < 1.
        });
        if !self.folds.is_empty() {
            tx.request_poll();
        }
        true
    }
}
enum Entry {
    Heading(&'static str),
    Folder(PathBuf, Option<usize>),
    Chat(usize, usize, bool, f32),
    More,
}
fn entries(s: &State) -> Vec<Entry> {
    let mut rows = vec![];
    let mut folders = vec![];
    let mut drafts = HashMap::new();
    let mut groups: HashMap<&PathBuf, Vec<usize>> = HashMap::new();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut pinned = vec![];
    let mut loose = vec![];
    let query = s.nav.query.text.trim().to_lowercase();
    let filtered = !query.is_empty() || s.nav.activity;
    if !filtered {
        for path in &s.prefs.folders {
            if groups.insert(path, vec![]).is_none() {
                folders.push(path);
            }
        }
    }
    // Register projects in discovery order. Recency only orders chats within a section.
    for (id, c) in s.chats.iter().enumerate() {
        if c.thread.is_none() && !c.busy() {
            if !c.loose && !filtered {
                if s.has_draft(c) {
                    drafts.insert(&c.project, id);
                }
                groups.entry(&c.project).or_insert_with(|| {
                    folders.push(&c.project);
                    vec![]
                });
            }
            continue;
        }
        if s.nav.activity
            && !c.busy()
            && !c.waiting()
            && !c.failed
            && !matches!(c.status.as_str(), "active" | "systemError")
        {
            continue;
        }
        if !query.is_empty()
            && !format!("{} {} {}", c.name, c.preview, c.project.display())
                .to_lowercase()
                .contains(&query)
        {
            continue;
        }
        if c.thread
            .as_ref()
            .is_some_and(|t| s.prefs.pinned.contains(t))
        {
            pinned.push(id);
        } else if !filtered
            && let Some(parent) = c.parent.as_ref().and_then(|p| s.rpc.threads.get(p))
        {
            children.entry(*parent).or_default().push(id);
        } else if c.loose {
            loose.push(id);
        } else {
            groups
                .entry(&c.project)
                .or_insert_with(|| {
                    folders.push(&c.project);
                    vec![]
                })
                .push(id);
        }
    }
    for chats in groups
        .values_mut()
        .chain(children.values_mut())
        .chain([&mut pinned, &mut loose])
    {
        chats.sort_by_key(|&id| std::cmp::Reverse(s.chats[id].updated));
    }
    let push = |rows: &mut Vec<Entry>, ids: &[usize], level| {
        let mut stack = ids.iter().rev().map(|i| (*i, level)).collect::<Vec<_>>();
        while let Some((id, depth)) = stack.pop() {
            rows.push(Entry::Chat(id, depth, children.contains_key(&id), ROW));
            if s.nav.expanded.contains(&id)
                && let Some(sub) = children.get(&id)
            {
                stack.extend(sub.iter().rev().map(|i| (*i, depth + 1)));
            }
        }
    };
    if !pinned.is_empty() {
        rows.push(Entry::Heading("置顶"));
        push(&mut rows, &pinned, 0);
    }
    if !folders.is_empty() {
        rows.push(Entry::Heading("项目"));
    }
    for f in folders {
        rows.push(Entry::Folder(f.clone(), drafts.get(f).copied()));
        if let Some(fold) = s.nav.folds.get(f).filter(|_| !filtered) {
            let start = rows.len();
            push(&mut rows, &groups[f], 1);
            let visible = (rows.len() - start) as f32 * fold.progress;
            rows.truncate(start + visible.ceil() as usize);
            if visible.fract() > 0.
                && let Some(Entry::Chat(_, _, _, height)) = rows.last_mut()
            {
                *height = visible.fract() * ROW;
            }
        } else if filtered || !s.nav.closed.contains(f) {
            push(&mut rows, &groups[f], 1);
        }
    }
    if !loose.is_empty() {
        rows.push(Entry::Heading("对话"));
        push(&mut rows, &loose, 0);
    }
    if rows.is_empty() && filtered {
        rows.push(Entry::Heading(if s.nav.activity {
            "暂无活动"
        } else {
            "没有匹配的对话"
        }));
    }
    if s.rpc.cursor.is_some() {
        rows.push(Entry::More);
    }
    rows
}
fn entry(s: &State, entry: &Entry) -> El {
    match entry {
        Entry::Heading(name) => row()
            .px(10.)
            .pt(10.)
            .h(38.)
            .center_y()
            .child(label(*name, 12., 580.).color(muted())),
        Entry::More => button(if s.rpc.loading {
            "加载中…"
        } else {
            "加载更多对话"
        })
        .on_press(State::threads),
        Entry::Folder(path, draft) => {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let dir = path.clone();
            let create = path.clone();
            let mut folder = row().w_full().center_y().child(
                Tip::Project(dir.clone()).bind(
                    action(&ic::FOLDER, &name, false)
                        .key(format!("folder-{}", path.display()))
                        .grow(1.)
                        .shrink()
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.tip = None;
                            s.nav.toggle(&dir, tx);
                        }),
                ),
            );
            if let Some(id) = *draft {
                folder = folder.child(
                    draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
                );
            }
            folder.child(
                icon_button(&ic::PLUS_SMALL, "在项目中新建聊天").on_press(
                    move |s: &mut State, tx: &mut Tx| s.new_in(create.clone(), false, tx),
                ),
            )
        }
        Entry::Chat(id, depth, has_children, height) => {
            let id = *id;
            let c = &s.chats[id];
            let title = if c.thread.is_none() {
                c.draft.summary()
            } else {
                c.title()
            };
            let selected = id == s.active && !s.stress;
            let mut line = row()
                .w_full()
                .h(33.)
                .center_y()
                .pl(10. + (*depth).min(4) as f32 * 17.)
                .pr(9.)
                .gap(4.)
                .radius(9.)
                .hover_fill(Color::WHITE.alpha(0.12))
                .motion(motion::SNAPPY)
                .press_scale(0.98);
            if selected {
                line = line.fill(Color::WHITE.alpha(0.15));
            }
            if *has_children {
                line = line.child(
                    icon_button(
                        if s.nav.expanded.contains(&id) {
                            &ic::CHEVRON_DOWN
                        } else {
                            &ic::CHEVRON_RIGHT
                        },
                        "子智能体",
                    )
                    .size(19., 24.)
                    .on_press(move |s: &mut State| {
                        if !s.nav.expanded.remove(&id) {
                            s.nav.expanded.insert(id);
                        }
                    }),
                );
            }
            let (status, symbol, color) = if c.waiting() {
                ("等待审批", Some(&ic::SHIELD), Color::srgba(0xffcc83ff))
            } else if c.failed || c.status == "systemError" {
                ("出错", Some(&ic::WARNING), Color::srgba(0xff989fff))
            } else if c.busy() || c.loading || c.status == "active" {
                ("进行中", Some(&ic::REFRESH), accent())
            } else if !c.branch.is_empty() {
                (
                    c.branch.as_str(),
                    Some(&ic::BRANCH),
                    Color::srgba(0xc5a6ffff),
                )
            } else {
                ("", None, muted())
            };
            line = line.child(
                row()
                    .h_full()
                    .center_y()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .child(
                        label(title, 13., if selected { 590. } else { 470. })
                            .truncate()
                            .shrink(),
                    )
                    .key(format!("chat-{id}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
            );
            if c.thread.is_some() && s.has_draft(c) {
                line = line.child(
                    draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
                );
            }
            if let Some(symbol) = symbol {
                let indicator = icon(symbol, 14.).color(color).help(status.to_owned());
                line = line.child(if status == "进行中" {
                    indicator.looping(rune::LoopSpec::rotation(1.25))
                } else {
                    indicator
                });
            }
            Tip::Thread(id).bind(
                el().w_full()
                    .h(*height)
                    .clip_rounded(0.)
                    .child(line.absolute(0., 1.)),
            )
        }
    }
}
pub fn frame(s: &State) -> El {
    s.wallpaper.appearance.sidebar.paint(
        col()
            .key("sidebar")
            .w(if s.sidebar || s.settings {
                SIDEBAR_WIDTH
            } else {
                0.
            })
            .h_full()
            .clip_x()
            .frame_motion(motion::SNAPPY)
            .radius(18.)
            .continuous_corners(),
    )
}
fn draft_tag() -> El {
    el().h(19.)
        .px(6.)
        .center()
        .radius(7.)
        .fill(accent().alpha(0.13))
        .child(label("草稿", 11., 560.).color(accent()))
}
pub fn view(s: &State) -> El {
    let mut new_chat = action(&ic::NEW_SESSION, "新聊天", false);
    if s.chats
        .iter()
        .any(|c| c.thread.is_none() && c.loose && s.has_draft(c))
    {
        new_chat = new_chat.child(el().grow(1.)).child(draft_tag());
    }
    let nav = &s.nav;
    let mut content = col()
        .w(SIDEBAR_WIDTH)
        .h_full()
        .padding(9.)
        .gap(3.)
        .child(
            row()
                .h(39.)
                .center_y()
                .pl(7.)
                .child(brand(s, 29.))
                .child(label(" Ciel", 21., 680.).grow(1.))
                .child(
                    icon_button(&ic::NOTIFICATIONS, "活动")
                        .key("activity")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.nav.activity = !s.nav.activity;
                            tx.scroll_to_y("history", 0.);
                        }),
                )
                .child(
                    icon_button(&ic::MAGNIFYING_GLASS, "命令面板  Ctrl+K")
                        .key("search")
                        .on_press(State::toggle_palette),
                ),
        )
        .child(new_chat.key("new-chat").on_press(State::new_chat))
        .child(
            action(&ic::EXTENSIONS, "插件", false)
                .key("plugins")
                .on_press(|s: &mut State| {
                    s.menu = Some(Menu::Plugins);
                    s.request(Request::Plugins, serde_json::json!({}));
                }),
        )
        .child(action(&ic::FOLDER_ADD_LEFT, "打开项目", false).on_press(open_folder));
    let mut filter = row().w_full().center_y().mt(5.).child(
        search(&nav.query, "search-threads", "搜索标题、首句、项目")
            .pr(34.)
            .on_edit(|s: &mut State| &mut s.nav.query)
            .on_input_change(|_: &mut State, tx| tx.scroll_to_y("history", 0.))
            .on_input_key(|s: &mut State, key, tx| {
                if key.key == rune::Key::Escape && !s.nav.query.is_composing() {
                    clear_filter(s, tx);
                    return true;
                }
                false
            }),
    );
    if !nav.query.text.is_empty() {
        filter = filter.child(
            icon_button(&ic::CLOSE_SMALL, "清空搜索")
                .key("clear-threads")
                .size(26., 26.)
                .pin(None, Some(5.), Some(5.), None)
                .on_press(clear_filter),
        );
    }
    content = content.child(filter);
    if nav.activity {
        content = content.child(
            action(&ic::NOTIFICATIONS, "活动 · 查看全部对话", true)
                .on_press(|s: &mut State| s.nav.activity = false),
        );
    }
    let rows = Rc::new(entries(s));
    let keys = rows.clone();
    let heights = rows.clone();
    let list = col()
        .key("history")
        .grow(1.)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .clip_fade(0., 8., 0., 8.)
        .child(
            col()
                .w_full()
                .key("nav-rows")
                .virtual_rows(
                    rows.len(),
                    34.,
                    move |_: &State, i| {
                        format!(
                            "nav-{}",
                            match &keys[i] {
                                Entry::Chat(id, ..) => id.to_string(),
                                Entry::Folder(f, _) => f.display().to_string(),
                                _ => format!("section-{i}"),
                            }
                        )
                        .into()
                    },
                    move |s: &State, i| entry(s, &rows[i]),
                )
                .virtual_row_heights(move |_: &State, i| match heights[i] {
                    Entry::Chat(_, _, _, height) => height,
                    Entry::More => 31.,
                    Entry::Heading(_) => 38.,
                    Entry::Folder(..) => 34.,
                }),
        );
    let mut avatar = el()
        .size(27., 27.)
        .radius(14.)
        .clip_rounded(14.)
        .fill(Color::WHITE.alpha(0.17))
        .center();
    if s.prefs.avatar.is_empty() {
        avatar = avatar.child(label(
            s.prefs
                .name()
                .chars()
                .next()
                .unwrap()
                .to_uppercase()
                .to_string(),
            14.,
            650.,
        ));
    } else {
        avatar = avatar.pixels_fit(
            s.cache
                .as_ref()
                .unwrap()
                .file_scaled(&s.prefs.avatar, 64., 1.)
                .pixels(),
            SurfaceFit::Fill,
        );
    }
    frame(s).child(
        content.child(list).child(
            row()
                .key("user")
                .h(39.)
                .center_y()
                .gap(9.)
                .px(8.)
                .radius(11.)
                .hover_fill(Color::WHITE.alpha(0.13))
                .motion(motion::SNAPPY)
                .child(avatar)
                .child(
                    label(s.prefs.name(), 14., 570.)
                        .grow(1.)
                        .shrink()
                        .truncate(),
                )
                .child(icon(&ic::OUTLINE_DOTS, 16.).color(muted()))
                .on_press(|s: &mut State| s.menu = Some(Menu::User)),
        ),
    )
}
fn clear_filter(s: &mut State, tx: &mut Tx) {
    s.nav.query = TextEdit::new("");
    tx.scroll_to_y("history", 0.);
    tx.focus("search-threads", false);
}

pub fn menu(s: &State, m: Menu) -> El {
    if m == Menu::User {
        return popup("user", Side::Top, Align::Start, 245.)
            .child(
                action(&ic::SETTINGS_GEAR, "设置", false)
                    .key("preferences")
                    .on_press(State::toggle_settings),
            )
            .child(
                action(&ic::EDIT_SMALL_2, "编辑个人资料", false).on_press(|s: &mut State| {
                    s.panel.tab = crate::config::Tab::Profile;
                    s.toggle_settings();
                }),
            );
    }
    let mut list = popup("plugins", Side::Right, Align::Start, 300.)
        .max_h(410.)
        .scroll(ScrollSpec::default());
    if s.rpc.plugins.is_empty() {
        list = list.child(label("暂无已安装的插件", 14., 530.).padding(10.));
    }
    for (name, enabled) in &s.rpc.plugins {
        list = list.child(action(
            if *enabled {
                &ic::CHECK
            } else {
                &ic::CIRCLE_BAN_SIGN
            },
            name,
            false,
        ));
    }
    list
}

#[test]
fn selecting_a_thread_keeps_projects_in_place() {
    let mut rt = crate::app().headless_runtime((1020., 740.), rune::Env::new(true, 1.));
    for project in ["one", "two", "three"] {
        let mut chat = crate::chat::Chat::new(project.into(), false);
        chat.thread = Some(project.to_owned());
        chat.read = true;
        rt.state.chats.push(chat);
    }
    rt.frame(0.);
    let position = rt.find("folder-three").unwrap();
    let (x, y) = rt.find("chat-3").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    assert_eq!(rt.state.active, 3);
    assert_eq!(rt.find("folder-three").unwrap(), position);
}
