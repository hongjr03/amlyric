//! Observe the client's current resources; no account, catalog or network fallback.
use amlyric_core as lyrics;
mod cache;
mod model;
pub mod native;
mod resolver;
mod warm;
pub use amlyric_core::clock;
pub use model::{LyricSource, NativeArtwork, Snapshot};
use native::{Client, Observation};
pub use resolver::Phase;
use resolver::Resolver;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub struct ViewState {
    pub snap: Option<Snapshot>,
    pub phase: Phase,
    pub track_key: String,
}
pub type Shared = Arc<Mutex<Arc<ViewState>>>;
pub fn shared() -> Shared {
    Arc::new(Mutex::new(Arc::new(ViewState {
        snap: None,
        phase: Phase::NoPlayer,
        track_key: String::new(),
    })))
}
pub struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub fn spawn(shared: Shared) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    Worker {
        stop,
        thread: Some(std::thread::spawn(move || run(shared, flag))),
    }
}
fn run(shared: Shared, stop: Arc<AtomicBool>) {
    let mut client = None;
    let mut retry_at = Instant::now();
    let mut last_reason = None;
    let mut resolver = Resolver::new();
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        if client.is_none() && started >= retry_at {
            client = Client::start().ok();
            retry_at = started + Duration::from_secs(2);
        }
        let observation = client.as_mut().map(Client::sample);
        let snap = match observation {
            Some(Observation::Snapshot(snap)) => {
                last_reason = None;
                resolver.observe(&snap);
                Some(snap)
            }
            Some(Observation::NoItem | Observation::Transition) => {
                resolver.clear();
                None
            }
            other => {
                let reason = match other {
                    Some(Observation::Unavailable(reason)) => reason,
                    _ => "worker_unavailable".into(),
                };
                resolver.clear();
                if reason != "no_unique_client" {
                    resolver.unavailable();
                }
                if last_reason.as_ref() != Some(&reason) {
                    eprintln!("[amlyric] 原生读取不可用 ({reason})");
                    last_reason = Some(reason.clone());
                }
                if matches!(
                    reason.as_str(),
                    "worker_timeout_or_protocol" | "worker_exited"
                ) {
                    client = None;
                    retry_at = Instant::now() + Duration::from_secs(2);
                }
                None
            }
        };
        *shared.lock().unwrap() = Arc::new(ViewState {
            snap,
            phase: resolver.phase().clone(),
            track_key: resolver.track_key().into(),
        });
        let next = started + Duration::from_millis(250);
        while !stop.load(Ordering::Relaxed) && Instant::now() < next {
            std::thread::sleep(
                next.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(25)),
            );
        }
    }
}
