use super::*;

const PALETTE: [[f32; 3]; 4] = [
    [0.62, 0.16, 0.22],
    [0.12, 0.28, 0.52],
    [0.55, 0.42, 0.12],
    [0.18, 0.40, 0.30],
];

fn audio() -> Audio {
    Audio {
        bands: [0.5; 3],
        width: [0.3; 3],
        centroid: 0.5,
        ..Audio::default()
    }
}

/// Feed analysis frames one UI frame apart and return the look each time.
fn run(background: &mut Background, frames: u32, mut frame: impl FnMut(u32) -> Audio) -> Vec<Look> {
    let start = Instant::now();
    (0..frames)
        .map(|step| {
            let now = start + std::time::Duration::from_millis(16 * step as u64);
            advance(background, now, 0.6, Some(frame(step)), true)
        })
        .collect()
}

fn advance(
    background: &mut Background,
    now: Instant,
    level: f32,
    audio: Option<Audio>,
    playing: bool,
) -> Look {
    background.advance(now, PALETTE, level, audio, playing);
    background.look()
}

fn field(look: &Look) -> Vec<u8> {
    mesh(PALETTE, look, 64, 48)
}

fn distance(a: &[u8], b: &[u8]) -> u32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs())
        .sum()
}

#[test]
fn the_packed_audio_round_trips() {
    let a = Audio {
        bands: [0.1, 0.2, 0.3],
        width: [0.4, 0.5, 0.6],
        flux: 0.25,
        centroid: 0.35,
        novelty: 0.45,
    };
    let floats = a.to_floats();
    assert_eq!(floats.len(), AUDIO_FLOATS);
    assert_eq!(Audio::from_floats(&floats), Some(a));
    assert_eq!(Audio::from_floats(&floats[..3]), None);
    let mut broken = floats;
    broken[4] = f32::NAN;
    assert_eq!(Audio::from_floats(&broken), None);
}

#[test]
fn a_hit_rises_in_about_forty_ms_and_falls_in_about_a_quarter_second() {
    let mut background = Background::default();
    // Settle, then one onset frame, then silence in the music again.
    // An onset stays above the floor for two analysis frames, so the envelope
    // gets two frames of attack.
    let looks = run(&mut background, 120, |step| Audio {
        flux: if (40..42).contains(&step) { 0.5 } else { 0.0 },
        ..audio()
    });
    let peak = looks.iter().map(|l| l.hit).fold(0.0f32, f32::max);
    assert!(peak > 0.9, "the onset did not punch: {peak}");
    let first = looks
        .iter()
        .position(|l| l.hit >= 0.5 * peak)
        .expect("a rise");
    let rise_ms = (first as f32 - 40.0) * 16.0;
    assert!(rise_ms <= 48.0, "the rise took {rise_ms} ms");
    // Back under a tenth of the peak within a quarter of a second.
    let after = &looks[first..];
    let settled = after.iter().position(|l| l.hit <= 0.1 * peak).unwrap_or(0);
    let fall_ms = settled as f32 * 16.0;
    assert!(fall_ms <= 280.0, "the fall took {fall_ms} ms");
    assert!(looks.last().unwrap().hit < 0.02);
}

#[test]
fn only_the_strong_onsets_punch() {
    // Hierarchy: against the loudest onset of recent seconds, a full hit is the
    // whole punch, a 70% one is a nudge, and a half-strength one (every sung
    // note, every strum) is nothing. Without this the field pumped on every note
    // and read as constant motion.
    let second_punch = |level: f32| {
        let mut background = Background::default();
        let looks = run(&mut background, 60, |step| Audio {
            flux: if step == 5 {
                0.6
            } else if (30..32).contains(&step) {
                level
            } else {
                0.0
            },
            ..audio()
        });
        looks[21..].iter().map(|l| l.hit).fold(0.0f32, f32::max)
    };
    let (full, medium, weak) = (second_punch(0.6), second_punch(0.42), second_punch(0.3));
    assert!(full > 0.9, "a full hit must punch: {full}");
    assert!(
        medium > 0.0 && medium < full * 0.6,
        "a 70% hit punched {medium} of {full}"
    );
    assert!(weak < 0.05, "a half hit punched {weak}");
}

#[test]
fn a_dense_onset_stream_cannot_machine_gun() {
    // Onsets every 60 ms: without a refractory period the field would pump at
    // ~16 Hz, which is the "always moving" feel. One punch per ~150 ms at most.
    let mut background = Background::default();
    let looks = run(&mut background, 120, |_| Audio {
        flux: 0.5,
        ..audio()
    });
    let punches = looks
        .windows(2)
        .filter(|pair| pair[1].hit > pair[0].hit + 0.2)
        .count();
    // 120 frames at 16 ms is 1.92 s; at most ~13 punches fit.
    assert!(punches <= 13, "{punches} punches in 1.92 s");
    assert!(punches >= 4, "the stream stopped punching: {punches}");
}

#[test]
fn silence_never_punches() {
    let mut background = Background::default();
    let looks = run(&mut background, 120, |_| Audio::default());
    assert!(looks.iter().all(|look| look.hit == 0.0));
    assert!(looks.iter().all(|look| look.glow == 0.0));
}

#[test]
fn a_harmony_change_rotates_the_colour_as_it_happens() {
    let mut steady = Background::default();
    let mut moving = Background::default();
    run(&mut steady, 60, |_| audio());
    run(&mut moving, 60, |_| Audio {
        novelty: 1.0,
        ..audio()
    });
    let steady_hue = steady.look().hue;
    let moving_hue = moving.look().hue;
    assert!(
        moving_hue > steady_hue + 0.2,
        "{moving_hue} vs {steady_hue}"
    );
    assert!(distance(&field(&moving.look()), &field(&steady.look())) > 200);
}

#[test]
fn stereo_width_pulls_the_voices_apart() {
    let narrow = Look {
        width: [0.0; 3],
        ..Look::default()
    };
    let wide = Look {
        width: [0.9; 3],
        ..Look::default()
    };
    assert!(distance(&field(&wide), &field(&narrow)) > 500);
}

#[test]
fn the_centroid_scales_the_grain() {
    let dark = Look {
        bright: 0.0,
        scale: 26.0,
        ..Look::default()
    };
    let bright = Look {
        bright: 1.0,
        scale: 36.0,
        ..Look::default()
    };
    assert!(distance(&field(&bright), &field(&dark)) > 500);
}

#[test]
fn the_hit_is_the_only_fast_layer_and_it_is_bounded() {
    // Whatever the music does, the parameters stay inside the calm envelope:
    // this is what stops the old "everything shakes" feel from coming back.
    let mut background = Background::default();
    let mut max_zoom = 0.0f32;
    let mut max_drift = 0.0f32;
    for step in 0..600u32 {
        let look = run(&mut background, 1, |_| Audio {
            bands: [(step % 7) as f32 / 6.0, 0.9, 1.0],
            width: [1.0; 3],
            flux: 1.0,
            centroid: (step % 13) as f32 / 12.0,
            novelty: (step % 17) as f32 / 16.0,
        });
        max_zoom = max_zoom.max(look[0].zoom[0]).max(look[0].zoom[1]);
        max_drift = max_drift
            .max(look[0].drift[0].abs())
            .max(look[0].drift[1].abs());
    }
    assert!(max_zoom < 1.6, "zoom ran away: {max_zoom}");
    assert!(max_drift < 0.10, "drift ran away: {max_drift}");
}

#[test]
fn a_constant_level_settles_and_pause_freezes_the_entire_look() {
    let mut background = Background::default();
    let start = Instant::now();
    for step in 0..200u32 {
        advance(
            &mut background,
            start + std::time::Duration::from_millis(16 * step as u64),
            0.7,
            Some(audio()),
            true,
        );
    }
    let frozen = background.look();
    assert!(frozen.hit < 0.01);
    // While playing, the orbit keeps the field moving even with a steady level.
    for step in 200..260u32 {
        advance(
            &mut background,
            start + std::time::Duration::from_millis(16 * step as u64),
            0.7,
            Some(audio()),
            true,
        );
    }
    assert_ne!(background.look(), frozen);
    let paused = background.look();
    for step in 260..320u32 {
        advance(
            &mut background,
            start + std::time::Duration::from_millis(16 * step as u64),
            0.0,
            None,
            false,
        );
    }
    assert_eq!(background.look(), paused);
}

#[test]
fn a_click_reaches_the_glow_in_under_sixty_ms() {
    // The whole chain: samples → spectrum → flux → hit → glow, driven at 60 fps.
    use crate::spectrum::{Analyzer, SAMPLE_RATE};
    let mut analyzer = Analyzer::new();
    let mut background = Background::default();
    let start = Instant::now();
    let click_at = SAMPLE_RATE;
    let burst = SAMPLE_RATE / 200;
    let mut click_ms = 0.0f32;
    let mut samples: Vec<(f32, f32)> = Vec::new();
    let mut frame = 0u32;
    for index in 0..SAMPLE_RATE * 2 {
        let mut value = 0.0;
        if (click_at..click_at + burst).contains(&index) {
            let phase = (index - click_at) as f32 / burst as f32;
            value = 0.7
                * (std::f32::consts::PI * phase).sin()
                * (std::f32::consts::TAU * 2000.0 * (index - click_at) as f32 / SAMPLE_RATE as f32)
                    .sin();
        }
        analyzer.push(value, value);
        if index % (SAMPLE_RATE / 60) == 0 {
            frame += 1;
            let now = start + std::time::Duration::from_millis(16 * frame as u64);
            let look = advance(
                &mut background,
                now,
                0.7,
                Some(Audio::from(analyzer.analysis())),
                true,
            );
            let ms = index as f32 * 1000.0 / SAMPLE_RATE as f32;
            if index == click_at {
                click_ms = ms;
            }
            samples.push((ms, look.glow));
        }
    }
    let peak = samples.iter().map(|(_, glow)| *glow).fold(0.0f32, f32::max);
    assert!(peak > 0.05, "the click never lit the field: {peak}");
    let reached = samples
        .iter()
        .find(|(_, glow)| *glow >= 0.5 * peak)
        .map(|(ms, _)| *ms)
        .expect("a rise");
    let latency = reached - click_ms;
    assert!(latency < 60.0, "the glow took {latency} ms to reach half");
}

#[test]
fn mesh_is_dark_opaque_and_palette_driven() {
    let look = Look::default();
    let warm = mesh([[0.28, 0.12, 0.08]; 4], &look, 32, 12);
    assert_eq!(warm.len(), 32 * 12 * 4);
    assert!(
        warm.as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255 && pixel[..3].iter().all(|c| *c <= 77))
    );
    let cool = mesh([[0.08, 0.14, 0.28]; 4], &look, 32, 12);
    assert_ne!(warm, cool);
}

#[test]
fn a_bright_palette_keeps_its_gradient_instead_of_clipping() {
    // Every channel above the band used to saturate, flattening the field.
    let pixels = mesh(PALETTE, &Look::default(), 64, 24);
    let red: Vec<f32> = pixels.chunks_exact(4).map(|p| p[0] as f32).collect();
    let mean = red.iter().sum::<f32>() / red.len() as f32;
    let variance = red.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / red.len() as f32;
    assert!(variance.sqrt() > 5.0, "red channel is flat: {variance}");
    assert!(
        pixels
            .chunks_exact(4)
            .all(|p| p[0] <= 77 && p[1] <= 77 && p[2] <= 77)
    );
}

#[test]
fn the_grain_stays_soft_instead_of_speckled() {
    // The field is 128 texels wide, so a feature finer than ~4 texels becomes
    // per-texel speckle: that is what the background looked "dense" for. Isolate
    // the grain by rendering the same field twice, once with the layer off.
    let [columns, rows] = MESH;
    let grained = Look {
        scale: 26.0,
        detail: 0.14,
        ..Look::default()
    };
    let smooth = Look {
        detail: 0.0,
        ..grained
    };
    let a = mesh(PALETTE, &grained, columns, rows);
    let b = mesh(PALETTE, &smooth, columns, rows);
    let grain: Vec<f32> = a
        .iter()
        .zip(&b)
        .step_by(4)
        .map(|(a, b)| *a as f32 - *b as f32)
        .collect();
    let amplitude = grain.iter().map(|value| value.abs()).sum::<f32>() / grain.len() as f32;
    assert!(
        (0.3..3.0).contains(&amplitude),
        "grain amplitude should be present but soft: {amplitude}"
    );
    let mut harsh = 0;
    let mut pairs = 0;
    for row in 0..rows {
        for column in 0..columns - 1 {
            let at = row * columns + column;
            if (grain[at] - grain[at + 1]).abs() > 3.0 {
                harsh += 1;
            }
            pairs += 1;
        }
    }
    let share = harsh as f32 / pairs as f32;
    assert!(
        share < 0.25,
        "{:.0}% of neighbours are hard steps",
        share * 100.0
    );
}

#[test]
fn the_punch_lifts_the_bubble_even_though_the_grain_is_soft() {
    // Same spin, same bands, same palette: only the hit-driven terms differ, so
    // the difference is what a drum would actually show.
    let quiet = Look::default();
    let hit = Look {
        hit: 1.0,
        glow: 0.16,
        detail: quiet.detail + 0.08,
        zoom: [quiet.zoom[0] + 0.14, quiet.zoom[1] + 0.14],
        ..quiet
    };
    let mean = |look: &Look| {
        let pixels = mesh(PALETTE, look, MESH[0], MESH[1]);
        let [columns, rows] = MESH;
        let window: f32 = (rows / 5..=rows / 3)
            .flat_map(|row| (columns * 2 / 5..=columns * 3 / 5).map(move |column| (row, column)))
            .map(|(row, column)| pixels[(row * columns + column) * 4] as f32)
            .sum();
        let count = (rows / 3 - rows / 5 + 1) * (columns * 3 / 5 - columns * 2 / 5 + 1);
        window / count as f32
    };
    let (on, off) = (mean(&hit), mean(&quiet));
    let swing = (on - off) / off;
    assert!(swing > 0.08, "the punch does not lift the field: {swing}");
}

#[test]
fn the_field_varies_across_a_single_bubble() {
    let [columns, rows] = MESH;
    let pixels = mesh(PALETTE, &Look::default(), columns, rows);
    // A 300x80 bubble covers a quarter of the field's width and 8% of its
    // height: the same slice the overlay samples, at the shared resolution.
    let window: Vec<f32> = (rows / 5..=rows / 3)
        .flat_map(|row| (columns * 2 / 5..=columns * 3 / 5).map(move |column| (row, column)))
        .map(|(row, column)| pixels[(row * columns + column) * 4] as f32)
        .collect();
    let mean = window.iter().sum::<f32>() / window.len() as f32;
    let variance = window.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / window.len() as f32;
    assert!(variance.sqrt() > 1.5, "bubble window is flat: {variance}");
}

#[test]
fn the_sampling_view_stays_inside_the_calm_envelope() {
    let look = Look::default();
    assert!(look.zoom[0] > 1.0 && look.zoom[1] > 1.0);
    assert!(look.zoom[0] < 1.5 && look.zoom[1] < 1.5);
    assert!(look.drift[0].abs() < 0.1 && look.drift[1].abs() < 0.1);
}

#[test]
fn the_artwork_field_fills_the_frame_blurs_and_stays_in_the_band() {
    // Left half bright red, right half dark blue: cover-fit keeps both, blur
    // softens the seam, and no channel exceeds the band ceiling.
    let (width, height) = (8u32, 4u32);
    let mut source = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            let pixel = if x < width / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            source[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    let (columns, rows) = (16usize, 12usize);
    let field = artwork_field(&source, width, height, columns, rows);
    assert_eq!(field.len(), columns * rows * 4);
    assert!(field.chunks_exact(4).all(|p| p[3] == 255));
    assert!(
        field
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|c| *c <= 77))
    );
    let middle = field[(6 * columns + 7) * 4..(6 * columns + 7) * 4 + 3].to_vec();
    assert!(middle[0] > 0 && middle[2] > 0, "{middle:?}");
    let left = field[(6 * columns + 1) * 4];
    let right = field[(6 * columns + 14) * 4 + 2];
    assert!(left > 0 && right > 0, "{left} {right}");
}
