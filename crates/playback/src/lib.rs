//! Observe active players and resolve lyric documents via pluggable providers.
use amlyric_core as lyrics;
mod apple_music;
mod cache;
mod model;
pub mod native;
pub mod provider;
mod resolver;
pub mod win;

pub use amlyric_core::clock;
pub use apple_music::{AppleMusicCacheLyricsProvider, AppleMusicPlayerProvider};
pub use model::{ArtworkRef, LyricSource, NativeArtwork, PlayerSnapshot, Snapshot};
pub use provider::{LyricQuery, LyricsProvider, PlayerEvent, PlayerProvider, ResolvedLyrics};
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
    pub waiting_label: String,
}

pub type Shared = Arc<Mutex<Arc<ViewState>>>;

pub fn shared() -> Shared {
    Arc::new(Mutex::new(Arc::new(ViewState {
        snap: None,
        phase: Phase::NoPlayer,
        track_key: String::new(),
        waiting_label: "等待播放器".into(),
    })))
}

pub fn default_players() -> Vec<Box<dyn PlayerProvider>> {
    vec![Box::new(AppleMusicPlayerProvider::new())]
}

pub fn default_lyrics_providers() -> Vec<Box<dyn LyricsProvider>> {
    vec![Box::new(AppleMusicCacheLyricsProvider::new())]
}

fn waiting_label_for(players: &[Box<dyn PlayerProvider>]) -> String {
    match players {
        [only] => format!("等待 {}", only.display_name()),
        _ => "等待播放器".into(),
    }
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
    spawn_with(
        shared,
        default_players(),
        default_lyrics_providers(),
        on_change,
    )
}

pub fn spawn_with(
    shared: Shared,
    players: Vec<Box<dyn PlayerProvider>>,
    lyrics: Vec<Box<dyn LyricsProvider>>,
    on_change: impl Fn() + Send + 'static,
) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    Worker {
        stop,
        thread: Some(std::thread::spawn(move || {
            run(shared, players, lyrics, flag, on_change)
        })),
    }
}

#[derive(PartialEq)]
struct PublishedKey {
    phase_tag: u8,
    lyrics_ptr: usize,
    track_key: String,
    waiting_label: String,
    has_snap: bool,
    player_id: String,
    raw_ms: i64,
    playing: bool,
    song_id: Option<String>,
    queue_id: Option<String>,
    title: String,
    artist: String,
    album: String,
    lyric_source: Option<LyricSource>,
    lyric_provider: Option<String>,
    artwork: Option<ArtworkRef>,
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
            waiting_label: state.waiting_label.clone(),
            has_snap: snap.is_some(),
            player_id: snap.map_or_else(String::new, |s| s.player_id.clone()),
            raw_ms: snap.map_or(0, |s| s.raw_ms),
            playing: snap.is_some_and(|s| s.playing),
            song_id: snap.and_then(|s| s.song_id.clone()),
            queue_id: snap.and_then(|s| s.queue_id.clone()),
            title: snap.map_or_else(String::new, |s| s.title.clone()),
            artist: snap.map_or_else(String::new, |s| s.artist.clone()),
            album: snap.map_or_else(String::new, |s| s.album.clone()),
            lyric_source: snap.and_then(|s| s.lyric_source.clone()),
            lyric_provider: snap.and_then(|s| s.lyric_provider.clone()),
            artwork: snap.and_then(|s| s.artwork.clone()),
        }
    }
}

struct PollStep {
    publish: bool,
    snap: Option<Snapshot>,
}

struct Coordinator {
    players: Vec<Box<dyn PlayerProvider>>,
    lyrics: Vec<Box<dyn LyricsProvider>>,
    resolver: Resolver,
    active_player: Option<String>,
    transition_since: Option<Instant>,
    waiting_label: String,
}

impl Coordinator {
    fn new(players: Vec<Box<dyn PlayerProvider>>, lyrics: Vec<Box<dyn LyricsProvider>>) -> Self {
        let waiting_label = waiting_label_for(&players);
        Self {
            players,
            lyrics,
            resolver: Resolver::new(),
            active_player: None,
            transition_since: None,
            waiting_label,
        }
    }

    fn poll_once(&mut self, now: Instant) -> PollStep {
        let mut selected: Option<PlayerSnapshot> = None;
        let mut active_transitioning = false;
        let mut unavailable_reason: Option<String> = None;

        for player in &mut self.players {
            let pid = player.id();
            match player.poll() {
                PlayerEvent::Snapshot(snap) => {
                    if selected.is_none() {
                        selected = Some(*snap);
                    }
                }
                PlayerEvent::Transition => {
                    if self.active_player.as_deref() == Some(pid) {
                        active_transitioning = true;
                    }
                }
                PlayerEvent::NoItem => {}
                PlayerEvent::Unavailable(reason) => {
                    if unavailable_reason.is_none() && reason != "no_unique_client" {
                        unavailable_reason = Some(reason);
                    }
                }
            }
        }

        if let Some(player_snap) = selected {
            self.transition_since = None;
            self.active_player = Some(player_snap.player_id.clone());
            let resolved = self.resolver.observe(&player_snap, &mut self.lyrics, now);
            let snap = Snapshot {
                player_id: player_snap.player_id,
                player_name: player_snap.player_name,
                duration_ms: player_snap.duration_ms,
                raw_ms: player_snap.raw_ms,
                sampled_at: player_snap.sampled_at,
                playing: player_snap.playing,
                song_id: player_snap.song_id,
                queue_id: player_snap.queue_id,
                title: player_snap.title,
                artist: player_snap.artist,
                album: player_snap.album,
                lyrics: resolved.as_ref().map(|r| Arc::clone(&r.lyrics)),
                lyric_source: resolved.as_ref().map(|r| r.source.clone()),
                lyric_provider: resolved.map(|r| r.provider_id),
                artwork: player_snap.artwork,
            };
            PollStep {
                publish: true,
                snap: Some(snap),
            }
        } else if active_transitioning {
            let since = *self.transition_since.get_or_insert(now);
            if now.saturating_duration_since(since) < TRANSITION_GRACE {
                PollStep {
                    publish: false,
                    snap: None,
                }
            } else {
                self.active_player = None;
                self.resolver.clear(&mut self.lyrics);
                PollStep {
                    publish: true,
                    snap: None,
                }
            }
        } else {
            self.transition_since = None;
            self.active_player = None;
            self.resolver.clear(&mut self.lyrics);
            if unavailable_reason.is_some() {
                self.resolver.unavailable();
            }
            PollStep {
                publish: true,
                snap: None,
            }
        }
    }

    fn state(&self, snap: Option<Snapshot>) -> Arc<ViewState> {
        Arc::new(ViewState {
            snap,
            phase: self.resolver.phase().clone(),
            track_key: self.resolver.track_key().into(),
            waiting_label: self.waiting_label.clone(),
        })
    }
}

fn run(
    shared: Shared,
    players: Vec<Box<dyn PlayerProvider>>,
    lyrics: Vec<Box<dyn LyricsProvider>>,
    stop: Arc<AtomicBool>,
    on_change: impl Fn(),
) {
    let mut coordinator = Coordinator::new(players, lyrics);
    let mut last_published = PublishedKey::of(&shared.lock().unwrap());

    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let step = coordinator.poll_once(started);
        if step.publish {
            let next_state = coordinator.state(step.snap);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct FakePlayer {
        id: &'static str,
        name: &'static str,
        events: VecDeque<PlayerEvent>,
    }

    impl PlayerProvider for FakePlayer {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> &'static str {
            self.name
        }
        fn poll(&mut self) -> PlayerEvent {
            self.events.pop_front().unwrap_or(PlayerEvent::NoItem)
        }
    }

    struct FakeLyrics {
        id: &'static str,
        text: &'static str,
    }

    impl LyricsProvider for FakeLyrics {
        fn id(&self) -> &'static str {
            self.id
        }
        fn poll(&mut self, query: &LyricQuery<'_>, _now: Instant) -> Option<ResolvedLyrics> {
            (query.player_id == "secondary").then(|| ResolvedLyrics {
                lyrics: Arc::new(crate::lyrics::parse(self.text).unwrap()),
                source: LyricSource::Custom(self.id.into()),
                provider_id: self.id.into(),
            })
        }
    }

    fn make_snap(id: &str, name: &str, key: &str) -> PlayerSnapshot {
        PlayerSnapshot {
            player_id: id.into(),
            player_name: name.into(),
            track_key: key.into(),
            duration_ms: 120_000,
            raw_ms: 1_000,
            sampled_at: Instant::now(),
            playing: true,
            song_id: Some("1".into()),
            queue_id: None,
            title: "T".into(),
            artist: "A".into(),
            album: "B".into(),
            embedded_lyrics: None,
            artwork: None,
        }
    }

    #[test]
    fn coordinator_prefers_first_active_player_and_resolves_secondary_lyrics() {
        let primary = FakePlayer {
            id: "primary",
            name: "Primary",
            events: VecDeque::from([
                PlayerEvent::Snapshot(Box::new(make_snap("primary", "Primary", "p:1"))),
                PlayerEvent::NoItem,
            ]),
        };
        let secondary = FakePlayer {
            id: "secondary",
            name: "Secondary",
            events: VecDeque::from([
                PlayerEvent::Snapshot(Box::new(make_snap("secondary", "Secondary", "s:1"))),
                PlayerEvent::Snapshot(Box::new(make_snap("secondary", "Secondary", "s:2"))),
            ]),
        };
        let mut coord = Coordinator::new(
            vec![Box::new(primary), Box::new(secondary)],
            vec![Box::new(FakeLyrics {
                id: "fake_lrc",
                text: r#"<tt><body><p begin="0s" end="5s">hi</p></body></tt>"#,
            })],
        );
        assert_eq!(coord.waiting_label, "等待播放器");
        let now = Instant::now();

        let s1 = coord.poll_once(now).snap.unwrap();
        assert_eq!(s1.player_id, "primary");
        assert!(matches!(coord.resolver.phase(), Phase::NoLyrics));

        let s2 = coord
            .poll_once(now + Duration::from_millis(250))
            .snap
            .unwrap();
        assert_eq!(s2.player_id, "secondary");
        assert_eq!(s2.lyric_provider.as_deref(), Some("fake_lrc"));
        assert!(matches!(coord.resolver.phase(), Phase::Ready(_)));
    }
}
