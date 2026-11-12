//! Fixed-size, overlapping FFT of stereo samples. No audio storage.
//!
//! The ring holds the signal in mid/side form, so one transform yields both the
//! band energy and how much of it sits outside the centre. Everything the visual
//! needs is derived from the same spectrum, with published algorithms only:
//!
//! - **mid/side bands** — linear RMS per band, and the stereo width for free.
//! - **spectral flux** (Böck & Widmer) — half-wave rectified rise of the
//!   magnitude spectrum, normalised by total magnitude so it measures change
//!   rather than loudness. This is the onset-strength envelope.
//! - **tempo and beat phase** — autocorrelation of that envelope with a
//!   log-Gaussian prior, then a PLL (`crate::beat`, Ellis 2007).
//! - **log-frequency centroid** — timbre, not loudness.
//! - **chroma movement** — cosine distance of pitch-class histograms folded from
//!   a ~200 ms smoothing of the spectrum (Müller), so a chord change or a new
//!   voice fires it but a drum hit does not.
use crate::beat::{Beat, Tempo};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub const SAMPLE_RATE: usize = 48_000;
const SIZE: usize = 4096;
const HOP: usize = 1024;
const BINS: usize = SIZE / 2;
const EDGES: [f32; 4] = [35.0, 250.0, 2_000.0, 16_000.0];
/// Chroma is folded from 35 Hz–2 kHz only: above that the partials of one note
/// would dominate the pitch-class histogram.
const CHROMA_TOP_HZ: f32 = 2_000.0;
/// Per-frame blend of the magnitude EMA the chroma is folded from: about
/// 200 ms of history, so a transient cannot rewrite the pitch-class histogram.
const HARMONIC_SMOOTHING: f32 = 0.1;
/// Frames the harmony is compared against: 24 × 21.3 ms ≈ 510 ms. Comparing a
/// single frame apart cannot see a slow chord change, and comparing against the
/// previous frame is what made a transient look like a new key.
const HARMONY_LAG: usize = 24;
/// Cosine distance is small for a real chord move; scale it into 0…1.
const NOVELTY_GAIN: f32 = 2.0;
/// Fixed visual window, in dBFS of one band. A real process-loopback capture
/// measured −67 dBFS in the low band and −45 dBFS in the mid band, so a −65 dBFS
/// floor clipped both outer bands to exactly zero. Silence still maps to zero
/// because the log runs out.
const FLOOR_DB: f32 = -85.0;
const CEIL_DB: f32 = -15.0;
/// Static tilt: mixes put far less energy in the outer bands than in the mid.
const TILT: [f32; 3] = [1.35, 1.0, 1.35];

/// One analysis frame: everything the platform hands the visual, before the
/// platform-specific mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Analysis {
    /// Linear RMS per band: 35–250 Hz, 250 Hz–2 kHz, 2–16 kHz.
    pub rms: [f32; 3],
    /// Linear RMS of the side signal `(left − right) / 2`, same bands.
    pub side: [f32; 3],
    /// Normalised spectral flux, 0…1: the onset-strength envelope.
    pub flux: f32,
    /// Log-frequency spectral centroid: 0 at 35 Hz, 1 at 16 kHz.
    pub centroid: f32,
    /// How far the smoothed chroma moved since the previous frame, 0…1.
    pub novelty: f32,
    /// Tempo and beat phase, locked to the onset envelope.
    pub beat: Beat,
    /// Analysis frame counter. The motion uses it to tell a fresh frame from a
    /// repeated one when it extrapolates the beat phase between frames.
    pub frame: u32,
}
impl Analysis {
    /// Bands on a fixed dBFS scale. Not normalised per band: silence stays zero
    /// and low-level noise is not amplified to full scale.
    pub fn visual(&self) -> [f32; 3] {
        std::array::from_fn(|i| {
            let db = 20.0 * self.rms[i].max(1e-8).log10();
            (((db - FLOOR_DB) / (CEIL_DB - FLOOR_DB)) * TILT[i]).clamp(0.0, 1.0)
        })
    }
    /// Share of each band that is not in the centre, 0…1. A mono master stays
    /// near zero; a wide chorus approaches one.
    pub fn width(&self) -> [f32; 3] {
        std::array::from_fn(|i| (self.side[i] / self.rms[i].max(1e-9)).clamp(0.0, 1.0))
    }
    /// Independent captures add in power, so their RMS values combine by
    /// hypotenuse; events and geometry come from whichever source is louder.
    pub fn combine(&mut self, other: Self) {
        for i in 0..3 {
            self.rms[i] = self.rms[i].hypot(other.rms[i]);
            self.side[i] = self.side[i].hypot(other.side[i]);
        }
        self.flux = self.flux.max(other.flux);
        self.novelty = self.novelty.max(other.novelty);
        if other.rms[1] > self.rms[1] {
            self.centroid = other.centroid;
        }
        if other.beat.confidence > self.beat.confidence {
            self.beat = other.beat;
        }
    }
}

pub struct Analyzer {
    /// `[mid, side]` rings of interleaved history.
    ring: [[f32; SIZE]; 2],
    position: usize,
    filled: usize,
    since_fft: usize,
    window: Vec<f32>,
    window_power: f32,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    /// Band index per FFT bin, or `None` outside 35 Hz–16 kHz.
    band_of_bin: Vec<Option<usize>>,
    /// Pitch class (0–11) per FFT bin, or `None` outside the chroma range.
    pitch_of_bin: Vec<Option<usize>>,
    /// Log-frequency position per bin, 0 at 35 Hz and 1 at 16 kHz.
    tone_of_bin: Vec<f32>,
    /// Combined channel power per bin, this frame, then magnitude.
    magnitude: Vec<f32>,
    /// Combined channel magnitude per bin, previous frame.
    previous: Vec<f32>,
    /// Harmonic picture: a ~200 ms EMA of the magnitude spectrum.
    smooth: Vec<f32>,
    /// Normalised pitch-class histograms, newest last. `HARMONY_LAG` frames back
    /// is what the current frame is compared against.
    chroma: [[f32; 12]; HARMONY_LAG],
    chroma_at: usize,
    /// Valid (non-silent) frames in the history, capped at `HARMONY_LAG`.
    chroma_valid: usize,
    frame: u32,
    tempo: Tempo,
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

    /// Taps and loopbacks are not always 48 kHz; the band edges have to follow
    /// the rate the platform actually delivers.
    pub fn with_sample_rate(sample_rate: usize) -> Self {
        let window: Vec<_> = (0..SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos())
            .collect();
        let window_power = window.iter().map(|x| x * x).sum();
        let fft = FftPlanner::new().plan_fft_forward(SIZE);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        let sample_rate = sample_rate.max(8_000) as f32;
        let hz_of_bin = |bin: usize| bin as f32 * sample_rate / SIZE as f32;
        let band_of_bin = (0..BINS)
            .map(|bin| {
                let hz = hz_of_bin(bin);
                EDGES
                    .windows(2)
                    .position(|range| range[0] <= hz && hz < range[1])
            })
            .collect();
        let pitch_of_bin = (0..BINS)
            .map(|bin| {
                let hz = hz_of_bin(bin);
                (EDGES[0]..CHROMA_TOP_HZ).contains(&hz).then(|| {
                    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
                    (midi.round() as i32).rem_euclid(12) as usize
                })
            })
            .collect();
        let tone_of_bin = (0..BINS)
            .map(|bin| {
                let hz = hz_of_bin(bin).max(EDGES[0]);
                ((hz / EDGES[0]).ln() / (EDGES[3] / EDGES[0]).ln()).clamp(0.0, 1.0)
            })
            .collect();
        Self {
            ring: [[0.0; SIZE]; 2],
            position: 0,
            filled: 0,
            since_fft: 0,
            window,
            window_power,
            fft,
            buffer: vec![Complex32::default(); SIZE],
            scratch,
            band_of_bin,
            pitch_of_bin,
            tone_of_bin,
            magnitude: vec![0.0; BINS],
            previous: vec![0.0; BINS],
            smooth: vec![0.0; BINS],
            chroma: [[0.0; 12]; HARMONY_LAG],
            chroma_at: 0,
            chroma_valid: 0,
            frame: 0,
            tempo: Tempo::new(HOP as f32 / sample_rate),
            primed: false,
            analysis: Analysis::default(),
        }
    }
    pub fn clear(&mut self) {
        self.ring = [[0.0; SIZE]; 2];
        self.position = 0;
        self.filled = 0;
        self.since_fft = 0;
        self.previous.fill(0.0);
        self.smooth.fill(0.0);
        self.chroma = [[0.0; 12]; HARMONY_LAG];
        self.chroma_at = 0;
        self.chroma_valid = 0;
        self.tempo.clear();
        self.frame = 0;
        // The first frame after a gap is all rise; it must not read as an onset.
        self.primed = false;
        self.analysis = Analysis::default();
    }
    pub fn push(&mut self, left: f32, right: f32) {
        let (left, right) = (finite(left), finite(right));
        for (channel, sample) in self
            .ring
            .iter_mut()
            .zip([0.5 * (left + right), 0.5 * (left - right)])
        {
            channel[self.position] = sample;
        }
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
        let mut rms = [0.0; 3];
        let mut side = [0.0; 3];
        self.magnitude.fill(0.0);
        for (channel, history) in self.ring.iter().enumerate() {
            for (i, value) in self.buffer.iter_mut().enumerate() {
                *value = Complex32::new(history[(self.position + i) % SIZE] * self.window[i], 0.0);
            }
            self.fft
                .process_with_scratch(&mut self.buffer, &mut self.scratch);
            for (bin, value) in self.buffer.iter().enumerate().take(BINS).skip(1) {
                // One-sided FFT factor 2; mid + side power is the per-channel
                // power of the original stereo pair, so the scale is unchanged.
                let power = 2.0 * value.norm_sqr() / (SIZE as f32 * self.window_power);
                self.magnitude[bin] += power;
                if let Some(band) = self.band_of_bin[bin] {
                    rms[band] += power;
                    if channel == 1 {
                        side[band] += power;
                    }
                }
            }
        }
        let (flux, centroid, novelty) = self.describe();
        let beat = self.tempo.push(flux);
        self.frame = self.frame.wrapping_add(1);
        self.analysis = Analysis {
            rms: rms.map(f32::sqrt),
            side: side.map(f32::sqrt),
            flux,
            centroid,
            novelty,
            beat,
            frame: self.frame,
        };
    }

    /// Second pass over the combined magnitude spectrum: spectral flux,
    /// log-frequency centroid and chroma movement.
    fn describe(&mut self) -> (f32, f32, f32) {
        let mut rise = 0.0;
        let mut total = 0.0;
        let mut tone = 0.0;
        let mut chroma = [0.0; 12];
        for (bin, power) in self.magnitude.iter().enumerate() {
            let magnitude = power.sqrt();
            total += magnitude;
            if self.primed {
                rise += (magnitude - self.previous[bin]).max(0.0);
            }
            tone += magnitude * self.tone_of_bin[bin];
            // Chroma comes from the smoothed spectrum: a drum hit splatters
            // across every pitch class for one frame, a new note does not.
            self.smooth[bin] += HARMONIC_SMOOTHING * (magnitude - self.smooth[bin]);
            if let Some(pitch) = self.pitch_of_bin[bin] {
                chroma[pitch] += self.smooth[bin];
            }
            self.previous[bin] = magnitude;
        }
        let flux = if self.primed {
            (rise / (total + 1e-6)).min(1.0)
        } else {
            0.0
        };
        let centroid = if total > 1e-6 {
            (tone / total).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let energy: f32 = chroma.iter().map(|value| value * value).sum();
        let novelty = if energy > 1e-7 {
            // L2, not L1: the dot product has to be a cosine for the distance to
            // mean "moved", not "less energy in the same bins".
            let norm = energy.sqrt();
            let unit = chroma.map(|value| value / norm);
            // Silence is not harmony: only compare against a reference that is
            // itself filled, otherwise every note start would read as a change.
            let novelty = if self.primed && self.chroma_valid >= HARMONY_LAG {
                let reference = self.chroma[self.chroma_at];
                let dot: f32 = unit.iter().zip(&reference).map(|(a, b)| a * b).sum();
                ((1.0 - dot) * NOVELTY_GAIN).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.chroma[self.chroma_at] = unit;
            self.chroma_at = (self.chroma_at + 1) % HARMONY_LAG;
            self.chroma_valid = (self.chroma_valid + 1).min(HARMONY_LAG);
            novelty
        } else {
            // A gap breaks the history: what follows is a new phrase, not a chord
            // change.
            self.chroma[self.chroma_at] = [0.0; 12];
            self.chroma_at = (self.chroma_at + 1) % HARMONY_LAG;
            self.chroma_valid = 0;
            0.0
        };
        self.primed = true;
        (flux, centroid, novelty)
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
mod tests;
