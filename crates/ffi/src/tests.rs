use super::*;
use std::path::PathBuf;

unsafe extern "C" fn measure(
    _ctx: *mut c_void,
    _text: *const u8,
    len: usize,
    size: f32,
    max_width: f32,
    _bold: i32,
    _hant: i32,
) -> AmlyricMetrics {
    let chars = len as f32;
    let glyph = size * 0.5;
    let per_line = (max_width / glyph).floor().max(1.0);
    let lines = (chars / per_line).ceil().max(1.0);
    AmlyricMetrics {
        width: chars.min(per_line) * glyph,
        lines: lines as u32,
    }
}

#[test]
fn header_matches_cbindgen() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let config = cbindgen::Config::from_file(crate_dir.join("cbindgen.toml")).unwrap();
    let bindings = cbindgen::Builder::new()
        .with_crate(&crate_dir)
        .with_config(config)
        .generate()
        .expect("cbindgen generation");
    let mut raw = Vec::new();
    bindings.write(&mut raw);
    let generated = String::from_utf8(raw).unwrap().replace("\r\n", "\n");
    let header_path = crate_dir.join("include/amlyric.h");
    if std::env::var_os("AMLYRIC_UPDATE_HEADER").is_some() {
        std::fs::write(&header_path, &generated).unwrap();
    } else {
        let existing = std::fs::read_to_string(&header_path)
            .expect("missing include/amlyric.h")
            .replace("\r\n", "\n");
        assert_eq!(
            existing, generated,
            "include/amlyric.h is out of sync; run AMLYRIC_UPDATE_HEADER=1 cargo test -p amlyric-ffi"
        );
    }
}

#[test]
fn abi_round_trips_plan_aurora_spectrum_and_clock() {
    let ttml = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4"><span begin="0" end="2">ab</span><span begin="2" end="4">cd</span><span ttm:role="x-bg" begin="1" end="5">(hum)</span></p></body></tt>"#;
    unsafe {
        let lyrics = amlyric_lyrics_parse(ttml.as_ptr(), ttml.len());
        assert!(!lyrics.is_null());
        assert_eq!(amlyric_lyrics_quality(lyrics), 1);
        assert_eq!(amlyric_lyrics_timed_unit_count(lyrics), 2);

        let rgba = [180u8, 40, 60, 255].repeat(64 * 64);
        let cover = amlyric_cover_new(64, 64, rgba.as_ptr());
        let tones = amlyric_tones_new(cover, lyrics);
        let plan = amlyric_plan_new(lyrics, 400.0, 0, tones);
        amlyric_plan_set_vertical_bounds(plan, 14.0, 900.0);
        let update = AmlyricUpdate {
            x: 40.0,
            y: 100.0,
            right: 0,
            bottom: 1,
            ms: 1500.0,
            now: 1000.0,
            reduced: 1,
        };
        let mut scene = AmlyricScene::default();
        let mut surfaces = [AmlyricSurface::default(); 8];
        let written = amlyric_plan_update(
            plan,
            &update,
            Some(measure),
            std::ptr::null_mut(),
            &mut scene,
            surfaces.as_mut_ptr(),
            surfaces.len(),
        );
        assert_eq!(written, 2);
        assert_eq!(scene.cover_radius, 14.0);
        assert_eq!(surfaces[0].radius, 14.0);
        assert_eq!(surfaces[1].radius, 9.0);
        assert_eq!(amlyric_design_surface_radius(200.0, 36.0), 8.0);
        assert_eq!(amlyric_design_artwork_radius(176.0), 21.0);
        assert!((amlyric_plan_sung_units(plan, 0, 1000.0) - 1.0).abs() < 0.001);

        let lrc = "[00:01.00]Hello\n[00:03.00]World";
        let lrc_lyrics = amlyric_lyrics_parse_format(AMLYRIC_FORMAT_LRC, lrc.as_ptr(), lrc.len());
        assert!(!lrc_lyrics.is_null());
        assert_eq!(amlyric_lyrics_line_count(lrc_lyrics), 2);
        assert_eq!(amlyric_lyrics_quality(lrc_lyrics), 0);
        amlyric_lyrics_free(lrc_lyrics);
        assert!(amlyric_lyrics_parse_format(99, lrc.as_ptr(), lrc.len()).is_null());

        let spectrum = amlyric_spectrum_new();
        for i in 0..4096 {
            let s = 0.6 * (std::f32::consts::TAU * 80.0 * i as f32 / 48_000.0).sin();
            amlyric_spectrum_push(spectrum, s, s);
        }
        let mut frame = [0f32; AUDIO_FLOATS];
        assert_eq!(amlyric_spectrum_frame(spectrum, frame.as_mut_ptr()), 5);

        let bg = amlyric_background_new();
        amlyric_background_set_cover(bg, rgba.as_ptr(), 64, 64);
        assert_eq!(
            amlyric_background_advance(bg, 1000.05, 0.8, frame.as_ptr(), 1),
            1
        );
        let mut params = AmlyricAuroraParams::default();
        assert_eq!(amlyric_background_params(bg, &mut params), 1);
        assert!(params.state[0] > 0.0);
        let needed = amlyric_background_render(bg, 16, 12, std::ptr::null_mut(), 0);
        assert_eq!(needed, 16 * 12 * 4);
        let mut field = vec![0u8; needed];
        assert_eq!(
            amlyric_background_render(bg, 16, 12, field.as_mut_ptr(), field.len()),
            needed
        );
        let glow_needed = amlyric_background_render_cover_glow(bg, 32, 1, std::ptr::null_mut(), 0);
        assert_eq!(glow_needed, 32 * 32 * 4);
        let mut glow = vec![0u8; glow_needed];
        assert_eq!(
            amlyric_background_render_cover_glow(bg, 32, 1, glow.as_mut_ptr(), glow.len()),
            glow_needed
        );

        let clock = amlyric_clock_new();
        amlyric_clock_observe(clock, 1000, 1000.0, 1, b"k".as_ptr(), 1, 1000.0);
        assert_eq!(amlyric_clock_tick(clock, 1001.0), 2000);

        amlyric_clock_free(clock);
        amlyric_background_free(bg);
        amlyric_spectrum_free(spectrum);
        amlyric_plan_free(plan);
        amlyric_tones_free(tones);
        amlyric_cover_free(cover);
        amlyric_lyrics_free(lyrics);
    }
}
