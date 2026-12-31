//! One worker per wallpaper. Dropping a job disconnects its result and cancels
//! the WinRT operation. The worker waits for it to finish before starting another.
mod files;
mod transcode;

use rune::Waker;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

type CancelAction = Box<dyn FnOnce() -> windows::core::Result<()> + Send>;

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Running(CancelAction),
    Cancelled,
}

#[derive(Default)]
struct Cancellation(Mutex<Phase>);

impl Cancellation {
    fn cancelled(&self) -> bool {
        matches!(*self.0.lock().unwrap(), Phase::Cancelled)
    }

    // Cancellation can arrive between creating an async operation and registering it.
    fn watch(&self, action: impl FnOnce() -> windows::core::Result<()> + Send + 'static) {
        let mut phase = self.0.lock().unwrap();
        if matches!(*phase, Phase::Cancelled) {
            drop(phase);
            if let Err(error) = action() {
                tracing::warn!(%error, "取消刚启动的视频转码失败");
            }
        } else {
            *phase = Phase::Running(Box::new(action));
        }
    }

    fn finish(&self) {
        let mut phase = self.0.lock().unwrap();
        if matches!(*phase, Phase::Running(_)) {
            *phase = Phase::Idle;
        }
    }

    fn cancel(&self) {
        let previous = std::mem::replace(&mut *self.0.lock().unwrap(), Phase::Cancelled);
        if let Phase::Running(action) = previous
            && let Err(error) = action()
        {
            tracing::warn!(%error, "取消视频转码失败");
        }
    }
}

struct Request {
    source: PathBuf,
    target: PathBuf,
    cancel: Arc<Cancellation>,
    result: mpsc::Sender<Result<bool, String>>,
    wake: Waker,
}

struct Job {
    source: PathBuf,
    target: PathBuf,
    cancel: Arc<Cancellation>,
    rx: mpsc::Receiver<Result<bool, String>>,
}

fn worker(queue: mpsc::Receiver<Request>) {
    crate::crash::register_thread();
    for request in queue {
        if request.cancel.cancelled() {
            continue;
        }
        let result = transcode::run(&request);
        if request.result.send(result).is_ok() {
            (request.wake)();
        }
    }
}

pub(super) enum Outcome {
    Ready { source: PathBuf, cached: PathBuf },
    Finished,
}

#[derive(Default)]
pub(super) struct VideoCache {
    queue: Option<mpsc::Sender<Request>>,
    job: Option<Job>,
    repaired: Option<PathBuf>,
}

impl Drop for VideoCache {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl VideoCache {
    pub fn active(&self) -> bool {
        self.job.is_some()
    }

    pub fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.cancel();
        }
    }

    pub fn select(&mut self, source: &Path, wake: &Waker) -> Option<PathBuf> {
        self.repaired = None;
        let target = files::cache_dir().and_then(|dir| files::cache_path_in(&dir, source));
        let Ok(target) = target else {
            self.cancel();
            return None;
        };
        if files::lookup(&target) {
            self.cancel();
            return Some(target);
        }
        self.request(source, target, wake);
        None
    }

    // One repair per selection. A decoder that rejects even the new encoding
    // must stay on the original instead of starting an endless transcode loop.
    pub fn repair(&mut self, source: &Path, target: PathBuf, wake: &Waker) {
        if let Err(err) = std::fs::remove_file(&target)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = %err, "无法清理损坏的视频缓存");
            return;
        }
        if self.repaired.as_ref() != Some(&target) {
            self.repaired = Some(target.clone());
            self.request(source, target, wake);
        }
    }

    fn request(&mut self, source: &Path, target: PathBuf, wake: &Waker) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.target == target && job.source == source)
        {
            return;
        }
        self.cancel();
        if cfg!(test) || rune::is_headless() {
            return;
        }
        if self.queue.is_none() {
            let (tx, rx) = mpsc::channel();
            if let Err(err) = std::thread::Builder::new()
                .name("ciel-wallpaper-cache".into())
                .spawn(move || worker(rx))
            {
                tracing::error!(error = %err, "无法启动视频转码");
                return;
            }
            self.queue = Some(tx);
        }
        let cancel = Arc::new(Cancellation::default());
        let (result, rx) = mpsc::channel();
        let request = Request {
            source: source.to_owned(),
            target: target.clone(),
            cancel: cancel.clone(),
            result,
            wake: wake.clone(),
        };
        if self.queue.as_ref().unwrap().send(request).is_err() {
            tracing::warn!("视频转码队列已关闭");
            self.queue = None;
            return;
        }
        self.job = Some(Job {
            source: source.to_owned(),
            target,
            cancel,
            rx,
        });
    }

    pub fn poll(&mut self) -> Option<Outcome> {
        let result = match self.job.as_ref()?.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.queue = None;
                Err("视频转码线程已退出".into())
            }
        };
        let job = self.job.take().unwrap();
        match result {
            Ok(true) => {
                return Some(Outcome::Ready {
                    source: job.source,
                    cached: job.target,
                });
            }
            Ok(false) => (),
            Err(err) => tracing::warn!(error = %err, "视频缓存生成失败"),
        }
        Some(Outcome::Finished)
    }
}

#[test]
fn cancellation_reaches_current_and_late_operations() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let register = |token: &Cancellation| {
        let calls = calls.clone();
        token.watch(move || {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
    };
    let token = Cancellation::default();
    register(&token);
    token.finish();
    register(&token);
    token.cancel();
    token.cancel();
    register(&token);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}
