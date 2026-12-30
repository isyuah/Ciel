use std::{borrow::Cow, time::Duration};

use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, el, memo, row};
use rune_kit::{
    Markdown, MarkdownStyle, ScrollBar, ScrollBarStyle,
    markdown::{self, Block, StreamSourceKey},
    math,
};
use rune_theme_opencode::{icons as ic, kit};
use serde_json::Value;
use std::collections::HashMap;

use crate::{
    State,
    items::{Activity, Detail, Item, Kind, Row, UserPart},
    media::Gallery,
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
const FOLD: rune::Spring = rune::Spring::new(0.25, 0.);
const BOTTOM_FADE: f32 = 12.;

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

struct DeferredRow {
    row: usize,
    revision: u64,
}
#[derive(Default)]
struct StreamViewport {
    visible_end: Option<(Page, usize)>,
    deferred: Option<DeferredRow>,
}
impl StreamViewport {
    fn observe(&mut self, page: Page, end: usize) -> bool {
        let previous = self.visible_end.replace((page, end));
        if previous.is_none_or(|(old, _)| old != page) {
            self.deferred = None;
        }
        self.deferred.take_if(|pending| pending.row < end).is_some()
    }
    // Rune keeps overscan rows mounted. Keep their memo keys stable until the
    // row becomes visible, even if scrolling commits another part of the view.
    fn revision(&self, page: Page, row: usize, current: u64) -> u64 {
        if self.visible_end.is_some_and(|(shown, _)| shown == page)
            && let Some(pending) = &self.deferred
            && pending.row == row
        {
            return pending.revision;
        }
        current
    }
    fn needs_redraw(&mut self, page: Page, row: usize, revision: u64) -> bool {
        if let Some((shown, end)) = self.visible_end
            && shown == page
            && row >= end
        {
            if self
                .deferred
                .as_ref()
                .is_none_or(|previous| previous.row != row)
            {
                self.deferred = Some(DeferredRow { row, revision });
            }
            return false;
        }
        true
    }
}

#[derive(Default)]
pub struct Navigation {
    viewport: StreamViewport,
    math: math::Client,
    wake_attached: bool,
    pub timers: crate::agents::Timers,
    anchors: HashMap<usize, (String, f32)>,
    distance: f32,
    scroll_offset: [f32; 2],
    near_top: bool,
    reveal_epoch: u64,
    requested: Option<(usize, String)>,
}

pub fn history_changed(s: &mut State, id: usize) {
    if s.chats[id].history.items.is_empty() {
        s.timeline.anchors.remove(&id);
    }
    if s.timeline
        .requested
        .as_ref()
        .is_some_and(|(chat, _)| *chat == id)
    {
        s.timeline.requested = None;
    }
    reindexed(s, id);
}

pub fn reindexed(s: &mut State, id: usize) {
    if s.active == id {
        s.timeline.viewport = StreamViewport::default();
        s.rail = Default::default();
        s.tip = None;
        s.link_preview.dismiss();
    }
}

pub fn select(s: &mut State, id: usize, tx: &mut Tx) {
    let old = s.active;
    if old == id && !s.stress {
        return;
    }
    if !s.stress && s.timeline.distance > 12. {
        tx.read_anchor(format!("rows-{old}"), move |s: &mut State, anchor, _| {
            if let Some(anchor) = anchor
                && !s.chats[old].history.items.is_empty()
            {
                s.timeline.anchors.insert(old, anchor);
            }
        });
    } else if !s.stress {
        s.timeline.anchors.remove(&old);
    }
    s.timeline.viewport = StreamViewport::default();
    s.timeline.near_top = false;
    s.timeline.distance = 0.;
    s.timeline.reveal_epoch += 1;
    if let Some((key, offset)) = s.timeline.anchors.get(&id) {
        tx.scroll_key_to(key.clone(), *offset);
    } else {
        tx.scroll_to_bottom_instant("timeline");
    }
}

pub fn jump(s: &mut State, i: usize, tx: &mut Tx) {
    s.timeline.reveal_epoch += 1;
    let h = &mut s.chats[s.active].history;
    let (row, inset) = match h.items[i].kind {
        Kind::Work(Activity::Agent) => {
            h.expand(i);
            (Row::Agents(h.group_start(i), i + 1), 35.)
        }
        Kind::Work(_) => {
            h.expand(i);
            (Row::Output(i), 70.)
        }
        Kind::Gallery => {
            let group = h
                .rows
                .iter()
                .copied()
                .find(|r| matches!(*r,Row::Gallery(start,end) if (start..end).contains(&i)))
                .unwrap();
            if let Row::Gallery(start, _) = group {
                h.items[start].group_open = true;
            }
            (group, 8.)
        }
        Kind::User => {
            h.items[i].expanded = true;
            (Row::Message(i), 8.)
        }
        Kind::Plan => {
            h.items[i].expanded = false;
            (Row::Message(i), 8.)
        }
        _ => (Row::Message(i), 8.),
    };
    h.items[i].revision += 1;
    tx.scroll_key_to(row.key(h), inset);
}

// Only defer text appended to a known offscreen message. Changes to layout,
// retry notices and interaction cards still have to reach the view immediately.
pub fn redraw_reply(s: &mut State, p: &Value) -> bool {
    let h = &s.chats[s.active].history;
    if let Some(&Row::Message(i)) = h.rows.last()
        && let Some((turn, item)) = h.items[i].key.split_once('/')
        && p["turnId"] == turn
        && p["itemId"] == item
    {
        return s.timeline.viewport.needs_redraw(
            Page::Chat(s.active),
            h.rows.len() - 1,
            h.items[i].revision,
        );
    }
    true
}

pub fn replay(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let previous = s.stream.end as u64;
    s.stream.tick(now, tx)
        && (!s.stream.playing()
            || s.timeline
                .viewport
                .needs_redraw(Page::Stress, STRESS_ROWS - 1, previous))
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    let Some(&id) = p["threadId"].as_str().and_then(|t| s.rpc.threads.get(t)) else {
        return;
    };
    let history = &mut s.chats[id].history;
    history.event(method, p, s.prefs.follow_latest);
    if method == "item/completed"
        && let Some(thread) = p["item"]["agentThreadId"].as_str()
    {
        s.preview_thread(thread);
    }
    if method == "item/completed" && p["item"]["type"] == "collabAgentToolCall" {
        for target in p["item"]["receiverThreadIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            s.preview_thread(target);
        }
    }
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    s.timeline.timers.poll(tx);
    if !s.timeline.wake_attached
        && let Some(wake) = &s.waker
    {
        s.timeline.math.set_waker(wake.clone());
        s.timeline.wake_attached = true;
    }
    let math = s.timeline.math.changed();
    let c = s.current();
    if !s.stress
        && !s.settings
        && s.menu.is_none()
        && s.timeline.near_top
        && s.rpc.ready
        && !c.loading
        && !c.failed
        && c.read
        && let Some(cursor) = &c.cursor
    {
        if !s
            .timeline
            .requested
            .as_ref()
            .is_some_and(|(id, last)| *id == s.active && last == cursor)
        {
            s.timeline.requested = Some((s.active, cursor.clone()));
            s.earlier();
            return true;
        }
    }
    math
}

fn scrolled(s: &mut State, pos: rune::ScrollPos, tx: &mut Tx) {
    let dismissed = pos.offset != s.timeline.scroll_offset && s.link_preview.dismiss();
    s.timeline.scroll_offset = pos.offset;
    if matches!(
        pos.source,
        rune::ScrollSource::Direct | rune::ScrollSource::Momentum
    ) {
        s.timeline.reveal_epoch += 1;
    }
    let distance = (pos.max[1] - pos.offset[1]).max(0.);
    let near_top = pos.offset[1] <= 140. && pos.max[1] > 0. && distance > 12.;
    let changed = (distance > 160.) != (s.timeline.distance > 160.);
    if near_top && !s.timeline.near_top {
        tx.request_poll();
    }
    s.timeline.near_top = near_top;
    s.timeline.distance = distance;
    if !changed && !dismissed {
        tx.live_only();
    }
}

pub fn link(tile: El, target: &str) -> El {
    let address = target.to_owned();
    let context = address.clone();
    tile.focusable(true)
        .role("link")
        .label(target.to_owned())
        .hover_brightness(1.2)
        .on_press(move |s: &mut State, tx: &mut Tx| crate::links::open(s, &address, tx))
        .on_secondary_press(move |s: &mut State, p, tx| {
            crate::links::LinkMenu::show(s, &context, p, tx)
        })
}

pub fn parts(s: &State, parts: &[UserPart], key: &str, right: bool) -> El {
    let mut body = col().w_full().gap(6.);
    let mut list = row().gap(6.);
    let mut images = vec![];
    for (index, part) in parts.iter().enumerate() {
        let (symbol, kind, address) = match part {
            UserPart::Audio(address) => {
                list = list.child(crate::audio::card(
                    s,
                    address,
                    &format!("audio-{key}-{index}"),
                    false,
                ));
                continue;
            }
            UserPart::File(address) => (&ic::FILE_DOCUMENT, "文件", address),
            UserPart::Skill(address) => (&ic::EXTENSIONS, "Skill", address),
            _ => {
                images.push(part.clone());
                continue;
            }
        };
        let name = address.rsplit(['/', '\\']).next().unwrap_or(address);
        let tile = part_tile(format!("part-{key}-{index}"), symbol, kind, Some(name))
            .help(address.clone());
        list = list.child(link(tile, address));
    }
    if !images.is_empty() {
        let placement = if right { Gallery::User } else { Gallery::Tool };
        body = body.child(crate::media::gallery(s, &images, key, placement));
    }
    if images.len() < parts.len() {
        body = body.child(crate::media::strip(list, right).key(format!("parts-{key}")));
    }
    body
}

fn images(blocks: &[Block], groups: &mut Vec<Vec<UserPart>>) {
    let mut current = Vec::new();
    for block in blocks {
        if let Block::Image { src, .. } = block {
            current.push(
                crate::items::image_part(src).unwrap_or_else(|| UserPart::ImageUrl(src.clone())),
            );
            continue;
        }
        if !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        match block {
            Block::Quote(inner) => images(inner, groups),
            Block::List { items, .. } => {
                for item in items {
                    images(item, groups);
                }
            }
            _ => (),
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
}

fn galleries(s: &State, i: usize, markdown: Markdown, body: &str) -> Markdown {
    if !body.contains("![") {
        return markdown;
    }
    let mut groups = vec![];
    images(&markdown::parse_cached(body), &mut groups);
    if groups.iter().all(|g| g.len() == 1) {
        return markdown;
    }
    // Keep one Markdown document so fence IDs, references and text selection stay intact.
    let mut cards = Vec::new();
    for (n, group) in groups.iter_mut().enumerate() {
        for part in group.iter_mut() {
            if let UserPart::Image(path) = part {
                *path = s.current().project.join(&*path);
            }
        }
        let key = format!(
            "inline-{}-{}-{n}",
            s.active,
            s.current().history.items[i].key
        );
        cards.push(crate::media::gallery(s, group, &key, Gallery::Inline(i)).py(5.));
        cards.extend((1..group.len()).map(|_| el().h(0.)));
    }
    let index = std::cell::Cell::new(0usize);
    markdown.image_fallback(move |_, _| {
        let i = index.get();
        index.set(i + 1);
        cards.get(i).cloned()
    })
}

fn formulas(body: &str) -> Vec<String> {
    fn inline(e: &markdown::Inline, out: &mut Vec<String>) {
        for &(a, b, style) in &e.spans {
            if style == markdown::Style::Math {
                out.push(e.text[a as usize..b as usize].to_owned());
            }
        }
    }
    if !math::may_have_math(body) {
        return vec![];
    }
    let mut out = vec![];
    let blocks = markdown::parse_cached(body);
    let rendered = markdown::Rendered::new(body);
    for (block, range) in blocks.iter().zip(rendered.block_sources()) {
        match block {
            Block::Code(code) => {
                let src = body[range.clone()].trim();
                if src.starts_with("$$") || src.starts_with("\\[") || math::may_have_math_fence(src)
                {
                    out.push(code.trim().to_owned());
                }
            }
            Block::Heading(_, value) | Block::Para(value) => inline(value, &mut out),
            Block::Table(table) => {
                for cell in table.head.iter().chain(table.rows.iter().flatten()) {
                    inline(cell, &mut out);
                }
            }
            _ => (),
        }
    }
    out
}
fn prompt_body(s: &State, id: usize, i: usize, body: El) -> El {
    let history = &s.chats[id].history;
    let generation = history.generation;
    let item = &history.items[i];
    let limit = s.prefs.font_size * 1.64 * 13.;
    let content = col()
        .child(body)
        .on_layout_tx(move |s: &mut State, [_, _, _, height], tx| {
            let history = &mut s.chats[id].history;
            if history.generation == generation
                && let Some(item) = history.items.get_mut(i)
                && item.long_prompt != (height > limit + 0.5)
            {
                item.long_prompt = height > limit + 0.5;
                item.revision += 1;
            } else {
                tx.live_only();
            }
        });
    let mut area = col().child(content);
    if !item.expanded {
        area = area.max_h(limit).clip_rounded(0.);
        if item.long_prompt {
            area = area.clip_fade(0., 0., 0., 42.);
        }
    }
    if !item.long_prompt {
        return area;
    }
    col().gap(3.).child(area).child(
        row().child(
            ui::button(if item.expanded {
                "收起"
            } else {
                "展开全部"
            })
            .key(format!("prompt-fold-{i}"))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                toggle_row(s, id, Row::Message(i), tx);
            }),
        ),
    )
}
fn render_message(
    page: Page,
    i: usize,
    s: &State,
    width: f32,
    copies: &crate::blocks::Copies,
) -> El {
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
    let font = s.prefs.font_size;
    let code = s.prefs.code_size;
    let kit = kit(true);
    let solid = ui::is_solid();
    let style = MarkdownStyle::from_kit(kit)
        .body_font(TextStyle::new(font, 450.0).lh(font * 1.64))
        .code_block_font(TextStyle::new(code, 450.).mono().lh(code + 8.))
        .inline_code_font(code / font, 480.)
        .table_body(
            if solid {
                Color::srgba(0x131313ff)
            } else {
                Color::BLACK.alpha(0.23)
            },
            9.,
            &[],
        )
        .table_cell_padding(11., 7.)
        .table_header_pad(11., 8.)
        .table_font(TextStyle::new(font, 450.).lh(font + 8.))
        .image_margin(0., 0.)
        .heading_font(2, TextStyle::new(font + 5., 620.0).lh(font + 15.))
        .heading_font(3, TextStyle::new(font + 2., 600.0).lh(font + 11.))
        .table_full_width(true)
        .table_header_fill(Color::WHITE.alpha(0.10))
        .table_header_text(Color::WHITE)
        .table_rules(Color::WHITE.alpha(0.14))
        .text(Color::WHITE)
        .muted(ui::muted())
        .inline_code_bg(Color::WHITE.alpha(0.12))
        .code_block(Color::TRANSPARENT, Color::TRANSPARENT)
        .diagram_surface(
            if solid {
                Color::srgba(0x141414ff)
            } else {
                Color::srgba(0x48484869)
            },
            if solid {
                Color::WHITE.alpha(0.09)
            } else {
                Color::TRANSPARENT
            },
            Color::WHITE.alpha(0.14),
        )
        .diagram(
            if solid {
                Color::srgba(0x282828ff)
            } else {
                Color::srgba(0x404040e5)
            },
            Color::WHITE.alpha(0.45),
            ui::accent(),
        )
        .diagram_hover(ui::accent(), true)
        .code_block_radius(12.0);
    let native = s.prefs.generative == crate::preferences::Generative::Ciel;
    let markdown = match page {
        Page::Stress => markdown,
        Page::Chat(_) => galleries(s, i, crate::links::wire(markdown, s, i), &body),
    };
    let content = || {
        if let Page::Chat(_) = page
            && let Some(text) = crate::search::highlight(s, i, &body)
        {
            return text;
        }
        let md = crate::blocks::wire(markdown, !user && native, width, copies, s, &style)
            .hard_breaks(user)
            .selectable(true)
            .wrap_anywhere(true)
            .render_str(&style, &body);
        if matches!(page, Page::Chat(_)) && !s.current().history.items[i].live() {
            let sources = formulas(&body);
            if !sources.is_empty() {
                let mut bar = row().w_full().justify_end().gap(4.).scroll_x();
                let multiple = sources.len() > 1;
                for (n, source) in sources.into_iter().enumerate() {
                    let title = if multiple {
                        format!("复制公式 {}", n + 1)
                    } else {
                        "复制公式".into()
                    };
                    bar = bar.child(
                        ui::button(title)
                            .focusable(true)
                            .help(source.clone())
                            .on_press(move |_: &mut State, tx: &mut Tx| {
                                tx.copy_then(
                                    source.clone(),
                                    |s: &mut State, result, _| match result {
                                        Ok(()) => s.toast("已复制公式源码"),
                                        Err(e) => s.error = Some(e.to_string()),
                                    },
                                );
                            }),
                    );
                }
                return col().w_full().child(md).child(bar);
            }
        }
        md
    };
    if user {
        let mut message = col()
            .w_full()
            .hover_group_focus()
            .py(if s.prefs.compact { 6. } else { 12. })
            .gap(4.);
        if !body.trim().is_empty() {
            message = message.child(
                row().w_full().justify_end().child(
                    ui::bubble_surface()
                        .max_w(550.)
                        .shrink()
                        .px(17.)
                        .py(if s.prefs.compact { 6. } else { 10. })
                        .child(match page {
                            Page::Chat(id) => prompt_body(s, id, i, content()),
                            Page::Stress => content(),
                        }),
                ),
            );
        }
        if let Page::Chat(_) = page {
            message = message.child(crate::history_actions::message_actions(s, i, copies));
        }
        return message;
    }
    let mut message = col().w_full();
    if !body.trim().is_empty() {
        message = message.child(content());
    }
    message
}

fn gallery(s: &State, start: usize, end: usize) -> El {
    let items = &s.current().history.items[start..end];
    let open = items[0].group_open;
    let parts = items
        .iter()
        .flat_map(|i| i.user_parts.iter().cloned())
        .collect::<Vec<_>>();
    let mut panel = col().w_full().gap(5.).py(6.);
    if items.len() > 1 {
        let caption = if items
            .iter()
            .all(|i| matches!(i.detail, Detail::Image { generated: false }))
        {
            "已查看"
        } else {
            "共"
        };
        let text = format!(
            "{}  {caption} {} 张图像",
            if open { "▾" } else { "▸" },
            parts.len()
        );
        panel = panel.child(
            ui::button(text)
                .focusable(true)
                .on_press(move |s: &mut State| {
                    s.chats[s.active].history.items[start].group_open = !open
                }),
        );
    }
    if (open || items.len() == 1) && !parts.is_empty() {
        panel = panel.child(crate::media::gallery(
            s,
            &parts,
            &items[0].key,
            Gallery::Tool,
        ));
    }
    for (offset, item) in items.iter().enumerate() {
        if item.live()
            || item.failed()
            || item.user_parts.is_empty()
            || matches!(item.detail, Detail::Image { generated: true })
        {
            let text = if !item.live() && item.user_parts.is_empty() && !item.failed() {
                "图像数据不可用"
            } else {
                &item.title
            };
            panel = panel.child(
                row()
                    .center_y()
                    .gap(8.)
                    .child(ui::label(text, 13., 530.).color(ui::muted()))
                    .child(crate::output::badge(item)),
            );
        }
        if !item.body.is_empty() && (open || item.failed() || items.len() == 1) {
            panel = panel.child(
                crate::search::highlight(s, start + offset, &item.body).unwrap_or_else(|| {
                    ui::label(&item.body, 13., 450.)
                        .wrap_anywhere()
                        .selectable(true)
                        .color(ui::muted())
                }),
            );
        }
    }
    panel
}

fn notice(s: &State, i: usize) -> El {
    let item = &s.current().history.items[i];
    if matches!(item.detail, Detail::Compaction) {
        let line = || el().grow(1.).h(1.).fill(Color::WHITE.alpha(0.15));
        return row()
            .w_full()
            .center_y()
            .gap(9.)
            .py(9.)
            .child(line())
            .child(
                ui::label(
                    if item.live() {
                        "正在压缩上下文…"
                    } else if item.failed() {
                        "压缩已中断"
                    } else {
                        "已压缩上下文"
                    },
                    12.,
                    480.,
                )
                .color(ui::muted()),
            )
            .child(line());
    }
    let mut panel = col().w_full().gap(4.).py(5.).child(
        row()
            .center_y()
            .gap(9.)
            .child(ui::label(&item.title, 13., 540.).color(ui::muted()))
            .child(crate::output::badge(item)),
    );
    if !item.body.is_empty() {
        let content = crate::search::highlight(s, i, &item.body).unwrap_or_else(|| {
            if matches!(item.detail, Detail::Review) {
                crate::links::wire(Markdown::borrowed(), s, i)
                    .selectable(true)
                    .render_str(&MarkdownStyle::from_kit(kit(true)), &item.body)
            } else {
                ui::label(&item.body, 13., 450.)
                    .wrap_anywhere()
                    .selectable(true)
                    .color(ui::muted())
            }
        });
        panel = panel.child(content);
    }
    panel
}
fn part_tile(key: String, symbol: &'static rune::Icon, kind: &str, name: Option<&str>) -> El {
    col()
        .key(key)
        .size(132., 68.)
        .radius(10.)
        .fill(Color::WHITE.alpha(0.10))
        .px(9.)
        .center_y()
        .gap(4.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(rune::icon(symbol, 16.).color(ui::muted()))
                .child(ui::label(kind, 11., 560.).color(ui::muted())),
        )
        .child(
            ui::label(name.unwrap_or_default(), 12., 500.)
                .w_full()
                .shrink()
                .truncate(),
        )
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

fn summary(s: &State, items: &[Item]) -> (String, El) {
    let mut counts = std::collections::BTreeMap::new();
    for item in items {
        if crate::hub::integrations::call(item).is_none()
            && let Kind::Work(kind) = item.kind
        {
            *counts.entry(kind).or_insert(0usize) += 1;
        }
    }
    let mut files = std::collections::HashSet::new();
    let (mut added, mut removed) = (0, 0);
    for change in items.iter().flat_map(|m| &m.changes) {
        files.insert(&change.path);
        let (a, d) = change.counts();
        added += a;
        removed += d;
    }
    let mut labels = Vec::with_capacity(counts.len());
    let mut line = row().center_y().shrink().min_w(0.).gap(10.).scroll_x();
    line = crate::hub::integrations::badges(s, items, &mut labels, line);
    for (kind, count) in counts {
        let (symbol, name) = activity(kind);
        let value = if kind == Activity::Edit && !files.is_empty() {
            let file = if files.len() == 1 {
                files
                    .iter()
                    .next()
                    .unwrap()
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap()
                    .to_owned()
            } else {
                format!("{} 个文件", files.len())
            };
            format!("{file}  +{added} −{removed}")
        } else {
            count.to_string()
        };
        let label = format!("{name} {value}");
        line = line.child(
            row()
                .h(27.)
                .center_y()
                .gap(5.)
                .help(label.clone())
                .help_delay(0.22)
                .child(rune::icon(symbol, 16.).color(ui::muted()))
                .child(ui::label(value, 13., 540.).color(ui::muted())),
        );
        labels.push(label);
    }
    (labels.join("，"), line)
}

fn reveal_row(
    anchor: String,
    end: Option<String>,
    offset: f32,
    inset: f32,
    epoch: u64,
    tx: &mut Tx,
) {
    // The next read sees the new rows' final layout while the fold is still opening.
    tx.read_elements(move |s: &mut State, els, tx| {
        tx.live_only();
        if s.timeline.reveal_epoch != epoch {
            return;
        }
        let find = |key: &str| {
            els.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let (Some(view), Some(header)) = (find("timeline"), find(&anchor)) else {
            return;
        };
        // An end marker beyond the virtual window already exceeds the viewport.
        let height = match end {
            None => header.target[3],
            Some(key) => find(&key).map_or(view.rect[3], |e| {
                e.target[1] + e.target[3] - header.target[1]
            }),
        };
        let target = (view.rect[3] - height - BOTTOM_FADE).min(offset).max(inset);
        if (target - offset).abs() <= 0.5 {
            return;
        }
        tx.release_stick_bottom("timeline");
        // Resolving the key can correct estimated heights above the visible rows.
        // Keep the header in place for that correction, then glide from its real position.
        tx.scroll_key_glide(
            &anchor,
            rune::ScrollAlign::Start(offset),
            rune::ScrollGlide::new().curve(rune::Curve::Instant),
        );
        tx.read_presented(anchor.clone(), move |s: &mut State, rect, tx| {
            if s.timeline.reveal_epoch == epoch && rect.is_some() {
                tx.animated();
                tx.scroll_key_glide(
                    anchor,
                    rune::ScrollAlign::Start(target),
                    rune::ScrollGlide::new().spring(FOLD),
                );
            }
        });
    });
}

fn toggle_row(s: &mut State, id: usize, row: Row, tx: &mut Tx) {
    let h = &mut s.chats[id].history;
    let i = row.first_item();
    let anchor = row.key(h);
    let (open, end, inset) = match row {
        Row::Message(_) => (h.items[i].expanded, None, 0.),
        Row::Group(..) => (h.items[i].group_open, Some(Row::End(i).key(h)), 0.),
        Row::Detail(_) => (h.items[i].expanded, Some(Row::Output(i).key(h)), 33.),
        _ => unreachable!(),
    };
    s.timeline.reveal_epoch += 1;
    let epoch = s.timeline.reveal_epoch;
    tx.stop_scroll("timeline");
    let toggle = move |s: &mut State| {
        let history = &mut s.chats[id].history;
        if matches!(row, Row::Message(_)) {
            history.items[i].expanded = !open;
            history.items[i].revision += 1;
            history.layout_version += 1;
        } else {
            history.toggle_work(i, matches!(row, Row::Group(..)));
        }
    };
    tx.read_elements(move |s: &mut State, els, tx| {
        let find = |key: &str| {
            els.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        let (Some(view), Some(header)) = (find("timeline"), find(&anchor)) else {
            toggle(s);
            tx.keep_on_screen(anchor);
            return;
        };
        let offset = header.rect[1] - view.rect[1];
        if open && end.is_none() && offset < 0. {
            // Rebase while the full row is mounted. Rune skips the part of a fold above the viewport.
            tx.release_stick_bottom("timeline");
            tx.scroll_key_to(&anchor, 0.);
            tx.read_presented(anchor.clone(), move |s: &mut State, rect, tx| {
                if s.timeline.reveal_epoch == epoch && rect.is_some() {
                    tx.animated();
                    tx.keep_on_screen(anchor);
                    toggle(s);
                }
            });
            return;
        }
        toggle(s);
        if open && header.stuck > 0. {
            // Rebase a stuck header before the virtual list drops the rows under it.
            tx.instant();
            tx.scroll_key_to(anchor, offset.max(inset));
            return;
        }
        tx.keep_on_screen(&anchor);
        if !open {
            reveal_row(anchor, end, offset, inset, epoch, tx);
        }
    });
}

fn work(s: &State, id: usize, r: Row, width: f32) -> El {
    let h = &s.chats[id].history;
    match r {
        Row::Gallery(start, end) => gallery(s, start, end),
        Row::Message(i) => {
            let item = &h.items[i];
            let plan = item.kind == Kind::Plan;
            if item.kind == Kind::Notice {
                return notice(s, i);
            }
            let key = format!("message-{id}-{}-{i}", h.generation);
            let copies = s.copies.message(format!("{id}/{}", item.key));
            let c = &s.chats[id];
            let width = if plan { (width - 28.).max(1.) } else { width };
            let revision = if item.live() && h.rows.last() == Some(&r) {
                s.timeline
                    .viewport
                    .revision(Page::Chat(id), h.rows.len() - 1, item.revision)
            } else {
                item.revision
            };
            let body = memo(
                key.clone(),
                (
                    revision,
                    (width.to_bits(), s.inline_images.side()),
                    s.prefs.generative,
                    s.prefs.font_size.to_bits(),
                    s.prefs.code_size.to_bits(),
                    (
                        s.prefs.compact,
                        s.prefs.accent,
                        ui::is_solid(),
                        (item.kind == Kind::User).then(|| chrono::Local::now().date_naive()),
                    ),
                    c.can_change_history(),
                    math::version(&key),
                    &copies,
                ),
                || {
                    if plan && item.expanded {
                        return el();
                    }
                    math::collect(&key, || {
                        render_message(Page::Chat(id), i, s, width, &copies)
                    })
                },
            );
            if plan {
                return crate::plan::card(s, i, body, &copies);
            }
            // Playback updates separately from memoized Markdown and syntax layout.
            let mut message = col().w_full();
            if item.kind == Kind::User && !item.user_parts.is_empty() {
                message =
                    message.child(row().w_full().justify_end().child(
                        col().w_full().max_w(550.).child(parts(
                            s,
                            &item.user_parts,
                            &item.key,
                            true,
                        )),
                    ));
            }
            message = message.child(body);
            if !item.questions.is_empty() {
                message = message.child(crate::requests::inline(s, i));
            }
            if item.kind == Kind::Reply {
                message = if h.is_final(i, c.turn.as_deref()) {
                    message
                        .hover_group_focus()
                        .py(if s.prefs.compact { 4. } else { 9. })
                        .gap(5.)
                        .child(crate::history_actions::answer_actions(s, i, &copies))
                } else {
                    message.py(if s.prefs.compact { 2. } else { 5. })
                };
            }
            if i + 1 == h.items.len()
                && item.kind == Kind::User
                && c.turn.as_deref() == Some(item.turn())
            {
                message = message.child(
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
                if item.kind == Kind::Work(Activity::Agent) {
                    crate::agents::summary(s, steps)
                } else if steps
                    .iter()
                    .any(|m| crate::hub::integrations::call(m).is_some())
                {
                    summary(s, steps)
                } else if let Some(step) = current
                    && let Kind::Work(kind) = step.kind
                {
                    let title = step.activity_text();
                    (title.to_owned(), progress(kind, title))
                } else if end == h.items.len() && s.chats[id].turn.as_deref() == Some(item.turn()) {
                    let title = steps
                        .last()
                        .and_then(Item::thought_title)
                        .unwrap_or("正在思考…");
                    (title.into(), progress(Activity::Think, title))
                } else {
                    summary(s, steps)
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
            let mut caption = row()
                .w_full()
                .h(33.)
                .center_y()
                .gap(7.)
                .pl(if group { 6. } else { 25. })
                .child(rune::icon(symbol, 14.).color(color))
                .child(content);
            if let Row::Group(_, end) = r {
                let steps = &h.items[i..end];
                if steps.iter().any(Item::failed) {
                    caption = caption
                        .child(rune::icon(&ic::WARNING, 15.).color(Color::srgba(0xff9c94ff)))
                        .child(ui::label("失败", 12., 550.).color(Color::srgba(0xff9c94ff)));
                }
                let duration = steps
                    .iter()
                    .filter_map(|item| item.duration_ms)
                    .reduce(u64::saturating_add);
                if let Some(ms) = duration {
                    caption = caption.child(
                        ui::label(crate::output::duration(ms), 12., 470.)
                            .color(ui::muted())
                            .help("步骤累计耗时"),
                    );
                }
            } else {
                caption = caption.child(crate::output::badge(item));
            }
            let mut bar = rune::el()
                .w_full()
                .h(33.)
                .role("button")
                .label(name)
                .focusable(true)
                .hover_brightness(1.32)
                .motion(rune::tok::motion::SNAPPY)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    toggle_row(s, id, r, tx);
                });
            if !group || open {
                bar = bar.sticky_top(0.);
            }
            bar.child(caption)
        }
        Row::Agents(start, end) => crate::agents::panel(s, &h.items[start..end]),
        Row::Output(i) => col()
            .w_full()
            .key(format!("detail-{i}"))
            .sticky_top_showing(0.)
            .pl(46.)
            .pr(8.)
            .py(6.)
            .child(crate::output::view(s, id, i)),
    }
}
fn optimistic_version(c: &crate::chat::Chat) -> (u8, u64, usize) {
    if let Some(msg) = &c.sending {
        (1, msg.id, 0)
    } else if let Some(echo) = &c.pending_echo {
        (2, echo.id, 0)
    } else if let Some(failed) = &c.failed_send {
        (3, failed.message.id, failed.error.len())
    } else {
        (0, 0, 0)
    }
}

fn optimistic_bubble(s: &State) -> El {
    let c = s.current();
    let (id, draft, sending, failed_error) = if let Some(msg) = &c.sending {
        (msg.id, &msg.draft, true, None)
    } else if let Some(echo) = &c.pending_echo {
        (echo.id, &echo.draft, false, None)
    } else if let Some(failed) = &c.failed_send {
        (
            failed.message.id,
            &failed.message.draft,
            false,
            Some(failed.error.as_str()),
        )
    } else {
        return el();
    };
    let user_parts = draft.user_parts();
    let body = draft.display_text();
    let font = s.prefs.font_size;
    let code = s.prefs.code_size;
    let kit = kit(true);
    let style = MarkdownStyle::from_kit(kit)
        .body_font(TextStyle::new(font, 450.0).lh(font * 1.64))
        .code_block_font(TextStyle::new(code, 450.).mono().lh(code + 8.))
        .inline_code_font(code / font, 480.)
        .text(Color::WHITE)
        .muted(ui::muted())
        .inline_code_bg(Color::WHITE.alpha(0.12))
        .code_block(Color::TRANSPARENT, Color::TRANSPARENT);
    let mut stack = col()
        .key(format!("optimistic-send-{id}"))
        .w_full()
        .py(if s.prefs.compact { 6. } else { 12. })
        .gap(5.);
    if !user_parts.is_empty() {
        stack =
            stack.child(row().w_full().justify_end().child(
                col().w_full().max_w(550.).child(parts(
                    s,
                    &user_parts,
                    &format!("pending-{id}"),
                    true,
                )),
            ));
    }
    let indicator = if sending {
        Some(
            el().key("sending-spinner")
                .size(28., 28.)
                .center()
                .help("正在发送…")
                .child(
                    rune::icon(&ui::SPINNER, 15.)
                        .color(ui::muted())
                        .looping(rune::LoopSpec::rotation(0.9)),
                ),
        )
    } else if let Some(err) = failed_error {
        let (bg, stroke, ink) = ui::Tone::Danger.colors();
        Some(
            el().key("retry-failed-send")
                .size(28., 28.)
                .radius(14.)
                .center()
                .fill(bg)
                .border(0.9, stroke)
                .hover_fill(Color::srgba(0xf05d6838))
                .role("button")
                .focusable(true)
                .label("重试发送")
                .help(format!("发送失败：{err}\n点击重试"))
                .press_scale(0.92)
                .motion(rune::tok::motion::SNAPPY)
                .child(rune::icon(&ic::REFRESH, 14.).color(ink))
                .on_press(State::retry_failed_send),
        )
    } else {
        None
    };
    let mut bubble_row = row().w_full().justify_end().center_y().gap(8.);
    if let Some(slot) = indicator {
        bubble_row = bubble_row.child(slot);
    }
    if !body.trim().is_empty() {
        let content = Markdown::borrowed()
            .hard_breaks(true)
            .selectable(true)
            .wrap_anywhere(true)
            .render_str(&style, &body);
        let mut bubble = ui::bubble_surface()
            .key("optimistic-bubble")
            .max_w(550.)
            .shrink()
            .px(17.)
            .py(if s.prefs.compact { 6. } else { 10. })
            .child(content);
        if failed_error.is_some() {
            bubble = bubble.border(1., ui::Tone::Danger.colors().1);
        }
        bubble_row = bubble_row.child(bubble);
    } else if let Some(err) = failed_error {
        bubble_row = bubble_row.child(
            ui::label(err, 12.5, 500.)
                .color(ui::Tone::Danger.ink())
                .max_w(420.)
                .truncate(),
        );
    }
    stack = stack.child(bubble_row);
    if let Some(err) = failed_error {
        let short = err.lines().next().unwrap_or(err);
        stack = stack.child(
            row().w_full().justify_end().pr(4.).child(
                ui::label(format!("发送失败：{short}"), 11.5, 480.)
                    .color(ui::Tone::Danger.ink())
                    .max_w(540.)
                    .truncate()
                    .help(err.to_owned()),
            ),
        );
    }
    stack
}

pub fn view(s: &State, width: f32, scale: f32) -> El {
    s.inline_images.set_width(width * scale);
    let c = s.current();
    let h = &c.history;
    let id = s.active;
    let has_optimistic = !s.stress && c.has_optimistic_message();
    let opt_ver = optimistic_version(c);
    let rows = if s.stress {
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
                            ui::is_solid(),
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
            .virtual_rows_version(STRESS_ROWS)
    } else if h.rows.is_empty() && !has_optimistic {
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
            .w_full()
            .max_w(width + 60.)
            .px(30.)
            .grow(1.)
            .shrink()
            .min_h(0.)
            .clip_rounded(0.)
            .center()
            .gap(15.)
            .child(ui::brand(s, 72.))
            .child(ui::label(title, 26., 580.));
        if c.failed && c.issue.is_none() && c.thread.is_some() {
            welcome = welcome.child(ui::button("重新加载").on_press(State::earlier));
        }
        if !c.loading && !c.busy() && c.thread.is_none() && !s.stress {
            let cwd = c.project.to_string_lossy();
            let project = crate::sidebar::project_name(s, s.active);
            let mut trigger = row()
                .key("welcome-project")
                .h(34.)
                .px(12.)
                .gap(7.)
                .max_w((width - 24.).max(260.).min(480.))
                .center_y()
                .radius(10.)
                .role("button")
                .focusable(true)
                .label("切换项目目录")
                .help(format!("点击切换项目目录（{cwd}）"))
                .fill(Color::WHITE.alpha(0.06))
                .border_gradient(1., Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.05))
                .hover_fill(Color::WHITE.alpha(0.12))
                .press_scale(0.98)
                .motion(rune::tok::motion::SNAPPY)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    crate::sidebar::pick_workspace(s, "welcome-project", tx);
                })
                .child(rune::icon(&ic::FOLDER, 14.).color(if c.loose {
                    ui::muted()
                } else {
                    ui::accent()
                }));
            if !c.loose && !project.is_empty() {
                trigger = trigger
                    .child(ui::label(project, 13., 580.).shrink().truncate())
                    .child(
                        ui::label(cwd.as_ref(), 12., 460.)
                            .color(ui::muted())
                            .shrink()
                            .truncate(),
                    );
            } else {
                trigger = trigger.child(
                    ui::label(cwd.as_ref(), 13., 500.)
                        .color(ui::muted())
                        .shrink()
                        .truncate(),
                );
                if c.loose {
                    trigger = trigger.child(ui::badge("未选项目", ui::Tone::Neutral).h(19.).px(6.));
                }
            }
            trigger = trigger.child(rune::icon(&ic::CHEVRON_DOWN, 12.).color(ui::muted()));
            let mut location = row().center_y().gap(8.).child(trigger);
            if !c.branch.is_empty() {
                location = location
                    .child(rune::icon(&ic::BRANCH, 14.).color(ui::muted()))
                    .child(ui::label(&c.branch, 13., 530.).color(ui::muted()));
            }
            let mut starts = row().center_y().gap(8.);
            for (name, prompt) in [
                ("了解项目", "请介绍这个项目的结构、入口和主要模块。"),
                (
                    "审查改动",
                    "请审查当前工作区的改动，重点检查潜在缺陷和缺失的测试。",
                ),
                ("规划任务", "请帮我拟定实施计划，目标是"),
            ] {
                starts = starts.child(ui::secondary(name).h(32.).px(13.).focusable(true).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        let draft = &mut s.chats[s.active].draft;
                        if draft.text.text.is_empty() {
                            draft.text.insert(prompt);
                            s.save_draft(s.active);
                        }
                        tx.focus("prompt", false);
                    },
                ));
            }
            welcome = welcome.child(location).child(starts);
        }
        return welcome;
    } else {
        let base_len = h.rows.len();
        let total = base_len + usize::from(has_optimistic);
        col()
            .key(format!("rows-{id}"))
            .w_full()
            .max_w(width + 60.)
            .px(30.)
            .whole_rows()
            .growth(GrowthSpec::default())
            .virtual_rows(
                total,
                110.,
                move |s: &State, i| {
                    let h = &s.chats[id].history;
                    if let Some(row) = h.rows.get(i) {
                        row.key(h).into()
                    } else {
                        format!("optimistic-row-{}", optimistic_version(&s.chats[id]).1).into()
                    }
                },
                move |s: &State, i| {
                    let c = &s.chats[id];
                    let Some(&row) = c.history.rows.get(i) else {
                        return optimistic_bubble(s);
                    };
                    let mut element = work(s, id, row, width);
                    if let Some(i) = c
                        .history_edit
                        .as_ref()
                        .and_then(|e| c.history.index_of(&e.key))
                    {
                        let first = row.first_item();
                        if first >= i || c.history.items[first].turn() == c.history.items[i].turn()
                        {
                            element = element.opacity(0.46);
                        }
                    }
                    // Streaming messages use Rune's speed cap. Disclosures have a fixed duration.
                    if matches!(row, Row::Message(i) if !c.history.items[i].long_prompt) {
                        element
                    } else {
                        element.fold_glide(FOLD).fold_feather(8.)
                    }
                },
            )
            .on_visible_rows(move |s: &mut State, range| {
                let end = range.end.min(s.chats[id].history.rows.len());
                let start = range.start.min(end);
                let refresh = s.timeline.viewport.observe(Page::Chat(id), end);
                crate::rail::Rail::observe(s, id, start..end) || refresh
            })
            .virtual_rows_version((h.layout_version, opt_ver))
            .virtual_sticky_header_levels(h.headers.iter().copied())
    };
    col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .child(scroller(s, rows))
        .child(navigation(s))
}
fn scroller(s: &State, rows: El) -> El {
    let mut pane = col()
        .key("timeline")
        .on_secondary_press(crate::links::LinkMenu::selection)
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .maintain_visible_content_position(rune::MaintainVisibleContentPosition::follow_bottom(12.))
        .clip_fade(0., 3., 0., BOTTOM_FADE)
        .child(rows);
    if !s.stress {
        pane = pane.on_scroll_offset_state(scrolled);
    }
    pane.scroll_bar_styled(
        ScrollBarStyle::from_kit(kit(true))
            .thumb(Color::WHITE.alpha(0.24))
            .thumb_hover(Color::WHITE.alpha(0.42))
            .inside(),
    )
}
fn navigation(s: &State) -> El {
    let mut controls = row()
        .pin(None, None, Some(22.), Some(10.))
        .gap(6.)
        .center_y();
    if s.stress {
        return controls;
    }
    if s.timeline.distance > 160. {
        let back = ui::icon_button(&ic::ARROW_DOWN_TO_LINE, "回到底部")
            .key("back-to-bottom")
            .size(36., 36.)
            .radius(18.)
            .fill(if ui::is_solid() {
                Color::srgba(0x262626ff)
            } else {
                Color::srgba(0x1c1c1ce8)
            })
            .border(1., Color::WHITE.alpha(0.14))
            .shadow(6., 16., Color::BLACK.alpha(0.48))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.timeline.reveal_epoch += 1;
                tx.scroll_to_bottom("timeline");
            });
        controls = controls.child(ui::appear(back));
    }
    controls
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

#[test]
fn active_group_keeps_the_completed_thought_until_the_next_step() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    progress_demo(&mut rt.state);
    let title = |rt: &rune::Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("group-demo/2") && !e.exiting)
            .unwrap()
            .label
            .unwrap()
    };
    rt.frame(0.);
    assert_eq!(title(&rt), "Designing image fallback");
    for (item, expected) in [
        (
            json!({"type":"reasoning","id":"5"}),
            "Designing image fallback",
        ),
        (
            json!({"type":"commandExecution","id":"6","command":"git status"}),
            "正在思考…",
        ),
    ] {
        rt.update(move |s, _| {
            s.chats[0]
                .history
                .snapshot(Item::parse("demo", &item, false).unwrap())
        });
        rt.frame(1. / 60.);
        assert_eq!(title(&rt), expected);
    }
}

#[test]
fn expanding_work_reveals_the_output_without_losing_its_start() {
    use serde_json::json;
    for (group, pinned, offset, lines) in [
        (false, false, 460., 6),
        (false, false, 110., 60),
        (false, true, 0., 60),
        (false, true, 0., 6),
        (true, false, 470., 6),
        (true, true, 0., 60),
        (false, false, 33., 60),
        (true, false, 0., 60),
    ] {
        let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
        let history = &mut rt.state.chats[0].history;
        for i in 0..26 {
            history.snapshot(
                Item::parse(
                    "t",
                    &json!({"id":i.to_string(),"type":"agentMessage","text":"before"}),
                    false,
                )
                .unwrap(),
            );
        }
        let summary = format!("**标题**\n{}", "正文\n\n".repeat(lines));
        let reasoning = json!({"id":"r","type":"reasoning","summary":[summary]});
        let mut item = Item::parse("t", &reasoning, false).unwrap();
        item.group_open = !group;
        item.expanded = group;
        history.snapshot(item);
        if !pinned {
            for i in 30..58 {
                history.snapshot(
                    Item::parse(
                        "t",
                        &json!({"id":i.to_string(),"type":"agentMessage","text":"after"}),
                        false,
                    )
                    .unwrap(),
                );
            }
        }
        rt.frame(0.);
        rt.settle_all();
        let key = if group { "group-t/r" } else { "detail-t/r" };
        if !pinned {
            rt.update(|_, tx| tx.scroll_key_to(key, offset));
        }
        rt.frame(1. / 60.);
        assert_eq!(rt.scroll_pinned("timeline"), Some(pinned));
        let view = rt.presented("timeline").unwrap().0;
        let top = view[1] + if group { 0. } else { 33. };
        let initial = rt.presented(key).unwrap().0[1];
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let mut positions = [0.; 54];
        for position in &mut positions {
            rt.frame(1. / 60.);
            *position = rt.presented(key).unwrap().0[1];
        }
        let output = rt.presented("output-t/r").unwrap().0;
        let header = rt.presented(key).unwrap().0;
        assert!(
            (positions[0] - initial).abs() < 1.,
            "{key} {pinned} {lines} {initial} -> {positions:?}"
        );
        assert!(
            positions.windows(2).all(|p| p[1] <= p[0] + 0.5),
            "{key}: {positions:?}"
        );
        if initial > top + 1. {
            assert!(positions.windows(2).filter(|p| p[0] - p[1] > 0.5).count() >= 5);
        }
        assert!(header[1] >= top - 1. && output[1] >= header[1] + header[3] - 1.);
        if lines > 10 {
            assert!((header[1] - top).abs() < 1.);
        } else {
            let gap = view[1] + view[3] - (output[1] + output[3]);
            assert!((-1.0..=14.0).contains(&gap), "{key}: {gap}");
        }
    }
}

#[test]
fn scrolling_during_reveal_takes_over_the_timeline() {
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    sticky_demo(&mut rt.state);
    rt.frame(0.);
    rt.settle_all();
    let key = "detail-demo/5";
    rt.update(|_, tx| tx.scroll_key_to(key, 420.));
    rt.frame(1. / 60.);
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    let moving = rt.find(key).unwrap().1;
    assert!(moving < y);
    rt.wheel(x, y, 60.);
    for _ in 0..54 {
        rt.frame(1. / 60.);
    }
    assert!(rt.find(key).unwrap().1 > moving);
}

#[test]
fn unpinned_disclosures_animate_after_the_previous_fold_has_settled() {
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    sticky_demo(&mut rt.state);
    rt.frame(0.);
    rt.settle_all();
    rt.frame(1. / 60.);
    assert_eq!(rt.scroll_pinned("timeline"), Some(true));
    rt.update(|_, tx| tx.scroll_key_to("detail-demo/5", 100.));
    rt.frame(1. / 60.);
    let stuck = |rt: &rune::Runtime<State>, key: &str| {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap()
            .stuck
    };
    assert!(stuck(&rt, "group-demo/2") > 0.);

    // Measure the space opened below the header, including exiting rows on collapse.
    let animate = |rt: &mut rune::Runtime<State>, header: &str, next: &str, opening: bool| {
        assert_eq!(rt.scroll_pinned("timeline"), Some(false));
        let (x, y) = rt.find(header).unwrap();
        let start = rt.find(next).unwrap().1;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        // Run past the spring's invisible tail before clicking the same row again.
        let mut distances = [0.; 72];
        for distance in &mut distances {
            rt.frame(1. / 60.);
            assert!(
                (rt.find(header).unwrap().1 - y).abs() < 1.,
                "{header} jumped"
            );
            let delta = rt.find(next).unwrap().1 - start;
            *distance = if opening { delta } else { -delta };
        }
        let end = *distances.last().unwrap();
        assert!(
            end > 0. && distances[0] < end,
            "{header}: {} to {end}",
            distances[0]
        );
        let steps = distances.windows(2).filter(|d| d[1] - d[0] > 0.5).count();
        assert!(steps >= 5, "{header}: {distances:?}");
    };
    animate(&mut rt, "detail-demo/6", "end-demo/2", true);
    animate(&mut rt, "detail-demo/6", "end-demo/2", false);
    animate(&mut rt, "detail-demo/6", "end-demo/2", true);
    animate(&mut rt, "detail-demo/5", "detail-demo/6", true);

    // Collapsing a stuck step or group must reposition the rows in the same frame.
    for (header, removed) in [
        ("detail-demo/3", "output-demo/3"),
        ("group-demo/2", "detail-demo/3"),
    ] {
        assert!(stuck(&rt, header) > 0.);
        let (x, y) = rt.find(header).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!((rt.find(header).unwrap().1 - y).abs() < 1.);
        assert!(rt.presented(removed).is_none(), "ghost of {removed}");
    }
    animate(&mut rt, "group-demo/2", "gallery-demo/7", true);
}

#[test]
fn disclosure_time_is_independent_of_output_length() {
    let frames_to_open = |lines| {
        let mut rt = crate::app().headless_runtime((1040., 2300.), rune::Env::new(true, 1.));
        sticky_demo(&mut rt.state);
        let history = &mut rt.state.chats[0].history;
        history.items[2].expanded = false;
        history.items[2].body = "output\n".repeat(lines);
        history.layout();
        rt.frame(0.);
        rt.settle_all();
        let next = "detail-demo/5";
        let start = rt.find(next).unwrap().1;
        let (x, y) = rt.find("detail-demo/3").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let mut positions = vec![];
        for _ in 0..36 {
            rt.frame(1. / 60.);
            positions.push(rt.find(next).unwrap().1);
        }
        rt.settle_all();
        rt.frame(1. / 60.);
        let distance = rt.find(next).unwrap().1 - start;
        assert!(distance > 0.);
        positions
            .iter()
            .position(|y| y - start >= distance * 0.95)
            .unwrap()
            + 1
    };
    let short = frames_to_open(2);
    let tall = frames_to_open(64);
    assert!(
        (5..=22).contains(&tall) && short.abs_diff(tall) <= 3,
        "{short} vs {tall}"
    );
}

#[test]
fn mcp_summary_names_distinct_integrations_without_counting_them_as_tools() {
    let s = State::new();
    let steps = ["Context7", "Context7", "Docs"].map(|name| {
        Item::parse("t", &serde_json::json!({"id":name,"type":"mcpToolCall","server":"tools","appContext":{"appName":name,"connectorId":name}}),false).unwrap()
    });
    assert_eq!(
        summary(&s, &steps).0,
        "已使用 Context7 集成，已使用 Docs 集成"
    );
}

#[test]
fn visually_long_prompt_folds_without_truncating_history() {
    let mut rt = crate::app().headless_runtime((1080., 850.), rune::Env::new(true, 1.));
    let text = "详细的日志内容 1234567890 ".repeat(100);
    let item = Item::parse(
        "t",
        &serde_json::json!({"type":"userMessage","id":"u","content":[{"type":"text","text":text}]}),
        false,
    )
    .unwrap();
    rt.state.chats[0].history.snapshot(item);
    rt.frame(0.);
    rt.frame(0.1);
    assert!(rt.state.current().history.items[0].long_prompt);
    rt.click("prompt-fold-0");
    rt.frame(0.2);
    assert!(rt.state.current().history.items[0].expanded);
    assert_eq!(rt.state.current().history.items[0].body, text);
    rt.settle_all();
    rt.update(|_, tx| tx.scroll_into_view("prompt-fold-0"));
    rt.frame(0.1);
    rt.settle_all();
    rt.click("prompt-fold-0");
    // Closing from below the first screen rebases the viewport before folding.
    rt.frame(1. / 60.);
    assert!(!rt.state.current().history.items[0].expanded);
    assert_eq!(rt.state.current().history.items[0].body, text);
}

#[test]
fn long_prompt_expands_and_collapses_with_a_visible_row_anchor() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    let h = &mut rt.state.chats[0].history;
    let reply = |i| {
        Item::parse(
            "t",
            &json!({"type":"agentMessage","id":format!("a{i}"),"text":"回复"}),
            false,
        )
        .unwrap()
    };
    for i in 0..20 {
        h.snapshot(reply(i));
    }
    let prompt = "详细的日志内容 1234567890 ".repeat(240);
    h.snapshot(
        Item::parse(
            "t",
            &json!({"type":"userMessage","id":"u","content":[{"type":"text","text":prompt}]}),
            false,
        )
        .unwrap(),
    );
    for i in 20..48 {
        h.snapshot(reply(i));
    }
    rt.frame(0.);
    rt.settle_all();
    let key = "message-t/u";
    let button = "prompt-fold-20";
    rt.update(|_, tx| tx.scroll_key_to(key, 90.));
    // Mount the virtual row, then deliver its layout observer and commit the disclosure.
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    rt.settle_all();
    assert!(rt.state.current().history.items[20].long_prompt);
    assert_eq!(rt.scroll_pinned("timeline"), Some(false));
    let view = rt.presented("timeline").unwrap().0;
    let initial = rt.presented(key).unwrap().0;
    let (x, y) = rt.find(button).unwrap();
    assert!((view[1]..view[1] + view[3]).contains(&y));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    let mut expanded_heights = [0.; 54];
    for height in &mut expanded_heights {
        rt.frame(1. / 60.);
        *height = rt.presented(key).unwrap().0[3];
    }
    let expanded = rt.presented(key).unwrap().0;
    assert!(
        (expanded[1] - view[1]).abs() < 1. && expanded[3] > view[3],
        "{expanded:?} {view:?}"
    );
    assert!(
        expanded_heights
            .windows(2)
            .filter(|pair| pair[1] > pair[0] + 1.)
            .count()
            >= 5,
        "{expanded_heights:?}"
    );

    // Scroll through the message to its lower edge, leaving later replies below it.
    let distance = expanded[3] - view[3] + 140.;
    rt.wheel(view[0] + view[2] / 2., view[1] + 240., -distance);
    rt.frame(1. / 60.);
    let (x, y) = rt.find(button).unwrap();
    assert!(rt.presented(key).unwrap().0[1] < view[1] - view[3]);
    assert!((view[1]..view[1] + view[3]).contains(&y), "{y} {view:?}");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    let mut collapsed_heights = [0.; 54];
    for height in &mut collapsed_heights {
        rt.frame(1. / 60.);
        let rect = rt.presented(key).unwrap().0;
        assert!((rect[1] - view[1]).abs() < 1., "{rect:?} {view:?}");
        *height = rect[3];
    }
    assert!(
        collapsed_heights
            .windows(2)
            .filter(|pair| pair[1] < pair[0] - 1.)
            .count()
            >= 5,
        "{collapsed_heights:?}"
    );
    let view = rt.presented("timeline").unwrap().0;
    let collapsed = rt.presented(key).unwrap().0;
    assert!(
        (collapsed[1] - view[1]).abs() < 1.,
        "{collapsed:?} {view:?}"
    );
    assert!((collapsed[3] - initial[3]).abs() < 1.);
    let next = rt.presented("message-t/a20").unwrap().0;
    assert!((next[1] - collapsed[1] - collapsed[3]).abs() < 1.);
}

#[test]
fn short_attachment_rows_align_right_and_overflow_keeps_first_card_reachable() {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| {
            let files = [
                UserPart::Audio("one.wav".into()),
                UserPart::Audio("two.wav".into()),
            ];
            col()
                .w_full()
                .child(parts(s, &files[..1], "one", true))
                .child(parts(s, &files, "both", true))
        },
        (550., 240.),
        rune::Env::new(true, 1.),
    );
    rt.frame(0.);
    let (short, _) = rt.find("audio-one-0").unwrap();
    let (first, _) = rt.find("audio-both-0").unwrap();
    assert!((short + 174. - 550.).abs() < 1., "{short}");
    assert!((first - 174.).abs() < 1., "{first}");
    let (max, _) = rt.scroll_max_f64("parts-both").unwrap();
    assert!((max - 152.).abs() < 1., "{max}");
    rt.update(|_, tx| tx.scroll_to_x_f64("parts-both", max));
    rt.frame(0.);
    assert_eq!(rt.scroll_offset_f64("parts-both").unwrap().0, max);
    let (last, _) = rt.find("audio-both-1").unwrap();
    assert!((last + 174. - 550.).abs() < 1., "{last}");
}

#[test]
fn gutter_wheel_scrolls_centered_timeline() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1440., 800.), rune::Env::new(true, 1.));
    rt.state.prefs.reading_width = 0;
    for i in 0..24 {
        let user = json!({"id":format!("u{i}"),"type":"userMessage","content":[{"type":"text","text":format!("问题 {i}")}]});
        let reply = json!({"id":format!("a{i}"),"type":"agentMessage","text":format!("回复内容 {i}\n\n{}", "详细说明。".repeat(24))});
        rt.state.chats[0]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &user, false).unwrap());
        rt.state.chats[0]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &reply, false).unwrap());
    }
    rt.frame(0.);
    rt.update(|_, tx| tx.scroll_to_bottom_instant("timeline"));
    rt.frame(0.);
    let timeline_rect = rt.presented("timeline").unwrap().0;
    let rows_rect = rt.presented("rows-0").unwrap().0;
    assert!(
        timeline_rect[2] > rows_rect[2] + 150.,
        "expected wide scroller gutter: timeline={timeline_rect:?} rows={rows_rect:?}"
    );
    let before = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(before > 200., "{before}");
    // Wheel in the right blank gutter outside the centered reading column.
    let right_gutter_x = rows_rect[0] + rows_rect[2] + 40.;
    let mid_y = timeline_rect[1] + timeline_rect[3] / 2.;
    rt.wheel(right_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_right = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_right < before - 50.,
        "right gutter wheel did not scroll: before={before} after={after_right}"
    );
    // Wheel in the left blank gutter (avoiding the 28px rail on the far left).
    let left_gutter_x = rows_rect[0] - 40.;
    rt.wheel(left_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_left = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_left < after_right - 50.,
        "left gutter wheel did not scroll: before={after_right} after={after_left}"
    );
}

#[test]
fn optimistic_message_shows_spinner_and_in_place_retry() {
    let mut rt = crate::app().headless_runtime((1200., 800.), rune::Env::new(true, 1.));
    let (server, requests) = crate::codex::Server::in_memory();
    rt.state.rpc.server = Some(server);
    rt.state.rpc.ready = true;
    rt.state.chats[0].thread = Some("t".into());
    rt.state.rpc.threads.insert("t".into(), 0);
    rt.state.chats[0].resumed = true;
    rt.state.chats[0].generative = Some(rt.state.prefs.generative);
    rt.state.chats[0].draft.text.insert("帮我看看这段代码");
    rt.state.submit(false, &mut Tx::default());
    let first = requests.try_recv().unwrap();
    rt.frame(0.);
    assert!(rt.find("sending-spinner").is_some());
    assert!(rt.find("retry-failed-send").is_none());
    // Simulate send failure: spinner becomes an in-place retry button.
    rt.update(|s, _| s.chats[0].fail_send("network timeout"));
    rt.frame(0.);
    assert!(rt.find("sending-spinner").is_none());
    assert!(rt.find("retry-failed-send").is_some());
    // Drain any background health probe before clicking retry.
    while requests.try_recv().is_ok() {}
    // Click retry in place: re-sends and restores the spinner without creating a second bubble.
    rt.click("retry-failed-send");
    rt.frame(0.);
    let retry = std::iter::from_fn(|| requests.try_recv().ok())
        .find(|req| req["method"] == "turn/start")
        .expect("expected turn/start on retry");
    assert_eq!(
        retry["params"]["input"][0]["text"],
        first["params"]["input"][0]["text"]
    );
    assert!(rt.find("sending-spinner").is_some());
    assert!(rt.find("retry-failed-send").is_none());
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("optimistic-bubble"))
            .count(),
        1
    );
    assert!(rt.state.chats[0].history.items.is_empty());
}

#[test]
fn user_message_preserves_single_line_breaks() {
    let measure = |body: &str| {
        let mut rt = crate::app().headless_runtime((1100., 760.), rune::Env::new(true, 1.));
        let item = Item::parse(
            "t",
            &serde_json::json!({"id":"u","type":"userMessage","content":[{"type":"text","text":body}]}),
            false,
        )
        .unwrap();
        rt.state.chats[0].history.snapshot(item);
        let row_key = Row::Message(0).key(&rt.state.chats[0].history);
        rt.frame(0.);
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(row_key.as_str()))
            .expect("user message row")
            .rect[3]
    };
    let single = measure("第一行 第二行");
    let multiline = measure("第一行\n第二行");
    assert!(
        multiline > single + 15.,
        "single newline in user message should render as a line break: single={single}, multiline={multiline}"
    );
}
