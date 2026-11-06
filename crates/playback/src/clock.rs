//! Local interpolation of the native client's cached playback position.
use crate::Snapshot;
use std::time::Instant;

pub struct PlaybackClock {
    track_key: String,
    pos_ms: f64,
    last_tick: Instant,
    last_progress_at: Instant,
    last_raw_ms: i64,
    playing: bool,
    initialized: bool,
}
impl Default for PlaybackClock {
    fn default() -> Self {
        Self::new()
    }
}
impl PlaybackClock {
    pub fn new() -> Self {
        Self {
            track_key: String::new(),
            pos_ms: 0.0,
            last_tick: Instant::now(),
            last_progress_at: Instant::now(),
            last_raw_ms: 0,
            playing: false,
            initialized: false,
        }
    }
    pub fn reset(&mut self) {
        self.initialized = false;
    }
    pub fn observe(&mut self, snap: &Snapshot, track_key: &str, now: Instant) {
        self.tick(now);
        let age = if snap.playing {
            now.saturating_duration_since(snap.sampled_at).as_secs_f64() * 1000.0
        } else {
            0.0
        };
        let target = snap.raw_ms as f64 + age;
        let changed =
            !self.initialized || self.track_key != track_key || self.playing != snap.playing;
        let fresh = snap.raw_ms != self.last_raw_ms;
        let err = target - self.pos_ms;
        if changed
            || !snap.playing
            || (fresh && (snap.raw_ms < self.last_raw_ms || err.abs() > 500.0))
        {
            // Pause, seek and track changes may move back.
            self.pos_ms = target;
        } else if fresh {
            self.pos_ms += err.clamp(-100.0, 100.0) * 0.25;
        }
        if changed || snap.raw_ms != self.last_raw_ms {
            self.last_progress_at = now;
        }
        self.track_key = track_key.into();
        self.last_raw_ms = snap.raw_ms;
        self.playing = snap.playing;
        self.initialized = true;
        self.last_tick = now;
    }
    pub fn tick(&mut self, now: Instant) -> i64 {
        if !self.initialized {
            return 0;
        }
        if self.playing {
            let limit = self.last_progress_at + std::time::Duration::from_secs(3);
            let until = now.min(limit);
            self.pos_ms += until
                .saturating_duration_since(self.last_tick)
                .as_secs_f64()
                * 1000.0;
        }
        self.last_tick = now;
        self.pos_ms.round() as i64
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn snap(ms: i64, playing: bool, at: Instant) -> Snapshot {
        Snapshot {
            duration_ms: 200_000,
            raw_ms: ms,
            sampled_at: at,
            playing,
            song_id: Some("123".into()),
            queue_id: None,
            native_lyrics: None,
            lyric_source: None,
            native_artwork: None,
        }
    }
    #[test]
    fn repeated_cache_values_do_not_pull_clock_back() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        c.observe(&snap(1000, true, t), "k", t);
        for i in 1..=5 {
            let now = t + Duration::from_millis(i * 500);
            c.observe(&snap(1000, true, now), "k", now);
        }
        assert_eq!(c.tick(t + Duration::from_millis(2500)), 3500);
    }
    #[test]
    fn a_stalled_position_cannot_extrapolate_forever() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        c.observe(&snap(1000, true, t), "k", t);
        let later = t + Duration::from_secs(30);
        c.observe(&snap(1000, true, later), "k", later);
        assert_eq!(c.tick(later), 4000);
        assert_eq!(c.tick(later + Duration::from_secs(30)), 4000);
    }
    #[test]
    fn pause_reanchors_even_backwards_then_stays_frozen() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        c.observe(&snap(1000, true, t), "k", t);
        let now = t + Duration::from_secs(1);
        c.observe(&snap(1700, false, now), "k", now);
        assert_eq!(c.tick(now + Duration::from_secs(20)), 1700);
    }
    #[test]
    fn seeks_in_both_directions() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        c.observe(&snap(10000, true, t), "k", t);
        let t = t + Duration::from_secs(1);
        c.observe(&snap(5000, true, t), "k", t);
        assert_eq!(c.tick(t), 5000);
        c.observe(&snap(25000, true, t), "k", t);
        assert_eq!(c.tick(t), 25000);
    }
    #[test]
    fn delivery_age_applies_only_while_playing() {
        let t = Instant::now();
        let mut s = snap(1000, true, t);
        let mut c = PlaybackClock::new();
        c.observe(&s, "k", t + Duration::from_secs(1));
        assert_eq!(c.tick(t + Duration::from_secs(1)), 2000);
        s.playing = false;
        c.observe(&s, "k", t + Duration::from_secs(1));
        assert_eq!(c.tick(t + Duration::from_secs(10)), 1000);
    }
}
