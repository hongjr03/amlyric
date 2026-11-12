use super::*;

const TTML: &str = r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><body><p begin="0" end="4">abc def<span ttm:role="x-bg" begin="1" end="5">hum</span></p></body></tt>"#;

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
fn the_abi_round_trips_a_scene_a_highlight_a_mesh_and_a_clock() {
    unsafe {
        let lyrics = amlyric_lyrics_parse(TTML.as_ptr(), TTML.len());
        assert!(!lyrics.is_null());
        assert_eq!(amlyric_lyrics_line_count(lyrics), 1);
        assert_eq!(amlyric_lyrics_quality(lyrics), 0);

        let rgba = [10u8, 20, 30, 255].repeat(64 * 64);
        let cover = amlyric_cover_new(64, 64, rgba.as_ptr());
        assert!(!cover.is_null());
        let mut palette = [0f32; 12];
        amlyric_cover_palette(cover, palette.as_mut_ptr());
        assert!(palette.iter().all(|channel| *channel > 0.0));

        let tones = amlyric_tones_new(cover, lyrics);
        let plan = amlyric_plan_new(lyrics, 400.0, 0, tones);
        assert!(!plan.is_null());

        let update = AmlyricUpdate {
            x: 40.0,
            y: 100.0,
            right: 0,
            bottom: 1,
            ms: 500.0,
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
        assert_eq!(written, 1);
        assert_eq!(scene.count, 1);
        assert_eq!(scene.cover_w, 64.0);
        assert_eq!(surfaces[0].role, ROLE_LEAD);
        assert_eq!(surfaces[0].voice, 0);
        let text = std::str::from_utf8(std::slice::from_raw_parts(
            surfaces[0].text,
            surfaces[0].text_len,
        ))
        .unwrap();
        assert_eq!(text, "abc def");
        assert_eq!(surfaces[0].text_size, 29.0);
        assert_eq!(surfaces[0].right, 0);
        // Line-timed lyrics light the whole line as soon as it starts.
        assert_eq!(amlyric_plan_sung_units(plan, 0, 500.0), 7.0);

        // Width changes re-measure through the same callback.
        amlyric_plan_configure(plan, 320.0, 0, Some(measure), std::ptr::null_mut());
        let update = AmlyricUpdate {
            ms: 2500.0,
            now: 1001.0,
            ..update
        };
        let written = amlyric_plan_update(
            plan,
            &update,
            Some(measure),
            std::ptr::null_mut(),
            &mut scene,
            surfaces.as_mut_ptr(),
            surfaces.len(),
        );
        assert_eq!(written, 2, "lead and backing");

        let background = amlyric_background_new();
        // Bands, width, flux, centroid, novelty, tempo, phase, confidence, frame.
        let audio = [
            0.8f32, 0.4, 0.2, 0.5, 0.5, 0.5, 0.3, 0.6, 0.1, 0.5, 0.25, 0.8, 4.0,
        ];
        amlyric_background_advance(background, 1000.0, palette.as_ptr(), 0.5, audio.as_ptr(), 1);
        let needed = amlyric_background_mesh(background, 8, 4, std::ptr::null_mut(), 0);
        assert_eq!(needed, 8 * 4 * 4);
        let mut mesh = vec![0u8; needed];
        assert_eq!(
            amlyric_background_mesh(background, 8, 4, mesh.as_mut_ptr(), mesh.len()),
            needed
        );
        assert!(mesh.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));

        // The sampling transform the platform applies is part of the contract:
        // four finite floats with a zoom above one, so the field never smears.
        let mut view = [0f32; 4];
        assert_eq!(amlyric_background_view(background, view.as_mut_ptr()), 4);
        assert!(view.iter().all(|value| value.is_finite()));
        assert!(
            view[0] > 1.0 && view[1] > 1.0,
            "zoom stays above one: {view:?}"
        );

        // The cover-derived field: same bytes the Windows overlay uploads.
        // Warm left half, cool right half: the blurred field must keep that
        // structure instead of flattening into one colour.
        let mut artwork = vec![0u8; 64 * 64 * 4];
        for y in 0..64 {
            for x in 0..64 {
                let offset = (y * 64 + x) * 4;
                let warm = x < 32;
                artwork[offset] = if warm { 210 } else { 20 };
                artwork[offset + 1] = 60;
                artwork[offset + 2] = if warm { 40 } else { 200 };
                artwork[offset + 3] = 255;
            }
        }
        let field_bytes =
            amlyric_artwork_field(artwork.as_ptr(), 64, 64, 16, 12, std::ptr::null_mut(), 0);
        assert_eq!(field_bytes, 16 * 12 * 4);
        let mut field = vec![0u8; field_bytes];
        assert_eq!(
            amlyric_artwork_field(
                artwork.as_ptr(),
                64,
                64,
                16,
                12,
                field.as_mut_ptr(),
                field.len()
            ),
            field_bytes
        );
        assert!(field.as_chunks::<4>().0.iter().all(|pixel| {
            pixel[3] == 255 && u8::max(pixel[0], u8::max(pixel[1], pixel[2])) <= 77
        }));
        // Every channel stays inside the dark band, and the texture keeps the
        // cover's left/right structure.
        let pixels = field.as_chunks::<4>().0;
        let left = pixels[6 * 16];
        let right = pixels[6 * 16 + 15];
        assert!(
            left[0] > right[0],
            "warm half stays warm: {left:?} {right:?}"
        );
        assert!(
            right[2] > left[2],
            "cool half stays cool: {left:?} {right:?}"
        );

        // Spectrum: a loud 750 Hz tone lands in the middle band and maps onto
        // the fixed dBFS scale, which is what the flow consumes.
        let spectrum = amlyric_spectrum_new();
        for i in 0..(4096 * 3) {
            let value = 0.5 * (std::f32::consts::TAU * 750.0 * i as f32 / 48_000.0).sin();
            amlyric_spectrum_push(spectrum, value, value);
        }
        let mut rms = [0f32; 3];
        assert_eq!(amlyric_spectrum_rms(spectrum, rms.as_mut_ptr()), 3);
        assert!(
            rms[1] > 0.3 && rms[1] < 0.4,
            "middle band carries the tone: {rms:?}"
        );
        assert!(
            rms[0] < 0.001 && rms[2] < 0.001,
            "other bands stay quiet: {rms:?}"
        );
        let mut visual = [0f32; 3];
        assert_eq!(amlyric_spectrum_visual(spectrum, visual.as_mut_ptr()), 3);
        assert!(visual[1] > 0.5 && visual[1] <= 1.0, "{visual:?}");
        assert_eq!(visual[0], 0.0, "silence stays zero, not normalised up");
        let mut frame = [0f32; amlyric_core::background::AUDIO_FLOATS];
        assert_eq!(amlyric_spectrum_frame(spectrum, frame.as_mut_ptr()), 13);
        assert!(frame[3..6].iter().all(|value| *value < 0.01), "{frame:?}");
        assert!(
            frame[6] < 0.05,
            "a steady tone is not an onset: {}",
            frame[6]
        );
        assert!(
            frame[9] > 0.0 && frame[10] >= 0.0 && frame[10] < 1.0,
            "{frame:?}"
        );
        amlyric_spectrum_clear(spectrum);
        assert_eq!(amlyric_spectrum_visual(spectrum, visual.as_mut_ptr()), 3);
        assert_eq!(visual, [0.0; 3]);
        assert_eq!(amlyric_spectrum_frame(spectrum, frame.as_mut_ptr()), 13);
        // Cleared: no bands, no onsets, no confidence. The tempo keeps its last
        // value so the visual still has a sane period to fall back on.
        assert!(frame[..9].iter().all(|value| *value == 0.0), "{frame:?}");
        assert_eq!(frame[11], 0.0);
        assert!(frame[9] > 0.0, "{frame:?}");
        amlyric_spectrum_free(spectrum);

        let clock = amlyric_clock_new();
        amlyric_clock_observe(clock, 1000, 1000.0, 1, b"k".as_ptr(), 1, 1000.0);
        assert_eq!(amlyric_clock_tick(clock, 1000.0), 1000);
        assert_eq!(amlyric_clock_tick(clock, 1001.0), 2000);
        amlyric_clock_reset(clock);

        // Nothing below should crash on null or invalid input.
        assert!(amlyric_lyrics_parse(b"\xff".as_ptr(), 1).is_null());
        assert!(amlyric_cover_new(0, 0, std::ptr::null()).is_null());
        amlyric_plan_free(std::ptr::null_mut());
        amlyric_plan_update(
            plan,
            std::ptr::null(),
            None,
            std::ptr::null_mut(),
            &mut scene,
            surfaces.as_mut_ptr(),
            surfaces.len(),
        );

        amlyric_clock_free(clock);
        amlyric_background_free(background);
        amlyric_plan_free(plan);
        amlyric_tones_free(tones);
        amlyric_cover_free(cover);
        amlyric_lyrics_free(lyrics);
    }
}

#[test]
fn word_timing_reports_fractional_sung_units() {
    let xml = r#"<tt><body><p begin="0" end="4"><span begin="0" end="2">ab</span><span begin="2" end="4">cd</span></p></body></tt>"#;
    unsafe {
        let lyrics = amlyric_lyrics_parse(xml.as_ptr(), xml.len());
        assert!(!lyrics.is_null());
        assert_eq!(amlyric_lyrics_quality(lyrics), 1);
        assert_eq!(amlyric_lyrics_timed_unit_count(lyrics), 2);
        let plan = amlyric_plan_new(lyrics, 400.0, 0, std::ptr::null());
        let update = AmlyricUpdate {
            x: 40.0,
            y: 100.0,
            right: 0,
            bottom: 1,
            ms: 1000.0,
            now: 1000.0,
            reduced: 1,
        };
        let mut scene = AmlyricScene::default();
        let mut surfaces = [AmlyricSurface::default(); 4];
        assert_eq!(
            amlyric_plan_update(
                plan,
                &update,
                Some(measure),
                std::ptr::null_mut(),
                &mut scene,
                surfaces.as_mut_ptr(),
                surfaces.len(),
            ),
            1
        );
        // Halfway through the first syllable.
        let sung = amlyric_plan_sung_units(plan, 0, 1000.0);
        assert!((sung - 1.0).abs() < 0.001, "{sung}");
        amlyric_plan_free(plan);
        amlyric_lyrics_free(lyrics);
    }
}
