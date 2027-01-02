use super::*;

struct ShortcutEntry {
    label: &'static str,
    keys: &'static str,
    keywords: &'static str,
}

struct ShortcutGroup {
    title: &'static str,
    entries: &'static [ShortcutEntry],
}

const GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        title: "全局与导航",
        entries: &[
            ShortcutEntry {
                label: "打开命令面板",
                keys: "Ctrl+K",
                keywords: "palette command 命令 跳转",
            },
            ShortcutEntry {
                label: "打开命令模式（仅筛命令）",
                keys: "Ctrl+Shift+P",
                keywords: "command palette 命令模式",
            },
            ShortcutEntry {
                label: "全局全文搜索",
                keys: "Ctrl+Shift+F",
                keywords: "global search 全文 搜索",
            },
            ShortcutEntry {
                label: "最近会话快速切换器",
                keys: "Ctrl+Tab",
                keywords: "switcher recent 切换 会话",
            },
            ShortcutEntry {
                label: "切换到上一 / 下一最近会话",
                keys: "Alt+↑ / ↓",
                keywords: "recent chat 上一个 下一个 会话",
            },
            ShortcutEntry {
                label: "展开 / 收起侧边栏",
                keys: "Ctrl+B",
                keywords: "sidebar 侧栏 侧边栏",
            },
            ShortcutEntry {
                label: "打开 / 关闭设置",
                keys: "Ctrl+,",
                keywords: "settings preferences 设置",
            },
            ShortcutEntry {
                label: "打开项目文件夹",
                keys: "Ctrl+O",
                keywords: "open folder project 项目 目录",
            },
            ShortcutEntry {
                label: "在当前项目中新建聊天",
                keys: "Ctrl+N",
                keywords: "new chat 新建 聊天 对话",
            },
            ShortcutEntry {
                label: "新建无项目聊天",
                keys: "Ctrl+Shift+N",
                keywords: "new loose chat 无项目 聊天",
            },
        ],
    },
    ShortcutGroup {
        title: "对话与输入",
        entries: &[
            ShortcutEntry {
                label: "切换规划模式",
                keys: "Shift+Tab",
                keywords: "plan mode 规划",
            },
            ShortcutEntry {
                label: "切换模型与推理强度",
                keys: crate::app::shortcuts::bindings::MODEL_KEYS,
                keywords: "model effort 模型 推理",
            },
            ShortcutEntry {
                label: "对话内查找",
                keys: "Ctrl+F",
                keywords: "find search 对话 查找",
            },
            ShortcutEntry {
                label: "复制最新回答",
                keys: "Ctrl+Shift+C",
                keywords: "copy reply 复制 回答",
            },
            ShortcutEntry {
                label: "关闭浮层 / 中断生成",
                keys: "Esc",
                keywords: "escape cancel stop 中断 取消 停止",
            },
        ],
    },
    ShortcutGroup {
        title: "工作区、文件与终端",
        entries: &[
            ShortcutEntry {
                label: "快速打开文件",
                keys: "Ctrl+P",
                keywords: "quick open file 快速打开 文件",
            },
            ShortcutEntry {
                label: "恢复关闭的文件标签",
                keys: "Ctrl+Shift+T",
                keywords: "reopen file tab 恢复 文件 标签",
            },
            ShortcutEntry {
                label: "展开 / 收起终端工作区",
                keys: "Ctrl+`",
                keywords: "terminal workbench 终端 工作区",
            },
            ShortcutEntry {
                label: "新建终端",
                keys: "Ctrl+Shift+`",
                keywords: "new terminal shell 新建 终端",
            },
            ShortcutEntry {
                label: "关闭当前终端 / 文件 / 网页标签",
                keys: "Ctrl+W",
                keywords: "close tab terminal browser reader 关闭 标签",
            },
            ShortcutEntry {
                label: "在终端 / 预览 / 命令输出内查找",
                keys: "Ctrl+F",
                keywords: "find workbench terminal reader 查找",
            },
            ShortcutEntry {
                label: "终端翻页与置顶 / 置底",
                keys: "Shift+PgUp / PgDn / Home / End",
                keywords: "terminal scroll 终端 滚动 翻页",
            },
            ShortcutEntry {
                label: "内置浏览器：新建标签",
                keys: "Ctrl+T",
                keywords: "browser tab 浏览器 新建 标签",
            },
            ShortcutEntry {
                label: "内置浏览器：聚焦地址栏",
                keys: "Ctrl+L",
                keywords: "browser address url 浏览器 地址栏",
            },
            ShortcutEntry {
                label: "内置浏览器：刷新页面",
                keys: "Ctrl+R",
                keywords: "browser reload refresh 浏览器 刷新 F5",
            },
            ShortcutEntry {
                label: "内置浏览器：后退 / 前进",
                keys: "Alt+← / →",
                keywords: "browser back forward 浏览器 后退 前进",
            },
        ],
    },
    ShortcutGroup {
        title: "视图与字号缩放",
        entries: &[
            ShortcutEntry {
                label: "放大正文字号",
                keys: "Ctrl++",
                keywords: "zoom in font 放大 字号",
            },
            ShortcutEntry {
                label: "缩小正文字号",
                keys: "Ctrl+-",
                keywords: "zoom out font 缩小 字号",
            },
            ShortcutEntry {
                label: "重置正文字号",
                keys: "Ctrl+0",
                keywords: "zoom reset font 重置 字号",
            },
        ],
    },
];

pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let enter_hint = format!(
        "当前输入行为：Enter {}，{} {}，{}。",
        s.prefs.enter.label(),
        shortcut_text("Ctrl+Enter"),
        s.prefs.ctrl_enter.label(),
        if s.prefs.double_esc {
            "双击 Esc 中断生成"
        } else {
            "单次 Esc 立即中断生成"
        }
    );
    let mut added_any = false;
    for (gi, group) in GROUPS.iter().enumerate() {
        let mut items = Vec::new();
        for entry in group.entries {
            let searchable = format!(
                "{} {} {} {}",
                group.title,
                entry.label,
                shortcut_text(entry.keys),
                entry.keywords
            );
            if matches(&searchable) {
                items.push(entry);
            }
        }
        if items.is_empty() {
            continue;
        }
        if !added_any {
            rows.push(note(&enter_hint).key("shortcuts-input-summary"));
            added_any = true;
        }
        let mut card = section_card()
            .key(format!("shortcuts-group-{gi}"))
            .gap(4.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .pb(4.)
                    .child(label(group.title, 14., 600.).grow(1.))
                    .child(badge(format!("{} 项", items.len()), Tone::Neutral)),
            );
        for (ei, entry) in items.into_iter().enumerate() {
            if ei > 0 {
                card = card.child(divider());
            }
            let keys = entry.keys;
            let control = if crate::app::shortcuts::bindings::editable(keys) {
                let recording = s.panel.recording == Some(keys);
                let display = shortcut_text(keys);
                row()
                    .center_y()
                    .gap(6.)
                    .child(
                        secondary(if recording {
                            "请按新组合键"
                        } else {
                            &display
                        })
                        .h(28.)
                        .px(8.)
                        .key(format!("record-{gi}-{keys}"))
                        .help("点击录制快捷键，Esc 取消")
                        .on_press(move |s: &mut State| {
                            s.panel.recording = (!recording).then_some(keys);
                        }),
                    )
                    .children(s.prefs.bindings.contains_key(keys).then(|| {
                        ghost("重置").h(28.).px(5.).on_press(move |s: &mut State| {
                            s.panel.recording = None;
                            s.prefs.bindings.remove(keys);
                            s.save_prefs();
                        })
                    }))
            } else {
                keycap(keys)
            };
            card = card.child(kv_row(entry.label, control));
        }
        rows.push(card);
    }
}
