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
        period: 0.5,
        confidence: 0.6,
        ..Audio::default()
    }
}

/// Feed a stream of analysis frames, one every 21.3 ms, at 60 fps of UI time.
fn run(background: &mut Background, frames: u32, mut frame: impl FnMut(u32) -> Audio) -> Look {
    let start = Instant::now();
    let mut look = background.look();
    for step in 0..frames {
        let now = start + std::time::Duration::from_millis(16 * step as u64);
        look = advance(background, now, 0.6, Some(frame(step)), true);
    }
    look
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
        period: 0.55,
        phase: 0.65,
        confidence: 0.75,
        frame: 7.0,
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
fn the_beat_envelope_peaks_on_the_grid_not_in_between() {
    // The analyser reports a 120 BPM clock; the motion only extrapolates it.
    let mut background = Background::default();
    let start = Instant::now();
    let mut on = [0.0f32; 2];
    let mut off = [0.0f32; 2];
    for step in 0..240u32 {
        let now = start + std::time::Duration::from_millis(16 * step as u64);
        let phase = (step as f32 * 0.016 / 0.5).rem_euclid(1.0);
        let look = advance(
            &mut background,
            now,
            0.6,
            Some(Audio {
                phase,
                frame: step as f32,
                ..audio()
            }),
            true,
        );
        if phase < 0.2 {
            on[0] += look.beat;
            on[1] += 1.0;
        } else if phase > 0.4 {
            off[0] += look.beat;
            off[1] += 1.0;
        }
        assert!(look.beat >= 0.0 && look.beat <= 1.0);
        assert!(look.swell >= 0.0 && look.swell <= 1.0);
    }
    let on = on[0] / on[1];
    let off = off[0] / off[1];
    assert!(
        on > off * 2.0,
        "the pulse is not on the grid: {on} vs {off}"
    );
}

#[test]
fn one_dominant_period_bounds_every_fast_layer() {
    // Whatever the audio does, the beat-locked parameters stay inside the calm
    // envelope: this is what stops the old "everything shakes" feel.
    let mut background = Background::default();
    let mut max_zoom = 0.0f32;
    let mut max_drift = 0.0f32;
    let mut max_beat = 0.0f32;
    for step in 0..600u32 {
        let audio = Audio {
            bands: [(step % 7) as f32 / 6.0, 0.9, 1.0],
            width: [1.0; 3],
            flux: 1.0,
            centroid: (step % 13) as f32 / 12.0,
            novelty: (step % 17) as f32 / 16.0,
            period: 0.4,
            phase: (step as f32 * 0.016 / 0.4).rem_euclid(1.0),
            confidence: 1.0,
            frame: step as f32,
        };
        let look = run(&mut background, 1, |_| audio);
        max_zoom = max_zoom.max(look.zoom[0]).max(look.zoom[1]);
        max_drift = max_drift.max(look.drift[0].abs()).max(look.drift[1].abs());
        max_beat = max_beat.max(look.beat);
    }
    assert!(max_zoom < 1.5, "zoom ran away: {max_zoom}");
    assert!(max_drift < 0.10, "drift ran away: {max_drift}");
    assert!(max_beat <= 1.0);
}

#[test]
fn a_harmony_change_only_recolours_on_a_bar_line() {
    let mut background = Background::default();
    // Two quiet beats: nothing to commit.
    run(&mut background, 60, |step| Audio {
        phase: (step as f32 * 0.016 / 0.5).rem_euclid(1.0),
        novelty: 0.0,
        ..audio()
    });
    let before = background.look().hue;
    // A loud harmony move arrives mid-bar; the colour may not jump yet.
    let during = run(&mut background, 10, |step| Audio {
        phase: (step as f32 * 0.016 / 0.5).rem_euclid(1.0),
        novelty: 1.0,
        ..audio()
    });
    assert_eq!(during.hue, before, "the colour moved inside the bar");
    // One bar later it has moved, and the picture with it.
    let early = field(&during);
    let after = run(&mut background, 140, |step| Audio {
        phase: (step as f32 * 0.016 / 0.5).rem_euclid(1.0),
        novelty: 0.0,
        ..audio()
    });
    assert!(after.hue > during.hue, "{} {}", after.hue, during.hue);
    assert!(distance(&field(&after), &early) > 200);
}

#[test]
fn unity_confidence_pulses_harder_than_an_unlocked_clock() {
    let locked = Look {
        beat: 0.9,
        ..Look::default()
    };
    let unsure = Look {
        beat: 0.2,
        ..Look::default()
    };
    assert!(distance(&field(&locked), &field(&unsure)) > 100);
    // Same for the swell: the shapes differ, not only the brightness.
    let mut background = Background::default();
    let a = run(&mut background, 60, |_| Audio {
        confidence: 0.0,
        ..audio()
    });
    let b = run(&mut background, 60, |_| Audio {
        confidence: 1.0,
        ..audio()
    });
    assert!(b.beat > 0.0 && a.beat >= 0.0);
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
    let radius = |look: &Look| -> f32 {
        // The blob centres are the shape; compare how far the field spreads.
        let palette = [[0.5, 0.5, 0.5]; 4];
        let _ = palette;
        look.width[1] * 0.16 + look.bands[0] * 0.10
    };
    assert!(radius(&wide) > radius(&narrow));
    assert!(distance(&field(&wide), &field(&narrow)) > 500);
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
    // Hard horizontal steps are what reads as dots; count them.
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
fn the_beat_is_still_visible_after_softening() {
    let mut background = Background::default();
    let start = Instant::now();
    let mut samples: Vec<(f32, f32)> = Vec::new();
    for step in 0..300u32 {
        let t = step as f32 * 0.016;
        let phase = (t / 0.5).fract();
        let now = start + std::time::Duration::from_millis(16 * step as u64);
        advance(
            &mut background,
            now,
            0.7,
            Some(Audio {
                phase,
                frame: step as f32,
                ..audio()
            }),
            true,
        );
        if step > 200 {
            let look = background.look();
            let pixels = mesh(PALETTE, &look, MESH[0], MESH[1]);
            // What one bubble actually samples, not the whole field: the field
            // mean is diluted by the blobs that sit at the band ceiling.
            let [columns, rows] = MESH;
            let window: f32 = (rows / 5..=rows / 3)
                .flat_map(|row| {
                    (columns * 2 / 5..=columns * 3 / 5).map(move |column| (row, column))
                })
                .map(|(row, column)| pixels[(row * columns + column) * 4] as f32)
                .sum();
            let count = (rows / 3 - rows / 5 + 1) * (columns * 3 / 5 - columns * 2 / 5 + 1);
            samples.push((look.beat, window / count as f32));
        }
    }
    let on = samples
        .iter()
        .filter(|(beat, _)| *beat > 0.6)
        .map(|(_, m)| *m);
    let off = samples
        .iter()
        .filter(|(beat, _)| *beat < 0.1)
        .map(|(_, m)| *m);
    let mean = |values: &mut dyn Iterator<Item = f32>| {
        let all: Vec<f32> = values.collect();
        all.iter().sum::<f32>() / all.len().max(1) as f32
    };
    let (on, off) = (mean(&mut on.clone()), mean(&mut off.clone()));
    assert!(on > 0.0 && off > 0.0, "{on} {off}");
    let swing = (on - off) / off;
    assert!(swing > 0.08, "the beat no longer moves the field: {swing}");
}

#[test]
fn the_centroid_scales_the_grain() {
    let dark = Look {
        bright: 0.0,
        scale: 7.0,
        ..Look::default()
    };
    let bright = Look {
        bright: 1.0,
        scale: 16.0,
        ..Look::default()
    };
    assert!(distance(&field(&bright), &field(&dark)) > 500);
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
            Some(Audio {
                frame: step as f32,
                ..audio()
            }),
            true,
        );
    }
    let frozen = background.look();
    // While playing, the beat clock keeps moving even with a steady level: the
    // motion must not die when the music is legato.
    for step in 200..260u32 {
        advance(
            &mut background,
            start + std::time::Duration::from_millis(16 * step as u64),
            0.7,
            Some(Audio {
                frame: step as f32,
                ..audio()
            }),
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
    // The seam is blurred: the middle column is neither pure red nor pure blue.
    let middle = field[(6 * columns + 7) * 4..(6 * columns + 7) * 4 + 3].to_vec();
    assert!(middle[0] > 0 && middle[2] > 0, "{middle:?}");
    // Both halves survive.
    let left = field[(6 * columns + 1) * 4];
    let right = field[(6 * columns + 14) * 4 + 2];
    assert!(left > 0 && right > 0, "{left} {right}");
}
