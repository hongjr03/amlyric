use super::*;

fn tone(hz: f32, anti_phase: bool) -> Analysis {
    let mut analyzer = Analyzer::new();
    for i in 0..SIZE * 3 {
        let value = 0.5 * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin();
        analyzer.push(value, if anti_phase { -value } else { value });
    }
    analyzer.analysis()
}

#[test]
fn a_44k1_tap_keeps_the_band_edges() {
    let mut analyzer = Analyzer::with_sample_rate(44_100);
    for i in 0..SIZE * 3 {
        let value = 0.5 * (std::f32::consts::TAU * 750.0 * i as f32 / 44_100.0).sin();
        analyzer.push(value, value);
    }
    let analysis = analyzer.analysis();
    assert!(analysis.rms[1] > 0.3, "{analysis:?}");
    assert!(
        analysis.rms[0] < 0.001 && analysis.rms[2] < 0.001,
        "{analysis:?}"
    );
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
fn a_centred_voice_has_no_width_and_an_inverted_one_is_all_width() {
    let centred = tone(750.0, false);
    assert!(centred.width().iter().all(|w| *w < 0.01), "{centred:?}");
    let wide = tone(750.0, true);
    assert!(wide.width()[1] > 0.99, "{wide:?}");
    // Energy is the same either way: width is new information, not louder.
    assert!((wide.rms[1] - centred.rms[1]).abs() < 0.001);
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
    let analysis = analyzer.analysis();
    assert_eq!(analysis.visual(), [0.0; 3]);
    assert_eq!(analysis.width(), [0.0; 3]);
    assert_eq!(analysis.flux, 0.0);
    assert_eq!(analysis.centroid, 0.0);
    assert_eq!(analysis.novelty, 0.0);
    assert_eq!(analysis.beat.confidence, 0.0);
    assert_eq!(Analysis::default().visual(), [0.0; 3]);
}

#[test]
fn a_quiet_capture_still_reaches_the_flow() {
    // Measured live process loopback: −67 dBFS low, −45 dBFS mid, −66 dBFS high.
    // The old −65 dBFS floor turned the outer bands into exact zeros, so nothing
    // downstream could react to them.
    let quiet = Analysis {
        rms: [0.000_447, 0.005_559, 0.000_488],
        ..Analysis::default()
    };
    let visual = quiet.visual();
    assert!(visual.iter().all(|v| *v > 0.15), "{visual:?}");
    assert!(visual[1] > visual[0] && visual[1] > visual[2], "{visual:?}");
    // Loud music keeps headroom instead of pinning at one.
    let loud = Analysis {
        rms: [0.02, 0.08, 0.015],
        ..Analysis::default()
    };
    assert!(
        loud.visual().iter().all(|v| *v > 0.5 && *v < 1.0),
        "{loud:?}"
    );
}

#[test]
fn a_steady_tone_has_no_flux_but_a_click_train_does() {
    let steady = tone(440.0, false);
    assert!(steady.flux < 0.02, "{}", steady.flux);

    let mut clicks = Analyzer::new();
    let mut loudest = 0.0f32;
    for i in 0..SIZE * 6 {
        let phase = i % (SAMPLE_RATE * 30 / 1000);
        let envelope = (-(phase as f32) / 400.0).exp();
        let value =
            0.6 * envelope * (std::f32::consts::TAU * 2200.0 * i as f32 / SAMPLE_RATE as f32).sin();
        clicks.push(value, value);
        loudest = loudest.max(clicks.analysis().flux);
    }
    assert!(
        loudest > 0.03,
        "clicks never reached the onset envelope: {loudest}"
    );
}

#[test]
fn the_centroid_follows_timbre_not_loudness() {
    let low = tone(93.75, false);
    let high = tone(6000.0, false);
    assert!(low.centroid < 0.35, "{low:?}");
    assert!(high.centroid > 0.75, "{high:?}");
    // Half the amplitude, same pitch: the centroid must not move.
    let mut quieter = Analyzer::new();
    for i in 0..SIZE * 3 {
        let value = 0.25 * (std::f32::consts::TAU * 6000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        quieter.push(value, value);
    }
    assert!((quieter.analysis().centroid - high.centroid).abs() < 0.01);
}

#[test]
fn a_chord_change_is_novel_but_a_steady_note_is_not() {
    let mut analyzer = Analyzer::new();
    let press = |analyzer: &mut Analyzer, hz: f32, amplitude: f32| {
        for i in 0..SIZE {
            let value =
                amplitude * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin();
            analyzer.push(value, value);
        }
    };
    // A chord has to be held for the comparison lag before the next one can be
    // called a change: 24 frames ≈ 0.5 s.
    for _ in 0..12 {
        press(&mut analyzer, 220.0, 0.3);
    }
    assert!(
        analyzer.analysis().novelty < 0.05,
        "a held note moved the harmony: {:?}",
        analyzer.analysis()
    );
    // Louder is not newer.
    for _ in 0..4 {
        press(&mut analyzer, 220.0, 0.6);
    }
    assert!(
        analyzer.analysis().novelty < 0.05,
        "{:?}",
        analyzer.analysis()
    );
    // A fifth arrives.
    let mut moved = 0.0f32;
    for _ in 0..12 {
        press(&mut analyzer, 330.0, 0.3);
        moved = moved.max(analyzer.analysis().novelty);
    }
    assert!(moved > 0.2, "a new pitch class was not novel: {moved}");
}

#[test]
fn a_click_track_locks_the_beat_end_to_end() {
    // 120 BPM: a 60 ms burst of 2 kHz every 0.5 s, the whole chain from samples
    // to beat phase.
    let mut analyzer = Analyzer::new();
    let frames = SAMPLE_RATE * 8;
    for i in 0..frames {
        let phase = (i % (SAMPLE_RATE / 2)) as f32 / SAMPLE_RATE as f32;
        let envelope = if phase < 0.06 {
            (std::f32::consts::PI * phase / 0.06).sin()
        } else {
            0.0
        };
        let value =
            0.7 * envelope * (std::f32::consts::TAU * 2000.0 * i as f32 / SAMPLE_RATE as f32).sin();
        analyzer.push(value, value);
    }
    let beat = analyzer.analysis().beat;
    let bpm = 60.0 / beat.period;
    assert!((bpm - 120.0).abs() < 8.0, "{bpm} BPM from a 120 BPM pulse");
    assert!(beat.confidence > 0.05, "{beat:?}");
    assert!(beat.phase >= 0.0 && beat.phase < 1.0);
}

#[test]
fn independent_captures_add_in_power_and_keep_the_richer_frame() {
    let mut left = Analysis {
        rms: [0.1, 0.1, 0.1],
        side: [0.0, 0.02, 0.0],
        flux: 0.2,
        centroid: 0.2,
        novelty: 0.1,
        beat: Beat {
            period: 0.5,
            phase: 0.25,
            confidence: 0.2,
        },
        frame: 3,
    };
    let right = Analysis {
        rms: [0.1, 0.1, 0.1],
        side: [0.1, 0.1, 0.1],
        flux: 0.6,
        centroid: 0.8,
        novelty: 0.4,
        beat: Beat {
            period: 0.4,
            phase: 0.75,
            confidence: 0.7,
        },
        frame: 9,
    };
    left.combine(right);
    assert!((left.rms[0] - 0.1 * 2.0_f32.sqrt()).abs() < 1e-6);
    assert!((left.side[1] - (0.0004f32 + 0.01).sqrt()).abs() < 1e-6);
    assert_eq!(left.flux, 0.6);
    assert_eq!(left.beat.period, 0.4);
    assert!(left.width()[1] > 0.5);
}
