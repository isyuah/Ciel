use super::{Request, send};
use crate::ChatId;
use crate::ui;
use crate::{
    State,
    items::{Item, Kind, UserPart},
};
use rune::{El, FileDialogOptions, Tx};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{self, BufWriter, Write},
    path::PathBuf,
};

#[derive(Default, Clone, Copy)]
pub(super) struct Options {
    tools: bool,
    reasoning: bool,
    json: bool,
}
impl Options {
    fn include(self, kind: &str) -> bool {
        match kind {
            "userMessage" | "agentMessage" | "plan" => true,
            "reasoning" => self.reasoning,
            _ => self.tools,
        }
    }
}

pub(super) struct Export {
    output: Output,
    options: Options,
    first: bool,
    cursors: HashSet<String>,
}
enum Output {
    Disk {
        path: PathBuf,
        file: BufWriter<tempfile::NamedTempFile>,
    },
    Text(Vec<u8>),
}
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Disk { file, .. } => file.write(buf),
            Self::Text(text) => text.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Disk { file, .. } => file.flush(),
            Self::Text(text) => text.flush(),
        }
    }
}
impl Export {
    fn create(
        path: Option<PathBuf>,
        title: &str,
        project: &str,
        options: Options,
    ) -> io::Result<Self> {
        let mut output = if let Some(path) = path {
            let file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            Output::Disk {
                path,
                file: BufWriter::new(file),
            }
        } else {
            Output::Text(vec![])
        };
        if options.json {
            write!(
                output,
                "{{\"title\":{},\"project\":{},\"items\":[",
                json!(title),
                json!(project)
            )?;
        } else {
            writeln!(output, "# {}", title.replace(['\r', '\n'], " "))?;
            if !project.is_empty() {
                writeln!(output, "\n项目：{project}")?;
            }
        }
        Ok(Self {
            output,
            options,
            first: true,
            cursors: HashSet::new(),
        })
    }
    fn item(&mut self, key: &str, value: &Value) -> io::Result<()> {
        let kind = value["type"]
            .as_str()
            .ok_or_else(|| io::Error::other("消息缺少类型"))?;
        if !self.options.include(kind) {
            return Ok(());
        }
        let out = &mut self.output;
        if self.options.json {
            if !self.first {
                write!(out, ",")?;
            }
            self.first = false;
            write!(out, "{{\"turnId\":{},\"item\":", json!(key))?;
            serde_json::to_writer(&mut *out, value)?;
            return write!(out, "}}");
        }
        match kind {
            "userMessage" | "agentMessage" | "plan" => {
                let item = Item::parse(key, value, false)
                    .ok_or_else(|| io::Error::other("无法解析消息"))?;
                message(out, &item)
            }
            "reasoning" => {
                writeln!(out, "\n## 思考过程\n")?;
                for field in ["summary", "content"] {
                    if field == "content" && value["summary"] == value[field] {
                        continue;
                    }
                    for text in value[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        writeln!(out, "{text}\n")?;
                    }
                }
                Ok(())
            }
            "fileChange" => {
                for change in value["changes"].as_array().into_iter().flatten() {
                    writeln!(
                        out,
                        "\n## 文件变更  {}\n",
                        change["path"].as_str().unwrap_or_default()
                    )?;
                    code(out, "diff", change["diff"].as_str().unwrap_or_default())?;
                }
                Ok(())
            }
            "commandExecution" => {
                writeln!(out, "\n## 命令执行\n")?;
                code(out, "sh", value["command"].as_str().unwrap_or_default())?;
                for (label, field) in [
                    ("工作目录", "cwd"),
                    ("退出码", "exitCode"),
                    ("耗时 (ms)", "durationMs"),
                ] {
                    if !value[field].is_null() {
                        writeln!(out, "- {label}  {}", value[field])?;
                    }
                }
                code(
                    out,
                    "text",
                    value["aggregatedOutput"].as_str().unwrap_or_default(),
                )
            }
            _ => {
                writeln!(out, "\n## 工具  {kind}\n")?;
                code(out, "json", &serde_json::to_string_pretty(value)?)
            }
        }
    }
    fn finish(mut self) -> io::Result<Option<String>> {
        if self.options.json {
            writeln!(self.output, "]}}")?;
        }
        self.output.flush()?;
        match self.output {
            Output::Disk { path, file } => {
                file.into_inner()
                    .map_err(|e| e.into_error())?
                    .persist(path)
                    .map_err(|e| e.error)?;
                Ok(None)
            }
            Output::Text(text) => Ok(Some(String::from_utf8(text).map_err(io::Error::other)?)),
        }
    }
}
fn code(out: &mut impl Write, lang: &str, text: &str) -> io::Result<()> {
    let length = text.split(|c| c != '~').map(str::len).max().unwrap_or(0);
    let fence = "~".repeat((length + 1).max(3));
    writeln!(out, "\n{fence}{lang}\n{text}\n{fence}")
}

pub fn export(s: &mut State, id: ChatId, _: &mut Tx) {
    s.menu = None;
    let chat = &s.sessions[id];
    if chat.meta.thread.is_none() || chat.meta.deleted {
        s.toast("请选择已保存的对话");
        return;
    }
    if s.nav.exports.contains_key(&id) {
        s.toast("正在导出对话");
        return;
    }
    s.nav.export_options = Options::default();
    s.menu = Some(crate::Menu::Export(id));
}
pub fn options(s: &State, id: ChatId) -> El {
    let opts = s.nav.export_options;
    let mut panel = ui::floating_panel()
        .w_full()
        .max_w(450.)
        .padding(18.)
        .gap(12.)
        .role("dialog")
        .label("导出对话")
        .modal(true, |s: &mut State| s.menu = None)
        .child(ui::label("导出对话", 16., 620.))
        .child(
            ui::label(s.sessions[id].title(), 13., 480.)
                .truncate()
                .color(ui::muted()),
        )
        .child(ui::segmented(
            ui::segments(
                "export-format",
                &["Markdown", "JSON"],
                usize::from(opts.json),
                260.,
            )
            .on_pick(|s: &mut State, i, _| s.nav.export_options.json = i == 1),
        ))
        .child(ui::label("默认只导出消息正文和计划", 12., 460.).color(ui::muted()));
    for (id, label, checked) in [
        ("export-tools", "包含工具与 Diff", opts.tools),
        ("export-reasoning", "包含已记录的思考过程", opts.reasoning),
    ] {
        panel = panel.child(ui::kv_row(
            label,
            ui::toggle(checked, false)
                .key(id)
                .label(label)
                .on_press(move |s: &mut State| {
                    let options = &mut s.nav.export_options;
                    if id == "export-tools" {
                        options.tools ^= true;
                    } else {
                        options.reasoning ^= true;
                    }
                }),
        ));
    }
    ui::dialog_layer().child(
        panel.child(
            rune::row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(
                    ui::secondary("复制为 Markdown")
                        .key("export-copy")
                        .on_press(move |s: &mut State| copy(s, id, opts)),
                )
                .child(rune::el().grow(1.))
                .child(ui::ghost("取消").on_press(|s: &mut State| s.menu = None))
                .child(
                    ui::primary("导出")
                        .key("export-save")
                        .on_press(move |s: &mut State, tx: &mut Tx| save(s, id, opts, tx)),
                ),
        ),
    )
}
pub(super) fn copy(s: &mut State, id: ChatId, mut opts: Options) {
    s.menu = None;
    opts.json = false;
    start(s, id, None, opts);
}
fn save(s: &mut State, id: ChatId, opts: Options, tx: &mut Tx) {
    s.menu = None;
    let chat = &s.sessions[id];
    let name: String = chat
        .title()
        .chars()
        .take(60)
        .map(|ch| {
            if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let (title, extension) = if opts.json {
        ("JSON", "json")
    } else {
        ("Markdown", "md")
    };
    let mut options = FileDialogOptions::new()
        .filter(title, &[extension])
        .confirm_label("导出");
    options.file_name = Some(format!("Ciel - {}.{extension}", name.trim()));
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => start(s, id, Some(path), opts),
        Ok(None) => (),
        Err(error) => s.notices.report(error.to_string()),
    });
}

fn start(s: &mut State, id: ChatId, path: Option<PathBuf>, opts: Options) {
    if s.sessions[id].meta.deleted {
        s.toast("对话已删除");
        return;
    }
    if s.nav.exports.contains_key(&id)
        || s.nav.exports.values().any(
            |e| matches!(&e.output,Output::Disk{path:target,..} if path.as_ref()==Some(target)),
        )
    {
        s.toast("该对话或文件正在导出");
        return;
    }
    match Export::create(
        path,
        &s.sessions[id].title(),
        &super::project_name(s, id),
        opts,
    ) {
        Ok(export) => {
            s.nav.exports.insert(id, export);
            request(s, id, None);
        }
        Err(error) => s.notices.report(format!("无法创建导出文件，{error}")),
    }
}

fn request(s: &mut State, id: ChatId, cursor: Option<&str>) {
    send(
        s,
        Request::Export(id),
        json!({
            "threadId": s.sessions[id].meta.thread, "cursor": cursor, "limit": 24,
            "sortDirection": "asc", "itemsView": "full"
        }),
    );
}

pub(super) fn page(s: &mut State, id: ChatId, response: &Value) -> Result<(), String> {
    // Delete and disconnect cancel the export even if a response was already queued.
    let Some(mut export) = s.nav.exports.remove(&id) else {
        return Ok(());
    };
    let turns = response["data"].as_array().ok_or("无法解析会话历史")?;
    for turn in turns {
        let key = turn["id"].as_str().ok_or("会话轮次缺少 ID")?;
        if turn.get("itemsView").is_some_and(|view| view != "full") {
            return Err("会话历史未完整加载".into());
        }
        for value in turn["items"].as_array().ok_or("会话轮次缺少消息列表")? {
            export
                .item(key, value)
                .map_err(|e| format!("无法写入对话，{e}"))?;
        }
    }
    match &response["nextCursor"] {
        Value::String(cursor) => {
            if !export.cursors.insert(cursor.clone()) {
                return Err("会话历史分页游标重复".into());
            }
            s.nav.exports.insert(id, export);
            request(s, id, Some(cursor));
        }
        Value::Null => match export.finish().map_err(|e| format!("保存对话失败，{e}"))? {
            Some(text) => s.nav.copied.push(text),
            None => s.toast("已导出对话"),
        },
        _ => return Err("无效的会话历史分页游标".into()),
    }
    Ok(())
}

fn message(out: &mut impl Write, item: &Item) -> io::Result<()> {
    let heading = match item.kind {
        Kind::User => "用户",
        Kind::Reply => "Codex",
        Kind::Plan => "计划",
        _ => unreachable!(),
    };
    if item.body.is_empty() && item.user_parts.is_empty() {
        return Ok(());
    }
    writeln!(out, "\n## {heading}\n")?;
    if !item.body.is_empty() {
        writeln!(out, "{}", item.body)?;
    }
    for part in &item.user_parts {
        match part {
            UserPart::Image(path) => writeln!(out, "- 图片：{}", path.display())?,
            UserPart::ImageData(_) | UserPart::ImageUrl(_) => writeln!(out, "- 图片附件")?,
            UserPart::Audio(_) => writeln!(out, "- 音频附件")?,
            UserPart::File(path) => writeln!(out, "- 文件：{path}")?,
            UserPart::Skill(path) => writeln!(out, "- 技能：{path}")?,
        }
    }
    Ok(())
}

#[test]
fn export_keeps_turns_and_limits_detail_to_the_selected_scope() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thread.json");
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.state.register(&json!({"id":"t","name":"test"}));
    let id = rt.state.sessions.threads["t"];
    let respond = |state: &mut State, cursor: Option<&str>, result: Value| {
        let request = requests
            .try_iter()
            .find(|r| r["method"] == "thread/turns/list")
            .unwrap();
        assert_eq!(request["params"]["threadId"], "t");
        assert_eq!(request["params"]["cursor"], json!(cursor));
        state
            .receive(json!({"id":request["id"],"result":result}))
            .unwrap();
    };
    let first = json!({"data":[{"id":"a","items":[
        {"type":"agentMessage","text":"hello","id":"m"},
        {"type":"reasoning","summary":["summary"]}
    ]}], "nextCursor":"next"});
    let last = json!({"data":[{"id":"b","items":[
        {"type":"fileChange","changes":[{"path":"a","diff":"+test"}]}
    ]}], "nextCursor":null});

    rt.update(|s, tx| export(s, id, tx));
    rt.frame(0.);
    rt.settle_all();
    rt.click("segment1");
    rt.click("export-tools");
    rt.click("export-save");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    rt.frame(0.);
    respond(&mut rt.state, None, first.clone());
    assert!(!path.exists());
    respond(&mut rt.state, Some("next"), last.clone());
    let data: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(data["items"].as_array().unwrap().len(), 2);
    assert_eq!(data["items"][1]["turnId"], "b");
    assert_eq!(data["items"][1]["item"]["changes"][0]["diff"], "+test");

    rt.update(|s, tx| export(s, id, tx));
    rt.frame(0.);
    rt.settle_all();
    rt.click("export-reasoning");
    rt.click("export-copy");
    respond(&mut rt.state, None, first);
    respond(&mut rt.state, Some("next"), last);
    rt.frame(0.);
    rt.frame(0.);
    let md = clip.text().unwrap();
    assert!(md.contains("hello") && md.contains("summary") && !md.contains("+test"));
}
