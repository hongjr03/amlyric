//! Observe the client's current resources; no account, catalog or network fallback.
use amlyric_core as lyrics;
mod cache;
mod model;
pub mod native;
mod resolver;
pub mod win;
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

const TRANSITION_GRACE: Duration = Duration::from_millis(1200);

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
    spawn_notifying(shared, || {})
}

pub fn spawn_notifying(shared: Shared, on_change: impl Fn() + Send + 'static) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    Worker {
        stop,
        thread: Some(std::thread::spawn(move || run(shared, flag, on_change))),
    }
}

#[derive(PartialEq)]
struct PublishedKey {
    phase_tag: u8,
    lyrics_ptr: usize,
    track_key: String,
    has_snap: bool,
    raw_ms: i64,
    playing: bool,
    song_id: Option<String>,
    queue_id: Option<String>,
    title: String,
    artist: String,
    album: String,
    lyric_source: Option<LyricSource>,
    artwork: Option<NativeArtwork>,
}

impl PublishedKey {
    fn of(state: &ViewState) -> Self {
        let (phase_tag, lyrics_ptr) = match &state.phase {
            Phase::NoPlayer => (0, 0),
            Phase::SourceUnavailable => (1, 0),
            Phase::NoLyrics => (2, 0),
            Phase::Ready(lyrics) => (3, Arc::as_ptr(lyrics) as usize),
        };
        let snap = state.snap.as_ref();
        Self {
            phase_tag,
            lyrics_ptr,
            track_key: state.track_key.clone(),
            has_snap: snap.is_some(),
            raw_ms: snap.map_or(0, |s| s.raw_ms),
            playing: snap.is_some_and(|s| s.playing),
            song_id: snap.and_then(|s| s.song_id.clone()),
            queue_id: snap.and_then(|s| s.queue_id.clone()),
            title: snap.map_or_else(String::new, |s| s.title.clone()),
            artist: snap.map_or_else(String::new, |s| s.artist.clone()),
            album: snap.map_or_else(String::new, |s| s.album.clone()),
            lyric_source: snap.and_then(|s| s.lyric_source),
            artwork: snap.and_then(|s| s.native_artwork.clone()),
        }
    }
}

fn run(shared: Shared, stop: Arc<AtomicBool>, on_change: impl Fn()) {
    let mut client = None;
    let mut retry_at = Instant::now();
    let mut last_reason = None;
    let mut transition_since: Option<Instant> = None;
    let mut resolver = Resolver::new();
    let mut last_published = PublishedKey::of(&shared.lock().unwrap());

    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        if client.is_none() && started >= retry_at {
            client = Client::start().ok();
            retry_at = started + Duration::from_secs(2);
        }
        let observation = client.as_mut().map(Client::sample);
        let mut publish = true;
        let snap = match observation {
            Some(Observation::Snapshot(snap)) => {
                transition_since = None;
                last_reason = None;
                resolver.observe(&snap);
                Some(snap)
            }
            Some(Observation::Transition) => {
                let since = *transition_since.get_or_insert(started);
                if started.saturating_duration_since(since) < TRANSITION_GRACE {
                    publish = false;
                    None
                } else {
                    resolver.clear();
                    None
                }
            }
            Some(Observation::NoItem) => {
                transition_since = None;
                resolver.clear();
                None
            }
            other => {
                transition_since = None;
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

        if publish {
            let next_state = Arc::new(ViewState {
                snap,
                phase: resolver.phase().clone(),
                track_key: resolver.track_key().into(),
            });
            let next_key = PublishedKey::of(&next_state);
            let changed = next_key != last_published;
            *shared.lock().unwrap() = next_state;
            if changed {
                last_published = next_key;
                on_change();
            }
        }

        let next = started + Duration::from_millis(250);
        while !stop.load(Ordering::Relaxed) && Instant::now() < next {
            std::thread::sleep(
                next.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(25)),
            );
        }
    }
}
