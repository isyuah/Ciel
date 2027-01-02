use super::*;

impl Item {
    pub fn parse(turn: &str, v: &Value, live: bool) -> Option<Self> {
        let mut item = Self::new(format!("{turn}/{}", v["id"].as_str()?), live);
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        item.status = get("status").into();
        item.timing(v);
        match get("type") {
            "userMessage" => {
                item.kind = Kind::User;
                user_content(v, &mut item);
            }
            "agentMessage" => {
                item.kind = Kind::Reply;
                item.body = get("text").into();
                item.phase = match get("phase") {
                    "commentary" => Some(Phase::Commentary),
                    "partial_answer" => Some(Phase::Partial),
                    "final_answer" => Some(Phase::Final),
                    _ => None,
                };
                item.questions = v["questions"].as_array().cloned().unwrap_or_default();
            }
            "plan" => {
                item.kind = Kind::Plan;
                item.expanded = true;
                item.body = get("text").into();
            }
            "reasoning" => item.parse_reasoning(v),
            "commandExecution" => {
                item.kind = Kind::Work(Activity::command(v));
                item.title = format!("运行  {}", get("command"));
                item.body = get("aggregatedOutput").into();
                item.exit_code = v["exitCode"].as_i64();
                item.detail = Detail::Command(Command {
                    cwd: get("cwd").into(),
                    ..Default::default()
                });
            }
            "fileChange" => {
                item.kind = Kind::Work(Activity::Edit);
                item.changes = Change::list(&v["changes"]);
                item.title = Change::title(&item.changes);
                item.detail = Detail::Patch;
            }
            "mcpToolCall" | "dynamicToolCall" => item.parse_tool_call(v),
            "functionCallOutput" => {
                item.kind = Kind::Work(Activity::tool(get("name")));
                item.title = format!("工具输出  {} {}", get("namespace"), get("name"));
                if let Some(body) = v["output"].as_str() {
                    item.body = body.into();
                } else {
                    output_parts(&mut item, &v["output"]);
                }
            }
            "webSearch" => item.parse_web_search(v),
            "collabAgentToolCall" | "subAgentActivity" => item.parse_agents(v),
            "contextCompaction" => {
                item.title = "压缩上下文".into();
                item.detail = Detail::Compaction;
            }
            "imageGeneration" | "imageView" => item.parse_image(v),
            "hookPrompt" => {
                item.title = "Hook 提示".into();
                item.detail = Detail::Hook;
                item.body = text_list(&v["fragments"], "text");
            }
            "sleep" => {
                item.title = "等待".into();
                item.detail = Detail::Sleep;
            }
            "enteredReviewMode" | "exitedReviewMode" => {
                item.title = if get("type") == "enteredReviewMode" {
                    "开始审查"
                } else {
                    "审查结束"
                }
                .into();
                item.body = get("review").into();
                item.detail = Detail::Review;
            }
            _ => return None,
        }
        Some(item)
    }
    fn parse_reasoning(&mut self, v: &Value) {
        self.kind = Kind::Work(Activity::Think);
        self.title = "思考摘要".into();
        let mut summary_start = 0;
        for (index, part) in strings(&v["summary"]).enumerate() {
            if index > 0 {
                self.body.push_str("\n\n");
            }
            if heading(part).is_some() {
                summary_start = self.body.len();
            }
            self.body.push_str(part);
        }
        self.detail = Detail::Reasoning {
            summary_start,
            content: strings(&v["content"]).collect::<Vec<_>>().join("\n\n"),
            last_index: v["content"]
                .as_array()
                .and_then(|a| a.len().checked_sub(1))
                .map(|n| n as u64),
        };
    }
    fn parse_tool_call(&mut self, v: &Value) {
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        let server = v["server"]
            .as_str()
            .or_else(|| v["namespace"].as_str())
            .unwrap_or_default();
        let tool = get("tool");
        self.kind = Kind::Work(Activity::tool(tool));
        self.title = if server.is_empty() {
            format!("调用  {tool}")
        } else {
            format!("调用  {server} / {tool}")
        };
        self.detail = Detail::Tool {
            integration: (get("type") == "mcpToolCall")
                .then(|| crate::hub::integrations::Call::parse(v)),
            arguments: format!("{:#}", v["arguments"]),
            show_input: false,
        };
        if v["success"] == false || !v["error"].is_null() {
            self.status = "failed".into();
        }
        if !v["error"].is_null() {
            self.body = v["error"]["message"]
                .as_str()
                .map_or_else(|| format!("{:#}", v["error"]), str::to_owned);
        } else if get("type") == "dynamicToolCall" {
            output_parts(self, &v["contentItems"]);
        } else {
            let result = &v["result"];
            output_parts(self, &result["content"]);
            if !result["structuredContent"].is_null() {
                self.body
                    .push_str(&format!("\n{:#}", result["structuredContent"]));
            } else if !result.is_null() && result.get("content").is_none() {
                self.body = format!("{result:#}");
            }
        }
    }
    fn parse_web_search(&mut self, v: &Value) {
        let a = &v["action"];
        let url = a["url"].as_str().unwrap_or_default();
        let action = match a["type"].as_str() {
            Some("open_page") => "打开页面",
            Some("find_in_page") => "页内查找",
            _ => "搜索网页",
        };
        let mut queries = vec![];
        for q in [
            a["pattern"].as_str(),
            v["query"].as_str(),
            a["query"].as_str(),
        ]
        .into_iter()
        .flatten()
        .chain(
            a["queries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        ) {
            if !q.is_empty() && !queries.contains(&q) {
                queries.push(q);
            }
        }
        self.kind = Kind::Work(Activity::Search);
        self.title = format!("{action}  {}", queries.first().copied().unwrap_or(url));
        self.body = queries.join("\n");
        self.detail = Detail::Search(Search {
            action: action.into(),
            url: url.into(),
            results: v["results"].as_array().cloned().unwrap_or_default(),
        });
    }
    fn parse_agents(&mut self, v: &Value) {
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        self.kind = Kind::Work(Activity::Agent);
        self.body = get("prompt").into();
        let mut targets = Vec::new();
        if get("type") == "subAgentActivity" {
            self.title = format!("子任务  {}", get("agentPath"));
            self.status = get("kind").into();
            targets.push(Agent {
                thread: get("agentThreadId").into(),
                path: get("agentPath").into(),
                status: self.status.clone(),
                message: String::new(),
            });
        } else {
            self.title = match get("tool") {
                "spawnAgent" => "启动子任务",
                "wait" => "等待子任务",
                "sendInput" | "sendMessage" => "发送消息",
                "closeAgent" => "关闭子任务",
                "resumeAgent" => "恢复子任务",
                "interruptAgent" => "中断子任务",
                "listAgents" => "列出子任务",
                "followupTask" => "追加任务",
                _ => "协作",
            }
            .into();
            let states = &v["agentsStates"];
            let mut seen = std::collections::HashSet::new();
            for thread in v["receiverThreadIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .chain(
                    states
                        .as_object()
                        .into_iter()
                        .flat_map(|map| map.keys().map(String::as_str)),
                )
            {
                if !seen.insert(thread) {
                    continue;
                }
                targets.push(Agent {
                    thread: thread.into(),
                    path: String::new(),
                    status: states[thread]["status"].as_str().unwrap_or_default().into(),
                    message: states[thread]["message"]
                        .as_str()
                        .unwrap_or_default()
                        .into(),
                });
            }
        }
        self.detail = Detail::Agents {
            targets,
            model: get("model").into(),
            effort: get("reasoningEffort").into(),
        };
    }
    fn parse_image(&mut self, v: &Value) {
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        let generated = get("type") == "imageGeneration";
        self.kind = Kind::Gallery;
        self.detail = Detail::Image { generated };
        self.group_open = true;
        self.title = if generated {
            "生成图像"
        } else {
            "查看图像"
        }
        .into();
        self.body = get("revisedPrompt").into();
        let path = if generated {
            get("savedPath")
        } else {
            get("path")
        };
        if !path.is_empty() {
            self.user_parts.push(UserPart::Image(path.into()));
        } else if !get("result").is_empty() {
            let raw = get("result");
            let part = if raw.starts_with("data:") {
                image_part(raw)
            } else {
                STANDARD
                    .decode(raw)
                    .ok()
                    .map(|data| UserPart::ImageData(data.into()))
            };
            self.user_parts.extend(part);
        } else if !get("fileId").is_empty() {
            self.body.push_str(&format!("\n文件 ID：{}", get("fileId")));
        }
        if !v["failure"].is_null() {
            self.status = "failed".into();
            let failure = &v["failure"];
            if failure["type"] == "usageLimitExceeded" {
                self.body.push_str("\n图像生成额度已用尽");
                if let Some(id) = failure["limitId"].as_str().filter(|id| !id.is_empty()) {
                    self.body.push_str(&format!("\n额度 ID：{id}"));
                }
                if let Some(t) = failure["resetsAt"].as_i64() {
                    self.body.push_str(&format!("\n重置时间戳：{t}"));
                }
            } else {
                self.body.push_str(&format!("\n{failure}"));
            }
        }
    }
}
