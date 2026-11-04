//! Playback observation, cancellable lyric requests and bounded same-track retries.
use crate::{
    auth::{self, Session},
    catalog,
    native::{Bridge, Observation},
    resolver::{Change, Phase, Resolver, Track},
    smtc::{Snap, Source},
    store,
    ttml::{self, Lyrics, Quality},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, SystemTime};

pub struct ViewState {
    pub snap: Option<Snap>,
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
enum Msg {
    Resolved {
        generation: u64,
        track_key: String,
        result: Result<catalog::SongMatch, catalog::Error>,
    },
    Fetched {
        generation: u64,
        storefront: String,
        song_id: String,
        result: Result<Option<String>, catalog::Error>,
    },
}
#[derive(Default)]
struct Pipeline {
    song_id: Option<String>,
    ready: Option<Arc<Lyrics>>,
    checked_at: u64,
    pending: bool,
    retry_at: Option<Instant>,
    attempts: u32,
}
impl Pipeline {
    fn accept(&mut self, lyrics: Arc<Lyrics>) -> bool {
        if self
            .ready
            .as_ref()
            .is_some_and(|current| current.quality() >= lyrics.quality())
        {
            return false;
        }
        self.ready = Some(lyrics);
        true
    }
    fn accept_native(&mut self, lyrics: Arc<Lyrics>) -> bool {
        if self.ready.as_ref().is_some_and(|current| {
            current.quality() > lyrics.quality()
                || Arc::ptr_eq(current, &lyrics)
                || current.as_ref() == lyrics.as_ref()
        }) {
            return false;
        }
        self.ready = Some(lyrics);
        true
    }
    fn phase(&self, fallback: Phase) -> Phase {
        self.ready.clone().map(Phase::Ready).unwrap_or(fallback)
    }
    fn refresh_due(&self) -> bool {
        self.ready.as_ref().is_none_or(|l| {
            l.quality() == Quality::Line
                && store::now_secs().saturating_sub(self.checked_at) >= store::QUALITY_RECHECK_SECS
        })
    }
    fn retry(&mut self) {
        self.pending = false;
        self.attempts = self.attempts.saturating_add(1);
        self.retry_at =
            Some(Instant::now() + Duration::from_secs((2u64.pow(self.attempts.min(6))).min(60)));
    }
}
fn publish(shared: &Shared, snap: Option<Snap>, resolver: &Resolver) {
    *shared.lock().unwrap() = Arc::new(ViewState {
        snap,
        phase: resolver.phase().clone(),
        track_key: resolver.track_key().into(),
    });
}
static NETWORK_JOBS: AtomicUsize = AtomicUsize::new(0);
fn spawn_request(task: impl FnOnce() + Send + 'static) -> bool {
    if NETWORK_JOBS
        .fetch_update(Ordering::AcqRel, Ordering::Relaxed, |n| {
            (n < 2).then_some(n + 1)
        })
        .is_err()
    {
        return false;
    }
    struct Slot;
    impl Drop for Slot {
        fn drop(&mut self) {
            NETWORK_JOBS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    let slot = Slot;
    std::thread::spawn(move || {
        let _slot = slot;
        task();
    });
    true
}
fn spawn_fetch(tx: &mpsc::Sender<Msg>, generation: u64, session: Session, song_id: String) -> bool {
    let tx = tx.clone();
    spawn_request(move || {
        let result =
            catalog::fetch_lyrics_cached(&session.media_user_token, &session.storefront, &song_id);
        let _ = tx.send(Msg::Fetched {
            generation,
            storefront: session.storefront,
            song_id,
            result,
        });
    })
}
fn begin_request(
    tx: &mpsc::Sender<Msg>,
    resolver: &mut Resolver,
    pipeline: &mut Pipeline,
    track: &Track,
    snap: &Snap,
    session: &Option<Session>,
) {
    pipeline.retry_at = None;
    if snap.source == Source::Native && track.song_id.is_none() {
        resolver.set_phase(pipeline.phase(Phase::NoLyrics));
        return;
    }
    if !pipeline.refresh_due() {
        resolver.set_phase(pipeline.phase(Phase::NoLyrics));
        return;
    }
    let Some(session) = session.clone() else {
        resolver.set_phase(pipeline.phase(Phase::SessionExpired));
        return;
    };
    pipeline.pending = true;
    if let Some(id) = pipeline.song_id.clone() {
        resolver.set_phase(pipeline.phase(Phase::Fetching));
        if !spawn_fetch(tx, resolver.generation(), session, id) {
            pipeline.retry();
        }
    } else {
        resolver.set_phase(pipeline.phase(Phase::Resolving));
        let tx = tx.clone();
        let track = track.clone();
        let generation = resolver.generation();
        if !spawn_request(move || {
            let result = catalog::resolve_cached(
                &session.storefront,
                &track.title,
                &track.artist,
                &track.album,
                track.duration_ms,
            );
            let _ = tx.send(Msg::Resolved {
                generation,
                track_key: track.cache_key(&session.storefront),
                result,
            });
        }) {
            pipeline.retry();
        }
    }
}
fn initialize(
    tx: &mpsc::Sender<Msg>,
    resolver: &mut Resolver,
    track: &Track,
    snap: &Snap,
    index: &std::collections::HashMap<String, String>,
    sf: &str,
    session: &Option<Session>,
) -> Pipeline {
    let mut pipeline = Pipeline {
        song_id: track.song_id.clone().or_else(|| {
            if snap.source == Source::SmtcFallback {
                index.get(&track.cache_key(sf)).cloned()
            } else {
                None
            }
        }),
        ..Pipeline::default()
    };
    if let Some(id) = &pipeline.song_id
        && let Some(cached) = store::load_lyrics(sf, id)
    {
        pipeline.checked_at = cached.checked_at;
        pipeline.accept(Arc::new(cached.lyrics));
    }
    if let Some(lyrics) = snap.native_lyrics.clone() {
        pipeline.accept_native(lyrics);
    }
    if let (Some(id), Some(lyrics)) = (&pipeline.song_id, &pipeline.ready) {
        store::save_lyrics(sf, id, lyrics, pipeline.checked_at);
    }
    begin_request(tx, resolver, &mut pipeline, track, snap, session);
    pipeline
}
fn request_error(
    error: catalog::Error,
    resolver: &mut Resolver,
    pipeline: &mut Pipeline,
    session: &mut Option<Session>,
) {
    pipeline.pending = false;
    let phase = match error {
        catalog::Error::Unauthorized => {
            *session = None;
            pipeline.retry_at = None;
            Phase::SessionExpired
        }
        catalog::Error::Match(_) => {
            pipeline.retry_at = Some(Instant::now() + Duration::from_secs(60));
            Phase::NoMatch
        }
        _ => {
            pipeline.retry();
            Phase::Error
        }
    };
    resolver.set_phase(pipeline.phase(phase));
}
fn run(shared: Shared, stop: Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let mut bridge = match Bridge::start() {
        Ok(bridge) => Some(bridge),
        Err(reason) => {
            eprintln!("[amlyric] 原生桥接未启动 ({reason})");
            None
        }
    };
    let mut bridge_reason = None::<String>;
    let mut resolver = Resolver::new();
    let mut pipeline = Pipeline::default();
    let mut index = store::load_index();
    let mut session = auth::load().ok();
    let mut session_mtime: Option<SystemTime> = auth::session_mtime();
    let mut sf = session
        .as_ref()
        .map(|s| s.storefront.to_ascii_lowercase())
        .unwrap_or_default();
    let mut current = None::<Snap>;
    let mut next_poll = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + Duration::from_millis(250);
            let new_mtime = auth::session_mtime();
            let session_changed = new_mtime != session_mtime;
            if session_changed {
                session_mtime = new_mtime;
                session = auth::load().ok();
                if let Some(session) = &session {
                    sf = session.storefront.to_ascii_lowercase();
                }
            }
            let observation = bridge.as_mut().map(Bridge::sample);
            let mut source_unavailable = bridge.is_none();
            let snap = match observation {
                Some(Observation::Snapshot(snap)) => {
                    bridge_reason = None;
                    Some(snap)
                }
                Some(Observation::NoItem | Observation::Transition) => None,
                Some(Observation::Unavailable(reason)) => {
                    if bridge_reason.as_ref() != Some(&reason) {
                        eprintln!("[amlyric] 原生读取不可用 ({reason})");
                        bridge_reason = Some(reason.clone());
                    }
                    if matches!(
                        reason.as_str(),
                        "bridge_timeout_or_protocol" | "bridge_exited"
                    ) {
                        bridge = None;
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
                        Change::None if session_changed => {
                            resolver.restart().map(|(_, track)| track)
                        }
                        _ => None,
                    };
                    if let Some(track) = track {
                        pipeline =
                            initialize(&tx, &mut resolver, &track, &snap, &index, &sf, &session);
                    } else {
                        if let Some(lyrics) = snap.native_lyrics.clone()
                            && pipeline.accept_native(lyrics)
                        {
                            resolver.set_phase(pipeline.phase(Phase::NoLyrics));
                            if let (Some(id), Some(lyrics)) = (&pipeline.song_id, &pipeline.ready) {
                                store::save_lyrics(&sf, id, lyrics, pipeline.checked_at);
                            }
                        }
                        if !pipeline.pending
                            && pipeline.retry_at.is_some_and(|at| Instant::now() >= at)
                        {
                            let track = resolver.track().unwrap().clone();
                            begin_request(
                                &tx,
                                &mut resolver,
                                &mut pipeline,
                                &track,
                                &snap,
                                &session,
                            );
                        }
                    }
                    current = Some(snap);
                }
            }
            publish(&shared, current.clone(), &resolver);
        }
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(100));
        match rx.recv_timeout(wait) {
            Ok(Msg::Resolved {
                generation,
                track_key,
                result,
            }) => {
                if generation != resolver.generation() || current.is_none() {
                    continue;
                }
                match result {
                    Ok(song) => {
                        pipeline.song_id = Some(song.song_id.clone());
                        index.insert(track_key.clone(), song.song_id.clone());
                        store::index_put(&track_key, &song.song_id);
                        if let Some(cache) = store::load_lyrics(&sf, &song.song_id) {
                            pipeline.checked_at = cache.checked_at;
                            pipeline.accept(Arc::new(cache.lyrics));
                        }
                        pipeline.pending = false;
                        let track = resolver.track().unwrap().clone();
                        begin_request(
                            &tx,
                            &mut resolver,
                            &mut pipeline,
                            &track,
                            current.as_ref().unwrap(),
                            &session,
                        );
                    }
                    Err(error) => request_error(error, &mut resolver, &mut pipeline, &mut session),
                }
                publish(&shared, current.clone(), &resolver);
            }
            Ok(Msg::Fetched {
                generation,
                storefront,
                song_id,
                result,
            }) => {
                if generation != resolver.generation()
                    || sf != storefront
                    || pipeline.song_id.as_deref() != Some(&song_id)
                    || current.is_none()
                {
                    continue;
                }
                pipeline.pending = false;
                match result {
                    Ok(raw) => {
                        if let Some(raw) = raw {
                            if let Some(lyrics) = ttml::parse(&raw) {
                                pipeline.accept(Arc::new(lyrics));
                            } else {
                                pipeline.retry();
                                resolver.set_phase(pipeline.phase(Phase::Error));
                                publish(&shared, current.clone(), &resolver);
                                continue;
                            }
                        }
                        pipeline.checked_at = store::now_secs();
                        pipeline.attempts = 0;
                        if let Some(lyrics) = &pipeline.ready {
                            store::save_lyrics(&sf, &song_id, lyrics, pipeline.checked_at);
                        } else {
                            pipeline.retry_at = Some(Instant::now() + Duration::from_secs(120));
                        }
                        resolver.set_phase(pipeline.phase(Phase::NoLyrics));
                    }
                    Err(error) => request_error(error, &mut resolver, &mut pipeline, &mut session),
                }
                publish(&shared, current.clone(), &resolver);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(bridge);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lyrics(word: bool) -> Arc<Lyrics> {
        Arc::new(ttml::parse(if word {r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">text</span></p></body></tt>"#}else{r#"<tt><body><p begin="1" end="3">text</p></body></tt>"#}).unwrap())
    }
    #[test]
    fn fresh_native_word_asset_replaces_an_equal_quality_old_cache() {
        let mut p = Pipeline::default();
        let old = lyrics(true);
        p.accept(old.clone());
        let mut fresh = old.as_ref().clone();
        fresh.lines[0].begin_ms = 900;
        assert!(p.accept_native(Arc::new(fresh.clone())));
        assert_eq!(p.ready.as_ref().unwrap().lines[0].begin_ms, 900);
        assert!(!p.accept(old));
        assert!(!p.accept_native(Arc::new(fresh)));
    }
    #[test]
    fn late_line_asset_cannot_downgrade_word_lyrics() {
        let mut p = Pipeline::default();
        assert!(p.accept(lyrics(false)));
        assert!(p.accept(lyrics(true)));
        assert!(!p.accept(lyrics(false)));
        assert_eq!(p.ready.unwrap().quality(), Quality::Word);
    }
    #[test]
    fn transient_refresh_failure_preserves_visible_lyrics_and_schedules_retry() {
        let mut p = Pipeline::default();
        p.accept(lyrics(false));
        let mut r = Resolver::new();
        let mut session = None;
        request_error(
            catalog::Error::Other("offline".into()),
            &mut r,
            &mut p,
            &mut session,
        );
        assert!(matches!(r.phase(), Phase::Ready(_)));
        assert!(p.retry_at.is_some());
        assert!(!p.pending);
    }
    #[test]
    fn unauthorized_waits_for_login_change_instead_of_repeating_requests() {
        let mut p = Pipeline::default();
        let mut r = Resolver::new();
        let mut session = None;
        request_error(catalog::Error::Unauthorized, &mut r, &mut p, &mut session);
        assert!(matches!(r.phase(), Phase::SessionExpired));
        assert!(p.retry_at.is_none());
    }
}
