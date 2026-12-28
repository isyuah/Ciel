use std::{borrow::Cow, time::Duration};

use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, memo, row, text};
use rune_kit::{Markdown, MarkdownStyle, markdown::StreamSourceKey};
use rune_theme_opencode::{icons as ic, kit};

use crate::{
    State,
    items::{Item, Kind, Row},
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
        Page::Chat(id) if s.chats[id].history.items[i].live && !user => {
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
        .code_block(ui::navy(0.66), Color::WHITE.alpha(0.15))
        .diagram_surface(
            Color::srgba(0x122841ac),
            Color::WHITE.alpha(0.16),
            Color::srgba(0x405f7d80),
        )
        .diagram(
            Color::srgba(0x274c69ff),
            Color::srgba(0x80b0d0ff),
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
        return row().w_full().py(12.0).justify_end().child(
            col()
                .max_w(550.0)
                .shrink()
                .radius(18.0)
                .fill(Color::srgba(0x192944b8))
                .border_gradient(1.0, Color::WHITE.alpha(0.24), Color::WHITE.alpha(0.06))
                .px(17.0)
                .py(10.0)
                .child(item),
        );
    }
    let copy =
        ui::icon_button(&ic::COPY, "复制回答").on_press(move |s: &mut State, tx: &mut Tx| {
            tx.copy(page.message(s, i).1.into_owned());
        });
    col().w_full().py(10.0).gap(12.0).child(item).child(copy)
}

fn work(s: &State, id: usize, r: Row, width: f32) -> El {
    let h = &s.chats[id].history;
    match r {
        Row::Message(i) => memo(
            format!("message-{id}-{}-{i}", h.generation),
            (h.items[i].revision, width.to_bits(), s.prefs.generative),
            || render_message(Page::Chat(id), i, s, width),
        ),
        Row::End(_) => rune::el().h(1.).sticky_top(0.),
        Row::Group(i, _) | Row::Detail(i) => {
            let item = &h.items[i];
            let group = matches!(r, Row::Group(..));
            let (name, open) = if let Row::Group(_, end) = r {
                (format!("{} 步思考与工具调用", end - i), item.group_open)
            } else {
                (item.title.clone(), item.expanded)
            };
            let symbol = if open {
                &ic::CHEVRON_DOWN
            } else {
                &ic::CHEVRON_RIGHT
            };
            let mut bar = ui::action(symbol, &name, false)
                .w_full()
                .h(33.)
                .pl(if group { 9. } else { 28. })
                .on_press(move |s: &mut State| {
                    let h = &mut s.chats[id].history;
                    if group {
                        h.items[i].group_open = !open;
                    } else {
                        h.items[i].expanded = !open;
                    }
                    h.layout();
                });
            if !group || open {
                bar = bar.sticky_top(0.).fill(if group {
                    ui::navy(1.)
                } else {
                    Color::srgba(0x12243bff)
                });
            }
            bar
        }
        Row::Output(i) => {
            let item = &h.items[i];
            let body = if item.body.is_empty() {
                if item.live {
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
                    .px(22.)
                    .py(14.)
                    .radius(10.)
                    .fill(ui::navy(0.46))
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
        } else if c.failed {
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
        if c.failed && c.thread.is_some() {
            welcome = welcome.child(ui::button("重新加载").on_press(State::earlier));
        }
        return welcome;
    } else {
        col()
            .key(format!("rows-{id}"))
            .w_full()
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
pub fn rail(s: &State) -> El {
    let id = s.active;
    let count = s.current().history.prompts.len();
    col()
        .pin(Some(4.), Some(56.), None, Some(136.))
        .w(24.)
        .center()
        .child(
            col()
                .w(22.)
                .max_h(320.)
                .shrink()
                .scroll(ScrollSpec::default())
                .child(col().key(format!("rail-{id}")).w_full().virtual_rows(
                    count,
                    13.,
                    move |_: &State, i| format!("mark-{id}-{i}").into(),
                    move |s: &State, i| {
                        let h = &s.chats[id].history;
                        let index = h.prompts[i];
                        let key = Row::Message(index).key(h);
                        rune::el()
                            .size(22., 13.)
                            .center()
                            .radius(5.)
                            .hover_fill(Color::WHITE.alpha(0.23))
                            .motion(rune::tok::motion::SNAPPY)
                            .help(h.items[index].body.chars().take(320).collect::<String>())
                            .help_side(rune::Side::Right)
                            .child(
                                rune::el()
                                    .size(9., 2.5)
                                    .radius(1.)
                                    .fill(Color::WHITE.alpha(0.6)),
                            )
                            .on_press(move |_: &mut State, tx: &mut Tx| {
                                tx.scroll_key_to(key.clone(), 0.)
                            })
                    },
                )),
        )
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

pub fn sticky_demo(s: &mut State) {
    demo(s);
    let history = &mut s.chats[0].history;
    history.items[1].group_open = true;
    history.items[2].expanded = true;
    history.items[2].body = (1..=100)
        .map(|i| format!("test timeline::virtual_rows_{i} ... ok"))
        .collect::<Vec<_>>()
        .join("\n");
    history.layout();
}
