use std::{borrow::Cow, time::Duration};

use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, memo, row, text};
use rune_kit::{Markdown, MarkdownStyle, markdown::StreamSourceKey};
use rune_theme_opencode::{icons as ic, kit};

use crate::{
    State,
    items::{Activity, Item, Kind, Row},
    ui,
};

const EXAMPLE: &str = "怎样让动态壁纸和长对话同时保持流畅？";
const ANSWER: &str = r#"## 壁纸在动，文字可以静止

把画面拆成独立的图层。视频帧更新时，已经排好版的 Markdown 可以继续复用。滚动时，只构建视口附近的消息。

| 图层 | 渲染方式 | 更新时机 |
|:---|:---|:---|
| 动态壁纸 | 静音循环播放 | 新视频帧到达 |
| 侧边栏 | 局部背景模糊 | 背景或布局变化 |
| 对话 | 虚拟列表 | 滚动或收到消息 |

~~~mermaid
flowchart LR
  A[视频解码] --> B[合成]
  C[可见消息] --> B
  B --> D[显示]
~~~"#;

pub const STRESS_ROWS: usize = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Stress,
    Chat(usize),
}
impl Page {
    fn message(self, state: &State, i: usize) -> (bool, Cow<'_, str>) {
        match self {
            Self::Chat(id) => {
                let item = &state.chats[id].history.items[i];
                (item.kind == Kind::User, Cow::Borrowed(&item.body))
            }
            Self::Stress => {
                if i == STRESS_ROWS - 1 {
                    return (false, ANSWER[..state.stream.end].into());
                }
                let body = match i % 6 {
                    0 => "怎样避免每次滚动时重新创建所有消息？",
                    1 => {
                        "### 只构建可见区域\n\n使用虚拟列表，对每行采用稳定的消息 ID。\n\n~~~rust\nlet visible = start..end;\n~~~"
                    }
                    2 => "切换壁纸以后，怎样让文字更清楚？",
                    3 => {
                        "在 **壁纸与外观** 中调高暗度。\n\n| 参数 | 作用 |\n| --- | --- |\n| 模糊 | 柔化细节 |\n| 暗度 | 降低亮度 |"
                    }
                    4 => EXAMPLE,
                    _ => ANSWER,
                };
                let body = if i == STRESS_ROWS - 2 { EXAMPLE } else { body };
                if i.is_multiple_of(2) {
                    (true, format!("**#{:05}**　{body}", i + 1).into())
                } else {
                    (false, body.into())
                }
            }
        }
    }
}

pub struct Replay {
    pub end: usize,
    next: f64,
    epoch: u64,
}

impl Default for Replay {
    fn default() -> Self {
        Self {
            end: ANSWER.len(),
            next: 0.0,
            epoch: 0,
        }
    }
}

impl Replay {
    pub fn start(&mut self, tx: &mut Tx) {
        self.epoch += 1;
        self.end = 0;
        self.next = 0.0;
        tx.scroll_to_bottom_instant("timeline");
        tx.request_poll();
    }

    pub fn playing(&self) -> bool {
        self.end < ANSWER.len()
    }

    pub fn stop(&mut self) {
        self.end = ANSWER.len();
    }

    pub fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.playing() {
            return false;
        }
        let advance = now >= self.next;
        if advance {
            let addition = &ANSWER[self.end..];
            self.end += addition
                .char_indices()
                .nth(3)
                .map_or(addition.len(), |(n, _)| n);
            self.next = now + 0.033;
        }
        tx.wake_after(Duration::from_secs_f64(self.next - now));
        advance
    }
}

fn render_message(page: Page, i: usize, s: &State, width: f32) -> El {
    let (user, body) = page.message(s, i);
    // Only deltas append to a stream. A completed item is an authoritative snapshot
    // and can replace earlier bytes, so it takes the normal Markdown path.
    let markdown = match page {
        Page::Chat(id) if s.chats[id].history.items[i].live() && !user => {
            Markdown::for_stream(StreamSourceKey::new(
                id as u64 + 1,
                (s.chats[id].history.generation << 32) | i as u64,
                body.len(),
            ))
        }
        Page::Stress if i + 1 == STRESS_ROWS && s.stream.playing() => {
            Markdown::for_stream(StreamSourceKey::new(0, s.stream.epoch, body.len()))
        }
        _ => Markdown::borrowed(),
    };
    let kit = kit(true);
    let style = MarkdownStyle::from_kit(kit)
        .body_font(TextStyle::new(15.0, 450.0).lh(25.0))
        .heading_font(2, TextStyle::new(20.0, 620.0).lh(30.0))
        .heading_font(3, TextStyle::new(17.0, 600.0).lh(26.0))
        .table_full_width(true)
        .table_header_fill(Color::WHITE.alpha(0.12))
        .table_header_text(Color::WHITE)
        .table_rules(Color::WHITE.alpha(0.16))
        .text(Color::WHITE)
        .muted(ui::muted())
        .inline_code_bg(Color::WHITE.alpha(0.14))
        .code_block(Color::BLACK.alpha(0.41), Color::WHITE.alpha(0.15))
        .diagram_surface(
            Color::srgba(0x48484869),
            Color::WHITE.alpha(0.16),
            Color::WHITE.alpha(0.14),
        )
        .diagram(
            Color::srgba(0x404040e5),
            Color::WHITE.alpha(0.52),
            ui::accent(),
        )
        .diagram_hover(ui::accent(), true)
        .code_block_radius(12.0);
    let native = s.prefs.generative == crate::preferences::Generative::Ciel;
    let item = markdown
        .code_frame(move |card, frame| {
            if native && !user && frame.language == Some("ui") && !frame.open {
                crate::parts::render(frame.source, width, card)
            } else {
                card
            }
        })
        .code_frame_key((user, native, width.to_bits()))
        .selectable(true)
        .wrap_anywhere(true)
        .on_link_tx(|s: &mut State, url, tx| {
            if (url.starts_with("https://") || url.starts_with("http://"))
                && let Err(e) = tx.open_url(url)
            {
                s.error = Some(e.to_string());
            }
        })
        .render_str(&style, &body);
    if user {
        let bubble = row().w_full().justify_end().child(
            col()
                .max_w(550.0)
                .shrink()
                .radius(18.0)
                .fill(Color::BLACK.alpha(0.34))
                .border_gradient(1.0, Color::WHITE.alpha(0.24), Color::WHITE.alpha(0.06))
                .px(17.0)
                .py(10.0)
                .child(item),
        );
        let mut message = col().w_full().py(12.).gap(4.).child(bubble);
        if let Page::Chat(_) = page {
            message = message.child(
                row()
                    .w_full()
                    .justify_end()
                    .child(crate::history_actions::message_actions(i)),
            );
        }
        return message;
    }
    let copy =
        ui::icon_button(&ic::COPY, "复制回答").on_press(move |s: &mut State, tx: &mut Tx| {
            tx.copy(page.message(s, i).1.into_owned());
        });
    col().w_full().py(10.0).gap(12.0).child(item).child(copy)
}

fn activity(kind: Activity) -> (&'static rune::Icon, &'static str) {
    match kind {
        Activity::Edit => (&ic::PENCIL_LINE, "编辑"),
        Activity::Read => (&ic::FILE_DOCUMENT, "读取"),
        Activity::Command => (&ic::TERMINAL, "命令"),
        Activity::Image => (&ic::OUTLINE_PHOTO, "图像"),
        Activity::Search => (&ic::MAGNIFYING_GLASS, "搜索"),
        Activity::Think => (&ic::OUTLINE_BRAIN, "思考"),
        Activity::Agent => (&ic::BRANCH, "协作"),
        Activity::Tool => (&ic::EXTENSIONS, "工具"),
        Activity::Compact => (&ic::COLLAPSE, "压缩上下文"),
    }
}

fn progress(kind: Activity, text: &str) -> El {
    row()
        .center_y()
        .shrink()
        .min_w(0.)
        .gap(8.)
        .child(rune::icon(activity(kind).0, 16.).color(ui::muted()))
        .child(ui::label(text, 14., 540.).shrink().truncate())
        .looping(rune::LoopSpec::opacity(1.85, 0., 0.64, 1.).fps(30.))
}

fn summary(items: &[Item]) -> (String, El) {
    let mut counts = std::collections::BTreeMap::new();
    for item in items {
        if let Kind::Work(kind) = item.kind {
            *counts.entry(kind).or_insert(0usize) += 1;
        }
    }
    let mut labels = Vec::with_capacity(counts.len());
    let mut line = row().center_y().gap(15.);
    for (kind, count) in counts {
        let (symbol, name) = activity(kind);
        let label = format!("{name} {count} 次");
        line = line.child(
            row()
                .h(27.)
                .center_y()
                .gap(5.)
                .help(label.clone())
                .help_delay(0.22)
                .child(rune::icon(symbol, 16.).color(ui::muted()))
                .child(ui::label(count.to_string(), 13., 540.).color(ui::muted())),
        );
        labels.push(label);
    }
    (labels.join("，"), line)
}
fn work(s: &State, id: usize, r: Row, width: f32) -> El {
    let h = &s.chats[id].history;
    match r {
        Row::Message(i) => {
            let message = memo(
                format!("message-{id}-{}-{i}", h.generation),
                (h.items[i].revision, width.to_bits(), s.prefs.generative),
                || render_message(Page::Chat(id), i, s, width),
            );
            let item = &h.items[i];
            if i + 1 == h.items.len()
                && item.kind == Kind::User
                && s.chats[id].turn.as_deref() == Some(item.turn())
            {
                return col().w_full().child(message).child(
                    row()
                        .h(33.)
                        .center_y()
                        .pl(27.)
                        .child(progress(Activity::Think, "正在思考…")),
                );
            }
            message
        }
        Row::End(_) => rune::el().h(1.).sticky_top(0.),
        Row::Group(i, _) | Row::Detail(i) => {
            let item = &h.items[i];
            let group = matches!(r, Row::Group(..));
            let open = if group {
                item.group_open
            } else {
                item.expanded
            };
            let (name, content) = if let Row::Group(_, end) = r {
                let steps = &h.items[i..end];
                let current = steps
                    .iter()
                    .rev()
                    .find(|step| step.live() && s.chats[id].turn.as_deref() == Some(step.turn()));
                if let Some(step) = current
                    && let Kind::Work(kind) = step.kind
                {
                    let title = step.activity_text();
                    (title.to_owned(), progress(kind, title))
                } else if end == h.items.len() && s.chats[id].turn.as_deref() == Some(item.turn()) {
                    let title = "正在思考…";
                    (title.into(), progress(Activity::Think, title))
                } else {
                    summary(steps)
                }
            } else {
                let title = item.activity_text();
                (
                    title.to_owned(),
                    ui::label(title, 13., 470.)
                        .color(Color::srgba(0xcacacaff))
                        .shrink()
                        .truncate(),
                )
            };
            let symbol = if open {
                &ic::CHEVRON_DOWN
            } else {
                &ic::CHEVRON_RIGHT
            };
            let color = if group {
                ui::muted()
            } else {
                Color::srgba(0xcacacaff)
            };
            let caption = row()
                .w_full()
                .h(33.)
                .center_y()
                .gap(7.)
                .pl(if group { 6. } else { 25. })
                .child(rune::icon(symbol, 14.).color(color))
                .child(content);
            let mut bar = rune::el()
                .w_full()
                .h(33.)
                .role("button")
                .label(name)
                .focusable(true)
                .hover_brightness(1.32)
                .motion(rune::tok::motion::SNAPPY)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let h = &mut s.chats[id].history;
                    tx.stop_scroll("timeline");
                    let anchor = r.key(h);
                    // Sticky positions include the parent's header. Read the last drawn frame
                    // before the virtual list drops its rows and clamps the old scroll offset.
                    tx.read_elements(move |_: &mut State, els, tx| {
                        let find = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key));
                        if let (Some(view), Some(header)) = (find("timeline"), find(&anchor)) {
                            let inset = if group { 0. } else { 33. };
                            let offset = header.rect[1] - view.rect[1];
                            // A pinned collapse rebases the viewport. An exiting output would
                            // otherwise fade over the next row at the new scroll position.
                            if open && header.stuck > 0. {
                                tx.instant();
                            }
                            tx.scroll_key_to(anchor, offset.max(inset));
                        }
                    });
                    if group {
                        h.items[i].group_open = !open;
                    } else {
                        h.items[i].expanded = !open;
                    }
                    h.layout();
                });
            if !group || open {
                bar = bar.sticky_top(0.);
            }
            bar.child(caption)
        }
        Row::Output(i) => {
            let item = &h.items[i];
            let body = if item.body.is_empty() {
                if item.live() {
                    "进行中…"
                } else {
                    "无输出"
                }
            } else {
                &item.body
            };
            ui::appear(
                col()
                    .w_full()
                    .key(format!("detail-{i}"))
                    .sticky_top_showing(0.)
                    .pl(46.)
                    .pr(8.)
                    .py(6.)
                    .child(
                        text(body.to_owned())
                            .font(TextStyle::new(13., 450.).lh(21.).mono())
                            .color(ui::muted())
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            )
        }
    }
}
pub fn view(s: &State, width: f32) -> El {
    let h = &s.current().history;
    let id = s.active;
    let rows = if s.stress {
        col()
            .key("stress-rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                STRESS_ROWS,
                180.,
                |_: &State, i| format!("stress-{i}").into(),
                |s: &State, i| {
                    memo(
                        format!("stress-msg-{i}"),
                        if i + 1 == STRESS_ROWS {
                            s.stream.end as u64
                        } else {
                            0
                        },
                        || render_message(Page::Stress, i, s, 788.),
                    )
                },
            )
            .virtual_rows_version(STRESS_ROWS)
    } else if h.rows.is_empty() {
        let c = s.current();
        let title = if c.loading {
            "正在加载对话…"
        } else if c.busy() {
            "正在思考…"
        } else if c.failed && c.issue.is_none() {
            "加载失败"
        } else {
            "今天想做点什么？"
        };
        let mut welcome = col()
            .grow(1.)
            .center()
            .gap(15.)
            .child(ui::brand(s, 72.))
            .child(ui::label(title, 26., 580.));
        if c.failed && c.issue.is_none() && c.thread.is_some() {
            welcome = welcome.child(ui::button("重新加载").on_press(State::earlier));
        }
        return welcome;
    } else {
        col()
            .key(format!("rows-{id}"))
            .w_full()
            .whole_rows()
            .growth(GrowthSpec::default())
            .virtual_rows(
                h.rows.len(),
                110.,
                move |s: &State, i| {
                    let h = &s.chats[id].history;
                    h.rows[i].key(h).into()
                },
                move |s: &State, i| work(s, id, s.chats[id].history.rows[i], width),
            )
            .on_visible_rows(move |s: &mut State, range| crate::rail::Rail::observe(s, id, range))
            .virtual_rows_version(h.layout_version)
            .virtual_sticky_header_levels(h.headers.iter().copied())
    };
    col()
        .key("timeline")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec { stick_bottom: true })
        .clip_fade(0., 3., 0., 12.)
        .child(rows)
}
pub fn demo(s: &mut State) {
    use serde_json::json;
    let c = &mut s.chats[0];
    c.preview = EXAMPLE.into();
    c.thread = Some("preview".into());
    c.read = true;
    c.branch = "main".into();
    c.usage = json!({"modelContextWindow":272000,"last":{"totalTokens":86400,"inputTokens":80000,"cachedInputTokens":52000,"outputTokens":6400}});
    for data in [
        json!({"id":"1","type":"userMessage","content":[{"type":"text","text":EXAMPLE}]}),
        json!({"id":"2","type":"reasoning","summary":["检查视频播放时的重排范围。"]}),
        json!({"id":"3","type":"commandExecution","command":"cargo test --release","aggregatedOutput":"test result: ok"}),
        json!({"id":"4","type":"agentMessage","text":ANSWER}),
    ] {
        c.history
            .snapshot(Item::parse("demo", &data, false).unwrap());
    }
}

pub fn parts_demo(s: &mut State) {
    demo(s);
    let c = &mut s.chats[0];
    c.history.items[3].body = String::from(
        r#"### 壁纸与会话的合成

~~~mermaid
flowchart LR
  A[视频解码] --> B[合成]
  C[可见消息] --> B
  B --> D[显示]
~~~

~~~ui
row
  screen 播放设置
    toggle {on} 静音播放
    toggle {on} 循环播放
    button {primary} 应用
  arrow
  box 窗口状态
    item {done} 播放中 · 30 fps
    kv 背景暗度: 43%
    kv 侧栏磨砂: 23 px
~~~"#,
    );
}

pub fn progress_demo(s: &mut State) {
    demo(s);
    let c = &mut s.chats[0];
    c.turn = Some("demo".into());
    c.history.items.pop();
    c.history.prepend(Vec::new());
    let data = serde_json::json!({"type":"reasoning","id":"5"});
    c.history
        .snapshot(Item::parse("demo", &data, true).unwrap());
    c.history.progress(
        "demo",
        "5",
        &serde_json::json!({"summaryIndex":0,"delta":"**Designing image fallback**"}),
    );
}

pub fn sticky_demo(s: &mut State) {
    demo(s);
    let history = &mut s.chats[0].history;
    history.items[1].group_open = true;
    history.items[2].expanded = true;
    history.items[2].body = (1..=100)
        .map(|i| format!("test timeline::virtual_rows_{i} ... ok"))
        .collect::<Vec<_>>()
        .join("\n");
    let answer = history.items.pop().unwrap();
    for data in [
        serde_json::json!({"id":"5","type":"fileChange","changes":[{"path":"src/main.rs","diff":"+mod timeline;"}]}),
        serde_json::json!({"id":"6","type":"commandExecution","command":"cat Cargo.toml","commandActions":[{"type":"read"}]}),
        serde_json::json!({"id":"7","type":"imageView","path":"assets/ciel.png"}),
    ] {
        history
            .items
            .push(Item::parse("demo", &data, false).unwrap());
    }
    history.items.push(answer);
    history.prepend(Vec::new());
}

pub fn navigation_demo(s: &mut State) {
    use serde_json::json;
    demo(s);
    let project = s.current().project.clone();
    let h = &mut s.chats[0].history;
    let mut earlier = Vec::new();
    for i in 1..=80 {
        let turn = format!("nav-{i}");
        for v in [
            json!({"id":"user","type":"userMessage","content":[{"type":"text","text":format!("第 {i} 次调整，如何减少 Markdown 重排？")}]}),
            json!({"id":"reply","type":"agentMessage","text":"增量构建可见范围内的内容，并复用已经测量的行高。"}),
        ] {
            earlier.push(Item::parse(&turn, &v, false).unwrap());
        }
    }
    h.prepend(earlier);
    for (i, title) in [
        "整理工作区的字体回退",
        "检查视频解码性能",
        "添加快捷键",
        "调试 Mermaid 渲染",
    ]
    .iter()
    .enumerate()
    {
        let mut chat = crate::chat::Chat::new(project.clone(), false);
        chat.name = title.to_string();
        chat.thread = Some(format!("example-{i}"));
        chat.read = true;
        chat.preview = "我想在 Windows 上测试不同的缩放比例，并检查界面里的中文是否对齐。".into();
        if i == 1 {
            chat.draft.text.insert("把测试结果整理成表格");
        }
        s.chats.push(chat);
    }
}
