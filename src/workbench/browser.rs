mod address;
pub(crate) mod agent;
mod engine;
mod host;
mod input;
mod settings;
mod tools_ui;
pub(crate) use tools_ui::context_menu;
#[cfg(test)]
mod tests;
mod view;
mod viewport;
use viewport::Metrics;
pub(super) use viewport::Viewport;

use super::{ChatId, State, Tx, reader};
use crate::attachments::{Attachment, Viewer};
use crate::references::{WebContent, WebReference};
pub(crate) use address::{detected, html, web};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use engine::{Action, Engine, Event};
pub(crate) use input::{ime, key};
use rune::{El, ImageLimits, Latest, Pixels, TextEdit};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use settings::{Preferences, bind, menu, settings, trigger};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Arc,
};
pub(super) use view::view;

type DecodedFrame = Result<(u32, u32, Vec<u8>), rune::ImageError>;

#[derive(Default)]
pub(super) struct Browser {
    pub tabs: HashMap<u64, Tab>,
    pub recent: HashMap<ChatId, u64>,
    clearing: std::collections::HashSet<ChatId>,
    pool: host::Pool,
    engines: HashMap<ChatId, Engine>,
    closing: Vec<std::thread::JoinHandle<()>>,
    showing: Option<u64>,
    saves: Vec<tools_ui::Save>,
    bridges: HashMap<ChatId, agent::Bridge>,
}
#[derive(Deserialize)]
struct Element {
    selector: String,
    tag: String,
    text: String,
    size: [u32; 2],
    styles: String,
    #[serde(rename = "box")]
    rect: [f32; 4],
    #[serde(skip)]
    png: Arc<[u8]>,
}
#[derive(Default)]
pub(super) struct Tab {
    owner: ChatId,
    pub title: String,
    pub url: String,
    address: TextEdit,
    frame: Option<Pixels>,
    decoding: Latest<DecodedFrame>,
    next_frame: Option<Vec<u8>>,
    size: [u32; 2],
    viewport: Viewport,
    dpi: f32,
    back: bool,
    forward: bool,
    loading: bool,
    deferred: bool,
    error: Option<String>,
    error_expanded: bool,
    picking: bool,
    selection: Option<Element>,
    with_image: bool,
    with_styles: bool,
    issues: VecDeque<String>,
    show_issues: bool,
    console: VecDeque<String>,
    network: VecDeque<String>,
    panel: usize,
    progress: f32,
    cursor: rune::Cursor,
    dialog: Option<Box<tools_ui::Dialog>>,
    find: Option<TextEdit>,
    found: Option<bool>,
    upload: Option<(u64, bool)>,
    downloads: VecDeque<tools_ui::Download>,
    point: [f32; 2],
    preedit: String,
}
impl Tab {
    fn new(owner: ChatId) -> Self {
        Self {
            owner,
            size: [800, 600],
            dpi: 1.,
            with_image: true,
            with_styles: true,
            ..Default::default()
        }
    }
    fn fail(&mut self, message: String) {
        self.error = Some(message);
        self.error_expanded = false;
        self.loading = false;
    }
    fn begin(&mut self, url: &str) {
        self.deferred = false;
        self.url = url.into();
        self.address = TextEdit::new(url);
        self.title.clear();
        self.error = None;
        self.loading = true;
        self.selection = None;
        self.picking = false;
        self.show_issues = false;
        self.issues.clear();
        self.progress = 0.1;
        self.dialog = None;
        self.upload = None;
        self.clear_frames();
    }
    fn clear_frames(&mut self) {
        self.frame = None;
        self.decoding.cancel();
        self.next_frame = None;
    }
    fn decode(&mut self) -> bool {
        if self.decoding.is_pending() {
            return false;
        }
        let decoded = self.decoding.take();
        if let Some(data) = self.next_frame.take() {
            self.decoding.request(data, |bytes| {
                let limits = ImageLimits::new();
                rune::raster_rgba_contain(&bytes, limits.max_side(), limits.max_side(), limits)
            });
        }
        match decoded {
            Some(Ok((w, h, rgba))) => {
                // A new Image can still be awaiting GPU upload after decode. Keep one
                // streaming surface mounted and let Pixels wake it after the first frame.
                let first = self.frame.is_none();
                self.frame.get_or_insert_with(Pixels::new).set(w, h, rgba);
                first
            }
            Some(Err(error)) => {
                tracing::warn!(stage = "decode", %error, "内置浏览器画面解码失败");
                false
            }
            None => false,
        }
    }
}
impl Browser {
    pub(super) fn restore(
        &mut self,
        chat: ChatId,
        id: u64,
        url: String,
        size: [u32; 2],
        viewport: Viewport,
    ) -> Option<u64> {
        let mut page = Tab::new(chat);
        if !url.is_empty() {
            let address = address::parse(&url)?;
            page.address = TextEdit::new(&address);
            page.url = address;
            page.deferred = true;
        }
        page.size = size.map(|v| v.clamp(1, 4096));
        page.viewport = match viewport {
            Viewport::Custom(size) => Viewport::custom(size).ok()?,
            preset => preset,
        };
        self.tabs.insert(id, page);
        self.recent.insert(chat, id);
        Some(id)
    }
    pub fn disconnect(&mut self) {
        self.bridges.clear();
        self.clearing.clear();
    }
    pub fn revoke(&mut self, chat: ChatId) {
        self.bridges.remove(&chat);
    }
    pub fn adopt(&mut self, old: ChatId, chat: ChatId) {
        if let Some(engine) = self.engines.remove(&old) {
            if let Some(existing) = self.engines.get(&chat) {
                self.closing.push(engine.stop());
                for (&id, page) in &self.tabs {
                    if page.owner == old && !page.url.is_empty() && !page.deferred {
                        existing.send(id, Action::Open(page.url.clone(), page.metrics(), None));
                        if self.showing == Some(id) {
                            self.showing = None;
                        }
                    }
                }
            } else {
                self.engines.insert(chat, engine);
            }
        }
        if let Some(id) = self.recent.remove(&old) {
            self.recent.entry(chat).or_insert(id);
        }
        for tab in self.tabs.values_mut().filter(|tab| tab.owner == old) {
            tab.owner = chat;
        }
        self.bridges.remove(&old);
        self.clearing.remove(&old);
    }
    pub fn close(&mut self, id: u64) {
        let Some(tab) = self.tabs.remove(&id) else {
            return;
        };
        if self.showing == Some(id) {
            self.showing = None;
        }
        if self.recent.get(&tab.owner) == Some(&id) {
            self.recent.remove(&tab.owner);
        }
        if !self.tabs.values().any(|t| t.owner == tab.owner) {
            if let Some(engine) = self.engines.remove(&tab.owner) {
                self.closing.push(engine.stop());
            }
            self.revoke(tab.owner);
        } else if let Some(engine) = self.engines.get(&tab.owner) {
            engine.send(id, Action::Close);
        }
    }
    fn disable(&mut self) {
        self.disconnect();
        self.tabs.clear();
        self.recent.clear();
        self.showing = None;
        self.closing
            .extend(self.engines.drain().map(|(_, engine)| engine.stop()));
    }
    pub fn shutdown(&mut self) {
        self.disable();
        for worker in self.closing.drain(..) {
            let _ = worker.join();
        }
    }
    fn send(&self, id: u64, action: Action) {
        if let Some(tab) = self.tabs.get(&id)
            && let Some(engine) = self.engines.get(&tab.owner)
        {
            engine.send(id, action);
        }
    }
    fn start(
        &mut self,
        chat: ChatId,
        opening: u64,
        wake: rune::Waker,
        profile: Option<std::path::PathBuf>,
    ) -> std::io::Result<()> {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.engines.entry(chat) {
            let engine = Engine::start(self.pool.clone(), wake, profile)?;
            for (&id, tab) in &self.tabs {
                if id != opening && tab.owner == chat && !tab.url.is_empty() && !tab.deferred {
                    engine.send(id, Action::Open(tab.url.clone(), tab.metrics(), None));
                }
            }
            entry.insert(engine);
        }
        Ok(())
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.shutdown();
    }
}
fn tab(s: &mut State, id: u64) -> &mut Tab {
    s.workbench.browser.tabs.get_mut(&id).unwrap()
}
fn send(s: &State, id: u64, action: Action) {
    s.workbench.browser.send(id, action);
}
fn create(s: &mut State, chat: ChatId) -> u64 {
    let bench = &mut s.workbench;
    bench.serial += 1;
    let id = bench.serial;
    bench.browser.tabs.insert(id, Tab::new(chat));
    bench.panels.entry(chat).or_default().files.tabs.push(id);
    id
}
pub(super) fn stored(page: &Tab) -> super::StoredTab {
    super::StoredTab::Browser {
        url: page.url.clone(),
        size: page.size,
        viewport: page.viewport,
    }
}
// A page opened by a command or a link in another page must not take keyboard
// focus away from the user's draft.
pub(super) fn reveal(s: &mut State, chat: ChatId, id: u64, tx: &mut Tx) {
    let panel = s.workbench.panels.get_mut(&chat).unwrap();
    panel.files.selected = Some(id);
    panel.files.open = true;
    panel.term.maximized = false;
    s.workbench.browser.recent.insert(chat, id);
    s.workbench.mark_changed(chat, tx);
    if s.sessions.active == chat && !s.settings {
        tx.scroll_into_view(format!("file-tab-{id}"));
        tx.request_poll();
    }
}
pub fn new_tab(s: &mut State, tx: &mut Tx) {
    s.menu = None;
    let id = create(s, s.sessions.active);
    reader::select(s, id, tx);
}
pub fn toggle_panel(s: &mut State, tx: &mut Tx) {
    s.menu = None;
    if reader::active(s).is_some_and(|id| s.workbench.browser.tabs.contains_key(&id)) {
        reader::hide(s, tx);
    } else if let Some(id) = selected(s, s.sessions.active) {
        reader::select(s, id, tx);
    } else {
        new_tab(s, tx);
    }
}
fn selected(s: &State, chat: ChatId) -> Option<u64> {
    let group = &s.workbench.panels.get(&chat)?.files;
    group
        .selected
        .into_iter()
        .chain(s.workbench.browser.recent.get(&chat).copied())
        .chain(group.tabs.iter().rev().copied())
        .find(|id| s.workbench.browser.tabs.contains_key(id))
}
fn target(s: &mut State, chat: ChatId, url: &str) -> u64 {
    let existing = s
        .workbench
        .browser
        .tabs
        .iter()
        .find_map(|(&id, page)| (page.owner == chat && page.url == url).then_some(id));
    existing
        .or_else(|| selected(s, chat).filter(|id| s.workbench.browser.tabs[id].url.is_empty()))
        .unwrap_or_else(|| create(s, chat))
}
fn start_engine(s: &mut State, chat: ChatId, id: u64) -> std::io::Result<()> {
    let profile = settings::profile(s, chat)?;
    s.workbench
        .browser
        .start(chat, id, s.waker.clone().unwrap(), profile)
}
fn navigate(s: &mut State, id: u64, url: String, tx: &mut Tx) {
    let chat = s.workbench.browser.tabs[&id].owner;
    if s.workbench.browser.tabs[&id].url != url {
        s.workbench.mark_changed(chat, tx);
    }
    let result = start_engine(s, chat, id);
    let page = tab(s, id);
    page.begin(&url);
    if let Err(error) = result {
        page.fail(error.to_string());
        return;
    }
    let size = page.metrics();
    send(s, id, Action::Open(url, size, None));
    tx.request_poll();
}
pub fn open(s: &mut State, url: String, tx: &mut Tx) {
    let url = address::web(&url).map_or(url, rune_url::Url::into_string);
    s.menu = None;
    s.link_menu = None;
    s.link_preview.dismiss();
    if s.settings {
        s.toggle_settings();
    }
    let chat = s.sessions.active;
    let id = target(s, chat, &url);
    let page = &s.workbench.browser.tabs[&id];
    if page.url.is_empty() || page.error.is_some() {
        navigate(s, id, url, tx);
    }
    reader::select(s, id, tx);
}
pub fn open_html(s: &mut State, path: &Path, tx: &mut Tx) {
    if let Ok(url) = rune_url::Url::from_file_path(path) {
        open(s, url.into_string(), tx);
    } else {
        s.toast("无法读取 HTML 路径");
    }
}
pub fn handles(s: &State, url: &str) -> bool {
    let prefs = &s.prefs.browser;
    prefs.enabled
        && address::web(url).is_some_and(|u| {
            if address::local(&u) {
                prefs.local
            } else {
                prefs.web
            }
        })
}
pub(crate) fn command_shortcut(s: &State, item: &crate::items::Item) -> Option<El> {
    let prefs = &s.prefs.browser;
    if !prefs.enabled || !prefs.detect {
        return None;
    }
    let crate::items::Detail::Command(cmd) = &item.detail else {
        return None;
    };
    let url = cmd.service.get_or_init(|| {
        cmd.log(item)
            .lines()
            .rev()
            .find_map(|line| detected(line.text()))
    });
    Some(shortcut(url.as_ref()?.clone()).key(format!("preview-command-{}", item.key)))
}
pub(super) fn shortcut(url: String) -> El {
    crate::ui::icon_button(&rune_theme_opencode::icons::GLOBE, "预览本地服务")
        .size(25., 25.)
        .help(format!("预览 {url}"))
        .on_press(move |s: &mut State, tx: &mut Tx| crate::links::open(s, &url, tx))
}
pub(crate) fn revisit(s: &mut State, url: &str, tx: &mut Tx) {
    let Some(address) = address::parse(url) else {
        s.toast("引用的网页地址已失效");
        return;
    };
    if s.prefs.browser.enabled {
        open(s, address, tx);
    } else {
        crate::links::open(s, &address, tx);
    }
}
fn reference(s: &mut State, id: u64, content: WebContent, tx: &mut Tx) {
    let page = &s.workbench.browser.tabs[&id];
    let reference = WebReference {
        title: page.title.clone(),
        url: address::public_label(&page.url),
        content,
    };
    let edit = &mut s.sessions.current_mut().input.draft.text;
    let (start, end) = edit.range();
    reference.insert(edit, start..end);
    super::finish_reference(s, tx);
}
fn quote_element(s: &mut State, id: u64, tx: &mut Tx) {
    let page = tab(s, id);
    let element = page.selection.take().unwrap();
    let content = WebContent::Element {
        selector: element.selector,
        tag: element.tag,
        text: element.text,
        size: element.size,
        styles: page.with_styles.then_some(element.styles),
        screenshot: page.with_image.then(|| {
            format!(
                "data:image/png;base64,{}",
                STANDARD.encode(element.png.as_ref())
            )
        }),
    };
    reference(s, id, content, tx);
}
fn receive(s: &mut State, chat: ChatId, id: u64, event: Event, tx: &mut Tx) {
    if let Event::Stopped(message) = event {
        let browser = &mut s.workbench.browser;
        browser.engines.remove(&chat);
        for (&id, tab) in browser.tabs.iter_mut().filter(|(_, tab)| tab.owner == chat) {
            tab.fail(message.clone());
            if browser.showing == Some(id) {
                browser.showing = None;
            }
        }
        return;
    }
    let active = reader::active(s) == Some(id) && s.viewer.is_none();
    if let Event::Popup(target) = event {
        if active {
            let parent = &s.workbench.browser.tabs[&id];
            let (viewport, dpi) = (parent.viewport, parent.dpi);
            let id = create(s, chat);
            tab(s, id).viewport = viewport;
            tab(s, id).dpi = dpi;
            reveal(s, chat, id, tx);
            let page = tab(s, id);
            let size = page.metrics();
            send(s, id, Action::Attach(target));
            send(s, id, Action::Resize(size));
        } else if let Some(engine) = s.workbench.browser.engines.get(&chat) {
            engine.send(id, Action::Dismiss(target));
        }
        return;
    }
    let Some(page) = s.workbench.browser.tabs.get_mut(&id) else {
        // The tab may have closed while the browser was sending events.
        return;
    };
    match event {
        Event::Page {
            url,
            title,
            back,
            forward,
        } => {
            if page.url.is_empty() {
                tx.request_poll();
            }
            if page.url != url && (!page.address.focused || page.address.text == page.url) {
                page.address = TextEdit::new(&url);
            }
            let navigated = page.url != url;
            if navigated {
                page.selection = None;
            }
            page.url = url;
            page.title = title;
            page.back = back;
            page.forward = forward;
            if navigated {
                s.workbench.mark_changed(chat, tx);
            }
        }
        Event::Loading(value) => {
            page.loading = value;
            if value {
                page.selection = None;
                page.issues.clear();
                page.console.clear();
                page.network.clear();
                page.upload = None;
                page.found = None;
                page.progress = 0.1;
                page.error = None;
                page.show_issues = false;
            }
        }
        Event::Error(message) => {
            page.fail(message);
        }
        Event::Issue(issue) => tools_ui::append(&mut page.issues, issue, 40),
        Event::Console(line) => tools_ui::append(&mut page.console, line, 250),
        Event::Network(line) => tools_ui::append(&mut page.network, line, 250),
        Event::Cursor(cursor) => page.cursor = cursor,
        Event::Progress(value) => page.progress = page.progress.max(value),
        Event::Dialog(dialog) => {
            page.dialog = dialog;
            if active && page.dialog.as_ref().is_some_and(|d| d.prompt.is_some()) {
                tx.focus("web-prompt", false);
            }
        }
        Event::Found(found) => page.found = Some(found),
        Event::Upload(node, multiple) => page.upload = Some((node, multiple)),
        Event::Download(file) => page.downloads.push_back(file),
        Event::Clipboard(text) if active => tx.copy(text),
        Event::Screenshot(bytes) if active => {
            s.viewer = Some(Viewer::new(
                &Attachment::Clipboard {
                    name: "网页截图.png".into(),
                    bytes,
                },
                None,
            ));
        }
        Event::Element(element) if active => {
            page.selection = Some(element);
            page.picking = false;
        }
        _ => (),
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = agent::poll(s, tx);
    changed |= tools_ui::poll_saves(s);
    let active = reader::active(s)
        .filter(|_| s.viewer.is_none() && tx.window_visible() && s.desktop.tray.visible());
    if let Some(id) = active
        && let Some(page) = s.workbench.browser.tabs.get(&id)
        && page.deferred
    {
        navigate(s, id, page.url.clone(), tx);
        changed = true;
    }
    s.workbench
        .browser
        .closing
        .retain(|worker| !worker.is_finished());
    let browser = &s.workbench.browser;
    if browser.engines.is_empty() {
        return changed;
    }
    let visible = active.filter(|id| {
        browser
            .tabs
            .get(id)
            .is_some_and(|p| !p.url.is_empty() && browser.engines.contains_key(&p.owner))
    });
    let browser = &mut s.workbench.browser;
    if browser.showing != visible {
        if let Some(id) = browser.showing {
            browser.send(id, Action::Show(false));
            browser.tabs.get_mut(&id).unwrap().clear_frames();
        }
        if let Some(id) = visible {
            let page = browser.tabs.get_mut(&id).unwrap();
            page.decoding.set_waker(s.waker.clone().unwrap());
            browser.send(id, Action::Show(true));
        }
        browser.showing = visible;
    }
    let mut events = Vec::new();
    for (&chat, engine) in &browser.engines {
        engine.set_agent_active(browser.bridges.contains_key(&chat));
        events.extend(
            engine
                .events
                .try_iter()
                .take(engine::EVENT_CAPACITY)
                .map(|(id, event)| (chat, id, event)),
        );
        for (id, bytes) in engine.frames() {
            if Some(id) == visible
                && let Some(page) = browser.tabs.get_mut(&id)
            {
                page.next_frame = Some(bytes);
            }
        }
    }
    if let Some(id) = visible {
        changed |= browser.tabs.get_mut(&id).unwrap().decode();
    }
    for (chat, id, event) in events {
        receive(s, chat, id, event, tx);
        changed |= chat == s.sessions.active;
    }
    changed
}
