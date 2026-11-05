//! Whole-asset quality selection, cache refresh and bounded lyric requests.
use super::{
    Snapshot,
    resolver::{Phase, Resolver, Track},
};
use crate::{
    apple::{catalog, session::Session},
    lyrics::{self, Lyrics, Quality, cache},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(super) struct FetchResult {
    generation: u64,
    storefront: String,
    song_id: String,
    result: Result<Option<String>, catalog::Error>,
}
#[derive(Default)]
pub(super) struct Pipeline {
    song_id: Option<String>,
    ready: Option<Arc<Lyrics>>,
    checked_at: u64,
    pending: bool,
    retry_at: Option<Instant>,
    attempts: u32,
}
impl Pipeline {
    pub(super) fn observe(
        &mut self,
        snap: &Snapshot,
        sf: &str,
        resolver: &mut Resolver,
        tx: &mpsc::Sender<FetchResult>,
        session: &Option<Session>,
    ) {
        if let Some(lyrics) = snap.native_lyrics.clone()
            && self.accept_native(lyrics)
        {
            resolver.set_phase(self.phase(Phase::NoLyrics));
            if let (Some(id), Some(lyrics)) = (&self.song_id, &self.ready) {
                cache::save_lyrics(sf, id, lyrics, self.checked_at);
            }
        }
        if !self.pending && self.retry_at.is_some_and(|at| Instant::now() >= at) {
            begin_request(tx, resolver, self, session);
        }
    }
    pub(super) fn complete(
        &mut self,
        fetch: FetchResult,
        resolver: &mut Resolver,
        session: &mut Option<Session>,
        sf: &str,
    ) {
        if fetch.generation != resolver.generation()
            || fetch.storefront != sf
            || self.song_id.as_deref() != Some(&fetch.song_id)
        {
            return;
        }
        self.pending = false;
        match fetch.result {
            Ok(raw) => {
                if let Some(raw) = raw {
                    let Some(lyrics) = lyrics::parse(&raw) else {
                        self.retry();
                        resolver.set_phase(self.phase(Phase::Error));
                        return;
                    };
                    self.accept(Arc::new(lyrics));
                }
                self.checked_at = cache::now_secs();
                self.attempts = 0;
                if let Some(lyrics) = &self.ready {
                    cache::save_lyrics(sf, &fetch.song_id, lyrics, self.checked_at);
                } else {
                    self.retry_at = Some(Instant::now() + Duration::from_secs(120));
                }
                resolver.set_phase(self.phase(Phase::NoLyrics));
            }
            Err(error) => request_error(error, resolver, self, session),
        }
    }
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
                && cache::now_secs().saturating_sub(self.checked_at) >= cache::QUALITY_RECHECK_SECS
        })
    }
    fn retry(&mut self) {
        self.pending = false;
        self.attempts = self.attempts.saturating_add(1);
        self.retry_at =
            Some(Instant::now() + Duration::from_secs((2u64.pow(self.attempts.min(6))).min(60)));
    }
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
fn spawn_fetch(
    tx: &mpsc::Sender<FetchResult>,
    generation: u64,
    session: Session,
    song_id: String,
) -> bool {
    let tx = tx.clone();
    spawn_request(move || {
        let result =
            catalog::fetch_lyrics_cached(&session.media_user_token, &session.storefront, &song_id);
        let _ = tx.send(FetchResult {
            generation,
            storefront: session.storefront,
            song_id,
            result,
        });
    })
}
fn begin_request(
    tx: &mpsc::Sender<FetchResult>,
    resolver: &mut Resolver,
    pipeline: &mut Pipeline,
    session: &Option<Session>,
) {
    pipeline.retry_at = None;
    let Some(id) = pipeline.song_id.clone() else {
        resolver.set_phase(pipeline.phase(Phase::NoLyrics));
        return;
    };
    if !pipeline.refresh_due() {
        resolver.set_phase(pipeline.phase(Phase::NoLyrics));
        return;
    }
    let Some(session) = session.clone() else {
        resolver.set_phase(pipeline.phase(Phase::SessionExpired));
        return;
    };
    pipeline.pending = true;
    resolver.set_phase(pipeline.phase(Phase::Fetching));
    if !spawn_fetch(tx, resolver.generation(), session, id) {
        pipeline.retry();
    }
}
pub(super) fn initialize(
    tx: &mpsc::Sender<FetchResult>,
    resolver: &mut Resolver,
    track: &Track,
    snap: &Snapshot,
    sf: &str,
    session: &Option<Session>,
) -> Pipeline {
    let mut pipeline = Pipeline {
        song_id: track.song_id.clone(),
        ..Pipeline::default()
    };
    if let Some(id) = &pipeline.song_id
        && let Some(cached) = cache::load_lyrics(sf, id)
    {
        pipeline.checked_at = cached.checked_at;
        pipeline.accept(Arc::new(cached.lyrics));
    }
    if let Some(lyrics) = snap.native_lyrics.clone() {
        pipeline.accept_native(lyrics);
    }
    if let (Some(id), Some(lyrics)) = (&pipeline.song_id, &pipeline.ready) {
        cache::save_lyrics(sf, id, lyrics, pipeline.checked_at);
    }
    begin_request(tx, resolver, &mut pipeline, session);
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
        _ => {
            pipeline.retry();
            Phase::Error
        }
    };
    resolver.set_phase(pipeline.phase(phase));
}
#[cfg(test)]
mod tests {
    use super::*;
    fn lyrics(word: bool) -> Arc<Lyrics> {
        Arc::new(lyrics::parse(if word {r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">text</span></p></body></tt>"#}else{r#"<tt><body><p begin="1" end="3">text</p></body></tt>"#}).unwrap())
    }
    #[test]
    fn stale_fetch_results_do_not_change_visible_asset_or_pending_request() {
        let mut resolver = Resolver::new();
        let mut pipeline = Pipeline {
            song_id: Some("123".into()),
            ready: Some(lyrics(true)),
            pending: true,
            ..Default::default()
        };
        let mut session = None;
        for (generation, sf, id) in [(1, "cn", "123"), (0, "us", "123"), (0, "cn", "456")] {
            let fetch = FetchResult {
                generation,
                storefront: sf.into(),
                song_id: id.into(),
                result: Err(catalog::Error::Unauthorized),
            };
            pipeline.complete(fetch, &mut resolver, &mut session, "cn");
            assert!(pipeline.pending);
            assert_eq!(pipeline.ready.as_ref().unwrap().quality(), Quality::Word);
            assert!(matches!(resolver.phase(), Phase::NoPlayer));
        }
    }
    #[test]
    fn missing_catalog_id_keeps_native_lyrics_without_requesting_a_lookup() {
        let (tx, rx) = mpsc::channel();
        let mut pipeline = Pipeline::default();
        let mut resolver = Resolver::new();
        begin_request(&tx, &mut resolver, &mut pipeline, &None);
        assert!(matches!(resolver.phase(), Phase::NoLyrics));
        pipeline.accept_native(lyrics(true));
        begin_request(&tx, &mut resolver, &mut pipeline, &None);
        assert!(matches!(resolver.phase(), Phase::Ready(_)));
        assert!(!pipeline.pending);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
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
