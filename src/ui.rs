use rune::tok::motion;
use rune::{
    Color, Cx, El, FileDialogOptions, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, text,
    text_input,
};
use rune_kit::Slider;
use rune_theme_opencode::{icons as ic, kit};

use crate::{
    State, glass,
    timeline::{self, Page},
    wallpaper::{self, Appearance},
};

pub const TITLEBAR_HEIGHT: f32 = 44.0;

pub fn navy(alpha: f32) -> Color {
    Color::srgba(0x071429ff).alpha(alpha)
}
pub fn muted() -> Color {
    Color::srgba(0xcfdef3ff)
}
fn accent() -> Color {
    Color::srgba(0xa6e5ffff)
}
fn label(value: impl Into<String>, size: f32, weight: f32) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight))
        .color(Color::WHITE)
}

pub fn icon_button(symbol: &'static Icon, title: &'static str) -> El {
    el().size(32.0, 32.0)
        .center()
        .radius(10.0)
        .role("button")
        .label(title)
        .focusable(true)
        .hover_fill(Color::WHITE.alpha(0.13))
        .press_scale(0.9)
        .motion(motion::SNAPPY)
        .child(icon(symbol, 17.0).color(Color::WHITE))
}

fn action(symbol: &'static Icon, title: &str, selected: bool) -> El {
    let base = row()
        .h(38.0)
        .px(11.0)
        .gap(11.0)
        .center_y()
        .radius(11.0)
        .role("button")
        .label(title)
        .focusable(true)
        .press_scale(0.98)
        .hover_fill(Color::WHITE.alpha(0.13))
        .motion(motion::SNAPPY)
        .child(icon(symbol, 17.0).color(if selected { accent() } else { muted() }))
        .child(label(title, 14.0, 510.0).shrink().truncate());
    if selected {
        base.fill(Color::WHITE.alpha(0.15)).border_gradient(
            1.0,
            Color::WHITE.alpha(0.18),
            Color::WHITE.alpha(0.05),
        )
    } else {
        base
    }
}

fn open_folder(_: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, tx| match answer {
            Ok(Some(dir)) => {
                s.project = dir;
                s.new_chat(tx);
            }
            Err(error) => s.error = Some(error.to_string()),
            Ok(None) => (),
        },
    );
}

fn sidebar(s: &State) -> El {
    let mut chats = col()
        .w_full()
        .gap(4.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default());
    for (id, chat) in s.chats.iter().enumerate().rev() {
        chats = chats.child(
            action(&ic::COMMENT, &chat.title(), s.page == Page::Chat(id))
                .on_press(move |s: &mut State| s.select(Page::Chat(id))),
        );
    }
    let items = col()
        .w(240.0)
        .h_full()
        .padding(12.0)
        .gap(4.0)
        .child(
            action(&ic::NEW_SESSION, "新对话", false)
                .key("new-chat")
                .on_press(State::new_chat),
        )
        .child(action(&ic::FOLDER, "打开项目", false).on_press(open_folder))
        .child(el().h(16.0))
        .child(
            row()
                .px(11.0)
                .h(30.0)
                .center_y()
                .child(label("本次会话", 12.0, 530.0).color(muted())),
        )
        .child(
            action(&ic::SPEECH_BUBBLE, "壁纸与长对话", s.page == Page::Guide)
                .key("guide")
                .on_press(|s: &mut State| s.select(Page::Guide)),
        )
        .child(chats)
        .child(
            action(&ic::FLASK, "渲染测试", s.page == Page::Stress)
                .key("stress")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.select(Page::Stress);
                    tx.scroll_to_bottom_instant("timeline");
                }),
        )
        .child(
            action(&ic::PHOTO, "壁纸与外观", s.settings)
                .key("appearance")
                .on_press(State::toggle_settings),
        );
    col()
        .key("sidebar")
        .w(if s.sidebar { 240.0 } else { 0.0 })
        .h_full()
        .clip_x()
        .frame_motion(motion::SNAPPY)
        .radius(21.0)
        .continuous_corners()
        .backdrop_blur(s.wallpaper.appearance.frost)
        .fill(navy(0.40))
        .border_gradient(1.0, Color::WHITE.alpha(0.26), Color::WHITE.alpha(0.10))
        .child(items)
}

fn titlebar(s: &State, cx: &mut Cx<State>) -> El {
    let insets = cx.chrome_insets();
    cx.caption_color(Color::WHITE);
    let (section, title) = match s.page {
        Page::Guide => ("示例对话", "壁纸与长对话".to_owned()),
        Page::Stress => ("渲染测试", "10,000 条消息".to_owned()),
        Page::Chat(id) => ("Codex", s.chats[id].title()),
    };
    let brand = row()
        .key("brand")
        .w(if s.sidebar { 246.0 } else { 125.0 })
        .center_y()
        .gap(8.0)
        .frame_motion(motion::SNAPPY)
        .child(
            icon_button(
                &ic::SIDEBAR,
                if s.sidebar {
                    "收起侧栏"
                } else {
                    "展开侧栏"
                },
            )
            .key("toggle-sidebar")
            .no_window_drag()
            .on_press(|s: &mut State| s.sidebar = !s.sidebar),
        )
        .child(label("✦", 20.0, 500.0).color(accent()))
        .child(label("Ciel", 20.0, 630.0));
    row()
        .key("titlebar")
        .h(TITLEBAR_HEIGHT)
        .w_full()
        .pl(insets.leading + 12.0)
        .pr(insets.trailing + 14.0)
        .window_drag()
        .center_y()
        .gap(9.0)
        .child(brand)
        .child(label(section, 13.0, 500.0).color(muted()))
        .child(icon(&ic::CHEVRON_RIGHT, 13.0).color(muted()))
        .child(label(title, 14.0, 590.0).grow(1.0).shrink().truncate())
        .child(
            icon_button(&ic::NEW_SESSION, "新对话")
                .no_window_drag()
                .on_press(State::new_chat),
        )
        .child(
            icon_button(&ic::SLIDERS, "壁纸与外观")
                .no_window_drag()
                .key("settings")
                .on_press(State::toggle_settings),
        )
}

fn composer(s: &State) -> El {
    let playing = s.stream.playing();
    let body = if s.page == Page::Stress {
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
        let input = text_input(&s.draft, TextStyle::new(15.0, 460.0).lh(24.0))
            .key("prompt")
            .label("对话输入")
            .w_full()
            .h(34.0)
            .color(Color::WHITE)
            .placeholder("与 Codex 一起工作…", muted())
            .on_edit(|s: &mut State| &mut s.draft)
            .on_submit(State::submit);
        let mut send = icon_button(&ic::ARROW_UP, "发送")
            .key("send")
            .radius(16.0)
            .fill(Color::WHITE.alpha(0.19))
            .on_press(State::submit);
        if s.running.is_some() {
            send = icon_button(&ic::STOP, "停止生成")
                .key("stop")
                .on_press(State::stop);
        }
        let folder = s
            .project
            .file_name()
            .unwrap_or(s.project.as_os_str())
            .to_string_lossy();
        let bar = row()
            .w_full()
            .center_y()
            .gap(9.0)
            .child(icon_button(&ic::FOLDER, "选择项目并新建对话").on_press(open_folder))
            .child(
                label(folder, 13.0, 530.0)
                    .grow(1.0)
                    .shrink()
                    .truncate()
                    .color(muted()),
            )
            .child(label(&s.status, 13.0, 530.0).color(accent()))
            .child(send);
        col()
            .w_full()
            .px(18.0)
            .py(11.0)
            .gap(8.0)
            .child(input)
            .child(bar)
    };
    col()
        .key("composer")
        .w_full()
        .radius(24.0)
        .child(glass::lens(24.0))
        .child(body)
}

fn choose_wallpaper(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions::new()
        .filter(
            "图片和视频",
            &[wallpaper::PICTURES, wallpaper::VIDEOS].concat(),
        )
        .filter("图片", wallpaper::PICTURES)
        .filter("视频", wallpaper::VIDEOS);
    tx.open_file(options, |s: &mut State, answer, _| match answer {
        Ok(Some(file)) => s.load(Some(file)),
        Err(e) => s.error = Some(e.to_string()),
        Ok(None) => (),
    });
}

fn slider(
    name: &'static str,
    value: f32,
    limit: f32,
    unit: &str,
    update: fn(&mut Appearance, f32),
) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(label(name, 14.0, 500.0))
                .child(label(format!("{value:.0}{unit}"), 13.0, 540.0).color(accent())),
        )
        .child(
            Slider::new(name, value)
                .range(0.0..=limit)
                .step(1.0)
                .label(name)
                .hide_label()
                .fill()
                .on_change(move |s: &mut State, v, _| update(&mut s.wallpaper.appearance, v))
                .build(kit(true))
                .w_full(),
        )
}

fn preferences(s: &State) -> El {
    let a = &s.wallpaper.appearance;
    let mut panel = col()
        .key("wallpaper-panel")
        .pin(None, Some(TITLEBAR_HEIGHT + 6.0), Some(16.0), None)
        .w(325.0)
        .radius(22.0)
        .padding(21.0)
        .gap(17.0)
        .backdrop_blur(30.0)
        .fill(navy(0.87))
        .border_gradient(1.0, Color::WHITE.alpha(0.35), Color::WHITE.alpha(0.10))
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(label("壁纸与外观", 18.0, 600.0))
                .child(
                    icon_button(&ic::CLOSE, "关闭")
                        .key("close-settings")
                        .on_press(State::toggle_settings),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(9.0)
                .child(icon(&ic::PHOTO, 17.0).color(accent()))
                .child(
                    label(
                        if s.wallpaper.loading() {
                            "加载中…".into()
                        } else {
                            a.name()
                        },
                        14.0,
                        500.0,
                    )
                    .shrink()
                    .truncate(),
                ),
        )
        .child(
            action(&ic::OPEN_FILE, "选择图片或视频", true)
                .w_full()
                .key("choose")
                .on_press(choose_wallpaper),
        );
    if s.wallpaper.is_video() {
        panel = panel.child(
            action(
                &ic::OUTLINE_VIDEO,
                if s.wallpaper.paused {
                    "继续播放"
                } else {
                    "暂停视频"
                },
                false,
            )
            .key("pause")
            .on_press(|s: &mut State| {
                s.wallpaper.paused = !s.wallpaper.paused;
                s.wallpaper.visibility(true);
            }),
        );
    }
    panel
        .child(slider("背景暗度", a.dim, 95.0, "%", |a, v| a.dim = v))
        .child(slider("背景模糊", a.blur, 32.0, " px", |a, v| {
            a.blur = v
        }))
        .child(slider("侧栏磨砂", a.frost, 48.0, " px", |a, v| {
            a.frost = v
        }))
        .child(
            action(&ic::RESET, "恢复默认外观", false)
                .key("reset")
                .on_press(|s: &mut State| {
                    s.wallpaper.appearance = Appearance::default();
                    s.load(None);
                }),
        )
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let main = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .items_center()
        .radius(21.0)
        .fill(navy(0.12))
        .border_gradient(1.0, Color::WHITE.alpha(0.17), Color::WHITE.alpha(0.07))
        .pt(14.0)
        .child(
            col()
                .w_full()
                .max_w(780.0)
                .px(26.0)
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .gap(10.0)
                .child(timeline::view(s))
                .child(composer(s))
                .child(el().h(8.0)),
        );
    let mut root = col()
        .w_full()
        .h_full()
        .fill(navy(1.0))
        .child(s.wallpaper.view())
        .child(titlebar(s, cx))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .shrink()
                .px(10.0)
                .pb(10.0)
                .gap(9.0)
                .child(sidebar(s))
                .child(main),
        );
    if s.settings {
        root = root
            .child(
                el().pin(Some(0.0), Some(TITLEBAR_HEIGHT), Some(0.0), Some(0.0))
                    .hit()
                    .on_press(State::toggle_settings),
            )
            .child(preferences(s));
    }
    if let Some(err) = &s.error {
        root = root.child(
            row()
                .pin(Some(32.0), None, Some(32.0), Some(30.0))
                .padding(14.0)
                .radius(14.0)
                .center_y()
                .gap(10.0)
                .fill(Color::srgba(0x4c2236ff))
                .child(label(err, 14.0, 500.0).grow(1.0).shrink().wrap())
                .child(
                    icon_button(&ic::CLOSE, "关闭提示").on_press(|s: &mut State| s.error = None),
                ),
        );
    }
    root
}
