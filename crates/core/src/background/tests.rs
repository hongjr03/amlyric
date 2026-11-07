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
    let displacement = (0..4)
        .map(|i| {
            let a = bass.center(i);
            let b = treble.center(i);
            (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
        })
        .sum::<f32>();
    assert!(displacement > 0.05);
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
    let a = sustained.center(0);
    let b = pulses.center(0);
    assert!((a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.03);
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
    assert!(flow.center(0).iter().all(|value| value.is_finite()));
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
