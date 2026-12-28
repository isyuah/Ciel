use std::{borrow::Cow, time::Duration};

use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, memo, row, text};
use rune_kit::{Markdown, MarkdownStyle, markdown::StreamSourceKey};
use rune_theme_opencode::{icons as ic, kit};

use crate::{State, ui};

const EXAMPLE: &str = "怎样让动态壁纸和长对话同时保持流畅？";
const ANSWER: &str = r#"## 壁纸在动，文字可以静止

把画面拆成独立的图层。视频帧更新时，已经排好版的 Markdown 可以继续复用。滚动时，只构建视口附近的消息。

| 图层 | 渲染方式 | 更新时机 |
|:---|:---|:---|
| 动态壁纸 | 静音循环播放 | 新视频帧到达 |
| 侧边栏 | 局部背景模糊 | 背景或布局变化 |
| 对话 | 虚拟列表 | 滚动或收到消息 |

### 让输入框像一片玻璃

在 **Rune FX** 的镜片材质里，磨砂让文字更清晰，边缘折射保留壁纸的光感。

~~~rust
let lens = LensParams {
    frost: 0.6,
    dispersion: 0.10,
    ..Default::default()
};
~~~"#;

pub const STRESS_ROWS: usize = 10_000;

pub struct Message {
    pub user: bool,
    pub body: String,
    pub revision: u64,
}

impl Message {
    pub fn new(user: bool, body: String) -> Self {
        Self {
            user,
            body,
            revision: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Guide,
    Stress,
    Chat(usize),
}

impl Page {
    fn count(self, state: &State) -> usize {
        match self {
            Self::Guide => 2,
            Self::Stress => STRESS_ROWS,
            Self::Chat(id) => state.chats[id].messages.len(),
        }
    }

    fn message(self, state: &State, i: usize) -> (bool, Cow<'_, str>) {
        match self {
            Self::Chat(id) => {
                let message = &state.chats[id].messages[i];
                (message.user, Cow::Borrowed(&message.body))
            }
            Self::Guide => {
                if i == 0 {
                    (true, EXAMPLE.into())
                } else {
                    (false, ANSWER.into())
                }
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

fn render_message(page: Page, i: usize, s: &State) -> El {
    let (user, body) = page.message(s, i);
    // Only deltas append to a stream. A completed item is an authoritative snapshot
    // and can replace earlier bytes, so it takes the normal Markdown path.
    let markdown = match page {
        Page::Chat(id) if s.streaming(id) && !user && i + 1 == page.count(s) => {
            Markdown::for_stream(StreamSourceKey::new(id as u64 + 1, i as u64, body.len()))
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
        .code_block_radius(12.0);
    let item = markdown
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
                .fill(Color::srgba(0x436995a8))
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

pub fn view(s: &State) -> El {
    let page = s.page;
    let count = page.count(s);
    if count == 0 {
        return col().grow(1.0).center().gap(12.0).child(
            text("今天想做点什么？")
                .font(TextStyle::new(28.0, 600.0))
                .color(Color::WHITE),
        );
    }
    let rows = col()
        .key(format!("rows-{page:?}"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            180.0,
            move |_: &State, i| format!("{page:?}-{i}").into(),
            move |s: &State, i| {
                let revision = match page {
                    Page::Chat(id) => s.chats[id].messages[i].revision,
                    Page::Stress if i + 1 == count => s.stream.end as u64,
                    _ => 0,
                };
                memo(format!("message-{page:?}-{i}"), revision, || {
                    render_message(page, i, s)
                })
            },
        );
    col()
        .key("timeline")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: page != Page::Guide,
        })
        .clip_fade(0.0, 12.0, 0.0, 16.0)
        .child(rows)
}
