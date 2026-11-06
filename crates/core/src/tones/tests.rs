use super::*;

fn lyrics(agents: &[&str], spans: &[(i64, i64, &str)]) -> Lyrics {
    let lines = spans
        .iter()
        .map(|(begin, end, agent)| Line {
            begin_ms: *begin,
            end_ms: *end,
            text: "x".into(),
            translation: None,
            key: String::new(),
            agents: agent.split(' ').map(str::to_owned).collect(),
            syllables: Vec::new(),
            is_background: false,
            background: Vec::new(),
        })
        .collect();
    Lyrics {
        lang: "en".into(),
        agents: agents.iter().map(|a| a.to_string()).collect(),
        lines,
    }
}
fn cover(rgb: [u8; 3]) -> Cover {
    Cover::filled(16, 16, rgb)
}

#[test]
fn co_active_pairs_stay_clearly_apart_on_a_tinted_cover() {
    let lyrics = lyrics(
        &["v1", "v2", "v3"],
        &[(0, 5000, "v1"), (1000, 6000, "v2"), (7000, 9000, "v3")],
    );
    let voices = VoiceTones::build(Some(&cover([120, 60, 30])), &lyrics);
    let a = voices.tone(&["v1".into()]).unwrap().0;
    let b = voices.tone(&["v2".into()]).unwrap().0;
    let distance = delta_e00(to_lab(rgb_f64(a)), to_lab(rgb_f64(b)));
    assert!(distance >= 10.0, "co-active pair only {distance:.2}");
    assert!(!voices.monochrome);
}

#[test]
fn monochrome_cover_falls_back_to_lightness_and_mesh_scale() {
    let lyrics = lyrics(&["v1", "v2"], &[(0, 5000, "v1"), (1000, 6000, "v2")]);
    let voices = VoiceTones::build(Some(&cover([128, 128, 128])), &lyrics);
    assert!(voices.monochrome);
    let (one, mesh_one) = voices.tone(&["v1".into()]).unwrap();
    let (two, mesh_two) = voices.tone(&["v2".into()]).unwrap();
    assert!(delta_e00(to_lab(rgb_f64(one)), to_lab(rgb_f64(two))) >= 6.0);
    assert!((mesh_one - mesh_two).abs() > 0.1, "mesh must differ");
}

#[test]
fn a_single_voice_song_keeps_the_shared_cover_mesh() {
    let lyrics = lyrics(&["solo"], &[(0, 5000, "solo")]);
    let voices = VoiceTones::build(Some(&cover([120, 60, 30])), &lyrics);
    assert!(voices.tone(&["solo".into()]).is_none());
}

#[test]
fn assignment_keeps_every_agent_and_joint_lines_average_members() {
    let lyrics = lyrics(
        &["a", "b"],
        &[(0, 4000, "a"), (1000, 5000, "b"), (6000, 9000, "a b")],
    );
    let voices = VoiceTones::build(Some(&cover([40, 90, 140])), &lyrics);
    let joint = voices.tone(&["a".into(), "b".into()]).unwrap().0;
    let a = voices.tone(&["a".into()]).unwrap().0;
    let b = voices.tone(&["b".into()]).unwrap().0;
    for c in 0..3 {
        assert!((joint[c] - (a[c] + b[c]) / 2.0).abs() < 1e-6);
    }
    assert!(voices.tone(&["unknown".into()]).is_none());
}

#[test]
fn tones_stay_inside_the_legible_dark_band() {
    for rgb in [[0, 0, 0], [255, 255, 255], [200, 30, 40], [30, 40, 200]] {
        let lyrics = lyrics(&["v1", "v2"], &[(0, 5000, "v1"), (1000, 6000, "v2")]);
        let voices = VoiceTones::build(Some(&cover(rgb)), &lyrics);
        for agent in ["v1", "v2"] {
            let tone = voices.tone(&[agent.into()]).unwrap().0;
            let y = 0.2126 * linear(tone[0] as f64)
                + 0.7152 * linear(tone[1] as f64)
                + 0.0722 * linear(tone[2] as f64);
            let contrast = (0.94 + 0.05) / (y + 0.05);
            assert!(
                contrast >= 7.0,
                "{agent} contrast {contrast:.2} for {rgb:?}"
            );
        }
    }
}
