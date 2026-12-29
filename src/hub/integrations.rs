use super::*;
use crate::items::{Detail, Item};
use rune::{El, SurfaceFit, el, row};
use std::{cell::RefCell, collections::HashSet, path::Path, sync::mpsc, time::Duration};

pub struct Call {
    server: String,
    connector: String,
    name: String,
    plugin: String,
}
impl Call {
    pub fn parse(item: &Value) -> Self {
        let app = &item["appContext"];
        Self {
            server: string(&item["server"]).into(),
            connector: string(&app["connectorId"]).into(),
            name: string(&app["appName"]).into(),
            plugin: string(&item["pluginId"]).into(),
        }
    }
}
struct Brand {
    name: String,
    icon: Option<String>,
}
#[derive(Default)]
pub(super) struct Catalog {
    apps: HashMap<String, Brand>,
    servers: HashMap<String, Brand>,
    icons: RefCell<Icons>,
    cursors: HashSet<(Op, String)>,
}
fn icon(v: &Value) -> Option<String> {
    for key in ["iconDarkAssets", "logoUrlDark", "iconAssets", "logoUrl"] {
        if let Some(url) = v[key]
            .as_str()
            .or_else(|| v[key].as_object()?.values().find_map(Value::as_str))
            && !url.is_empty()
        {
            return Some(url.into());
        }
    }
    list(&v["icons"])
        .iter()
        .find_map(|i| i["src"].as_str().map(str::to_owned))
}
impl Catalog {
    pub(super) fn update(&mut self, op: Op, r: &Value) {
        for v in list(&r["data"]) {
            if matches!(op, Op::Brands | Op::Servers) {
                let info = &v["serverInfo"];
                let server = string(&v["name"]);
                let name = info["title"]
                    .as_str()
                    .or_else(|| info["name"].as_str())
                    .unwrap_or(server);
                for key in [server, string(&v["pluginId"])] {
                    if !key.is_empty() {
                        self.servers.insert(
                            key.into(),
                            Brand {
                                name: name.into(),
                                icon: icon(info),
                            },
                        );
                    }
                }
            } else if let (Some(id), Some(name)) = (v["id"].as_str(), v["name"].as_str()) {
                self.apps.insert(
                    id.into(),
                    Brand {
                        name: name.into(),
                        icon: icon(v),
                    },
                );
            }
        }
        for v in list(&r["apps"]) {
            if let (Some(id), Some(name)) = (v["id"].as_str(), v["runtimeName"].as_str()) {
                self.apps.entry(id.into()).or_insert_with(|| Brand {
                    name: name.into(),
                    icon: None,
                });
            }
        }
    }
    fn brand<'a>(&'a self, c: &'a Call) -> (&'a str, Option<&'a str>) {
        let app = self
            .apps
            .get(&c.connector)
            .or_else(|| self.apps.get(&c.plugin));
        let server = self
            .servers
            .get(&c.server)
            .or_else(|| self.servers.get(&c.plugin));
        let name = app
            .map(|a| a.name.as_str())
            .or_else(|| (!c.name.is_empty()).then_some(c.name.as_str()))
            .or_else(|| server.map(|a| a.name.as_str()))
            .or_else(|| {
                [&c.server, &c.connector, &c.plugin]
                    .into_iter()
                    .find(|v| !v.is_empty())
                    .map(String::as_str)
            })
            .unwrap_or("MCP");
        (
            name,
            app.and_then(|a| a.icon.as_deref())
                .or_else(|| server?.icon.as_deref()),
        )
    }
}
#[derive(Default)]
struct Icons {
    worker: Option<Worker>,
    images: HashMap<String, Option<rune::Image>>,
}
struct Worker {
    requests: mpsc::Sender<String>,
    results: mpsc::Receiver<(String, Vec<u8>)>,
}
impl Worker {
    fn start(wake: rune::Waker) -> Self {
        use ureq::tls::{TlsConfig, TlsProvider};
        let (requests, urls) = mpsc::channel::<String>();
        let (sender, results) = mpsc::sync_channel(8);
        std::thread::spawn(move || {
            let client = ureq::Agent::config_builder()
                .tls_config(
                    TlsConfig::builder()
                        .provider(TlsProvider::NativeTls)
                        .build(),
                )
                .timeout_global(Some(Duration::from_secs(6)))
                .build()
                .new_agent();
            for url in urls {
                // Failed URLs keep the monogram until the next connection.
                let Ok(bytes) = client.get(&url).call().and_then(|mut response| {
                    response
                        .body_mut()
                        .with_config()
                        .limit(2 * 1024 * 1024)
                        .read_to_vec()
                }) else {
                    continue;
                };
                if sender.send((url, bytes)).is_err() {
                    break;
                }
                wake();
            }
        });
        Self { requests, results }
    }
}
impl Icons {
    fn get(&mut self, src: &str, wake: &rune::Waker) -> Option<rune::Image> {
        if let Some(img) = self.images.get(src) {
            return img.clone();
        }
        let worker = self
            .worker
            .get_or_insert_with(|| Worker::start(wake.clone()));
        if worker.requests.send(src.into()).is_ok() {
            self.images.insert(src.into(), None);
        }
        None
    }
}
pub(super) fn poll(s: &mut State) -> bool {
    let icons = s.hub.integrations.icons.get_mut();
    let (Some(worker), Some(cache)) = (&icons.worker, &s.cache) else {
        return false;
    };
    let mut changed = false;
    for (url, bytes) in worker.results.try_iter() {
        icons
            .images
            .insert(url, Some(cache.load_scaled(bytes, 32., 1.)));
        changed = true;
    }
    changed
}
pub(super) fn load(s: &mut State) {
    send(s, Op::Apps, json!({"limit":100}));
    send(s, Op::Connectors, json!({}));
    send(s, Op::Brands, json!({"limit":64,"detail":"full"}));
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    let catalog = &mut s.hub.integrations;
    catalog.update(op, r);
    if let Some(cursor) = r["nextCursor"].as_str()
        && catalog.cursors.insert((op, cursor.into()))
    {
        send(s, op, json!({"cursor":cursor,"limit":64}));
    }
}
pub fn call(item: &Item) -> Option<&Call> {
    match &item.detail {
        Detail::Tool { integration, .. } => integration.as_ref(),
        _ => None,
    }
}
pub fn badges(s: &State, items: &[Item], labels: &mut Vec<String>, mut line: El) -> El {
    let mut shown = HashSet::new();
    for call in items.iter().filter_map(call) {
        let (name, src) = s.hub.integrations.brand(call);
        if !shown.insert(name) {
            continue;
        }
        let image = src.and_then(|src| {
            let cache = s.cache.as_ref()?;
            if src.starts_with("https://") || src.starts_with("http://") {
                s.hub
                    .integrations
                    .icons
                    .borrow_mut()
                    .get(src, s.waker.as_ref()?)
            } else if src.starts_with("file:") {
                Some(cache.url(src, 32., 1.))
            } else if Path::new(src).is_absolute() {
                Some(cache.file_scaled(Path::new(src), 32., 1.))
            } else {
                None
            }
        });
        let mark = if let Some(img) = image
            && img.size().is_some()
        {
            el().pixels_fit(img.pixels(), SurfaceFit::Fit)
        } else {
            el().center()
                .fill(rune::Color::srgba(0x657ebacc))
                .child(crate::ui::label(
                    name.chars()
                        .next()
                        .unwrap_or('M')
                        .to_uppercase()
                        .to_string(),
                    11.,
                    640.,
                ))
        };
        labels.push(format!("已使用 {name} 集成"));
        line = line.child(
            row()
                .center_y()
                .gap(5.)
                .child(mark.size(17., 17.).radius(5.))
                .child(crate::ui::label(name, 13., 550.)),
        );
    }
    line
}
#[test]
fn app_metadata_supersedes_runtime_names_and_keeps_server_fallback() {
    let mut c = Catalog::default();
    c.update(
        Op::Brands,
        &json!({"data":[{"name":"docs","serverInfo":{"title":"Manuals"}}]}),
    );
    let call = Call::parse(&json!({"server":"docs","appContext":{"connectorId":"lib"}}));
    assert_eq!(c.brand(&call).0, "Manuals");
    c.update(
        Op::Apps,
        &json!({"data":[{"id":"lib","name":"Library","logoUrlDark":"dark.png"}]}),
    );
    c.update(
        Op::Connectors,
        &json!({"apps":[{"id":"lib","runtimeName":"old"}]}),
    );
    assert_eq!(c.brand(&call), ("Library", Some("dark.png")));
}
