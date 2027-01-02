use super::*;
use crate::ChatId;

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
impl Page {
    pub(super) fn message(self, state: &State, i: usize) -> (bool, Cow<'_, str>) {
        match self {
            Self::Chat(id) => {
                let item = &state.sessions[id].history.items[i];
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
                        "在 **壁纸与外观** 中调高背景遮罩。\n\n| 参数 | 作用 |\n| --- | --- |\n| 模糊 | 柔化细节 |\n| 遮罩 | 减弱背景干扰 |"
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
    pub(super) epoch: u64,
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

    fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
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
        if self.playing() {
            tx.wake_after(Duration::from_secs_f64(self.next - now));
        }
        advance
    }
}

pub fn replay(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let previous = s.stream.end as u64;
    s.stream.tick(now, tx)
        && (!s.stream.playing()
            || s.timeline
                .viewport
                .needs_redraw(Page::Stress, STRESS_ROWS - 1, previous))
}

pub(super) fn stress_rows(s: &State, width: f32) -> El {
    col()
        .key("stress-rows")
        .w_full()
        .max_w(width + 60.)
        .px(30.)
        .growth(GrowthSpec::default())
        .virtual_rows(
            STRESS_ROWS,
            180.,
            |_: &State, i| format!("stress-{i}").into(),
            |s: &State, i| {
                let copies = s.copies.message(format!("stress-{i}"));
                memo(
                    format!("stress-msg-{i}"),
                    (
                        &copies,
                        ui::theme_key(s),
                        if i + 1 == STRESS_ROWS {
                            s.timeline
                                .viewport
                                .revision(Page::Stress, i, s.stream.end as u64)
                        } else {
                            0
                        },
                    ),
                    || render_message(Page::Stress, i, s, 788., &copies),
                )
            },
        )
        .on_visible_rows(|s: &mut State, range| {
            s.timeline.viewport.observe(Page::Stress, range.end)
        })
        .virtual_rows_version((STRESS_ROWS, ui::theme_key(s)))
}
pub fn demo(s: &mut State) {
    use serde_json::json;
    let c = &mut s.sessions[ChatId(0)];
    c.meta.preview = EXAMPLE.into();
    c.meta.thread = Some("preview".into());
    c.history.loaded = true;
    c.workspace.branch = "main".into();
    c.runtime.usage = Some(crate::chat::TokenUsage::parse(
        &json!({"modelContextWindow":272000,"last":{"totalTokens":86400,"inputTokens":80000,"cachedInputTokens":52000,"outputTokens":6400}}),
    ));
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
    let c = &mut s.sessions[ChatId(0)];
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
    kv 背景遮罩: 43%
    kv 侧栏磨砂: 23 px
~~~"#,
    );
}

pub fn progress_demo(s: &mut State) {
    demo(s);
    let c = &mut s.sessions[ChatId(0)];
    c.turn_state.id = Some("demo".into());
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
    let history = &mut s.sessions[ChatId(0)].history;
    history.items[1].group_open = true;
    history.items[2].expanded = true;
    history.items[2].body = (1..=100)
        .map(|i| format!("test timeline::virtual_rows_{i} ... ok"))
        .collect::<Vec<_>>()
        .join("\n");
    let answer = history.items.pop().unwrap();
    for data in [
        serde_json::json!({"id":"5","type":"fileChange","changes":[{"path":"src/main.rs","kind":{"type":"update"},"diff":"@@ -11,2 +11,3 @@\n mod items;\n+mod links;\n mod parts;\n@@ -48,2 +49,3 @@\n     menu: Option<Menu>,\n-    cache: Option<ImageCache>,\n+    link_menu: Option<links::LinkMenu>,\n+    cache: Option<std::rc::Rc<ImageCache>>,"}]}),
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
    let project = s.current().workspace.project.clone();
    let h = &mut s.sessions[ChatId(0)].history;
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
        let mut chat = crate::chat::Chat::new(project.clone(), crate::chat::WorkspaceKind::Project);
        chat.meta.name = title.to_string();
        chat.meta.thread = Some(format!("example-{i}"));
        chat.history.loaded = true;
        chat.meta.preview =
            "我想在 Windows 上测试不同的缩放比例，并检查界面里的中文是否对齐。".into();
        if i == 1 {
            chat.input.draft.text.insert("把测试结果整理成表格");
        }
        s.sessions.push(chat);
    }
}
