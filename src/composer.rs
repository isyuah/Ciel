use crate::references::{self, Reference};
use crate::{State, attachments, chat::PERMISSIONS, preferences::Shortcut, rpc::Request, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextStyle, Tx, auto_grow, col, el, icon,
    row, text_input,
};
use rune_theme_opencode::icons as ic;
use serde_json::json;
use std::ops::Range;

#[derive(Default)]
pub struct Suggest {
    pub version: u64,
    pub picked: usize,
    pub loading: bool,
    token: Option<Range<usize>>,
    query: String,
    choices: Vec<Choice>,
    skills: Vec<Choice>,
    skill_request: Option<u64>,
}
#[derive(Clone)]
enum Choice {
    Command(Command),
    Reference(Reference, String),
}
#[derive(Clone, Copy)]
enum Command {
    Attach,
    File,
    Skill,
    Model,
    Permissions,
    Compact,
    New,
}
impl Command {
    fn info(self) -> (&'static rune::Icon, &'static str, &'static str) {
        match self {
            Self::Attach => (&ic::PLUS, "attach", "添加图片、音频或文件"),
            Self::File => (&ic::FILE_DOCUMENT, "file", "引用项目文件"),
            Self::Skill => (&ic::POST_SKILL, "skill", "调用 Skill"),
            Self::Model => (&ic::MODELS, "model", "选择模型与推理强度"),
            Self::Permissions => (&ic::SHIELD, "permissions", "选择权限"),
            Self::Compact => (&ic::COLLAPSE, "compact", "压缩上下文"),
            Self::New => (&ic::NEW_SESSION, "new", "新聊天"),
        }
    }
}
impl Suggest {
    pub fn files(
        &mut self,
        paths: impl Iterator<Item = std::path::PathBuf>,
        project: &std::path::Path,
    ) {
        self.choices = paths
            .map(|path| {
                let relative = path.strip_prefix(project).unwrap_or(&path);
                let folder = relative.parent().unwrap_or(project).display().to_string();
                Choice::Reference(Reference::file(&path), folder)
            })
            .collect();
        self.loading = false;
        self.picked = 0;
    }
    pub fn skills(&mut self, version: u64, items: impl Iterator<Item = (Reference, String)>) {
        if self.skill_request != Some(version) {
            return;
        }
        self.skill_request = None;
        self.loading = false;
        self.skills = items
            .map(|(reference, description)| Choice::Reference(reference, description))
            .collect();
        self.filter_skills();
    }
    fn filter_skills(&mut self) {
        self.choices = self
            .skills
            .iter()
            .filter(|choice| match choice {
                Choice::Reference(r, description) => {
                    r.name.to_lowercase().contains(&self.query)
                        || description.to_lowercase().contains(&self.query)
                }
                _ => false,
            })
            .cloned()
            .collect();
        self.picked = 0;
    }
}
impl State {
    pub fn compact(&mut self) {
        self.menu = None;
        if let Some(thread) = &self.current().thread {
            self.request(Request::Compact, json!({"threadId":thread}));
        }
    }
    fn suggestions(&mut self, menu: Menu, token: Option<Range<usize>>, query: String) {
        let refining = self.menu == Some(Menu::Skills) && menu == Menu::Skills;
        self.menu = Some(menu);
        let suggest = &mut self.suggest;
        suggest.token = token;
        suggest.picked = 0;
        suggest.query = query;
        suggest.choices.clear();
        if refining {
            suggest.filter_skills();
            return;
        }
        suggest.version += 1;
        suggest.skill_request = None;
        suggest.skills.clear();
        suggest.loading = self.rpc.ready && menu != Menu::Commands;
        let version = suggest.version;
        match menu {
            Menu::Files if self.rpc.ready => {
                let query = if suggest.query.is_empty() {
                    "."
                } else {
                    &suggest.query
                };
                let params = json!({"query":query,"roots":[self.chats[self.active].project]});
                self.request(Request::Files(version), params);
            }
            Menu::Skills if self.rpc.ready => {
                suggest.skill_request = Some(version);
                self.request(
                    Request::Skills(version),
                    json!({"cwds":[self.current().project]}),
                );
            }
            Menu::Commands => {
                use Command::*;
                for command in [Attach, File, Skill, Model, Permissions, Compact, New] {
                    if matches!(command, Compact) && self.chats[self.active].thread.is_none() {
                        continue;
                    }
                    let (_, name, description) = command.info();
                    if name.contains(&suggest.query)
                        || description.to_lowercase().contains(&suggest.query)
                    {
                        suggest.choices.push(Choice::Command(command));
                    }
                }
                if suggest.choices.is_empty() {
                    self.menu = None;
                }
            }
            _ => (),
        }
    }
    pub fn input_changed(&mut self, tx: &mut Tx) {
        self.draft_edited(tx);
        tx.follow_edge();
        let edit = &self.current().draft.text;
        let prefix = &edit.text[..edit.focus];
        let after_pill = edit
            .pills()
            .take_while(|(r, _)| r.end <= edit.focus)
            .last()
            .map_or(0, |(r, _)| r.end);
        let part = prefix[after_pill..]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap();
        let part = if let Some(start) = part.rfind(['@', '$'])
            && part[..start].ends_with(|c: char| !c.is_ascii() || "([{".contains(c))
        {
            &part[start..]
        } else {
            part
        };
        let menu = match part.as_bytes().first() {
            Some(b'/') => Menu::Commands,
            Some(b'@') => Menu::Files,
            Some(b'$') => Menu::Skills,
            _ => {
                self.menu = None;
                return;
            }
        };
        self.suggestions(
            menu,
            Some(prefix.len() - part.len()..prefix.len()),
            part[1..].to_lowercase(),
        );
    }
    fn choose(&mut self, index: usize, tx: &mut Tx) {
        self.draft_edited(tx);
        tx.focus("prompt", false);
        let edit = &mut self.chats[self.active].draft.text;
        let token = self.suggest.token.take();
        let choice = self.suggest.choices[index].clone();
        self.menu = None;
        let command = match choice {
            Choice::Reference(reference, _) => {
                reference.insert(edit, token.unwrap());
                tx.follow_edge();
                return;
            }
            Choice::Command(command) => command,
        };
        if let Some(range) = &token {
            edit.set_selection(range.start, range.end);
        }
        if matches!(command, Command::File | Command::Skill) {
            let (trigger, menu) = if matches!(command, Command::File) {
                ("@", Menu::Files)
            } else {
                ("$", Menu::Skills)
            };
            edit.insert(trigger);
            let end = edit.focus;
            self.suggestions(menu, Some(end - 1..end), String::new());
            return;
        }
        if token.is_some() {
            edit.insert("");
        }
        match command {
            Command::Attach => self.attach(tx),
            Command::Model => self.show_models(tx),
            Command::Permissions => self.menu = Some(Menu::Permission),
            Command::Compact => self.compact(),
            Command::New => self.new_chat(tx),
            Command::File | Command::Skill => unreachable!(),
        }
    }
    fn input_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.current().draft.text.is_composing() {
            return false;
        }
        if matches!(self.menu, Some(Menu::Files | Menu::Commands | Menu::Skills)) {
            let n = self.suggest.choices.len();
            let i = self.suggest.picked;
            match event.key {
                Key::Escape => {
                    self.menu = None;
                    return true;
                }
                Key::Up | Key::Down if n > 0 => {
                    self.suggest.picked = if event.key == Key::Up {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    };
                    tx.scroll_key_to(format!("suggest-{}", self.suggest.picked), 0.5);
                    return true;
                }
                Key::Enter | Key::Tab if n > 0 && !event.mods.shift => {
                    self.choose(i, tx);
                    return true;
                }
                Key::Enter | Key::Tab if self.suggest.loading => return true,
                _ => (),
            }
        }
        if event.key != Key::Enter {
            return false;
        }
        let behavior = if event.mods.shift {
            Shortcut::Newline
        } else if event.mods.cmd {
            self.prefs.ctrl_enter
        } else {
            self.prefs.enter
        };
        if behavior == Shortcut::Newline {
            self.chats[self.active].draft.text.insert("\n");
            self.draft_edited(tx);
            self.menu = None;
        } else {
            self.submit(behavior == Shortcut::Steer, tx);
        }
        true
    }
}
fn controls(s: &State) -> El {
    let c = s.current();
    let permission = c
        .options
        .permission
        .map(|i| PERMISSIONS[i].0)
        .unwrap_or("默认权限");
    let name = crate::picker::caption(s);
    let mut bar = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(
            icon_button(&ic::PLUS, "添加附件或命令")
                .key("plus")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if s.menu == Some(Menu::Commands) {
                        s.menu = None;
                    } else {
                        s.suggestions(Menu::Commands, None, String::new());
                    }
                    tx.focus("prompt", false);
                }),
        )
        .child(
            button(permission)
                .key("permission")
                .gap(4.)
                .child(icon(&ic::CHEVRON_DOWN, 12.).color(muted()))
                .on_press(|s: &mut State| s.menu = Some(Menu::Permission)),
        )
        .child(el().grow(1.))
        .child(crate::tooltip::context(s).trigger())
        .child(
            button(name)
                .key("model")
                .shrink()
                .gap(5.)
                .child(icon(&ic::CHEVRON_DOWN, 13.).color(muted()))
                .on_press(State::show_models),
        );
    if c.busy() {
        if !c.draft.empty() {
            bar = bar
                .child(
                    icon_button(&ic::OUTLINE_STEER, "插队")
                        .key("steer")
                        .on_press(|s: &mut State, tx: &mut Tx| s.submit(true, tx)),
                )
                .child(
                    icon_button(&ic::ARROW_UP, "排队")
                        .key("queue")
                        .on_press(|s: &mut State, tx: &mut Tx| s.submit(false, tx)),
                );
        }
        bar = bar.child(
            icon_button(&ic::STOP, "中断")
                .key("stop")
                .radius(16.)
                .fill(Color::WHITE.alpha(0.18))
                .on_press(State::stop),
        );
    } else {
        bar = bar.child(
            icon_button(&ic::ARROW_UP, "发送")
                .key("send")
                .radius(16.)
                .fill(Color::WHITE.alpha(if c.draft.empty() { 0.12 } else { 0.32 }))
                .on_press(|s: &mut State, tx: &mut Tx| s.submit(false, tx)),
        );
    }
    bar
}
fn pending(s: &State) -> El {
    let c = s.current();
    let mut list = col()
        .w_full()
        .max_h(120.)
        .scroll(ScrollSpec::default())
        .gap(4.);
    for (i, msg) in c.queue.iter().enumerate() {
        let mut line = row()
            .w_full()
            .center_y()
            .gap(8.)
            .pl(10.)
            .pr(3.)
            .radius(10.)
            .fill(Color::WHITE.alpha(0.055))
            .hover_fill(Color::WHITE.alpha(0.09))
            .motion(rune::tok::motion::SNAPPY)
            .child(
                icon(
                    if msg.steer {
                        &ic::OUTLINE_STEER
                    } else {
                        &ic::BULLET_LIST
                    },
                    15.,
                )
                .color(if msg.steer { accent() } else { muted() })
                .help(if msg.steer { "插队" } else { "排队" }),
            )
            .child(
                label(msg.draft.summary(), 13., 470.)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
        if !msg.draft.files.is_empty() {
            line = line.child(
                label(format!("{} 个附件", msg.draft.files.len()), 12., 500.).color(muted()),
            );
        }
        if c.paused {
            line = line.child(button("继续").on_press(|s: &mut State| {
                s.chats[s.active].paused = false;
                s.advance(s.active);
            }));
        } else if !msg.steer && c.busy() {
            line = line.child(icon_button(&ic::OUTLINE_STEER, "现在插队").on_press(
                move |s: &mut State| {
                    let c = &mut s.chats[s.active];
                    let mut msg = c.queue.remove(i).unwrap();
                    msg.steer = true;
                    c.queue.push_front(msg);
                    s.advance(s.active);
                },
            ));
        }
        list = list.child(line.child(icon_button(&ic::CLOSE, "移出队列").on_press(
            move |s: &mut State| {
                s.chats[s.active].queue.remove(i);
            },
        )));
    }
    list
}
pub fn view(s: &State) -> El {
    let playing = s.stream.playing();
    let body = if s.stress {
        row()
            .w_full()
            .h(68.0)
            .px(18.0)
            .center_y()
            .gap(8.0)
            .child(label("Markdown", 15.0, 560.0).grow(1.0))
            .child(
                action(&ic::ARROW_UP, "顶部", false)
                    .key("first")
                    .on_press(|_: &mut State, tx: &mut Tx| tx.scroll_to_y("timeline", 0.0)),
            )
            .child(
                action(&ic::ARROW_DOWN_TO_LINE, "底部", false)
                    .key("last")
                    .on_press(|_: &mut State, tx: &mut Tx| tx.scroll_to_bottom_instant("timeline")),
            )
            .child(
                action(
                    if playing { &ic::STOP } else { &ic::WAVEFORM },
                    if playing {
                        "停止回放"
                    } else {
                        "流式回放"
                    },
                    true,
                )
                .key("stream")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if s.stream.playing() {
                        s.stream.stop();
                    } else {
                        s.stream.start(tx);
                    }
                }),
            )
    } else {
        let c = s.current();
        let mut body = col().w_full().px(12.).py(9.).gap(7.);
        if let Some((_, detail)) = c.approvals.front() {
            body = body
                .child(
                    col()
                        .w_full()
                        .max_h(130.)
                        .scroll(ScrollSpec::default())
                        .child(label(detail, 14., 520.).wrap_anywhere().selectable(true)),
                )
                .child(
                    row()
                        .gap(6.)
                        .child(button("允许此次操作").on_press(|s: &mut State| s.decide("accept")))
                        .child(button("拒绝").on_press(|s: &mut State| s.decide("decline"))),
                );
        }
        if let Some(issue) = &c.issue {
            body = body.child(issue.view(s));
        }
        if !c.queue.is_empty() {
            body = body.child(pending(s));
        }
        if !c.draft.files.is_empty() {
            body = body.child(attachments::strip(s));
        }
        let input = text_input(&c.draft.text, TextStyle::new(15., 470.).lh(24.))
            .key("prompt")
            .pill_style(references::style)
            .pill_copy_text(references::copy)
            .label("对话输入")
            .w_full()
            .wrap_anywhere()
            .animate_edit_layout()
            .color(Color::WHITE)
            .placeholder(
                if c.busy() {
                    "补充说明或排队发送…"
                } else {
                    "给 Codex 发送消息…"
                },
                muted(),
            )
            .on_edit(|s: &mut State| &mut s.chats[s.active].draft.text)
            .on_input_change(State::input_changed)
            .on_input_selection(|s: &mut State, _| {
                if matches!(s.menu, Some(Menu::Files | Menu::Skills | Menu::Commands))
                    && let Some(token) = &s.suggest.token
                    && s.current().draft.text.range() != (token.end, token.end)
                {
                    s.menu = None;
                }
            })
            .on_input_key(State::input_key)
            .on_input_paste(State::paste);
        body.child(auto_grow(input, 1, 7).min_h(43.).px(5.))
            .child(controls(s))
    };
    col()
        .key("composer")
        .w_full()
        .radius(20.)
        .continuous_corners()
        .fill(Color::BLACK.alpha(0.54))
        .child(body)
}
pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Permission => {
            let mut panel = popup("permission", Side::Top, Align::Start, 215.);
            for (i, (name, _, _)) in PERMISSIONS.iter().enumerate() {
                panel = panel.child(
                    action(&ic::SHIELD, name, s.current().options.permission == Some(i)).on_press(
                        move |s: &mut State| {
                            s.chats[s.active].options.permission = Some(i);
                            s.menu = None;
                        },
                    ),
                );
            }
            panel
        }
        _ => suggestions_view(s, m),
    }
}

fn suggestions_view(s: &State, menu: Menu) -> El {
    let choices = &s.suggest.choices;
    let mut panel = popup("composer", Side::Top, Align::Start, 480.).padding(7.);
    if choices.is_empty() {
        let hint = if !s.rpc.ready {
            "等待连接 Codex…"
        } else if s.suggest.loading {
            "正在查找…"
        } else if menu == Menu::Skills {
            "没有匹配的 Skill"
        } else {
            "没有匹配的文件"
        };
        return panel.child(label(hint, 13., 500.).color(muted()).padding(10.));
    }
    let rows = col().w_full().virtual_rows(
        choices.len(),
        37.,
        |_: &State, i| format!("suggest-{i}").into(),
        |s: &State, i| {
            let (symbol, name, description) = match &s.suggest.choices[i] {
                Choice::Command(command) => {
                    let (symbol, name, description) = command.info();
                    (symbol, format!("/{name}"), description)
                }
                Choice::Reference(reference, description) => {
                    let symbol = match reference.kind {
                        references::Kind::Skill => &ic::POST_SKILL,
                        references::Kind::Mention => &ic::FILE_DOCUMENT,
                    };
                    (symbol, reference.name.clone(), description.as_str())
                }
            };
            let picked = i == s.suggest.picked;
            let mut entry = row()
                .w_full()
                .h(35.)
                .center_y()
                .px(10.)
                .gap(10.)
                .radius(9.)
                .role("button")
                .label(&name)
                .hover_fill(Color::WHITE.alpha(0.09))
                .motion(rune::tok::motion::SNAPPY)
                .child(icon(symbol, 16.).color(muted()))
                .child(label(name, 14., 570.).max_w(199.).truncate())
                .child(
                    label(description, 13., 450.)
                        .color(muted())
                        .grow(1.)
                        .shrink()
                        .truncate(),
                )
                .on_press(move |s: &mut State, tx: &mut Tx| s.choose(i, tx));
            if picked {
                entry = entry
                    .fill(Color::WHITE.alpha(0.15))
                    .child(icon(&ic::ENTER, 14.).color(muted()));
            }
            col().w_full().h(37.).center_y().child(entry)
        },
    );
    panel = panel.child(
        col()
            .w_full()
            .h(37. * choices.len().min(7) as f32)
            .key("suggestions")
            .scroll(ScrollSpec::default())
            .child(rows),
    );
    panel
}

#[test]
fn completing_inline_tokens_respects_chinese_text_and_caret_moves() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.click("prompt");
    rt.paste("请看@文");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Files));
    let root = rt.state.current().project.clone();
    rt.state
        .suggest
        .files(std::iter::once(root.join("文 档.md")), &root);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    rt.paste("，调用$rev");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Skills));
    rt.state.suggest.choices.push(Choice::Reference(
        Reference {
            kind: references::Kind::Skill,
            name: "review".into(),
            path: "review/SKILL.md".into(),
        },
        String::new(),
    ));
    rt.key(Key::Tab.into());
    rt.frame(0.02);
    let draft = &rt.state.current().draft;
    assert_eq!(draft.text.text, "请看@文 档.md，调用$review");
    assert!(draft.files.is_empty());
    assert_eq!(draft.text.pills().count(), 2);
    rt.paste("@draft");
    rt.frame(0.02);
    rt.key(Key::Left.into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, None);
}
