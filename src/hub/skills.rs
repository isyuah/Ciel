use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{FileDialogOptions, TextEdit, col, row};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Skills {
    roots: Vec<PathBuf>,
    pub(super) pending_roots: Option<Vec<PathBuf>>,
    show_roots: bool,
    query: TextEdit,
    entries: Vec<Value>,
    found: Vec<usize>,
    selected: Option<usize>,
    body: Option<String>,
}
impl Skills {
    pub(super) fn reset(&mut self) {
        self.entries.clear();
        self.found.clear();
        self.query = TextEdit::default();
        self.selected = None;
        self.show_roots = false;
        self.body = None;
    }
    fn filter(&mut self) {
        let q = self.query.text.trim().to_lowercase();
        self.found = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                q.is_empty()
                    || [&v["name"], &v["description"], &v["pluginId"], &v["path"]]
                        .iter()
                        .any(|field| string(field).to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect();
        self.selected = None;
        self.body = None;
    }
}
fn roots_file() -> io::Result<PathBuf> {
    Ok(crate::wallpaper::Appearance::file()?.with_file_name("skill-roots.json"))
}
fn persist(paths: &[PathBuf]) -> io::Result<()> {
    if rune::is_headless() {
        return Ok(());
    }
    let path = roots_file()?;
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(paths)?)?;
    fs::rename(temp, path)
}
pub(super) fn restore(s: &mut State) {
    if rune::is_headless() {
        return;
    }
    let paths = roots_file()
        .and_then(fs::read)
        .and_then(|data| Ok(serde_json::from_slice::<Vec<PathBuf>>(&data)?));
    match paths {
        Ok(paths) if !paths.is_empty() => {
            s.hub.skills.roots = paths;
            set_roots(s, s.hub.skills.roots.clone());
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            report(s, format!("无法读取 Skill 根目录 · {e}"))
        }
        _ => (),
    }
}
fn set_roots(s: &mut State, roots: Vec<PathBuf>) {
    let params = json!({"extraRoots":roots});
    s.hub.skills.pending_roots = Some(roots);
    send(s, Op::Roots, params);
}

#[test]
fn rejected_extra_roots_keep_last_applied_set_and_can_be_retried() {
    let (mut s, requests) = crate::test_support::connected();
    let root = std::env::current_dir().unwrap();
    s.hub.skills.roots = vec![root.clone()];
    let next = vec![root.clone(), root.join("more")];
    set_roots(&mut s, next.clone());
    assert_eq!(
        requests.try_recv().unwrap()["params"],
        json!({"extraRoots":next})
    );
    let req = super::tests::pending(&s, Op::Roots);
    failed(&mut s, req, &json!({"message":"unavailable"}));
    assert_eq!(s.hub.skills.roots, vec![root]);
    assert!(s.hub.skills.pending_roots.is_none());
    set_roots(&mut s, vec![]);
    assert_eq!(
        requests.try_recv().unwrap()["params"],
        json!({"extraRoots":[]})
    );
}
fn add(_: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, _| match answer {
            Ok(Some(path)) if visible(s, Tab::Skills) && !s.hub.busy() => {
                let mut paths = s.hub.skills.roots.clone();
                if paths.contains(&path) {
                    s.toast("已添加此目录");
                    return;
                }
                paths.push(path);
                set_roots(s, paths);
            }
            Err(e) => report(s, e.to_string()),
            _ => (),
        },
    );
}
pub(super) fn load(s: &mut State) {
    send(s, Op::Skills, json!({"cwds":cwds(s),"forceReload":true}));
}
fn select(s: &mut State, i: usize) {
    let skills = &mut s.hub.skills;
    skills.selected = Some(i);
    skills.body = None;
    s.hub.revision += 1;
    let path = &skills.entries[skills.found[i]]["path"];
    let params = json!({"path":path});
    send(s, Op::File, params);
}
pub(super) fn decode(r: &Value) -> Result<String, String> {
    let raw = r["dataBase64"].as_str().ok_or("缺少文件内容")?;
    let bytes = STANDARD
        .decode(raw)
        .map_err(|e| format!("Skill 内容解码失败 · {e}"))?;
    String::from_utf8(bytes).map_err(|_| "Skill 文件需要使用 UTF-8 编码".into())
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    match op {
        Op::Skills => {
            let skills = &s.hub.skills;
            let old = skills
                .selected
                .map(|i| skills.entries[skills.found[i]]["path"].clone());
            s.hub.pending.remove(&Op::File);
            s.hub.skills.entries.clear();
            for group in list(&r["data"]) {
                problems(s, &group["errors"], "path");
                s.hub
                    .skills
                    .entries
                    .extend_from_slice(list(&group["skills"]));
            }
            let skills = &mut s.hub.skills;
            skills.filter();
            if let Some(path) = old
                && let Some(i) = skills
                    .found
                    .iter()
                    .position(|&idx| skills.entries[idx]["path"] == path)
            {
                select(s, i);
            }
        }
        Op::File => match decode(r) {
            Ok(text) => s.hub.skills.body = Some(text),
            Err(e) => s.hub.warn(e),
        },
        Op::ToggleSkill => {
            s.toast(if r["effectiveEnabled"] == true {
                "Skill 当前已启用"
            } else {
                "Skill 当前已停用"
            });
            if visible(s, Tab::Skills) {
                load(s);
            }
        }
        Op::Roots => {
            let skills = &mut s.hub.skills;
            let roots = skills.pending_roots.take().unwrap();
            if skills.roots != roots {
                skills.roots = roots;
                if let Err(e) = persist(&skills.roots) {
                    report(s, format!("已应用目录，本地保存失败 · {e}"));
                }
            }
            if visible(s, Tab::Skills) {
                load(s);
            }
        }
        _ => unreachable!(),
    }
}
fn scope(v: &Value) -> &str {
    match string(&v["scope"]) {
        "user" => "全局",
        "repo" => "项目",
        "system" => "内置",
        "admin" => "管理员",
        other => other,
    }
}
fn skill(s: &State, i: usize) -> El {
    let p = &s.hub.skills;
    let v = &p.entries[p.found[i]];
    let (enabled, tone) = if v["enabled"] == true {
        ("已启用", ui::Tone::Success)
    } else {
        ("已停用", ui::Tone::Neutral)
    };
    let source = v["pluginId"].as_str().unwrap_or_else(|| scope(v));
    item_with_badge(
        string(&v["name"]),
        source,
        Some((enabled, tone)),
        p.selected == Some(i),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        select(s, i);
        tx.scroll_to_y("hub-skill-detail", 0.);
    })
}
fn root(s: &State, i: usize) -> El {
    let path = s.hub.skills.roots[i].clone();
    bar()
        .py(6.)
        .child(note(path.display().to_string()).grow(1.).shrink().min_w(0.))
        .child(danger_action("移除", s.hub.busy(), move |s| {
            let mut roots = s.hub.skills.roots.clone();
            roots.retain(|p| p != &path);
            set_roots(s, roots);
        }))
}
fn roots(s: &State) -> El {
    let n = s.hub.skills.roots.len();
    let mut body = scroll("hub-root-list").child(heading("自定义 Skill 根目录"));
    if n == 0 {
        body = body.child(note("暂未添加目录"));
    } else {
        body = body.child(rows(s, "hub-root", n, root));
    }
    if !s.hub.busy() {
        body = body.child(bar().child(button("添加目录…").key("hub-add-root").on_press(add)));
    }
    body
}
fn detail(s: &State) -> El {
    let p = &s.hub.skills;
    let Some(i) = p.selected else {
        return empty(s, "选择 Skill 查看说明与正文");
    };
    let v = &p.entries[p.found[i]];
    let path = string(&v["path"]);
    let enable = v["enabled"] != true;
    let params = if Path::new(path).is_absolute() {
        json!({"path":path,"enabled":enable})
    } else {
        json!({"name":v["name"],"enabled":enable})
    };
    let toggle_btn = if enable {
        primary_action(
            "启用",
            s.hub.busy() || s.hub.pending.contains_key(&Op::Skills),
            move |s| send(s, Op::ToggleSkill, params.clone()),
        )
    } else {
        action(
            "停用",
            s.hub.busy() || s.hub.pending.contains_key(&Op::Skills),
            move |s| send(s, Op::ToggleSkill, params.clone()),
        )
    };
    let header = card()
        .child(
            bar()
                .child(heading(string(&v["name"])).grow(1.).shrink().min_w(0.))
                .child(ui::badge(scope(v), ui::Tone::Accent))
                .child(toggle_btn.key("hub-toggle-skill")),
        )
        .child(ui::kv_row(
            "路径",
            ui::label(path, 12., 460.)
                .font(rune::TextStyle::new(12., 460.).mono())
                .color(ui::muted())
                .shrink()
                .wrap_anywhere()
                .selectable(true),
        ))
        .child(note(string(&v["description"])));
    let mut body = scroll("hub-skill-detail").child(header);
    if let Some(text) = &p.body {
        body = body
            .child(heading("SKILL.md"))
            .child(
                ui::inset(col())
                    .w_full()
                    .padding(11.)
                    .child(note(if text.is_empty() {
                        "文件为空"
                    } else {
                        text
                    })),
            );
    } else if s.hub.pending.contains_key(&Op::File) {
        body = body.child(note("正在读取正文…"));
    } else {
        body = body.child(button("重新读取正文").on_press(move |s: &mut State| select(s, i)));
    }
    body
}
pub(super) fn view(s: &State) -> El {
    let p = &s.hub.skills;
    let tabs = bar()
        .child(
            choice("全部 Skills", !p.show_roots)
                .on_press(|s: &mut State| s.hub.skills.show_roots = false),
        )
        .child(
            choice("根目录", p.show_roots)
                .key("hub-roots")
                .on_press(|s: &mut State| s.hub.skills.show_roots = true),
        );
    if p.show_roots {
        return column().child(tabs).child(roots(s));
    }
    let query = ui::search(&p.query, "hub-skill-search", "搜索名称、来源或说明")
        .label("搜索 Skill 名称、来源或说明")
        .on_edit(|s: &mut State| &mut s.hub.skills.query)
        .on_input_change(|s: &mut State, tx| {
            s.hub.pending.remove(&Op::File);
            s.hub.skills.filter();
            s.hub.revision += 1;
            tx.scroll_to_y("hub-skill", 0.);
        });
    let left = col()
        .w(268.)
        .h_full()
        .gap(8.)
        .child(tabs)
        .child(query)
        .child(index(
            s,
            "hub-skill",
            p.found.len(),
            p.selected,
            skill,
            select,
            "没有匹配的 Skill",
        ));
    row()
        .w_full()
        .h_full()
        .gap(14.)
        .child(left)
        .child(column().child(detail(s)))
}
