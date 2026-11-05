//! Playback observation, cancellable lyric requests and bounded same-track retries.
pub(crate) mod clock;
mod model;
pub(crate) mod native;
pub(crate) mod resolver;
pub use model::Snapshot;
pub use resolver::Phase;
mod pipeline;
use crate::apple::session;
use native::{Client, Observation};
use pipeline::{Pipeline, initialize};
use resolver::{Change, Resolver};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, SystemTime};

pub struct ViewState {
    pub snap: Option<Snapshot>,
    pub phase: Phase,
    pub track_key: String,
    pub storefront: String,
}
pub type Shared = Arc<Mutex<Arc<ViewState>>>;
pub fn shared() -> Shared {
    Arc::new(Mutex::new(Arc::new(ViewState {
        snap: None,
        phase: Phase::NoPlayer,
        track_key: String::new(),
        storefront: String::new(),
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
fn publish(shared: &Shared, snap: Option<Snapshot>, resolver: &Resolver, sf: &str) {
    *shared.lock().unwrap() = Arc::new(ViewState {
        snap,
        phase: resolver.phase().clone(),
        track_key: resolver.track_key().into(),
        storefront: sf.into(),
    });
}
fn run(shared: Shared, stop: Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let mut client = match Client::start() {
        Ok(client) => Some(client),
        Err(reason) => {
            eprintln!("[amlyric] 原生 worker 未启动 ({reason})");
            None
        }
    };
    let mut native_reason = None::<String>;
    let mut resolver = Resolver::new();
    let mut pipeline = Pipeline::default();
    let mut session = session::load().ok();
    let mut session_mtime: Option<SystemTime> = session::session_mtime();
    let mut sf = session
        .as_ref()
        .map(|s| s.storefront.to_ascii_lowercase())
        .unwrap_or_default();
    let mut current = None::<Snapshot>;
    let mut next_poll = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + Duration::from_millis(250);
            let new_mtime = session::session_mtime();
            let session_changed = new_mtime != session_mtime;
            if session_changed {
                session_mtime = new_mtime;
                session = session::load().ok();
                if let Some(session) = &session {
                    sf = session.storefront.to_ascii_lowercase();
                }
            }
            let observation = client.as_mut().map(Client::sample);
            let mut source_unavailable = client.is_none();
            let snap = match observation {
                Some(Observation::Snapshot(snap)) => {
                    native_reason = None;
                    Some(snap)
                }
                Some(Observation::NoItem | Observation::Transition) => None,
                Some(Observation::Unavailable(reason)) => {
                    if native_reason.as_ref() != Some(&reason) {
                        eprintln!("[amlyric] 原生读取不可用 ({reason})");
                        native_reason = Some(reason.clone());
                    }
                    if matches!(
                        reason.as_str(),
                        "worker_timeout_or_protocol" | "worker_exited"
                    ) {
                        client = None;
                    }
                    source_unavailable = reason != "no_unique_client";
                    None
                }
                None => None,
            };
            match snap {
                None => {
                    resolver.clear();
                    if source_unavailable {
                        resolver.set_phase(Phase::SourceUnavailable);
                    }
                    pipeline = Pipeline::default();
                    current = None;
                }
                Some(snap) => {
                    let change = resolver.on_snapshot(&snap);
                    let track = match change {
                        Change::Track { track, .. } => Some(track),
                        Change::None if session_changed => resolver.restart(),
                        _ => None,
                    };
                    if let Some(track) = track {
                        pipeline = initialize(&tx, &mut resolver, &track, &snap, &sf, &session);
                    } else {
                        pipeline.observe(&snap, &sf, &mut resolver, &tx, &session);
                    }
                    current = Some(snap);
                }
            }
            publish(&shared, current.clone(), &resolver, &sf);
        }
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(100));
        match rx.recv_timeout(wait) {
            Ok(fetch) => {
                if current.is_some() {
                    pipeline.complete(fetch, &mut resolver, &mut session, &sf);
                }
                publish(&shared, current.clone(), &resolver, &sf);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(client);
}
