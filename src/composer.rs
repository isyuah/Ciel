use crate::Menu;
mod context;
mod editing;
mod files;
mod suggestions;

pub use files::drop_target;
pub use suggestions::{Request, disconnect, failed, notify, ready, response};

use crate::references::{self, Reference};
use crate::{State, attachments, preferences::Shortcut, rpc::Request as Rpc, ui::*};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextStyle, Tx, auto_grow, col, el, icon, row,
};
use rune_theme_opencode::icons as ic;
use serde_json::json;
use std::ops::Range;

#[derive(Default)]
pub struct Suggest {
    pub(crate) queue_target: Option<u64>,
    drop_hover: Option<bool>,
    picked: usize,
    token: Option<Range<usize>>,
    query: String,
    choices: Vec<Choice>,
    search: suggestions::Search,
    recall: Option<editing::Recall>,
    pending: Option<context::Pending>,
    serial: u64,
}

impl Suggest {
    fn next_id(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let changed = suggestions::poll(s);
    context::poll(s, tx) || changed
}

#[derive(Clone)]
enum Choice {
    Command(Command),
    Reference(Reference, String),
    Folder(Reference, String),
    Diff,
    Clipboard,
    Thread(usize),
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
    Plan,
    Review,
    Diff,
    Fork,
    Rename,
    Undo,
    Status,
    Mcp,
    Export,
    Clear,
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
            Self::Plan => (&ic::OUTLINE_BRAIN, "plan", "切换规划模式"),
            Self::Review => (&ic::REVIEW, "review", "启动代码审查"),
            Self::Diff => (&ic::OUTLINE_LIST_CHANGELOG, "diff", "查看 Git 变更"),
            Self::Fork => (&ic::BRANCH, "fork", "从当前进度创建分支"),
            Self::Rename => (&ic::PENCIL_LINE, "rename", "重命名会话"),
            Self::Undo => (&ic::RESET, "undo", "回退上一轮"),
            Self::Status => (&ic::STATUS, "status", "账号、配额与会话信息"),
            Self::Mcp => (&ic::EXTENSIONS, "mcp", "查看 MCP 服务状态"),
            Self::Export => (&ic::DOWNLOAD, "export", "导出会话为 Markdown"),
            Self::Clear => (&ic::NEW_SESSION, "clear", "在当前项目新建空白会话"),
            Self::New => (&ic::NEW_SESSION, "new", "新聊天"),
        }
    }
}
impl State {
    pub fn compact(&mut self) {
        self.menu = None;
        let id = self.active;
        let Some(thread) = self.chats[id].thread.clone() else {
            self.toast("当前会话还没有可压缩的上下文");
            return;
        };
        if self.chats[id].compacting {
            self.toast("正在压缩上下文，请稍候");
            return;
        }
        if self.chats[id].busy() || self.chats[id].waiting() || self.chats[id].status == "active" {
            self.toast("请等当前回复完成后再压缩上下文");
            return;
        }
        self.chats[id].compacting = true;
        if self.chats[id].resumed {
            self.start_compact(id);
        } else {
            self.request(
                Rpc::BeforeCompact(id),
                json!({"threadId": thread, "excludeTurns": true}),
            );
        }
    }
    pub fn start_compact(&mut self, id: usize) {
        if let Some(thread) = &self.chats[id].thread {
            self.request(Rpc::Compact(id), json!({"threadId": thread}));
        }
    }
    pub fn input_changed(&mut self, tx: &mut Tx) {
        self.suggest.recall = None;
        if self.current().draft.text.text.is_empty() {
            self.chats[self.active].prompt_height = None;
        }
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
        self.suggest.recall = None;
        let token = self.suggest.token.take();
        let choice = self.suggest.choices[index].clone();
        self.menu = None;
        suggestions::stop(self);
        let edit = &mut self.chats[self.active].draft.text;
        let command = match choice {
            Choice::Diff | Choice::Thread(_) | Choice::Clipboard => {
                context::begin(self, choice, token.unwrap(), tx);
                return;
            }
            Choice::Reference(reference, _) | Choice::Folder(reference, _) => {
                let (a, b) = edit.range();
                reference.insert(edit, token.unwrap_or(a..b));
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
            Command::Permissions => crate::controls::open(self),
            Command::Compact => self.compact(),
            Command::New => self.new_chat(tx),
            Command::Plan => self.toggle_plan(tx),
            Command::Review => self.open_review(),
            Command::Diff => self.open_git(self.active),
            Command::Fork | Command::Undo => {
                if let Some(&last) = self.current().history.prompts.last() {
                    if matches!(command, Command::Fork) {
                        self.change_history(last, true);
                    } else {
                        self.confirm_revert(last);
                    }
                } else {
                    self.toast("当前会话还没有可操作的轮次");
                }
            }
            Command::Rename => self.start_rename(tx),
            Command::Status => self.open_account(),
            Command::Mcp => self.open_hub(),
            Command::Export => crate::sidebar::export(self, self.active, tx),
            Command::Clear => self.new_in(self.current().project.clone(), self.current().loose, tx),
            Command::File | Command::Skill => unreachable!(),
        }
    }
    pub fn reset_prompt_context(&mut self, tx: &mut Tx) {
        self.menu = None;
        self.suggest.recall = None;
        self.suggest.pending = None;
        focus_prompt(self, tx);
    }
    fn submit_prompt(&mut self, mode: crate::chat::SendMode, tx: &mut Tx) {
        if self.suggest.pending.is_some() {
            self.toast("引用仍在加载，可先取消引用");
            return;
        }
        self.suggest.recall = None;
        self.submit(mode, tx);
    }
    fn input_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.current().draft.text.is_composing() {
            return false;
        }
        if event.key == Key::Tab && event.mods.shift {
            self.toggle_plan(tx);
            return true;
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
                Key::Enter | Key::Tab if !event.mods.shift => return true,
                Key::Up | Key::Down => return false,
                _ => (),
            }
        }
        if event.key != Key::Enter {
            return editing::recall(self, event, tx);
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
            self.submit_prompt(
                if behavior == Shortcut::Steer {
                    crate::chat::SendMode::Steer
                } else {
                    crate::chat::SendMode::Queue
                },
                tx,
            );
        }
        true
    }
}
fn meter(s: &State) -> El {
    let context = crate::tooltip::context(s);
    let bar = context.trigger();
    let (Some(percent), Some(ratio)) = (context.percent(), context.warning_ratio()) else {
        return bar;
    };
    let ink = if ratio >= 0.95 {
        Color::srgba(0xff968aff)
    } else if ratio >= 0.8 {
        Color::srgba(0xffcc7aff)
    } else {
        muted()
    };
    bar.child(
        label(format!("{percent:.0}%"), 11.5, 590.)
            .ml(3.)
            .color(ink),
    )
}

fn send_button(key: &'static str, title: &'static str, active: bool) -> El {
    let button = el()
        .key(key)
        .size(32., 32.)
        .radius(16.)
        .center()
        .role("button")
        .label(title)
        .help(title)
        .motion(rune::tok::motion::SNAPPY);
    if active {
        button
            .fill(Color::WHITE)
            .press_scale(0.92)
            .focusable(true)
            .child(icon(&ic::ARROW_UP, 18.).color(Color::BLACK))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.submit_prompt(crate::chat::SendMode::Queue, tx)
            })
    } else {
        button
            .fill(Color::WHITE.alpha(0.12))
            .child(icon(&ic::ARROW_UP, 18.).color(Color::WHITE.alpha(0.48)))
    }
}

pub fn focus_prompt(s: &mut State, tx: &mut Tx) {
    if !s.settings
        && s.viewer.is_none()
        && !s.current().draft.text.is_composing()
        && !crate::requests::composing(s)
        && !s.picker.query.is_composing()
    {
        tx.focus("prompt", false);
    }
}

fn controls(s: &State) -> El {
    let c = s.current();
    let active = !c.draft.empty() && !c.archived && !c.deleted && s.suggest.pending.is_none();
    let mut bar = row()
        .key("composer-controls")
        .on_press(focus_prompt)
        .on_press_within(focus_prompt)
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
        .child(crate::controls::trigger(s))
        .child(crate::plan::toggle(s).focusable(true))
        .child(el().key("controls-space").h(32.).grow(1.))
        .child(meter(s))
        .child(crate::picker::trigger(s));
    let editing = c.editing.is_some();
    if editing {
        bar = bar.child(
            icon_button(&ic::CLOSE, "取消编辑")
                .key("cancel-edit")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.finish_edit(crate::queue::EditAction::Cancel, tx)
                }),
        );
    }
    if active && c.busy() && !c.queue_state.stopping() && !c.queue_state.paused() {
        bar = bar.child(
            icon_button(
                &ic::OUTLINE_STEER,
                if editing { "保存并插队" } else { "插队" },
            )
            .key(if editing { "steer-edit" } else { "steer" })
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.submit_prompt(crate::chat::SendMode::Steer, tx)
            }),
        );
    }
    if editing {
        let mut save = el()
            .key("save-edit")
            .role("button")
            .label("保存消息")
            .help("保存消息")
            .size(32., 32.)
            .center()
            .radius(16.)
            .fill(Color::WHITE.alpha(if active { 1. } else { 0.12 }))
            .child(icon(&ic::CHECK, 17.).color(if active { Color::BLACK } else { muted() }));
        if active {
            save = save.focusable(true).on_press(|s: &mut State, tx: &mut Tx| {
                s.submit_prompt(crate::chat::SendMode::Queue, tx)
            });
        }
        bar = bar.child(save);
    } else if c.busy() || !c.queue.is_empty() {
        if !c.draft.empty() {
            bar = bar.child(send_button("queue", "排队", active));
        }
    } else {
        bar = bar.child(send_button("send", "发送", active));
    }
    if c.busy() {
        bar = bar.child(
            icon_button(&ic::STOP, "中断")
                .key("stop")
                .radius(16.)
                .fill(Color::WHITE.alpha(0.18))
                .on_press(State::stop),
        );
    }
    bar.cursor(rune::Cursor::Default)
}
fn resize_handle(id: usize, limit: f32) -> El {
    el().key("prompt-resize")
        .pin(Some(18.), Some(0.), Some(18.), None)
        .h(9.)
        .cursor(rune::Cursor::ResizeRow)
        .on_double_press(move |s: &mut State| s.chats[id].prompt_height = None)
        .on_drag(move |s: &mut State, d, _| {
            let chat = &mut s.chats[id];
            if d.phase == rune::Phase::Down {
                d.data = chat.measured_prompt;
            }
            if !d.escaped && !d.cancelled && d.dy.abs() >= 1. {
                let h = (d.data - d.dy).clamp(43., limit);
                chat.prompt_height = (h > 43.).then_some(h);
            }
        })
}
fn quotes(s: &State) -> El {
    let mut list = col()
        .w_full()
        .gap(6.)
        .max_h(124.)
        .scroll(ScrollSpec::default());
    for (i, quote) in s.current().draft.quotes.iter().enumerate() {
        let card = row()
            .key(format!("quote-{i}"))
            .w_full()
            .center_y()
            .gap(8.)
            .radius(10.)
            .px(9.)
            .py(6.)
            .fill(Color::WHITE.alpha(0.055))
            .border(1., Color::WHITE.alpha(0.08))
            .child(el().size(3., 31.).radius(2.).fill(accent()))
            .child(icon(&ic::OUTLINE_QUOTE, 15.).color(muted()))
            .child(
                label(quote, 12.5, 470.)
                    .grow(1.)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(2)
                    .help(quote.clone()),
            )
            .child(
                icon_button(&ic::CLOSE_SMALL, "移除引用")
                    .size(24., 24.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.chats[s.active].draft.quotes.remove(i);
                        s.save_draft(s.active);
                        focus_prompt(s, tx);
                    }),
            );
        list = list.child(card);
    }
    list
}
pub fn view(s: &State, height: f32, scale: f32) -> El {
    let limit = (height * 0.48).max(43.);
    let id = s.active;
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
        let mut body = col()
            .w_full()
            .px(12.)
            .py(9.)
            .gap(7.)
            .cursor(rune::Cursor::Text)
            .on_press(focus_prompt);
        if c.compacting {
            let (bg, stroke, ink) = Tone::Accent.colors();
            body = body.child(
                row()
                    .key("compacting-banner")
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .px(10.)
                    .py(7.)
                    .radius(10.)
                    .fill(bg)
                    .border(0.8, stroke)
                    .child(
                        icon(&SPINNER, 14.)
                            .color(ink)
                            .looping(rune::LoopSpec::rotation(0.9)),
                    )
                    .child(badge("压缩上下文", Tone::Accent).h(20.).px(7.))
                    .child(
                        label("正在整理历史对话，完成后可继续输入", 12.5, 500.)
                            .color(ink)
                            .grow(1.)
                            .shrink()
                            .wrap_anywhere(),
                    ),
            );
        }
        if c.history_edit.is_some() {
            let (bg, stroke, ink) = Tone::Warning.colors();
            body = body.child(
                row()
                    .key("history-edit")
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .px(10.)
                    .py(6.)
                    .radius(10.)
                    .fill(bg)
                    .border(0.8, stroke)
                    .child(icon(&ic::PENCIL_LINE, 15.).color(ink))
                    .child(badge("编辑历史", Tone::Warning).h(20.).px(7.))
                    .child(
                        label("发送后将从此轮重新生成", 12.5, 520.)
                            .color(ink)
                            .grow(1.)
                            .shrink()
                            .wrap_anywhere(),
                    )
                    .child(
                        ghost("取消编辑")
                            .h(26.)
                            .px(8.)
                            .key("cancel-history-edit")
                            .child(keycap("Esc"))
                            .on_press(State::cancel_history_edit),
                    ),
            );
        }
        if c.options.plan {
            body = body.child(crate::plan::banner());
        }
        if let Some(pending) = &s.suggest.pending {
            body = body.child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        label(format!("正在引用{}…", pending.title), 13., 510.)
                            .truncate()
                            .grow(1.)
                            .shrink(),
                    )
                    .child(
                        button("取消引用")
                            .focusable(true)
                            .on_press(|s: &mut State| s.suggest.pending = None),
                    ),
            );
        }
        if let Some(issue) = &c.issue {
            body = body.child(issue.view(s));
        }
        if !c.draft.quotes.is_empty() {
            body = body.child(quotes(s));
        }
        if !c.draft.files.is_empty() {
            body = body.child(attachments::strip(s, scale));
        }
        let input = crate::ui::editor(&c.draft.text, TextStyle::new(15., 470.).lh(24.))
            .key("prompt")
            .pill_style(references::style)
            .pill_copy_text(references::copy)
            .on_pill_press(editing::expand)
            .on_pill_secondary(editing::remove)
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
                    suggestions::stop(s);
                }
            })
            .on_input_key(State::input_key)
            .on_input_paste(State::paste_prompt);
        let mut area = auto_grow(input, 1, 7)
            .key("prompt-area")
            .min_h(43.)
            .px(5.)
            .cursor(rune::Cursor::Text)
            .on_press(focus_prompt);
        if let Some(h) = c.prompt_height {
            let h = h.min(limit);
            area = area.min_h(h).max_h(h);
        }
        body.child(area.on_layout_tx(move |s: &mut State, [_, _, _, h], tx| {
            s.chats[id].measured_prompt = h;
            tx.live_only();
        }))
        .child(controls(s))
    };
    let card = composer_surface().key("composer").child(body);
    let mut stack = col().w_full().gap(8.).key("composer-stack");
    if !s.stress {
        stack = stack.children(crate::plan::tracker(s));
        if !s.current().queue.is_empty() {
            stack = stack.child(crate::queue::view(s));
        }
        if crate::requests::visible(s) {
            stack = stack.child(inline_panel().padding(12.).child(crate::requests::view(s)));
        }
    }
    stack.child(card.children((!s.stress).then(|| resize_handle(id, limit))))
}

pub fn menu(s: &State, m: Menu) -> El {
    match m {
        Menu::Permission => crate::controls::menu(s),
        _ => suggestions_view(s, m),
    }
}

fn suggestions_view(s: &State, menu: Menu) -> El {
    let choices = &s.suggest.choices;
    let mut panel = popup("composer", Side::Top, Align::Start, 480.).padding(7.);
    if let Some(hint) = suggestions::hint(s, menu) {
        panel = panel.child(
            label(hint, 13., 500.)
                .color(muted())
                .padding(8.)
                .wrap_anywhere(),
        );
    }
    if choices.is_empty() {
        return panel;
    }
    let rows = col().w_full().virtual_rows(
        choices.len(),
        37.,
        |_: &State, i| format!("suggest-{i}").into(),
        |s: &State, i| {
            let thread;
            let (symbol, name, description) = match &s.suggest.choices[i] {
                Choice::Folder(reference, path) => {
                    (&ic::FOLDER, reference.name.clone(), path.as_str())
                }
                Choice::Clipboard => (&ic::COPY, "@clipboard".into(), "剪贴板文本"),
                Choice::Diff => (&ic::BRANCH, "@diff".into(), "当前 Git 变更"),
                Choice::Thread(id) => {
                    let c = &s.chats[*id];
                    thread = format!("最近 8 轮 · {}", c.project.display());
                    (&ic::SPEECH_BUBBLE, c.title(), thread.as_str())
                }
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
                .help(format!("{name}  {description}"))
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
    rt.state.suggest.choices = vec![Choice::Reference(
        Reference::file(&root.join("文 档.md")),
        String::new(),
    )];
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    rt.paste("，调用$rev");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Skills));
    rt.state.suggest.choices = vec![Choice::Reference(
        Reference {
            kind: references::Kind::Skill,
            name: "review".into(),
            path: "review/SKILL.md".into(),
        },
        String::new(),
    )];
    rt.state.suggest.picked = 0;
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

#[test]
fn prompt_resize_tracks_top_edge_and_resets_after_send() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    let (x, y) = rt.find("prompt-resize").unwrap();
    let old = rt.state.current().measured_prompt;
    rt.pointer_down(x, y);
    rt.pointer_move(x, y - 100.);
    rt.pointer_up(x, y - 100.);
    rt.frame(0.2);
    assert!(rt.state.current().prompt_height.unwrap() > old + 80.);
    rt.state.chats[0].turn = Some("running".into());
    rt.state.chats[0].draft.text.insert("test");
    rt.state
        .submit(crate::chat::SendMode::Queue, &mut Tx::default());
    assert!(rt.state.current().prompt_height.is_none());
}
#[test]
fn blank_space_and_picker_actions_return_focus_to_the_prompt() {
    let mut rt = crate::app().headless_runtime((1170., 840.), rune::Env::new(true, 1.));
    crate::picker::demo(&mut rt.state);
    rt.state.menu = None;
    rt.state.chats[0].prompt_height = Some(110.);
    rt.frame(0.);
    rt.click("search-threads");
    let (x, y) = rt.find("prompt-area").unwrap();
    rt.pointer_down(x, y + 38.);
    rt.pointer_up(x, y + 38.);
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.click("search-threads");
    rt.click("controls-space");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.click("permission");
    rt.click("access-read-only");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.key(Key::Escape.into());
    rt.click("model");
    rt.click("model-gpt-6.2");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    assert_eq!(rt.state.current().options.model.as_deref(), Some("gpt-6.2"));
}
