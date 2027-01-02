mod github;
pub(crate) mod local;
mod view;
mod web;

use crate::ChatId;
use crate::{
    State,
    links::{self, Target},
    media::ImageLoad,
};
use rune::{El, Tx};
use std::{collections::VecDeque, path::PathBuf, rc::Rc, sync::mpsc, thread};

const OPEN_DELAY: f64 = 0.4;
const CLOSE_DELAY: f64 = 0.15;
const CAPACITY: usize = 128;
const IMAGE_CAPACITY: usize = 16;
const WORKERS: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    BlockedPrivate,
    Timeout,
    Tls,
    HttpStatus(u16),
    TooManyRedirects,
    Network,
    UnsupportedContent,
    NotFound,
    PermissionDenied,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Route {
    Thread(String),
    Web(rune_url::Url),
    Github(rune_url::Url, github::Link),
    File(PathBuf, Option<local::Location>),
}
impl Route {
    fn resolve(s: &State, address: &str) -> Option<Self> {
        if let Some(thread) = links::thread_id(address) {
            return Some(Self::Thread(thread.into()));
        }
        match Target::resolve(address, &s.current().workspace.project).ok()? {
            Target::Web(address) if s.prefs.link_preview_web => {
                let url = rune_url::Url::parse(&address).ok()?;
                if let Some(link) = github::Link::parse(&url) {
                    return Some(Self::Github(url, link));
                }
                matches!(url.scheme(), "http" | "https").then_some(Self::Web(url))
            }
            Target::Local(path) if s.prefs.link_preview_local => {
                Some(Self::File(path, local::split_location(address).1))
            }
            _ => None,
        }
    }
    fn fetch(&self) -> Result<Fetched, Failure> {
        match self {
            Self::Web(url) => web::fetch_result(url),
            Self::Github(url, link) => github::fetch(link, url).ok_or_else(|| {
                if !web::is_allowed(url) {
                    Failure::BlockedPrivate
                } else {
                    Failure::Unavailable
                }
            }),
            Self::File(path, loc) => {
                local::fetch(path, *loc).ok_or_else(|| match std::fs::metadata(path) {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Failure::NotFound,
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                        Failure::PermissionDenied
                    }
                    _ => Failure::Unavailable,
                })
            }
            Self::Thread(_) => unreachable!("thread previews use the session RPC"),
        }
    }
}
enum Content {
    File(local::FileInfo),
    Web(web::Page),
    Github(github::Details),
}
enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}
struct Fetched {
    content: Content,
    image: Option<Source>,
}
struct Card {
    content: Content,
    image: Option<rune::Image>,
}
impl Fetched {
    fn decode(self, cache: &rune::ImageCache) -> Rc<Card> {
        let image = self.image.map(|source| match source {
            Source::Bytes(bytes) => cache.load_scaled(bytes, 512., 1.),
            Source::File(path) => cache.file_scaled(path, 512., 1.),
        });
        Rc::new(Card {
            content: self.content,
            image,
        })
    }
}
type ResultCard = Result<Rc<Card>, Failure>;
struct Entry {
    route: Route,
    expires: f64,
    card: ResultCard,
}
#[derive(Default)]
struct Cache(VecDeque<Entry>);
impl Cache {
    fn get(&mut self, route: &Route, now: f64) -> Option<ResultCard> {
        let index = self.0.iter().position(|item| &item.route == route)?;
        let item = self.0.remove(index).unwrap();
        if item.expires <= now {
            return None;
        }
        let card = item.card.clone();
        self.0.push_back(item);
        Some(card)
    }
    fn put(&mut self, route: Route, card: ResultCard, now: f64) {
        self.0
            .retain(|item| item.expires > now && item.route != route);
        if self.0.len() == CAPACITY {
            self.0.pop_front();
        }
        let expires = now + if card.is_ok() { 900. } else { 90. };
        self.0.push_back(Entry {
            route,
            card,
            expires,
        });
        let mut images = self
            .0
            .iter()
            .filter(|e| e.card.as_ref().ok().is_some_and(|c| c.image.is_some()))
            .count();
        if images > IMAGE_CAPACITY {
            let mut i = 0;
            while i < self.0.len() && images > IMAGE_CAPACITY {
                if self.0[i]
                    .card
                    .as_ref()
                    .ok()
                    .is_some_and(|c| c.image.is_some())
                {
                    self.0.remove(i);
                    images -= 1;
                } else {
                    i += 1;
                }
            }
        }
    }
    fn remove(&mut self, route: &Route) {
        self.0.retain(|item| &item.route != route);
    }
    fn trim(&mut self, now: f64, visible: bool) {
        if !visible {
            self.0.clear();
            return;
        }
        self.0.retain(|item| item.expires > now);
    }
}

enum Phase {
    Waiting(f64),
    Loading,
    Ready(ResultCard),
    Thread,
}
struct Hover {
    token: u64,
    chat: ChatId,
    address: String,
    route: Route,
    rect: [f32; 4],
    phase: Phase,
    on_link: bool,
    on_card: bool,
    close_at: Option<f64>,
    decoding: Option<ImageLoad>,
}
impl Hover {
    fn display(&mut self, card: ResultCard) {
        self.decoding = card
            .as_ref()
            .ok()
            .and_then(|c| c.image.clone())
            .map(ImageLoad::new);
        self.phase = Phase::Ready(card);
    }
    fn keep_alive(&mut self, tx: &mut Tx) {
        self.close_at = if self.on_link || self.on_card {
            None
        } else {
            let due = tx.clock() + CLOSE_DELAY;
            tx.wake_at(due);
            Some(due)
        };
    }
}
struct Job {
    token: u64,
    route: Route,
    result: mpsc::Receiver<Result<Fetched, Failure>>,
}
#[derive(Default)]
pub struct Previews {
    serial: u64,
    active: Option<Hover>,
    cache: Cache,
    running: Vec<Job>,
}
impl Previews {
    pub fn dismiss(&mut self) -> bool {
        self.active.take().is_some()
    }
    pub fn trim_memory(&mut self, now: f64, visible: bool) {
        if !visible {
            self.active = None;
        }
        self.cache.trim(now, visible);
    }
    fn card_hover(&mut self, token: u64, inside: bool, tx: &mut Tx) {
        if let Some(h) = &mut self.active
            && h.token == token
        {
            h.on_card = inside;
            h.keep_alive(tx);
        }
    }
    fn retry(&mut self, token: u64, tx: &mut Tx) {
        let Some(h) = &mut self.active else {
            return;
        };
        if h.token != token || !matches!(h.phase, Phase::Ready(Err(_))) {
            return;
        }
        self.cache.remove(&h.route);
        self.running.retain(|job| job.route != h.route);
        h.phase = Phase::Loading;
        h.decoding = None;
        h.close_at = None;
        tx.request_poll();
    }
    fn finish(&mut self, token: u64, route: Route, card: ResultCard, now: f64) -> bool {
        self.cache.put(route.clone(), card.clone(), now);
        if let Some(h) = &mut self.active
            && h.token == token
            && h.route == route
        {
            h.display(card);
            return true;
        }
        false
    }
    fn collect(&mut self, cache: &rune::ImageCache, now: f64) -> bool {
        let mut changed = false;
        for i in (0..self.running.len()).rev() {
            let card = match self.running[i].result.try_recv() {
                Ok(Ok(data)) => Ok(data.decode(cache)),
                Ok(Err(failure)) => Err(failure),
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => Err(Failure::Unavailable),
            };
            let job = self.running.swap_remove(i);
            changed |= self.finish(job.token, job.route, card, now);
        }
        changed
    }
}
pub fn blocked(s: &State) -> bool {
    s.settings
        || s.menu.is_some()
        || s.viewer.is_some()
        || s.link_menu.is_some()
        || s.desktop.tray.dialog_open()
        || s.updater.open
}
pub fn hover(s: &mut State, address: Option<&str>, rect: Option<[f32; 4]>, tx: &mut Tx) {
    let Some((address, rect)) = address.zip(rect) else {
        if let Some(h) = &mut s.link_preview.active {
            if matches!(h.phase, Phase::Waiting(_)) {
                s.link_preview.dismiss();
            } else {
                h.on_link = false;
                h.keep_alive(tx);
            }
        }
        return;
    };
    let address = address.trim();
    if blocked(s) || tx.pressing() {
        s.link_preview.dismiss();
        return;
    }
    let Some(route) = Route::resolve(s, address) else {
        s.link_preview.dismiss();
        return;
    };
    s.tip = None;
    let previews = &mut s.link_preview;
    if let Some(h) = &mut previews.active
        && h.rect == rect
        && h.address == address
        && h.chat == s.sessions.active
    {
        h.on_link = true;
        h.keep_alive(tx);
        return;
    }
    previews.serial += 1;
    let due = tx.clock() + OPEN_DELAY;
    previews.active = Some(Hover {
        token: previews.serial,
        chat: s.sessions.active,
        address: address.into(),
        route,
        rect,
        phase: Phase::Waiting(due),
        on_link: true,
        on_card: false,
        close_at: None,
        decoding: None,
    });
    tx.wake_at(due);
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.link_preview.running.is_empty() {
        changed = s.link_preview.collect(s.cache.as_ref().unwrap(), now);
    }
    let Some(h) = &s.link_preview.active else {
        return changed;
    };
    if blocked(s)
        || s.tip.is_some()
        || h.chat != s.sessions.active
        || h.close_at.is_some_and(|due| due <= now)
    {
        return s.link_preview.dismiss();
    }
    let previews = &mut s.link_preview;
    let h = previews.active.as_mut().unwrap();
    if let Some(due) = h.close_at {
        tx.wake_at(due);
    }
    if let Phase::Waiting(due) = h.phase {
        if now < due {
            tx.wake_at(due);
            return changed;
        }
        if let Route::Thread(id) = &h.route {
            h.phase = Phase::Thread;
            let id = id.clone();
            s.preview_thread(&id);
            return true;
        }
        if let Some(card) = previews.cache.get(&h.route, now) {
            h.display(card);
            return true;
        }
        h.phase = Phase::Loading;
        changed = true;
    }
    if !matches!(h.phase, Phase::Loading) {
        return h.decoding.as_mut().is_some_and(ImageLoad::poll) || changed;
    }
    // Only the visible request waits for a slot. A new hover replaces it immediately.
    if let Some(job) = previews.running.iter_mut().find(|job| job.route == h.route) {
        job.token = h.token;
    } else if previews.running.len() < WORKERS && h.close_at.is_none() {
        let (send, result) = mpsc::channel();
        let wake = s.waker.clone().unwrap();
        let route = h.route.clone();
        thread::spawn(move || {
            if send.send(route.fetch()).is_ok() {
                wake();
            }
        });
        previews.running.push(Job {
            token: h.token,
            route: h.route.clone(),
            result,
        });
    }
    changed
}
pub fn view(s: &State) -> Option<El> {
    let h = s.link_preview.active.as_ref()?;
    view::card(s, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn enter(s: &mut State, url: &str) {
        hover(s, Some(url), Some([1.; 4]), &mut Tx::default());
    }
    #[test]
    fn routes_only_enabled_targets() {
        let mut s = State::new();
        assert!(matches!(
            Route::resolve(&s, "src/main.rs:8"),
            Some(Route::File(_, Some(_)))
        ));
        s.prefs.link_preview_local = false;
        for url in [
            "src/main.rs",
            "https://github.com/a/b",
            "mailto:a@b",
            "file://server/a",
            "javascript:bad",
        ] {
            assert!(Route::resolve(&s, url).is_none());
        }
        s.prefs.link_preview_web = true;
        assert!(matches!(
            Route::resolve(&s, "https://github.com/acme/tool/issues/1"),
            Some(Route::Github(..))
        ));
        assert!(matches!(
            Route::resolve(&s, "https://example.com/a.png"),
            Some(Route::Web(_))
        ));
        assert!(Route::resolve(&s, "mailto:a@b").is_none());
        enter(&mut s, "https://example.com");
        hover(&mut s, None, None, &mut Tx::default());
        assert!(!poll(&mut s, 1., &mut Tx::default()));
        assert!(s.link_preview.running.is_empty());
        assert_eq!(
            Route::resolve(&s, "codex://threads/abc"),
            Some(Route::Thread("abc".into()))
        );
    }
    #[test]
    fn debounce_and_crossing_to_card() {
        let mut s = State::new();
        let mut tx = Tx::default();
        enter(&mut s, "src/main.rs");
        assert!(!poll(&mut s, 0.39, &mut tx));
        hover(&mut s, None, None, &mut tx);
        assert!(!poll(&mut s, 1., &mut tx));
        assert!(s.link_preview.running.is_empty());
        enter(&mut s, "codex://threads/test");
        assert!(poll(&mut s, 0.4, &mut tx));
        hover(&mut s, None, None, &mut tx);
        let token = s.link_preview.serial;
        s.link_preview.card_hover(token, true, &mut tx);
        poll(&mut s, 0.9, &mut tx);
        assert!(s.link_preview.active.is_some());
        s.link_preview.card_hover(token, false, &mut tx);
        assert!(!poll(&mut s, tx.clock() + 0.14, &mut tx));
        assert!(poll(&mut s, tx.clock() + 0.16, &mut tx));
        assert!(s.link_preview.active.is_none());
    }
    #[test]
    fn stale_results_only_populate_the_bounded_cache() {
        let mut s = State::new();
        enter(&mut s, "src/main.rs");
        let key = Route::resolve(&s, "src/main.rs").unwrap();
        let token = s.link_preview.serial;
        enter(&mut s, "Cargo.toml");
        let p = &mut s.link_preview;
        assert!(!p.finish(token, key.clone(), Err(Failure::Unavailable), 0.));
        assert!(matches!(
            p.active.as_ref().unwrap().phase,
            Phase::Waiting(_)
        ));
        assert!(matches!(
            p.cache.get(&key, 89.),
            Some(Err(Failure::Unavailable))
        ));
        assert!(p.cache.get(&key, 90.).is_none());
        let file = local::fetch(std::path::Path::new("Cargo.toml"), None).unwrap();
        let card = Rc::new(Card {
            content: file.content,
            image: None,
        });
        p.cache.put(key.clone(), Ok(card), 0.);
        for i in 1..CAPACITY {
            p.cache.put(
                Route::File(i.to_string().into(), None),
                Err(Failure::NotFound),
                0.,
            );
        }
        assert!(p.cache.get(&key, 1.).is_some());
        p.cache
            .put(Route::File("last".into(), None), Err(Failure::NotFound), 1.);
        assert!(p.cache.get(&Route::File("1".into(), None), 2.).is_none());
        assert!(p.cache.get(&key, 899.).is_some());
        assert!(p.cache.get(&key, 900.).is_none());
    }
    #[test]
    fn overlays_and_timeline_scroll_end_hover() {
        let mut rt = crate::app().headless_runtime((1040., 740.), rune::Env::new(true, 1.));
        crate::timeline::sticky_demo(&mut rt.state);
        rt.frame(0.);
        rt.settle_all();
        let show = |s: &mut State, tx: &mut Tx| {
            hover(
                s,
                Some("codex://threads/test"),
                Some([320., 50., 40., 17.]),
                tx,
            );
            poll(s, tx.clock() + OPEN_DELAY, tx);
        };
        rt.update(show);
        rt.frame(0.);
        assert!(rt.find("link-preview").is_some());
        let (x, y) = rt.find("timeline").unwrap();
        rt.wheel(x, y, 100.);
        rt.frame(1. / 60.);
        assert!(rt.state.link_preview.active.is_none());
        rt.settle_all();
        rt.update(show);
        rt.update(|s, tx| {
            s.menu = Some(crate::Menu::File);
            poll(s, tx.clock(), tx);
        });
        assert!(rt.state.link_preview.active.is_none());
    }
    #[test]
    fn markdown_hover_keeps_actions_live_and_copies_target() {
        let mut rt = crate::app().headless_runtime((1040., 940.), rune::Env::new(true, 1.));
        let clip = rune::clipboard::memory();
        rt.use_clipboard(&clip);
        crate::timeline::demo(&mut rt.state);
        rt.state.sessions[ChatId(0)].history.items[3].body = "[源码](src/main.rs#L10-L14)".into();
        rt.frame(0.);
        let (x, y) = rt.find("src/main.rs#L10-L14").unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.2);
        assert!(rt.find("link-preview").is_none());
        rt.frame(0.45);
        let (x, y) = rt.find("link-preview").unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.5);
        rt.frame(0.8);
        rt.click("preview-copy");
        assert_eq!(
            clip.text().as_deref().map(String::as_str),
            Some("src/main.rs#L10-L14")
        );
        assert!(rt.state.link_preview.active.is_none());
    }

    #[test]
    fn failed_preview_displays_reason_and_retry_requeues_fetch() {
        let mut rt = crate::app().headless_runtime((1040., 740.), rune::Env::new(true, 1.));
        rt.state.prefs.link_preview_web = true;
        rt.frame(0.);
        rt.settle_all();
        rt.update(|s, tx| {
            hover(
                s,
                Some("https://example.com/private"),
                Some([320., 50., 80., 17.]),
                tx,
            );
            let token = s.link_preview.serial;
            let route = Route::resolve(s, "https://example.com/private").unwrap();
            s.link_preview
                .finish(token, route, Err(Failure::HttpStatus(403)), tx.clock());
            s.link_preview.card_hover(token, true, tx);
        });
        rt.frame(0.05);
        assert!(rt.find("link-preview").is_some());
        assert!(rt.find("preview-failure-reason").is_some());
        assert!(rt.find("preview-retry").is_some());
        let reason_text = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("preview-failure-reason"))
            .and_then(|e| e.text)
            .expect("failure reason text");
        assert!(reason_text.contains("权限") || reason_text.contains("登录"));

        let route = Route::resolve(&rt.state, "https://example.com/private").unwrap();
        assert!(rt.state.link_preview.cache.get(&route, 1.).is_some());
        rt.click("preview-retry");
        rt.frame(0.02);
        let h = rt.state.link_preview.active.as_ref().expect("preview stays open on retry");
        assert!(matches!(h.phase, Phase::Loading));
        assert!(rt.state.link_preview.cache.get(&route, 1.).is_none());
    }
}
