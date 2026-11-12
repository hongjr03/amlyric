//! Tempo and beat phase from the onset envelope.
//!
//! The estimator is the published one behind `librosa.beat.tempo`: autocorrelate
//! the onset-strength envelope over 60–180 BPM and weight the lags with a
//! log-Gaussian prior around 120 BPM (Ellis 2007), which is what stops the
//! estimate from jumping to half or double tempo. A phase-locked loop then pulls
//! the phase so strong onsets land on the grid.
//!
//! Every visual in this app is a function of that phase, not of per-frame
//! springs: one dominant period is what makes motion read as music rather than
//! as jitter, and it is how beat-synced visuals are built everywhere else.

/// Tempo search range. Below 60 the half-tempo of a fast track looks like a
/// different song; above 180 the double of a slow one does.
pub const BPM_MIN: f32 = 60.0;
pub const BPM_MAX: f32 = 180.0;
/// Onset envelope history kept for the autocorrelation: 256 frames ≈ 5.5 s.
const HISTORY: usize = 256;
/// Frames the tempo is measured over: 188 × 21.3 ms ≈ 4 s, four beats at 60 BPM.
const WINDOW: usize = 188;
/// Re-measure this often (≈2 s). Tempo changes between sections are slower.
const REESTIMATE: usize = 94;
/// Centre and width of the tempo prior, in octaves.
const PRIOR_BPM: f32 = 120.0;
const PRIOR_OCTAVES: f32 = 1.0;
/// How hard one accented onset pulls the phase toward the grid.
const PHASE_GAIN: f32 = 0.18;
/// An onset has to beat the recent mean by this much before it is a beat.
const ACCENT_RATIO: f32 = 1.6;
/// Hysteresis: a new tempo has to explain the same window this much better than
/// the tempo currently locked, otherwise a transition noise would win.
const SWITCH_MARGIN: f32 = 1.15;
/// ...and much better before an octave jump (half or double) is accepted.
const OCTAVE_MARGIN: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// Seconds per beat.
    pub period: f32,
    /// Position inside the beat, 0…1, 0 = on the beat.
    pub phase: f32,
    /// How periodic the envelope actually is, 0…1.
    pub confidence: f32,
}
impl Default for Beat {
    fn default() -> Self {
        Self {
            period: 0.5,
            phase: 0.0,
            confidence: 0.0,
        }
    }
}

pub struct Tempo {
    frame_dt: f32,
    envelope: [f32; HISTORY],
    at: usize,
    filled: usize,
    since_estimate: usize,
    period: f32,
    phase: f32,
    confidence: f32,
    /// Set once a tempo has been adopted from the envelope.
    adopted: bool,
}
impl Tempo {
    /// `frame_dt` is the analysis hop in seconds.
    pub fn new(frame_dt: f32) -> Self {
        Self {
            frame_dt: frame_dt.max(1e-3),
            envelope: [0.0; HISTORY],
            at: 0,
            filled: 0,
            since_estimate: 0,
            period: 60.0 / PRIOR_BPM,
            phase: 0.0,
            confidence: 0.0,
            adopted: false,
        }
    }
    pub fn clear(&mut self) {
        self.envelope = [0.0; HISTORY];
        self.at = 0;
        self.filled = 0;
        self.since_estimate = 0;
        self.phase = 0.0;
        self.confidence = 0.0;
        self.adopted = false;
    }
    pub fn beat(&self) -> Beat {
        Beat {
            period: self.period.clamp(60.0 / BPM_MAX, 60.0 / BPM_MIN),
            phase: self.phase,
            confidence: self.confidence,
        }
    }
    /// One analysis frame of onset strength.
    pub fn push(&mut self, onset: f32) -> Beat {
        let onset = if onset.is_finite() {
            onset.max(0.0)
        } else {
            0.0
        };
        self.envelope[self.at] = onset;
        self.at = (self.at + 1) % HISTORY;
        self.filled = (self.filled + 1).min(HISTORY);

        self.phase = (self.phase + self.frame_dt / self.period).rem_euclid(1.0);
        // An accent pulls the phase toward the grid: this is a PLL, so the beat
        // tracks a drifting performance instead of assuming a fixed grid.
        if onset > 0.03 && onset > ACCENT_RATIO * self.recent_mean() {
            let error = self.phase - (self.phase + 0.5).floor();
            self.phase = (self.phase - PHASE_GAIN * error).rem_euclid(1.0);
        }

        self.since_estimate += 1;
        if self.filled >= WINDOW && self.since_estimate >= REESTIMATE {
            self.since_estimate = 0;
            self.estimate();
        }
        self.beat()
    }

    /// Mean of the last second, used as the accent threshold.
    fn recent_mean(&self) -> f32 {
        let count = (1.0 / self.frame_dt) as usize;
        let count = count.clamp(1, self.filled.max(1));
        let mut sum = 0.0;
        for step in 0..count {
            sum += self.envelope[(self.at + HISTORY - 1 - step) % HISTORY];
        }
        sum / count as f32
    }

    /// Autocorrelation over the tempo range with the log-Gaussian prior.
    fn estimate(&mut self) {
        let lag_min = (60.0 / BPM_MAX / self.frame_dt).floor().max(2.0) as usize;
        let lag_max = ((60.0 / BPM_MIN / self.frame_dt).ceil() as usize).min(WINDOW / 2);
        if lag_max <= lag_min + 2 {
            return;
        }
        // Oldest-to-newest window.
        let window: Vec<f32> = (0..WINDOW)
            .map(|step| self.envelope[(self.at + HISTORY - WINDOW + step) % HISTORY])
            .collect();
        let mean = window.iter().sum::<f32>() / WINDOW as f32;
        let centred: Vec<f32> = window.iter().map(|value| value - mean).collect();
        let energy: f32 = centred.iter().map(|value| value * value).sum();
        if energy <= 1e-9 {
            self.confidence *= 0.5;
            return;
        }
        let score_at = |lag: usize| -> f32 {
            let mut sum = 0.0;
            for i in 0..WINDOW - lag {
                sum += centred[i] * centred[i + lag];
            }
            let bpm = 60.0 / (lag as f32 * self.frame_dt);
            let octaves = (bpm / PRIOR_BPM).log2() / PRIOR_OCTAVES;
            (sum / energy) * (-0.5 * octaves * octaves).exp()
        };
        let mut best = (lag_min, f32::MIN);
        for lag in lag_min..=lag_max {
            let score = score_at(lag);
            if score > best.1 {
                best = (lag, score);
            }
        }
        // Parabolic refinement for sub-frame period resolution.
        let (lag, score) = best;
        let (left, right) = (score_at(lag - 1), score_at(lag + 1));
        let denominator = left - 2.0 * score + right;
        let offset = if denominator.abs() > 1e-9 {
            (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let period = (lag as f32 + offset) * self.frame_dt;
        self.confidence = score.clamp(0.0, 1.0);

        // Compare against the tempo in hand on this same window, not against a
        // historical score: during a transition the old tempo still explains
        // part of the window, and once it stops explaining it, the new one wins.
        let current = (self.period / self.frame_dt).round() as usize;
        let current = current.clamp(lag_min, lag_max);
        let held = score_at(current);
        let ratio = (period / self.period).log2().abs();
        let octave = (ratio - 1.0).abs() < 0.15 || (ratio - 2.0).abs() < 0.2;
        let margin = if octave { OCTAVE_MARGIN } else { SWITCH_MARGIN };
        if !self.adopted || score > held * margin {
            self.period = period.clamp(60.0 / BPM_MAX, 60.0 / BPM_MIN);
            self.adopted = true;
        }
    }
}

#[cfg(test)]
mod tests;
