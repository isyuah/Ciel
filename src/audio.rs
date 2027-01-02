#[cfg(test)]
use crate::ChatId;
use crate::{State, ui};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{
    Color, El, MediaSource, MediaStream, Player, PlayerState, TextStyle, Tx, Waker, col, row, text,
};
use rune_kit::Slider;
use rune_theme_opencode::{icons as ic, kit};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow, cell::RefCell, collections::HashMap, path::PathBuf, sync::mpsc, time::Duration,
};

const MAX_TRACKS: usize = 128;

fn track_key(id: &str) -> Cow<'_, str> {
    if id.starts_with("data:") {
        let digest = Sha256::digest(id.as_bytes());
        let mut hex = String::with_capacity(12 + digest.len() * 2);
        hex.push_str("data-sha256:");
        for byte in digest {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
        }
        Cow::Owned(hex)
    } else {
        Cow::Borrowed(id)
    }
}

pub fn path(address: &str) -> Option<PathBuf> {
    if address.starts_with("file:") {
        return rune_url::Url::parse(address).ok()?.to_file_path().ok();
    }
    (!address.contains("://") && !address.starts_with("data:")).then(|| address.into())
}
fn filename(address: &str) -> &str {
    if address.starts_with("data:") {
        return "内嵌音频";
    }
    address
        .split(['?', '#'])
        .next()
        .unwrap()
        .rsplit(['/', '\\'])
        .next()
        .unwrap()
}
fn source(address: &str) -> Option<MediaSource> {
    if let Some(file) = path(address) {
        return Some(file.into());
    }
    if let Some(data) = address.strip_prefix("data:") {
        let (mime, encoded) = data.split_once(";base64,")?;
        let ext = mime.strip_prefix("audio/")?;
        let bytes = STANDARD.decode(encoded).ok()?;
        return Some(MediaStream::from_bytes(bytes.into(), mime, ext).into());
    }
    (address.starts_with("https://") || address.starts_with("http://")).then(|| address.into())
}
#[derive(Default)]
struct Track {
    duration: Option<f64>,
    position: f64,
    missing: bool,
    probing: bool,
    failed: bool,
}
struct Probes {
    send: mpsc::Sender<(String, String)>,
    receive: mpsc::Receiver<(String, Track)>,
}
impl Probes {
    fn start(wake: Waker) -> Self {
        let (send, queue) = mpsc::channel::<(String, String)>();
        let (results, receive) = mpsc::channel();
        std::thread::spawn(move || {
            for (key, id) in queue {
                let missing = path(&id).is_some_and(|p| !p.is_file());
                let duration = if missing {
                    None
                } else {
                    source(&id).and_then(|src| rune::probe_media(src).ok()?.duration)
                };
                if results
                    .send((
                        key,
                        Track {
                            duration,
                            missing,
                            ..Default::default()
                        },
                    ))
                    .is_err()
                {
                    break;
                }
                wake();
            }
        });
        Self { send, receive }
    }
}
#[derive(Default)]
pub struct Playback {
    probes: RefCell<Option<Probes>>,
    tracks: RefCell<HashMap<String, Track>>,
    active: Option<(String, Player)>,
    last: Option<(u64, bool, bool)>,
}
impl Playback {
    fn prune_tracks(tracks: &mut HashMap<String, Track>, active_key: Option<&str>) {
        if tracks.len() < MAX_TRACKS {
            return;
        }
        let drop_key = tracks
            .keys()
            .find(|k| Some(k.as_str()) != active_key)
            .cloned();
        if let Some(k) = drop_key {
            tracks.remove(&k);
        }
    }
    fn watch(&self, id: &str, wake: &Waker) {
        let key = track_key(id);
        if self.tracks.borrow().contains_key(key.as_ref()) {
            return;
        }
        let mut probes = self.probes.borrow_mut();
        let worker = probes.get_or_insert_with(|| Probes::start(wake.clone()));
        let owned_key = key.into_owned();
        if worker.send.send((owned_key.clone(), id.into())).is_ok() {
            let mut tracks = self.tracks.borrow_mut();
            let active_key = self.active.as_ref().map(|(k, _)| k.as_str());
            Self::prune_tracks(&mut tracks, active_key);
            tracks.insert(
                owned_key,
                Track {
                    probing: true,
                    ..Default::default()
                },
            );
        }
    }
    fn player(&self, key: &str) -> Option<&Player> {
        self.active
            .as_ref()
            .filter(|(active, _)| active == key)
            .map(|(_, p)| p)
    }
    fn toggle(&mut self, id: &str, wake: &Waker) {
        let key = track_key(id);
        if let Some(player) = self.player(key.as_ref())
            && !matches!(player.state(), PlayerState::Failed(_))
        {
            if player.is_playing() {
                player.pause();
            } else {
                player.play();
            }
            return;
        }
        let tracks = self.tracks.get_mut();
        let owned_key = key.into_owned();
        let track = tracks.entry(owned_key.clone()).or_default();
        track.missing = path(id).is_some_and(|p| !p.is_file());
        if track.missing {
            return;
        }
        let Some(src) = source(id) else {
            track.failed = true;
            return;
        };
        track.failed = false;
        let start = track.position;
        if let Some((previous, p)) = self.active.take() {
            p.pause();
            if let Some(prev_track) = tracks.get_mut(&previous) {
                prev_track.position = if matches!(p.state(), PlayerState::Ended) {
                    0.
                } else {
                    p.time()
                };
            }
        }
        let player = Player::audio(src);
        player.set_waker(wake.clone());
        if start > 0. {
            player.seek(start);
        }
        player.play();
        self.active = Some((owned_key, player));
        self.last = None;
    }
    fn seek(&mut self, key: &str, seconds: f64) {
        if let Some(p) = self.player(key) {
            p.seek(seconds);
        }
        if let Some(track) = self.tracks.get_mut().get_mut(key) {
            track.position = seconds;
        }
    }
    pub fn trim_memory(&mut self, visible: bool) {
        let release = self.active.as_ref().is_some_and(|(_, p)| {
            matches!(p.state(), PlayerState::Ended | PlayerState::Failed(_))
                || (!visible && !p.is_playing() && !p.is_seeking())
        });
        if release && let Some((key, p)) = self.active.take() {
            let pos = if matches!(p.state(), PlayerState::Ended) {
                0.
            } else {
                p.time()
            };
            if let Some(track) = self.tracks.get_mut().get_mut(&key) {
                track.position = pos;
            }
            self.last = None;
        }
        if !visible {
            let active_key = self.active.as_ref().map(|(k, _)| k.as_str());
            self.tracks
                .get_mut()
                .retain(|key, track| track.position > 0. || active_key == Some(key.as_str()));
        }
    }
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(worker) = self.probes.get_mut() {
            for (key, info) in worker.receive.try_iter() {
                if let Some(track) = self.tracks.get_mut().get_mut(&key) {
                    track.duration = info.duration.or(track.duration);
                    track.probing = false;
                    track.missing = info.missing;
                    changed = true;
                }
            }
        }
        if let Some((key, p)) = &self.active
            && let Some(track) = self.tracks.get_mut().get_mut(key)
        {
            track.duration = p.duration().or(track.duration);
            let failed = matches!(p.state(), PlayerState::Failed(_));
            if failed && !track.failed {
                track.missing = path(key).is_some_and(|p| !p.is_file());
            }
            changed |= track.failed != failed;
            track.failed = failed;
            let playing = p.is_playing() && !track.failed;
            if playing || p.is_seeking() {
                tx.wake_after(Duration::from_millis(150));
            }
            let snapshot = (
                (p.time() * 8.) as u64,
                playing,
                matches!(p.state(), PlayerState::Loading),
            );
            changed |= self.last.replace(snapshot) != Some(snapshot);
        }
        changed
    }
}
fn clock(seconds: f64) -> String {
    let seconds = seconds as u64;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
fn toggle(s: &mut State, id: &str, tx: &mut Tx) {
    s.audio.toggle(id, s.waker.as_ref().unwrap());
    tx.request_poll();
}
static PLAY: rune::Icon = rune::Icon {
    name: "audio-play",
    view: 20.,
    body: r#"<path fill="currentColor" d="M4 3.4Q4 2 5.3 2.75L17 9.3Q18.2 10 17 10.7L5.3 17.25Q4 18 4 16.6Z"/>"#,
};
static PAUSE: rune::Icon = rune::Icon {
    name: "audio-pause",
    view: 20.,
    body: r#"<path fill="currentColor" d="M4 3h4v14H4zm8 0h4v14h-4z"/>"#,
};
static LOADING: rune::Icon = rune::Icon {
    name: "audio-loading",
    view: 20.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" d="M10 3a7 7 0 1 1-7 7"/>"#,
};
pub fn card(s: &State, id: &str, key: &str, draft: bool) -> El {
    if let Some(wake) = &s.waker {
        s.audio.watch(id, wake);
    }
    let tkey = track_key(id);
    let player = s.audio.player(tkey.as_ref());
    let playing = player.is_some_and(Player::is_playing);
    let tracks = s.audio.tracks.borrow();
    let empty = Track::default();
    let track = tracks.get(tkey.as_ref()).unwrap_or(&empty);
    let loading = player.is_some_and(|p| matches!(p.state(), PlayerState::Loading));
    let position = player.map_or(track.position, Player::time);
    let name = filename(id);
    let play = id.to_owned();
    let menu = id.to_owned();
    let seek_key = tkey.into_owned();
    let symbol = if loading {
        rune::icon(&LOADING, 18.).looping(rune::LoopSpec::rotation(1.))
    } else if playing {
        rune::icon(&PAUSE, 18.)
    } else {
        rune::icon(&PLAY, 18.).ml(2.)
    };
    let button = rune::el()
        .size(36., 36.)
        .radius(18.)
        .center()
        .key(format!("{key}-play"))
        .role("button")
        .focusable(true)
        .label(if playing { "暂停" } else { "播放" })
        .fill(Color::WHITE.alpha(0.17))
        .hover_fill(Color::WHITE.alpha(0.24))
        .press_scale(0.96)
        .child(symbol.color(Color::WHITE))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            toggle(s, &play, tx);
            if draft {
                crate::composer::focus_prompt(s, tx);
            }
        });
    let mut info = col()
        .grow(1.)
        .min_w(0.)
        .gap(2.)
        .child(ui::label(name, 13., 570.).truncate());
    if track.missing || track.failed {
        info = info.child(
            ui::label(
                if track.missing {
                    "音频文件已不存在"
                } else {
                    "音频无法播放，点击重试"
                },
                12.,
                470.,
            )
            .color(ui::muted()),
        );
    } else {
        let duration = track.duration.unwrap_or_default();
        info = info.child(
            Slider::new(format!("{key}-position"), position as f32)
                .range(0.0..=duration.max(0.1) as f32)
                .label("播放进度")
                .hide_label()
                .fill()
                .on_change(move |s: &mut State, value, _| s.audio.seek(&seek_key, value as f64))
                .build(kit(true))
                .w_full()
                .disabled(duration <= 0.),
        );
    }
    let total = track.duration.map(clock).unwrap_or_else(|| {
        if track.probing {
            "…".into()
        } else {
            "--:--".into()
        }
    });
    let time = format!("{} / {total}", clock(position));
    ui::media_surface(
        row()
            .key(key.to_owned())
            .size(
                if draft { 312. } else { 348. },
                if draft { 72. } else { 68. },
            )
            .center_y()
            .pl(12.)
            .pr(if draft { 28. } else { 12. })
            .gap(10.)
            .radius(16.),
    )
    .help(if id.starts_with("data:") { name } else { id })
    .child(button)
    .child(info)
    .child(
        text(time)
            .font(TextStyle::new(11., 500.).mono())
            .w(94.)
            .color(ui::muted()),
    )
    .on_secondary_press(move |s: &mut State, p, tx| crate::links::LinkMenu::audio(s, &menu, p, tx))
}
pub fn menu(s: &State, mut panel: El, id: &str) -> El {
    let tkey = track_key(id);
    let playing = s
        .audio
        .player(tkey.as_ref())
        .is_some_and(Player::is_playing);
    let play = id.to_owned();
    let copy = id.to_owned();
    panel = panel
        .child(
            ui::action(
                if playing { &PAUSE } else { &PLAY },
                if playing { "暂停" } else { "播放" },
                false,
            )
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.link_menu = None;
                toggle(s, &play, tx);
            }),
        )
        .child(
            ui::action(
                &ic::COPY,
                if path(id).is_some() {
                    "复制路径"
                } else {
                    "复制链接"
                },
                false,
            )
            .key("audio-copy")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.link_menu = None;
                tx.copy(copy.clone());
            }),
        );
    if let Some(file) = path(id) {
        let open = file.clone();
        panel = panel
            .child(ui::divider())
            .child(
                ui::action(&ic::OPEN_FILE, "用系统默认播放器打开", false).on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        s.link_menu = None;
                        if let Err(e) = tx.open_path(open.clone()) {
                            s.notices.report(e.to_string());
                        }
                    },
                ),
            )
            .child(ui::action(&ic::DOWNLOAD, "另存为…", false).on_press(
                move |s: &mut State, tx: &mut Tx| {
                    s.link_menu = None;
                    let from = file.clone();
                    let mut options = rune::FileDialogOptions::new();
                    options.file_name = from.file_name().map(|v| v.to_string_lossy().into_owned());
                    tx.save_file(options, move |s: &mut State, result, _| match result {
                        Ok(Some(to)) => {
                            if std::fs::canonicalize(&from)
                                .ok()
                                .is_some_and(|p| Some(p) == std::fs::canonicalize(&to).ok())
                            {
                                s.toast("已是原文件");
                                return;
                            }
                            match std::fs::copy(from, to) {
                                Ok(_) => s.toast("已保存音频"),
                                Err(e) => s.notices.report(e.to_string()),
                            }
                        }
                        Err(e) => s.notices.report(e.to_string()),
                        Ok(None) => (),
                    });
                },
            ));
    }
    panel
}
#[test]
fn missing_audio_keeps_a_copyable_path() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    let address = "C:/missing/ciel-test-note.wav";
    rt.state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(crate::attachments::Attachment::Audio(address.into()));
    rt.frame(0.);
    rt.click("draft-audio-0-play");
    assert!(rt.state.audio.tracks.borrow()[address].missing);
    let (x, y) = rt.find("attachment-0").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.1);
    rt.click("audio-copy");
    assert_eq!(clip.text().as_deref().map(String::as_str), Some(address));
}

#[test]
fn local_clip_probes_seeks_and_pauses_when_another_card_plays() {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("ciel-audio-{}.wav", std::process::id()));
    let mut wav = b"RIFF".to_vec();
    wav.extend(16036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for n in [16u32, 65537, 8000, 16000, 1048578] {
        wav.extend(n.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(16000u32.to_le_bytes());
    wav.resize(16044, 0);
    std::fs::write(&path, wav).unwrap();
    let mut audio = Playback::default();
    let id = path.to_str().unwrap();
    let wake: Waker = std::sync::Arc::new(|| {});
    audio.watch(id, &wake);
    let (_, info) = audio
        .probes
        .get_mut()
        .as_ref()
        .unwrap()
        .receive
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!(info.duration.map(clock).as_deref(), Some("00:01"));
    audio.seek(id, 0.5);
    assert_eq!(audio.tracks.get_mut()[id].position, 0.5);
    let mut rt = crate::app().headless_runtime((1080., 850.), rune::Env::new(true, 1.));
    rt.frame(0.);
    audio.toggle(id, &wake);
    let first = audio.player(id).unwrap().clone();
    assert!(first.is_playing(), "{:?}", first.state());
    assert!((first.time() - 0.5).abs() < 0.01);
    audio.toggle(id, &wake);
    audio.trim_memory(false);
    audio.watch(id, &wake);
    audio.toggle(id, &wake);
    let resumed = audio.player(id).unwrap().clone();
    assert!(resumed.is_playing());
    assert!((resumed.time() - 0.5).abs() < 0.01);
    let other = rune_url::Url::from_file_path(&path).unwrap();
    audio.toggle(other.as_str(), &wake);
    assert!(!resumed.is_playing());
    assert!(audio.player(other.as_str()).unwrap().is_playing());
    audio.toggle(other.as_str(), &wake);
    assert!(!audio.player(other.as_str()).unwrap().is_playing());
    std::fs::remove_file(path).unwrap();
}
