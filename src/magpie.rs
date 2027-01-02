use crate::ChatId;
use crate::{State, chat::Chat};
use rune::{Tx, Waker};
use serde::Deserialize;
use std::{
    io::Read,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
use ureq::{
    Agent,
    tls::{TlsConfig, TlsProvider},
};

const ONESHOT_TIMEOUT_SECS: u64 = 4;
const LONG_POLL_WAIT_SECS: u64 = 12;
const LONG_POLL_TIMEOUT_SECS: u64 = LONG_POLL_WAIT_SECS + 5;
const ERROR_BACKOFF_SECS: f64 = 15.0;
const RESPONSE_LIMIT: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub seq: u64,
    pub id: Option<u64>,
    pub model: String,
    pub effort: Option<String>,
    pub served: Option<String>,
    pub done: bool,
    pub status: Option<u16>,
}

impl Route {
    pub fn split_model(&self) -> (Option<&str>, &str) {
        match self.model.split_once('/') {
            Some((provider, model)) if !provider.is_empty() && !model.is_empty() => {
                (Some(provider), model)
            }
            _ => (None, self.model.as_str()),
        }
    }

    pub fn succeeded(&self) -> bool {
        self.status.is_none_or(|code| code < 400)
    }
}

#[derive(Deserialize)]
struct RouteResponse {
    seq: Option<u64>,
    route: Option<RawRoute>,
}

#[derive(Deserialize)]
struct RawRoute {
    id: Option<u64>,
    model: Option<String>,
    effort: Option<String>,
    served: Option<String>,
    done: Option<bool>,
    status: Option<u16>,
}

enum Outcome {
    Route(Route),
    Empty { seq: u64 },
    Failed,
}

struct Inflight {
    chat: ChatId,
    thread: String,
    long_poll: bool,
    rx: Receiver<Outcome>,
}

#[derive(Default)]
pub struct Watcher {
    inflight: Option<Inflight>,
    final_sync: Option<ChatId>,
    backoff_until: Option<f64>,
}

impl Watcher {
    pub fn reset(&mut self) {
        self.inflight = None;
        self.final_sync = None;
        self.backoff_until = None;
    }

    pub fn invalidate(&mut self, chat: ChatId) {
        self.inflight.take_if(|job| job.chat == chat);
        self.final_sync.take_if(|id| *id == chat);
    }
    pub fn request_final_sync(&mut self, chat: ChatId) {
        self.final_sync = Some(chat);
        self.backoff_until = None;
    }
}

pub fn is_provider(s: &State, provider: &str) -> bool {
    let entry = &s.config.values["model_providers"][provider];
    provider.eq_ignore_ascii_case("magpie")
        || entry["name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case("magpie"))
}

pub fn base_url(s: &State, chat: &Chat) -> Option<String> {
    let provider = chat
        .runtime
        .provider
        .as_deref()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            s.config.values["model_provider"]
                .as_str()
                .filter(|v| !v.is_empty())
        })?;
    if !is_provider(s, provider) {
        return None;
    }
    let entry = &s.config.values["model_providers"][provider];
    let raw = entry["base_url"].as_str()?.trim().trim_end_matches('/');
    if raw.starts_with("http://") || raw.starts_with("https://") {
        Some(raw.to_owned())
    } else {
        None
    }
}

fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn route_url(base: &str, session: &str, after: Option<u64>, wait: Option<u64>) -> String {
    let mut url = format!("{base}/magpie/route?session={}", encode_query(session));
    if let Some(seq) = after {
        use std::fmt::Write;
        let _ = write!(url, "&after={seq}");
    }
    if let Some(secs) = wait {
        use std::fmt::Write;
        let _ = write!(url, "&wait={secs}");
    }
    url
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.and_then(|s| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn parse_response(bytes: &[u8], fallback_seq: u64) -> Option<Outcome> {
    let parsed: RouteResponse = serde_json::from_slice(bytes).ok()?;
    let seq = parsed.seq.unwrap_or(fallback_seq);
    let Some(raw) = parsed.route else {
        return Some(Outcome::Empty { seq });
    };
    let Some(model) = non_empty(raw.model) else {
        return Some(Outcome::Empty { seq });
    };
    Some(Outcome::Route(Route {
        seq,
        id: raw.id,
        model,
        effort: non_empty(raw.effort),
        served: non_empty(raw.served),
        done: raw.done.unwrap_or(false),
        status: raw.status,
    }))
}

fn shared_agent() -> &'static Agent {
    static AGENT: std::sync::OnceLock<Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .build(),
            )
            .http_status_as_error(false)
            .max_redirects(2)
            .timeout_connect(Some(Duration::from_secs(3)))
            .build()
            .into()
    })
}

fn fetch(url: &str, timeout_secs: u64, fallback_seq: u64) -> Outcome {
    let Ok(response) = shared_agent()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .header("User-Agent", concat!("Ciel/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/json")
        .call()
    else {
        return Outcome::Failed;
    };
    if response.status().as_u16() != 200 {
        return Outcome::Failed;
    }
    let mut bytes = Vec::new();
    if response
        .into_body()
        .into_reader()
        .take(RESPONSE_LIMIT)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return Outcome::Failed;
    }
    parse_response(&bytes, fallback_seq).unwrap_or(Outcome::Failed)
}

fn spawn(
    waker: Waker,
    chat: ChatId,
    thread: String,
    base: &str,
    after: Option<u64>,
    wait: Option<u64>,
) -> Option<Inflight> {
    let url = route_url(base, &thread, after, wait);
    let timeout = if wait.is_some() {
        LONG_POLL_TIMEOUT_SECS
    } else {
        ONESHOT_TIMEOUT_SECS
    };
    let fallback_seq = after.unwrap_or_default();
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("ciel-magpie-route".into())
        .spawn(move || {
            let outcome = fetch(&url, timeout, fallback_seq);
            if tx.send(outcome).is_ok() {
                waker();
            }
        })
        .ok()?;
    Some(Inflight {
        chat,
        thread,
        long_poll: wait.is_some(),
        rx,
    })
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;

    if let Some(outcome) = s
        .magpie
        .inflight
        .as_ref()
        .and_then(|job| match job.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Outcome::Failed),
        })
    {
        let job = s.magpie.inflight.take().unwrap();
        let c = &mut s.sessions[job.chat];
        if c.meta.thread.as_deref() == Some(job.thread.as_str()) {
            match outcome {
                Outcome::Route(route) => {
                    c.runtime.route_seq = c.runtime.route_seq.max(route.seq);
                    c.runtime.route_fetched = true;
                    s.magpie.backoff_until = None;
                    let keep_existing = !c.busy()
                        && route.done
                        && !route.succeeded()
                        && c.runtime.route.as_ref().is_some_and(Route::succeeded);
                    if !keep_existing && c.runtime.route.as_ref() != Some(&route) {
                        c.runtime.route = Some(route);
                        changed = true;
                    }
                }
                Outcome::Empty { seq } => {
                    c.runtime.route_seq = c.runtime.route_seq.max(seq);
                    c.runtime.route_fetched = true;
                    s.magpie.backoff_until = None;
                }
                Outcome::Failed => {
                    c.runtime.route_fetched = true;
                    s.magpie.backoff_until = Some(now + ERROR_BACKOFF_SECS);
                }
            }
        }
    }

    let id = s.sessions.active;
    let c = &s.sessions[id];
    let busy = c.busy();
    let thread = c.meta.thread.as_ref().filter(|_| !c.meta.deleted).cloned();

    // Detach stale in-flight poll when the user switches chats or the turn finishes.
    if let Some(job) = &s.magpie.inflight {
        let stale_chat = job.chat != id || thread.as_deref() != Some(job.thread.as_str());
        let stale_poll = job.long_poll && !busy;
        if stale_chat || stale_poll {
            s.magpie.inflight = None;
        }
    }

    if s.magpie.inflight.is_some() {
        return changed;
    }

    let Some(thread) = thread else {
        return changed;
    };
    let Some(base) = base_url(s, c) else {
        return changed;
    };
    let Some(waker) = s.waker.clone() else {
        return changed;
    };

    if let Some(until) = s.magpie.backoff_until {
        if now < until {
            if busy {
                tx.wake_at(until);
            }
            return changed;
        }
        s.magpie.backoff_until = None;
    }

    let need_final = s.magpie.final_sync == Some(id) && !busy;
    if need_final {
        s.magpie.final_sync = None;
        s.magpie.inflight = spawn(waker, id, thread, &base, None, None);
    } else if busy {
        let (after, wait) = if c.runtime.route_fetched {
            (Some(c.runtime.route_seq), Some(LONG_POLL_WAIT_SECS))
        } else {
            (None, None)
        };
        s.magpie.inflight = spawn(waker, id, thread, &base, after, wait);
    } else if !c.runtime.route_fetched {
        s.magpie.inflight = spawn(waker, id, thread, &base, None, None);
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn resolves_magpie_base_url_only_for_magpie_provider() {
        let mut s = State::new();
        s.config.values = json!({
            "model_provider": "openai",
            "model_providers": {
                "magpie": { "name": "magpie", "base_url": "http://127.0.0.1:3425/v1/" },
                "custom-gw": { "name": "Magpie", "base_url": "http://127.0.0.1:4000/v1" },
                "openai": { "name": "openai", "base_url": "https://api.openai.com/v1" }
            }
        });
        assert_eq!(base_url(&s, s.current()), None);
        s.sessions[ChatId(0)].runtime.provider = Some("magpie".into());
        assert_eq!(
            base_url(&s, s.current()).as_deref(),
            Some("http://127.0.0.1:3425/v1")
        );
        s.sessions[ChatId(0)].runtime.provider = Some("custom-gw".into());
        assert_eq!(
            base_url(&s, s.current()).as_deref(),
            Some("http://127.0.0.1:4000/v1")
        );
    }

    #[test]
    fn polls_local_magpie_route_and_long_polls_updates_during_busy_turn() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let responses = [
                json!({
                    "session": "sess-1",
                    "seq": 10,
                    "route": {
                        "id": 1,
                        "asked": "group/auto-route",
                        "asked_effort": "medium",
                        "model": "anzhiyu/gpt-6.3-astra",
                        "effort": "high",
                        "served": "gpt-6.3-astra",
                        "done": false,
                        "status": 200
                    }
                }),
                json!({
                    "session": "sess-1",
                    "seq": 11,
                    "route": {
                        "id": 2,
                        "asked": "group/auto-route",
                        "asked_effort": "medium",
                        "model": "ai-hub/gpt-6.3-astra",
                        "effort": "xhigh",
                        "served": "gpt-6.3-astra-preview",
                        "done": true,
                        "status": 200
                    }
                }),
            ];
            let mut seen_queries = Vec::new();
            for body in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                seen_queries.push(line);
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let payload = body.to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream.write_all(reply.as_bytes()).unwrap();
            }
            seen_queries
        });

        let mut s = State::new();
        let (wake, ready) = mpsc::channel();
        s.waker = Some(std::sync::Arc::new(move || {
            let _ = wake.send(());
        }));
        s.config.values = json!({
            "model_provider": "magpie",
            "model_providers": {
                "magpie": { "name": "magpie", "base_url": format!("http://{addr}/v1") }
            }
        });
        s.sessions[ChatId(0)].meta.thread = Some("sess-1".into());
        s.sessions[ChatId(0)].runtime.provider = Some("magpie".into());
        s.sessions[ChatId(0)].turn_state.id = Some("t1".into());

        let mut tx = Tx::default();
        // 1st poll triggers initial one-shot route query.
        poll(&mut s, 0.0, &mut tx);
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        // 2nd poll applies 1st route AND immediately starts long-poll with after=10&wait=12.
        assert!(poll(&mut s, 0.1, &mut tx));
        let route1 = s.sessions[ChatId(0)].runtime.route.as_ref().unwrap();
        assert_eq!(route1.model, "anzhiyu/gpt-6.3-astra");
        assert_eq!(route1.effort.as_deref(), Some("high"));
        assert_eq!(route1.split_model(), (Some("anzhiyu"), "gpt-6.3-astra"));

        // Long-poll returns updated route.
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        s.sessions[ChatId(0)].turn_state.id = None;
        assert!(poll(&mut s, 0.2, &mut tx));
        let route2 = s.sessions[ChatId(0)].runtime.route.as_ref().unwrap();
        assert_eq!(route2.model, "ai-hub/gpt-6.3-astra");
        assert_eq!(route2.effort.as_deref(), Some("xhigh"));
        assert_eq!(route2.served.as_deref(), Some("gpt-6.3-astra-preview"));
        assert!(route2.done);

        let queries = server.join().unwrap();
        assert!(queries[0].contains("/v1/magpie/route?session=sess-1 "));
        assert!(queries[1].contains("/v1/magpie/route?session=sess-1&after=10&wait=12"));
    }
}
