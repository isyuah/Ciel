use crate::{State, attachments, chat::PERMISSIONS, preferences::Shortcut, rpc::Request, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextStyle, Tx, auto_grow, col, el, icon,
    row, text_input,
};
use rune_theme_opencode::icons as ic;
use serde_json::json;
use std::{ops::Range, path::PathBuf};

#[derive(Default)]
pub struct Suggest {
    pub version: u64,
    pub files: Vec<PathBuf>,
    pub picked: usize,
    token: Option<Range<usize>>,
    commands: Vec<usize>,
}
const COMMANDS: [(&str, &str); 6] = [
    ("attach", "添加附件"),
    ("file", "引用项目文件"),
    ("model", "选择模型"),
    ("permissions", "选择权限"),
    ("compact", "压缩上下文"),
    ("new", "新聊天"),
];
impl State {
    pub fn compact(&mut self) {
        self.menu = None;
        if let Some(thread) = &self.current().thread {
            self.request(Request::Compact, json!({"threadId":thread}));
        }
    }
    fn suggestions(&mut self, menu: Menu, token: Option<Range<usize>>, query: String) {
        self.menu = Some(menu);
        self.suggest.token = token;
        self.suggest.picked = 0;
        self.suggest.version += 1;
        self.suggest.files.clear();
        if menu == Menu::Files {
            if self.rpc.ready {
                self.request(
                    Request::Files(self.suggest.version),
                    json!({"query":if query.is_empty(){"."}else{&query},"roots":[self.current().project]}),
                );
            }
        } else {
            self.suggest.commands = COMMANDS
                .iter()
                .enumerate()
                .filter(|(i, (name, label))| {
                    (*i != 4 || self.current().thread.is_some())
                        && (name.contains(&query) || label.contains(&query))
                })
                .map(|(i, _)| i)
                .collect();
            if self.suggest.commands.is_empty() {
                self.menu = None;
            }
        }
    }
    pub fn input_changed(&mut self, tx: &mut Tx) {
        self.draft_edited(tx);
        tx.follow_edge();
        let edit = &self.current().draft.text;
        let prefix = &edit.text[..edit.focus];
        let part = prefix.rsplit(char::is_whitespace).next().unwrap();
        let menu = match part.as_bytes().first() {
            Some(b'/') => Menu::Commands,
            Some(b'@') => Menu::Files,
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
        let draft = &mut self.chats[self.active].draft;
        if let Some(range) = self.suggest.token.take() {
            draft.text.set_selection(range.start, range.end);
            draft.text.insert("");
        }
        tx.focus("prompt", false);
        if self.menu.take() == Some(Menu::Files) {
            draft.files.push(attachments::Attachment::File(
                self.suggest.files[index].clone(),
            ));
            self.save_draft(self.active);
            return;
        }
        match self.suggest.commands[index] {
            0 => self.attach(tx),
            1 => {
                draft.text.insert("@");
                self.input_changed(tx);
            }
            2 => self.show_models(tx),
            3 => self.menu = Some(Menu::Permission),
            4 => self.compact(),
            _ => self.new_chat(tx),
        }
    }
    fn input_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.current().draft.text.is_composing() {
            return false;
        }
        if matches!(self.menu, Some(Menu::Files | Menu::Commands)) {
            let n = if self.menu == Some(Menu::Files) {
                self.suggest.files.len()
            } else {
                self.suggest.commands.len()
            };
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
fn meter(s: &State) -> El {
    let usage = &s.current().usage;
    let full = usage["modelContextWindow"]
        .as_u64()
        .or(s.config.values["model_context_window"].as_u64());
    let limit = s.config.values["model_auto_compact_token_limit"].as_u64();
    let compact = s.prefs.compact_meter && limit.is_some();
    let max = if compact { limit } else { full }.unwrap_or(0);
    let last = &usage["last"];
    let used = last["totalTokens"].as_u64().unwrap_or_default();
    let cached = last["cachedInputTokens"].as_u64().unwrap_or_default();
    let input = last["inputTokens"].as_u64().unwrap_or_default();
    let output = last["outputTokens"].as_u64().unwrap_or_default();
    let mode = if compact {
        "压缩阈值"
    } else if s.prefs.compact_meter {
        "未设压缩阈值，按模型窗口"
    } else {
        "模型窗口"
    };
    let tip = if max == 0 {
        "等待模型返回上下文用量".into()
    } else {
        format!(
            "{mode}  {used} / {max} tokens  ·  {:.1}%\n缓存 {cached}   输入 {}   输出 {output}",
            used as f64 * 100. / max as f64,
            input.saturating_sub(cached)
        )
    };
    let mut bar = row()
        .h(28.)
        .center_y()
        .gap(2.)
        .help(tip)
        .help_side(Side::Top);
    for i in 0..16 {
        let at = (u128::from(max) * i / 16) as u64;
        let fill = if at >= used || max == 0 {
            Color::WHITE.alpha(0.21)
        } else if at < cached {
            Color::srgba(0x72dbceff)
        } else if at < input {
            accent()
        } else {
            Color::srgba(0xccafffff)
        };
        bar = bar.child(
            el().size(3., 10.)
                .radius(1.5)
                .fill(fill)
                .motion(rune::tok::motion::SNAPPY),
        );
    }
    bar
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
        .child(meter(s))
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
        if !c.queue.is_empty() {
            body = body.child(pending(s));
        }
        if !c.draft.files.is_empty() {
            body = body.child(attachments::strip(s));
        }
        let input = text_input(&c.draft.text, TextStyle::new(15., 470.).lh(24.))
            .key("prompt")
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
        .fill(Color::srgba(0x10131dc9))
        .border_gradient(1., Color::WHITE.alpha(0.2), Color::WHITE.alpha(0.09))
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
        _ => {
            let mut panel = popup("composer", Side::Top, Align::Start, 390.)
                .max_h(242.)
                .scroll(ScrollSpec::default());
            let names = if m == Menu::Commands {
                s.suggest
                    .commands
                    .iter()
                    .map(|&i| format!("/{}     {}", COMMANDS[i].0, COMMANDS[i].1))
                    .collect::<Vec<_>>()
            } else {
                s.suggest
                    .files
                    .iter()
                    .map(|p| {
                        p.strip_prefix(&s.current().project)
                            .unwrap_or(p)
                            .display()
                            .to_string()
                    })
                    .collect()
            };
            if names.is_empty() {
                panel = panel.child(label("输入文件名搜索项目…", 13., 520.).padding(10.));
            }
            for (i, name) in names.iter().enumerate() {
                panel = panel.child(
                    action(
                        if m == Menu::Files {
                            &ic::FILE_DOCUMENT
                        } else {
                            &ic::PROMPT
                        },
                        name,
                        i == s.suggest.picked,
                    )
                    .key(format!("suggest-{i}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.choose(i, tx)),
                );
            }
            panel
        }
    }
}
