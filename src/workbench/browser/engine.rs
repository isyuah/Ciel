use super::*;
use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    io,
    net::TcpStream,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

mod actions;
mod queue;
mod tools;
use queue::Commands;

pub(super) const EVENT_CAPACITY: usize = 128;
const FREEZE_AFTER: Duration = Duration::from_secs(60);

pub(super) enum Action {
    Open(String, Metrics, Option<agent::Reply>),
    Attach(String),
    Dismiss(String),
    Close,
    Show(bool),
    Resize(Metrics),
    Go(i32),
    Reload,
    Stop,
    Dialog(bool, String),
    Upload(u64, Vec<std::path::PathBuf>),
    Find(String, bool),
    Move { point: [f32; 2], drag: Option<u32> },
    Scroll { point: [f32; 2], delta: [f32; 2] },
    Mouse(Value),
    Key(Value),
    Text(String),
    Copy,
    Screenshot,
    Inspect(i32, i32),
    Agent(agent::Operation, Metrics, agent::Reply),
}
pub(super) enum Event {
    Page {
        url: String,
        title: String,
        back: bool,
        forward: bool,
    },
    Loading(bool),
    Error(String),
    Issue(String),
    Console(String),
    Network(String),
    Cursor(rune::Cursor),
    Dialog(Option<Box<tools_ui::Dialog>>),
    Upload(u64, bool),
    Download(tools_ui::Download),
    Found(bool),
    Progress(f32),
    Clipboard(String),
    Screenshot(Arc<[u8]>),
    Element(Element),
    Popup(String),
    Stopped(String),
}

// Keep only the latest display frame when the UI is busy. User-requested PNGs
// and command replies travel separately and cannot be displaced by a frame.
type Frames = Arc<Mutex<HashMap<u64, Vec<u8>>>>;
pub(super) struct Engine {
    commands: Arc<Commands>,
    pub events: mpsc::Receiver<(u64, Event)>,
    frames: Frames,
    worker: thread::JoinHandle<()>,
    cancelled: Arc<AtomicBool>,
    agent_active: Arc<AtomicBool>,
}
impl Engine {
    pub fn start(
        pool: host::Pool,
        wake: rune::Waker,
        profile: Option<std::path::PathBuf>,
    ) -> io::Result<Self> {
        let commands = Arc::new(Commands::default());
        let rx = Arc::downgrade(&commands);
        let (tx, events) = mpsc::sync_channel(EVENT_CAPACITY);
        let frames = Frames::default();
        let output = frames.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let agent_active = Arc::new(AtomicBool::new(false));
        let busy = agent_active.clone();
        let worker = thread::Builder::new()
            .name("ciel-browser".into())
            .spawn(move || {
                crate::crash::register_thread();
                let persistent = profile.is_some();
                let result = pool.connect(&stop, profile).and_then(|(host, socket)| {
                    let mut worker =
                        Worker::new(socket, output, tx.clone(), wake.clone(), stop.clone(), busy);
                    worker.persistent = persistent;
                    worker.downloads = Some(host.downloads.clone());
                    let result = worker.run(rx);
                    if persistent {
                        worker.close_targets();
                    }
                    if let Some(mut last) = Arc::into_inner(host) {
                        last.close(&mut worker.socket);
                    }
                    result
                });
                if let Err(error) = result
                    && !stop.load(Ordering::Acquire)
                {
                    tracing::warn!(stage = "browser", "浏览器会话已断开");
                    let _ = tx.send((0, Event::Stopped(error.to_string())));
                    wake();
                }
            })?;
        Ok(Self {
            commands,
            events,
            frames,
            worker,
            cancelled,
            agent_active,
        })
    }
    pub fn set_agent_active(&self, active: bool) {
        self.agent_active.store(active, Ordering::Release);
    }
    pub fn send(&self, id: u64, action: Action) {
        self.commands.push(id, action);
        self.worker.thread().unpark();
    }
    pub fn frames(&self) -> HashMap<u64, Vec<u8>> {
        std::mem::take(&mut *self.frames.lock().unwrap())
    }
    pub fn stop(self) -> thread::JoinHandle<()> {
        self.cancelled.store(true, Ordering::Release);
        self.worker.thread().unpark();
        self.worker
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Visibility {
    Visible,
    Hidden(Instant),
    Frozen,
}
struct Page {
    target: String,
    session: String,
    snapshot: Option<agent::Snapshot>,
    metrics: Option<Metrics>,
    detached: bool,
    visibility: Visibility,
    navigating: bool,
    dialog: bool,
    cursor: rune::Cursor,
    streaming: bool,
    refresh: bool,
    requests: HashMap<String, (String, Instant)>,
    completed: usize,
}
struct Worker {
    socket: WebSocket<TcpStream>,
    context: String,
    persistent: bool,
    downloads: Option<Arc<tempfile::TempDir>>,
    pending_downloads: HashMap<String, (u64, String)>,
    next: u64,
    pages: HashMap<u64, Page>,
    frames: Frames,
    events: mpsc::SyncSender<(u64, Event)>,
    wake: rune::Waker,
    cancelled: Arc<AtomicBool>,
    agent_active: Arc<AtomicBool>,
}
impl Worker {
    fn new(
        socket: WebSocket<TcpStream>,
        frames: Frames,
        events: mpsc::SyncSender<(u64, Event)>,
        wake: rune::Waker,
        cancelled: Arc<AtomicBool>,
        agent_active: Arc<AtomicBool>,
    ) -> Self {
        Self {
            socket,
            context: String::new(),
            persistent: false,
            downloads: None,
            pending_downloads: HashMap::new(),
            next: 0,
            pages: HashMap::new(),
            frames,
            events,
            wake,
            cancelled,
            agent_active,
        }
    }
    fn emit(&self, id: u64, event: Event) {
        if self.events.send((id, event)).is_ok() {
            (self.wake)();
        }
    }
    fn close_targets(&mut self) {
        for page in self.pages.values() {
            let close =
                json!({"id":0, "method":"Target.closeTarget", "params":{"targetId":page.target}});
            if self.socket.send(Message::text(close.to_string())).is_err() {
                break;
            }
        }
    }
    fn initialize(&mut self) -> Result<()> {
        // The CDP connection owns this chat's off-the-record storage. Even
        // an unexpected disconnect disposes only the corresponding context.
        if !self.persistent {
            let result = self.call(
                0,
                "Target.createBrowserContext",
                json!({"disposeOnDetach":true}),
            )?;
            self.context = result["browserContextId"]
                .as_str()
                .context("无法创建浏览器上下文")?
                .to_owned();
        }
        self.call(0, "Target.setDiscoverTargets", json!({"discover":true}))?;
        if let Some(dir) = &self.downloads {
            let mut params =
                json!({"behavior":"allowAndName","downloadPath":dir.path(),"eventsEnabled":true});
            if !self.persistent {
                params["browserContextId"] = json!(self.context);
            }
            self.call(0, "Browser.setDownloadBehavior", params)?;
        }
        Ok(())
    }
    fn run(&mut self, rx: std::sync::Weak<Commands>) -> Result<()> {
        self.initialize()?;
        let mut next_idle_check = Instant::now() + FREEZE_AFTER;
        loop {
            let mut idle = false;
            for _ in 0..64 {
                if self.cancelled.load(Ordering::Acquire) {
                    return Ok(());
                }
                let Some(commands) = rx.upgrade() else {
                    return Ok(());
                };
                let Some((id, action)) = commands.pop() else {
                    idle = true;
                    break;
                };
                if let Err(err) = self.perform(id, action) {
                    tracing::warn!(stage = "action", tab = id, "浏览器操作失败");
                    self.emit(id, Event::Error(err.to_string()));
                }
            }
            let now = Instant::now();
            if now >= next_idle_check {
                self.freeze_idle(now);
                next_idle_check = now + Duration::from_secs(1);
            }
            if let Some(id) = self.pages.iter().find_map(|(&id, p)| {
                (p.refresh
                    && !p.dialog
                    && !p.navigating
                    && !p.detached
                    && p.visibility != Visibility::Frozen)
                    .then_some(id)
            }) {
                self.pages.get_mut(&id).unwrap().refresh = false;
                if let Err(err) = self.sync(id) {
                    self.emit(id, Event::Error(err.to_string()));
                }
            }
            self.receive()?;
            if idle
                && self
                    .pages
                    .values()
                    .all(|p| p.detached || p.visibility == Visibility::Frozen)
            {
                thread::park_timeout(Duration::from_secs(1));
            }
        }
    }
    fn send(&mut self, id: u64, method: &str, params: Value) -> Result<u64> {
        self.next += 1;
        let mut request = json!({"id":self.next,"method":method,"params":params});
        if id != 0 {
            request["sessionId"] = json!(self.pages.get(&id).context("标签页已关闭")?.session);
        }
        self.socket.send(Message::text(request.to_string()))?;
        Ok(self.next)
    }
    fn call(&mut self, id: u64, method: &str, params: Value) -> Result<Value> {
        let seq = self.send(id, method, params)?;
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if self.cancelled.load(Ordering::Acquire) {
                bail!("浏览器已关闭");
            }
            if let Some(mut body) = self.receive()?
                && body["id"] == seq
            {
                if let Some(message) = body["error"]["message"].as_str() {
                    bail!("{method}，{message}");
                }
                return Ok(body["result"].take());
            }
            if self.pages.get(&id).is_some_and(|page| page.dialog)
                && method != "Page.handleJavaScriptDialog"
            {
                bail!("请先处理网页对话框");
            }
        }
        bail!("{method} 超时")
    }
    fn receive(&mut self) -> Result<Option<Value>> {
        let data = match self.socket.read() {
            Ok(Message::Text(data)) => data,
            Ok(Message::Close(_)) => bail!("浏览器连接已关闭"),
            Ok(_) => return Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let mut msg: Value = serde_json::from_str(&data)?;
        if msg.get("id").is_some() {
            return Ok(Some(msg));
        }
        let p = msg["params"].take();
        let method = msg["method"].as_str().unwrap_or_default();
        let Some(session) = msg["sessionId"].as_str() else {
            self.download(method, &p);
            let info = &p["targetInfo"];
            if matches!(
                method,
                "Target.detachedFromTarget" | "Target.targetDestroyed"
            ) && let Some((&id, _)) = self
                .pages
                .iter()
                .find(|(_, page)| p["sessionId"] == page.session || p["targetId"] == page.target)
            {
                self.detach(id);
            }
            if method == "Target.targetCreated"
                && info["type"] == "page"
                && (self.persistent || info["browserContextId"] == self.context)
                && let Some(target) = info["targetId"].as_str()
                && let Some((&opener, _)) = self
                    .pages
                    .iter()
                    .find(|(_, page)| info["openerId"] == page.target)
            {
                self.emit(opener, Event::Popup(target.into()));
            }
            if method == "Target.targetInfoChanged"
                && let Some(page) = self
                    .pages
                    .values_mut()
                    .find(|page| p["targetInfo"]["targetId"] == page.target)
            {
                page.refresh = true;
            }
            return Ok(None);
        };
        let Some(id) = self
            .pages
            .iter()
            .find_map(|(&k, page)| (page.session == session).then_some(k))
        else {
            return Ok(None);
        };
        let page = self.pages.get_mut(&id).unwrap();
        match method {
            "Page.screencastFrame" => {
                let visible = page.visibility == Visibility::Visible && page.streaming;
                self.send(
                    id,
                    "Page.screencastFrameAck",
                    json!({"sessionId":p["sessionId"]}),
                )?;
                if visible && let Some(data) = p["data"].as_str() {
                    self.frames
                        .lock()
                        .unwrap()
                        .insert(id, STANDARD.decode(data)?);
                    (self.wake)();
                }
            }
            "Page.frameStartedNavigating" if p["frameId"] == page.target => {
                page.snapshot = None;
                page.navigating = true;
                self.emit(id, Event::Loading(true));
            }
            "Page.frameNavigated" if p["frame"]["parentId"].is_null() => {
                page.snapshot = None;
                page.navigating = true;
                page.completed = 0;
                page.requests.clear();
            }
            "Page.domContentEventFired" => {
                page.navigating = false;
                page.refresh = true;
                self.emit(id, Event::Progress(0.8));
            }
            "Page.loadEventFired" | "Page.navigatedWithinDocument" | "Page.frameStoppedLoading"
                if p["frameId"].is_null() || p["frameId"] == page.target =>
            {
                if method == "Page.navigatedWithinDocument" {
                    page.snapshot = None;
                }
                page.navigating = false;
                page.refresh = true;
                self.emit(id, Event::Loading(false));
            }
            "Page.javascriptDialogOpening" => {
                page.dialog = true;
                page.snapshot = None;
                self.emit(id, Event::Dialog(Some(Box::new(tools_ui::Dialog::new(&p)))));
            }
            "Page.javascriptDialogClosed" => {
                page.dialog = false;
                page.refresh = true;
                self.emit(id, Event::Dialog(None));
            }
            "Page.fileChooserOpened" => {
                if let Some(node) = p["backendNodeId"].as_u64() {
                    self.emit(id, Event::Upload(node, p["mode"] == "selectMultiple"));
                }
            }
            "Inspector.targetCrashed" | "Inspector.detached" => self.detach(id),
            "Runtime.exceptionThrown" => {
                let e = &p["exceptionDetails"];
                let text = e["exception"]["description"]
                    .as_str()
                    .or(e["text"].as_str())
                    .unwrap_or("脚本异常");
                self.issue(id, text);
            }
            "Runtime.consoleAPICalled" => self.console(id, &p),
            "Network.requestWillBeSent"
            | "Network.responseReceived"
            | "Network.loadingFinished"
            | "Network.loadingFailed" => self.network(id, method, &p),
            _ => (),
        }
        Ok(None)
    }
    fn detach(&mut self, id: u64) {
        let page = self.pages.get_mut(&id).unwrap();
        if !page.detached {
            page.detached = true;
            page.snapshot = None;
            page.navigating = false;
            page.streaming = false;
            self.frames.lock().unwrap().remove(&id);
            self.emit(id, Event::Error("网页已关闭，请刷新重试".into()));
        }
    }
    fn issue(&self, id: u64, text: &str) {
        self.try_emit(
            id,
            Event::Console(format!(
                "错误  {}",
                text.chars().take(600).collect::<String>()
            )),
        );
        // A noisy console must not block input or navigation updates.
        self.try_emit(id, Event::Issue(text.chars().take(600).collect()));
    }
    fn try_emit(&self, id: u64, issue: Event) {
        if self.events.try_send((id, issue)).is_ok() {
            (self.wake)();
        }
    }
}
