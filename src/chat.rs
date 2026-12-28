use std::{io, path::PathBuf, sync::mpsc::TryRecvError};

use rune::{TextEdit, Tx};
use serde_json::{Value, json};

use crate::{
    State,
    codex::{Run, Server},
    timeline::{Message, Page},
};

pub struct Chat {
    pub project: PathBuf,
    pub thread: Option<String>,
    pub messages: Vec<Message>,
}

impl Chat {
    pub fn title(&self) -> String {
        self.messages
            .first()
            .map(|m| m.body.chars().take(40).collect())
            .unwrap_or_else(|| "新对话".to_owned())
    }
}

impl State {
    pub fn select(&mut self, page: Page) {
        if let Page::Chat(id) = page {
            self.project = self.chats[id].project.clone();
        }
        self.page = page;
    }

    pub fn new_chat(&mut self, tx: &mut Tx) {
        let id = self
            .chats
            .iter()
            .position(|c| c.messages.is_empty() && c.project == self.project)
            .unwrap_or_else(|| {
                self.chats.push(Chat {
                    project: self.project.clone(),
                    thread: None,
                    messages: vec![],
                });
                self.chats.len() - 1
            });
        self.select(Page::Chat(id));
        tx.focus("prompt", false);
    }

    pub fn streaming(&self, id: usize) -> bool {
        self.running
            .as_ref()
            .is_some_and(|job| job.chat == id && job.item.is_some())
    }

    pub fn submit(&mut self, tx: &mut Tx) {
        if self.draft.text.trim().is_empty() || self.running.is_some() {
            return;
        }
        if self.page == Page::Guide {
            self.new_chat(tx);
        }
        let Page::Chat(id) = self.page else {
            return;
        };
        let prompt = self.draft.text.trim().to_owned();
        self.chats[id].messages.push(Message::new(true, prompt));
        self.running = Some(Run::new(id));
        self.error = None;
        self.status = "正在连接…".into();
        self.draft = TextEdit::new("");
        tx.scroll_to_bottom_instant("timeline");
        let result = if self.server.is_some() {
            self.begin_turn()
        } else {
            Server::start(self.waker.as_ref().unwrap().clone())
                .map(|server| self.server = Some(server))
        };
        if let Err(e) = result {
            self.disconnected(e);
        }
    }

    fn begin_turn(&mut self) -> io::Result<()> {
        let job = self.running.as_ref().unwrap();
        let chat = &self.chats[job.chat];
        let server = self.server.as_mut().unwrap();
        let Some(thread) = &chat.thread else {
            return server.request("thread/start", json!({"cwd":chat.project}));
        };
        if !server.loaded.contains(thread) {
            return server.request("thread/resume", json!({"threadId":thread}));
        }
        self.status = "正在思考…".into();
        let text = &chat.messages.last().unwrap().body;
        server.request(
            "turn/start",
            json!({"threadId":thread,"input":[{"type":"text","text":text}]}),
        )
    }

    pub fn stop(&mut self) {
        let Some(job) = &mut self.running else {
            return;
        };
        if job.stopping {
            return;
        }
        job.stopping = true;
        self.status = "正在停止…".into();
        if job.turn.is_some()
            && let Err(e) = self.interrupt()
        {
            self.disconnected(e);
        }
    }

    fn interrupt(&mut self) -> io::Result<()> {
        let job = self.running.as_ref().unwrap();
        self.server.as_mut().unwrap().request(
            "turn/interrupt",
            json!({
                "threadId":self.chats[job.chat].thread,"turnId":job.turn
            }),
        )
    }

    fn finish(&mut self, error: Option<String>) {
        let job = self.running.take().unwrap();
        let chat = &mut self.chats[job.chat];
        if let Some(message) = chat.messages.last_mut() {
            message.revision += 1;
        }
        if let Some(error) = error {
            self.error = Some(error);
            if chat.messages.last().is_some_and(|message| message.user)
                && self.draft.text.is_empty()
                && self.page == Page::Chat(job.chat)
            {
                self.draft = TextEdit::new(chat.messages.pop().unwrap().body);
            }
        }
        self.status = "Codex".into();
    }

    fn disconnected(&mut self, error: io::Error) {
        self.server = None;
        if self.running.is_some() {
            self.finish(Some(format!("Codex 连接失败，{error}")));
        }
    }

    pub fn poll_server(&mut self, tx: &mut Tx) -> bool {
        for n in 0..128 {
            let Some(server) = self.server.as_ref() else {
                return n > 0;
            };
            let event = match server.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => return n > 0,
                Err(TryRecvError::Disconnected) => Err(io::Error::other("本地进程已退出")),
            };
            if let Err(e) = event.and_then(|v| self.receive(v)) {
                self.disconnected(e);
                return true;
            }
        }
        tx.request_poll();
        true
    }

    fn receive(&mut self, event: Value) -> io::Result<()> {
        let server = self.server.as_mut().unwrap();
        if event.get("method").is_some()
            && let Some(id) = event.get("id")
        {
            // Never implicitly approve a server request in the rendering client.
            self.error = Some(format!("此操作需要交互确认，已取消 {}", event["method"]));
            return server.send(
                json!({"id":id,"error":{"code":-32601,"message":"Unsupported client request"}}),
            );
        }
        let Some(job) = &mut self.running else {
            return Ok(());
        };
        let chat = &mut self.chats[job.chat];
        if let Some(error) = event["error"]["message"].as_str() {
            if event["id"] == "turn/interrupt" {
                job.stopping = false;
                self.status = "正在生成…".into();
                self.error = Some(error.to_owned());
            } else {
                if event["id"] == "initialize" {
                    self.server = None;
                }
                self.finish(Some(error.to_owned()));
            }
            return Ok(());
        }
        let result = &event["result"];
        match event["id"].as_str() {
            Some("initialize") => {
                server.send(json!({"method":"initialized"}))?;
                if job.stopping {
                    self.finish(None);
                    return Ok(());
                }
                return self.begin_turn();
            }
            Some("thread/start" | "thread/resume") => {
                let id = result["thread"]["id"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("缺少会话 ID"))?;
                chat.thread = Some(id.to_owned());
                server.loaded.insert(id.to_owned());
                if job.stopping {
                    self.finish(None);
                    return Ok(());
                }
                return self.begin_turn();
            }
            Some("turn/start") => {
                job.turn = Some(
                    result["turn"]["id"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("缺少轮次 ID"))?
                        .into(),
                );
                if job.stopping {
                    return self.interrupt();
                }
            }
            _ => (),
        }
        let p = &event["params"];
        if chat.thread.is_none() || p["threadId"].as_str() != chat.thread.as_deref() {
            return Ok(());
        }
        let item = &p["item"];
        if let Some(turn_id) = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str())
            && job.turn.as_deref().is_some_and(|active| active != turn_id)
        {
            return Ok(());
        }
        match event["method"].as_str() {
            Some("item/agentMessage/delta") => {
                let id = p["itemId"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("缺少消息 ID"))?;
                if job.item.as_deref() != Some(id) {
                    job.item = Some(id.to_owned());
                    chat.messages.push(Message::new(false, String::new()));
                }
                let message = chat.messages.last_mut().unwrap();
                message.body.push_str(
                    p["delta"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("缺少增量文本"))?,
                );
                message.revision += 1;
                self.status = "正在生成…".into();
            }
            Some("item/completed") if item["type"] == "agentMessage" => {
                let body = item["text"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("缺少回复文本"))?
                    .to_owned();
                if job.item.is_some() && job.item.as_deref() == item["id"].as_str() {
                    let message = chat.messages.last_mut().unwrap();
                    message.body = body;
                    message.revision += 1;
                } else {
                    chat.messages.push(Message::new(false, body));
                }
                job.item = None;
            }
            Some("turn/completed") => {
                self.finish(p["turn"]["error"]["message"].as_str().map(String::from))
            }
            _ => (),
        }
        Ok(())
    }
}
