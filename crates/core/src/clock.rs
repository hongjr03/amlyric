//! Interpolation of the client's reported playback position between samples.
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
    /// Feed one observation. `sampled_at` is when the client produced the
    /// position, not when it reached us: the difference is real playback age.
    pub fn observe(
        &mut self,
        raw_ms: i64,
        sampled_at: Instant,
        playing: bool,
        track_key: &str,
        now: Instant,
    ) {
        self.tick(now);
        let age = if playing {
            now.saturating_duration_since(sampled_at).as_secs_f64() * 1000.0
        } else {
            0.0
        };
        let target = raw_ms as f64 + age;
        let changed = !self.initialized || self.track_key != track_key || self.playing != playing;
        let fresh = raw_ms != self.last_raw_ms;
        let err = target - self.pos_ms;
        if changed || !playing || (fresh && (raw_ms < self.last_raw_ms || err.abs() > 500.0)) {
            // Pause, seek and track changes may move back.
            self.pos_ms = target;
        } else if fresh {
            self.pos_ms += err.clamp(-100.0, 100.0) * 0.25;
        }
        if changed || raw_ms != self.last_raw_ms {
            self.last_progress_at = now;
        }
        self.track_key = track_key.into();
        self.last_raw_ms = raw_ms;
        self.playing = playing;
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
    fn observe(clock: &mut PlaybackClock, ms: i64, playing: bool, at: Instant, now: Instant) {
        clock.observe(ms, at, playing, "k", now);
    }
    #[test]
    fn repeated_cache_values_do_not_pull_clock_back() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        observe(&mut c, 1000, true, t, t);
        for i in 1..=5 {
            let now = t + Duration::from_millis(i * 500);
            observe(&mut c, 1000, true, now, now);
        }
        assert_eq!(c.tick(t + Duration::from_millis(2500)), 3500);
    }
    #[test]
    fn a_stalled_position_cannot_extrapolate_forever() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        observe(&mut c, 1000, true, t, t);
        let later = t + Duration::from_secs(30);
        observe(&mut c, 1000, true, later, later);
        assert_eq!(c.tick(later), 4000);
        assert_eq!(c.tick(later + Duration::from_secs(30)), 4000);
    }
    #[test]
    fn pause_reanchors_even_backwards_then_stays_frozen() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        observe(&mut c, 1000, true, t, t);
        let now = t + Duration::from_secs(1);
        observe(&mut c, 1700, false, now, now);
        assert_eq!(c.tick(now + Duration::from_secs(20)), 1700);
    }
    #[test]
    fn seeks_in_both_directions() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        observe(&mut c, 10000, true, t, t);
        let t = t + Duration::from_secs(1);
        observe(&mut c, 5000, true, t, t);
        assert_eq!(c.tick(t), 5000);
        observe(&mut c, 25000, true, t, t);
        assert_eq!(c.tick(t), 25000);
    }
    #[test]
    fn delivery_age_applies_only_while_playing() {
        let t = Instant::now();
        let mut c = PlaybackClock::new();
        observe(&mut c, 1000, true, t, t + Duration::from_secs(1));
        assert_eq!(c.tick(t + Duration::from_secs(1)), 2000);
        observe(&mut c, 1000, false, t, t + Duration::from_secs(1));
        assert_eq!(c.tick(t + Duration::from_secs(10)), 1000);
    }
}
