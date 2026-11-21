//! Fixed-size, overlapping mono FFT for low-latency energy and drum onset detection.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub const SAMPLE_RATE: usize = 48_000;
const SIZE: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = SIZE / 2;
const EDGES: [f32; 4] = [35.0, 250.0, 2_000.0, 16_000.0];
const FLOOR_DB: f32 = -85.0;
const CEIL_DB: f32 = -15.0;
const TILT: [f32; 3] = [1.35, 1.0, 1.35];

/// Number of floats in the packed [`Audio`] contract.
pub const AUDIO_FLOATS: usize = 5;

/// Packed audio metrics shared across platforms: `[low, mid, high, flux, kick]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Audio {
    pub bands: [f32; 3],
    pub flux: f32,
    pub kick: f32,
}

impl Audio {
    pub fn to_floats(self) -> [f32; AUDIO_FLOATS] {
        [
            self.bands[0],
            self.bands[1],
            self.bands[2],
            self.flux,
            self.kick,
        ]
    }

    pub fn from_floats(values: &[f32]) -> Option<Self> {
        let values: [f32; AUDIO_FLOATS] = values.get(..AUDIO_FLOATS)?.try_into().ok()?;
        if !values.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self {
            bands: [values[0], values[1], values[2]],
            flux: values[3],
            kick: values[4],
        })
    }
}

/// One analysis frame: three RMS bands plus full-band and kick-band spectral flux.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Analysis {
    /// Linear RMS per band: 35–250 Hz, 250 Hz–2 kHz, 2–16 kHz.
    pub rms: [f32; 3],
    /// Normalised full-band spectral flux (0..1).
    pub flux: f32,
    /// Normalised low-band (35–250 Hz) spectral flux (0..1) for kick-drum tracking.
    pub kick: f32,
}

impl Analysis {
    /// Bands mapped to 0..1 on a fixed dBFS window.
    pub fn visual(&self) -> [f32; 3] {
        std::array::from_fn(|i| {
            let db = 20.0 * self.rms[i].max(1e-8).log10();
            (((db - FLOOR_DB) / (CEIL_DB - FLOOR_DB)) * TILT[i]).clamp(0.0, 1.0)
        })
    }

    /// Combines independent process captures in power; onsets take the max.
    pub fn combine(&mut self, other: Self) {
        for i in 0..3 {
            self.rms[i] = self.rms[i].hypot(other.rms[i]);
        }
        self.flux = self.flux.max(other.flux);
        self.kick = self.kick.max(other.kick);
    }
}

impl From<Analysis> for Audio {
    fn from(analysis: Analysis) -> Self {
        Self {
            bands: analysis.visual(),
            flux: analysis.flux,
            kick: analysis.kick,
        }
    }
}

pub struct Analyzer {
    ring: [f32; SIZE],
    position: usize,
    filled: usize,
    since_fft: usize,
    window: Vec<f32>,
    window_power: f32,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    band_of_bin: Vec<Option<usize>>,
    previous: Vec<f32>,
    primed: bool,
    analysis: Analysis,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Self {
        Self::with_sample_rate(SAMPLE_RATE)
    }

    pub fn with_sample_rate(sample_rate: usize) -> Self {
        let window: Vec<f32> = (0..SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos())
            .collect();
        let window_power = window.iter().map(|x| x * x).sum();
        let fft = FftPlanner::new().plan_fft_forward(SIZE);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        let sample_rate = sample_rate.max(8_000) as f32;
        let band_of_bin = (0..BINS)
            .map(|bin| {
                let hz = bin as f32 * sample_rate / SIZE as f32;
                EDGES
                    .windows(2)
                    .position(|range| range[0] <= hz && hz < range[1])
            })
            .collect();
        Self {
            ring: [0.0; SIZE],
            position: 0,
            filled: 0,
            since_fft: 0,
            window,
            window_power,
            fft,
            buffer: vec![Complex32::default(); SIZE],
            scratch,
            band_of_bin,
            previous: vec![0.0; BINS],
            primed: false,
            analysis: Analysis::default(),
        }
    }

    pub fn clear(&mut self) {
        self.ring = [0.0; SIZE];
        self.position = 0;
        self.filled = 0;
        self.since_fft = 0;
        self.previous.fill(0.0);
        self.primed = false;
        self.analysis = Analysis::default();
    }

    pub fn push(&mut self, left: f32, right: f32) {
        let mono = 0.5 * (finite(left) + finite(right));
        self.ring[self.position] = mono;
        self.position = (self.position + 1) % SIZE;
        self.filled = (self.filled + 1).min(SIZE);
        self.since_fft += 1;
        if self.filled == SIZE && self.since_fft >= HOP {
            self.since_fft = 0;
            self.transform();
        }
    }

    pub fn analysis(&self) -> Analysis {
        self.analysis
    }

    fn transform(&mut self) {
        for (i, value) in self.buffer.iter_mut().enumerate() {
            *value = Complex32::new(self.ring[(self.position + i) % SIZE] * self.window[i], 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);

        let mut rms = [0.0_f32; 3];
        let mut rise = 0.0_f32;
        let mut total = 0.0_f32;
        let mut kick_rise = 0.0_f32;
        let mut kick_total = 0.0_f32;

        for (bin, value) in self.buffer.iter().enumerate().take(BINS).skip(1) {
            let power = 2.0 * value.norm_sqr() / (SIZE as f32 * self.window_power);
            let mag = power.sqrt();
            total += mag;
            if self.primed {
                rise += (mag - self.previous[bin]).max(0.0);
            }
            if let Some(band) = self.band_of_bin[bin] {
                rms[band] += power;
                if band == 0 {
                    kick_total += mag;
                    if self.primed {
                        kick_rise += (mag - self.previous[bin]).max(0.0);
                    }
                }
            }
            self.previous[bin] = mag;
        }

        let flux = if self.primed {
            (rise / (total + 1e-6)).min(1.0)
        } else {
            0.0
        };
        let kick = if self.primed {
            (kick_rise / (kick_total + 1e-6)).min(1.0)
        } else {
            0.0
        };
        self.primed = true;
        self.analysis = Analysis {
            rms: rms.map(f32::sqrt),
            flux,
            kick,
        };
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_band_energy_and_detects_low_end_onset() {
        let mut analyzer = Analyzer::new();
        for i in 0..SIZE {
            let s = 0.5 * (std::f32::consts::TAU * 750.0 * i as f32 / SAMPLE_RATE as f32).sin();
            analyzer.push(s, s);
        }
        let steady = analyzer.analysis();
        assert!(steady.rms[1] > 0.3 && steady.rms[0] < 0.005);

        // Inject a strong 90 Hz drum burst.
        for i in 0..HOP {
            let s = 0.8 * (std::f32::consts::TAU * 90.0 * i as f32 / SAMPLE_RATE as f32).sin();
            analyzer.push(s, s);
        }
        let hit = analyzer.analysis();
        assert!(hit.kick > 0.25 && hit.flux > 0.15);
    }
}
