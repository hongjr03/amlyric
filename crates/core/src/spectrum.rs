//! Fixed-size, overlapping FFT of stereo process-loopback samples. No audio storage.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub const SAMPLE_RATE: usize = 48_000;
const SIZE: usize = 4096;
const HOP: usize = 1024;
const EDGES: [f32; 4] = [35.0, 250.0, 2000.0, 16000.0];

#[derive(Clone, Copy, Debug, Default)]
pub struct Bands {
    /// Linear RMS per band: 35–250 Hz, 250 Hz–2 kHz, 2–16 kHz.
    pub rms: [f32; 3],
}
impl Bands {
    pub fn visual(self) -> [f32; 3] {
        self.rms.map(|rms| {
            // Fixed dBFS scale, not independent normalization of each band.
            // Silence remains zero and low-level noise is not amplified to full scale.
            ((20.0 * rms.max(1e-8).log10() + 65.0) / 55.0).clamp(0.0, 1.0)
        })
    }
    pub fn combine(&mut self, other: Self) {
        for (a, b) in self.rms.iter_mut().zip(other.rms) {
            *a = a.hypot(b);
        }
    }
}

pub struct Analyzer {
    sample_rate: usize,
    ring: [[f32; SIZE]; 2],
    position: usize,
    filled: usize,
    since_fft: usize,
    window: Vec<f32>,
    window_power: f32,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    bands: Bands,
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
        Self {
            sample_rate: sample_rate.max(8_000),
            ring: [[0.0; SIZE]; 2],
            position: 0,
            filled: 0,
            since_fft: 0,
            window,
            window_power,
            fft,
            buffer: vec![Complex32::default(); SIZE],
            scratch,
            bands: Bands::default(),
        }
    }
    pub fn clear(&mut self) {
        self.ring = [[0.0; SIZE]; 2];
        self.position = 0;
        self.filled = 0;
        self.since_fft = 0;
        self.bands = Bands::default();
    }
    pub fn push(&mut self, left: f32, right: f32) {
        for (channel, sample) in self.ring.iter_mut().zip([left, right]) {
            channel[self.position] = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        self.position = (self.position + 1) % SIZE;
        self.filled = (self.filled + 1).min(SIZE);
        self.since_fft += 1;
        if self.filled == SIZE && self.since_fft >= HOP {
            self.since_fft = 0;
            self.transform();
        }
    }
    pub fn bands(&self) -> Bands {
        self.bands
    }
    fn transform(&mut self) {
        let mut power = [0.0; 3];
        for channel in &self.ring {
            for (i, value) in self.buffer.iter_mut().enumerate() {
                *value = Complex32::new(channel[(self.position + i) % SIZE] * self.window[i], 0.0);
            }
            self.fft
                .process_with_scratch(&mut self.buffer, &mut self.scratch);
            for (bin, value) in self.buffer.iter().enumerate().take(SIZE / 2).skip(1) {
                let hz = bin as f32 * self.sample_rate as f32 / SIZE as f32;
                if let Some(band) = EDGES.windows(2).position(|r| r[0] <= hz && hz < r[1]) {
                    // One-sided FFT factor 2 and stereo average /2 cancel.
                    power[band] += value.norm_sqr() / (SIZE as f32 * self.window_power);
                }
            }
        }
        self.bands = Bands {
            rms: power.map(f32::sqrt),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f32, anti_phase: bool) -> Bands {
        let mut analyzer = Analyzer::new();
        for i in 0..SIZE * 3 {
            let value = 0.5 * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin();
            analyzer.push(value, if anti_phase { -value } else { value });
        }
        analyzer.bands()
    }
    #[test]
    fn a_44k1_tap_keeps_the_band_edges() {
        let mut analyzer = Analyzer::with_sample_rate(44_100);
        for i in 0..SIZE * 3 {
            let value = 0.5 * (std::f32::consts::TAU * 750.0 * i as f32 / 44_100.0).sin();
            analyzer.push(value, value);
        }
        let bands = analyzer.bands();
        assert!(bands.rms[1] > 0.3, "{bands:?}");
        assert!(bands.rms[0] < 0.001 && bands.rms[2] < 0.001, "{bands:?}");
    }

    #[test]
    fn real_frequencies_land_in_their_bands_with_calibrated_rms() {
        for (band, hz) in [93.75, 750.0, 6000.0].into_iter().enumerate() {
            let result = tone(hz, false);
            assert!(
                (result.rms[band] - 0.5 / 2.0_f32.sqrt()).abs() < 0.005,
                "{result:?}"
            );
            for (other, rms) in result.rms.into_iter().enumerate() {
                if other != band {
                    assert!(rms < 0.001, "{result:?}");
                }
            }
        }
    }
    #[test]
    fn opposite_phase_channels_do_not_cancel_and_silence_clears_history() {
        assert!((tone(750.0, true).rms[1] - tone(750.0, false).rms[1]).abs() < 0.001);
        let mut analyzer = Analyzer::new();
        for _ in 0..SIZE * 2 {
            analyzer.push(0.4, -0.4);
        }
        analyzer.clear();
        for _ in 0..SIZE {
            analyzer.push(f32::NAN, 0.0);
        }
        assert_eq!(analyzer.bands().visual(), [0.0; 3]);
        assert_eq!(Bands::default().visual(), [0.0; 3]);
    }
}
