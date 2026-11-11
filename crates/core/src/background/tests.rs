use super::*;

#[test]
fn equal_loudness_in_different_bands_changes_the_flow_geometry() {
    let mut bass = Flow::default();
    let mut treble = Flow::default();
    for _ in 0..100 {
        bass.spectral(0.03, Some([0.82, 0.0, 0.0]), true);
        treble.spectral(0.03, Some([0.0, 0.0, 0.82]), true);
        bass.advance(0.03, 0.4, true);
        treble.advance(0.03, 0.4, true);
    }
    let palette = [
        [0.6, 0.2, 0.2],
        [0.2, 0.3, 0.6],
        [0.6, 0.5, 0.2],
        [0.2, 0.5, 0.3],
    ];
    let bass_field = mesh(palette, &bass, 32, 12);
    let treble_field = mesh(palette, &treble, 32, 12);
    let displacement: u32 = bass_field
        .iter()
        .zip(&treble_field)
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs())
        .sum();
    assert!(displacement > 1000);
    assert!(bass.bands[0] > 0.5 && treble.bands[2] > 0.5);
    let paused = bass.clone();
    bass.spectral(0.1, Some([0.0; 3]), false);
    bass.advance(0.1, 0.0, false);
    assert_eq!(bass, paused);
    for _ in 0..150 {
        bass.spectral(0.03, None, true);
    }
    assert!(bass.bands.iter().all(|level| *level < 0.001));
}

#[test]
fn equal_peak_and_average_with_different_rhythms_produce_different_flow() {
    let mut sustained = Flow::default();
    let mut pulses = Flow::default();
    // Both have a maximum of .8 and average .4 over each eight-sample block.
    for i in 0..400 {
        sustained.advance(0.05, if i % 8 < 4 { 0.8 } else { 0.0 }, true);
        pulses.advance(0.05, if i % 2 == 0 { 0.8 } else { 0.0 }, true);
    }
    sustained.advance(0.05, 0.4, true);
    pulses.advance(0.05, 0.4, true);
    let palette = [
        [0.6, 0.2, 0.2],
        [0.2, 0.3, 0.6],
        [0.6, 0.5, 0.2],
        [0.2, 0.5, 0.3],
    ];
    let sustained_field = mesh(palette, &sustained, 32, 12);
    let pulses_field = mesh(palette, &pulses, 32, 12);
    assert_ne!(sustained_field, pulses_field);
}

#[test]
fn a_constant_level_settles_and_pause_freezes_the_entire_flow() {
    let mut flow = Flow::default();
    for _ in 0..200 {
        flow.advance(0.05, 0.7, true);
    }
    assert!(flow.impulse < 0.001 && flow.variation < 0.001);
    let paused = flow.clone();
    for _ in 0..100 {
        flow.advance(0.05, 0.0, false);
    }
    assert_eq!(flow, paused);
    flow.advance(0.05, f32::NAN, true);
    let palette = [[0.5, 0.3, 0.2]; 4];
    assert!(
        mesh(palette, &flow, 32, 12)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[..3].iter().all(|c| *c <= 77))
    );
}

#[test]
fn mesh_is_dark_opaque_and_palette_driven() {
    let mut flow = Flow::default();
    for _ in 0..60 {
        flow.advance(0.05, 0.6, true);
    }
    let warm = mesh([[0.28, 0.12, 0.08]; 4], &flow, 32, 12);
    assert_eq!(warm.len(), 32 * 12 * 4);
    assert!(
        warm.as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255 && pixel[..3].iter().all(|c| *c <= 77))
    );
    let cool = mesh([[0.08, 0.14, 0.28]; 4], &flow, 32, 12);
    assert_ne!(warm, cool);
}

#[test]
fn a_bright_palette_keeps_its_gradient_instead_of_clipping() {
    // Every channel above the band used to saturate, flattening the field.
    let palette = [
        [0.62, 0.16, 0.22],
        [0.12, 0.28, 0.52],
        [0.55, 0.42, 0.12],
        [0.18, 0.40, 0.30],
    ];
    let flow = Flow::default();
    let pixels = mesh(palette, &flow, 64, 24);
    let red: Vec<f32> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[0] as f32)
        .collect();
    let mean = red.iter().sum::<f32>() / red.len() as f32;
    let variance = red.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / red.len() as f32;
    assert!(variance.sqrt() > 5.0, "red channel is flat: {variance}");
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] <= 77 && p[1] <= 77 && p[2] <= 77)
    );
}

#[test]
fn the_field_varies_across_a_single_bubble() {
    let palette = [
        [0.62, 0.16, 0.22],
        [0.12, 0.28, 0.52],
        [0.55, 0.42, 0.12],
        [0.18, 0.40, 0.30],
    ];
    let mut background = Background::default();
    let start = Instant::now();
    for step in 1..=120u32 {
        background.advance(
            start + std::time::Duration::from_millis(16 * step as u64),
            palette,
            0.6,
            Some([0.8, 0.8, 0.6]),
            true,
        );
    }
    let pixels = mesh(background.palette(), background.flow(), 64, 24);
    // A 300x80 bubble covers a quarter of the field's width and 8% of its height.
    let window: Vec<f32> = (5..=7)
        .flat_map(|row| (26..=41).map(move |column| (row, column)))
        .map(|(row, column)| pixels[(row * 64 + column) * 4] as f32)
        .collect();
    let mean = window.iter().sum::<f32>() / window.len() as f32;
    let variance = window.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / window.len() as f32;
    assert!(variance.sqrt() > 1.5, "bubble window is flat: {variance}");
}

#[test]
fn the_sampling_view_zooms_in_and_stays_inside() {
    let mut background = Background::default();
    let start = Instant::now();
    for step in 1..=60u32 {
        background.advance(
            start + std::time::Duration::from_millis(16 * step as u64),
            NEUTRAL,
            0.8,
            Some([1.0, 0.6, 0.4]),
            true,
        );
    }
    let view = background.flow().view();
    assert!(view.zoom[0] > 1.0 && view.zoom[1] > 1.0, "{view:?}");
    assert!(view.zoom[0] < 1.5 && view.zoom[1] < 1.5, "{view:?}");
    assert!(
        view.drift[0].abs() < 0.05 && view.drift[1].abs() < 0.05,
        "{view:?}"
    );
}

#[test]
fn a_paused_player_freezes_the_sampling_view() {
    let mut background = Background::default();
    let start = Instant::now();
    for step in 1..=30u32 {
        background.advance(
            start + std::time::Duration::from_millis(16 * step as u64),
            NEUTRAL,
            0.7,
            None,
            true,
        );
    }
    let frozen = background.flow().view();
    for step in 31..=90u32 {
        background.advance(
            start + std::time::Duration::from_millis(16 * step as u64),
            NEUTRAL,
            0.0,
            None,
            false,
        );
    }
    assert_eq!(background.flow().view(), frozen);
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
    assert!(field.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert!(
        field
            .as_chunks::<4>()
            .0
            .iter()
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
