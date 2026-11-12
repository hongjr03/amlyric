use super::*;

const FRAME: f32 = 1024.0 / 48_000.0;

/// A tempo whose beat is a whole number of analysis frames, so the synthetic
/// grid has no rounding jitter of its own.
fn grid(frames_per_beat: usize) -> f32 {
    60.0 / (frames_per_beat as f32 * FRAME)
}

/// An onset envelope with one frame of strength per beat, like a kick on a grid.
fn clicks(bpm: f32, seconds: f32) -> Vec<f32> {
    clicks_with(bpm, seconds, |_| 1.0)
}

fn clicks_with(bpm: f32, seconds: f32, amplitude: impl Fn(usize) -> f32) -> Vec<f32> {
    let period = 60.0 / bpm;
    let frames = (seconds / FRAME) as usize;
    (0..frames)
        .map(|i| {
            let t = i as f32 * FRAME;
            let index = (t / period).round() as usize;
            // One frame wide, at the beat itself.
            if (t - index as f32 * period).abs() < FRAME * 0.5 {
                amplitude(index)
            } else {
                0.0
            }
        })
        .collect()
}

fn run(envelope: &[f32]) -> (Tempo, Beat) {
    let mut tempo = Tempo::new(FRAME);
    let mut beat = Beat::default();
    for onset in envelope {
        beat = tempo.push(*onset);
    }
    (tempo, beat)
}

fn bpm(beat: Beat) -> f32 {
    60.0 / beat.period
}

#[test]
fn a_click_track_is_measured_in_tempo_and_phase() {
    for expected in [grid(32), grid(28), grid(24), grid(20)] {
        let (_, beat) = run(&clicks(expected, 8.0));
        assert!(
            (bpm(beat) - expected).abs() < 5.0,
            "{expected} BPM measured as {}",
            bpm(beat)
        );
        assert!(beat.confidence > 0.15, "{beat:?}");
    }
}

#[test]
fn slow_and_fast_tempos_stay_inside_the_range() {
    // The prior pulls toward 120 BPM; it must not drag 88 up to 176 or 141 down
    // to 70.
    let (_, slow) = run(&clicks(grid(32), 8.0));
    assert!(
        (bpm(slow) - grid(32)).abs() < 4.0,
        "88 BPM became {}",
        bpm(slow)
    );
    let (_, fast) = run(&clicks(grid(20), 8.0));
    assert!(
        (bpm(fast) - grid(20)).abs() < 4.0,
        "141 BPM became {}",
        bpm(fast)
    );
}

#[test]
fn a_backbeat_does_not_halve_the_tempo() {
    // Off-beats at −4 dB, which is what a real backbeat looks like. A 14 dB
    // accent would legitimately read as half tempo: the bar, not the beat.
    let envelope = clicks_with(
        grid(20),
        8.0,
        |index| if index % 2 == 0 { 1.0 } else { 0.6 },
    );
    let (_, beat) = run(&envelope);
    assert!(
        bpm(beat) > grid(20) * 0.75,
        "the backbeat halved the tempo: {}",
        bpm(beat)
    );
}

#[test]
fn the_phase_settles_on_the_click() {
    let envelope = clicks(120.0, 8.0);
    let mut tempo = Tempo::new(FRAME);
    let mut error = 0.0;
    let mut count = 0;
    for onset in &envelope {
        let beat = tempo.push(*onset);
        if *onset > 0.5 {
            // Signed distance to the grid, in beats.
            let offset = beat.phase - (beat.phase + 0.5).floor();
            error += offset.abs();
            count += 1;
        }
    }
    let mean = error / count as f32;
    assert!(mean < 0.12, "mean phase error {mean} beats on a clean grid");
}

#[test]
fn a_tempo_change_is_followed_once_the_old_window_is_gone() {
    let mut envelope = clicks(grid(24), 6.0);
    envelope.extend(clicks(grid(32), 8.0));
    let (_, beat) = run(&envelope);
    assert!(
        (bpm(beat) - grid(32)).abs() < 5.0,
        "did not follow the change: {}",
        bpm(beat)
    );
}

#[test]
fn silence_keeps_a_steady_phase_and_low_confidence() {
    let (_, beat) = run(&vec![0.0; 400]);
    assert!(beat.confidence < 0.05, "{beat:?}");
    // 400 frames at 21.3 ms is 8.5 s: the phase still advanced.
    assert!(beat.period > 0.0 && beat.phase < 1.0);
}

#[test]
fn the_same_envelope_gives_the_same_beat() {
    let envelope = clicks(128.0, 7.0);
    let (_, first) = run(&envelope);
    let (_, second) = run(&envelope);
    assert_eq!(first, second);
}
