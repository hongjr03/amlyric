//! C ABI over `amlyric-core`.
//!
//! The macOS app owns windows, fonts and AppleScript; everything below the
//! scene comes from the shared core here. The header in `include/amlyric.h`
//! is the contract, including pointer lifetimes:
//!
//! - Every `Amlyric*` pointer is owned by the caller and freed with its
//!   matching `_free` function.
//! - `AmlyricSurface.text` borrows plan-owned storage. It stays valid until
//!   the next `amlyric_plan_update`/`amlyric_plan_configure` call on that
//!   plan, or until the plan is freed. Copy it before then.
//! - `measure` is called during update/configure only, never retained.
#![allow(clippy::missing_safety_doc)]

use amlyric_core::{
    Lyrics,
    background::Background,
    clock::PlaybackClock,
    cover::{Cover, NEUTRAL, palette},
    layout::{Direction, Placement, Plan, Role, TextContent, TextEngine, TextMetrics, Tones},
    tones::VoiceTones,
};
use std::{
    ffi::c_void,
    sync::Arc,
    time::{Duration, Instant},
};

pub struct AmlyricLyrics(Arc<Lyrics>);
pub struct AmlyricCover {
    cover: Cover,
    palette: [[f32; 3]; 4],
}
pub struct AmlyricTones(VoiceTones);
pub struct AmlyricPlan {
    plan: Plan,
    origin: Instant,
}
pub struct AmlyricBackground {
    state: Background,
    origin: Instant,
}
pub struct AmlyricClock {
    clock: PlaybackClock,
    origin: Instant,
}

pub const ROLE_LEAD: u32 = 0;
pub const ROLE_BACKING: u32 = 1;
pub const ROLE_TRANSLATION: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricMetrics {
    pub width: f32,
    pub lines: u32,
}

pub type AmlyricMeasure = unsafe extern "C" fn(
    ctx: *mut c_void,
    text: *const u8,
    len: usize,
    size: f32,
    max_width: f32,
    bold: i32,
    hant: i32,
) -> AmlyricMetrics;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricUpdate {
    pub x: f32,
    pub y: f32,
    pub right: i32,
    pub bottom: i32,
    pub ms: f64,
    pub now: f64,
    pub reduced: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricScene {
    pub cover_x: f32,
    pub cover_y: f32,
    pub cover_w: f32,
    pub cover_h: f32,
    pub count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AmlyricSurface {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
    pub role: u32,
    pub tint: [f32; 3],
    pub mesh: f32,
    pub voice: u32,
    pub text: *const u8,
    pub text_len: usize,
    pub text_size: f32,
    pub max_width: f32,
    pub bold: i32,
    pub hant: i32,
    pub right: i32,
}

impl Default for AmlyricSurface {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            opacity: 0.0,
            role: ROLE_LEAD,
            tint: [0.0; 3],
            mesh: 1.0,
            voice: u32::MAX,
            text: std::ptr::null(),
            text_len: 0,
            text_size: 0.0,
            max_width: 0.0,
            bold: 0,
            hant: 0,
            right: 0,
        }
    }
}

struct CallbackEngine {
    measure: AmlyricMeasure,
    ctx: *mut c_void,
}
impl TextEngine for CallbackEngine {
    fn measure(&self, content: &TextContent) -> TextMetrics {
        // SAFETY: the caller promised the callback and context live for the call.
        let metrics = unsafe {
            (self.measure)(
                self.ctx,
                content.text.as_ptr(),
                content.text.len(),
                content.size,
                content.max_width,
                content.bold as i32,
                content.hant as i32,
            )
        };
        TextMetrics {
            width: metrics.width,
            lines: metrics.lines as usize,
        }
    }
}

fn at(origin: Instant, seconds: f64) -> Instant {
    let seconds = if seconds.is_finite() {
        seconds.clamp(0.0, 1e9)
    } else {
        0.0
    };
    origin
        .checked_add(Duration::from_secs_f64(seconds))
        .unwrap_or(origin)
}

// MARK: - Lyrics

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_parse(ttml: *const u8, len: usize) -> *mut AmlyricLyrics {
    if ttml.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(text) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(ttml, len) }) else {
        return std::ptr::null_mut();
    };
    match amlyric_core::parse(text) {
        Some(lyrics) => Box::into_raw(Box::new(AmlyricLyrics(Arc::new(lyrics)))),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_free(lyrics: *mut AmlyricLyrics) {
    if !lyrics.is_null() {
        drop(unsafe { Box::from_raw(lyrics) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_line_count(lyrics: *const AmlyricLyrics) -> u32 {
    unsafe { lyrics.as_ref() }
        .map(|lyrics| lyrics.0.lines.len() as u32)
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_timed_unit_count(lyrics: *const AmlyricLyrics) -> u32 {
    fn count(line: &amlyric_core::Line) -> usize {
        line.syllables.len() + line.background.iter().map(count).sum::<usize>()
    }
    unsafe { lyrics.as_ref() }
        .map(|lyrics| lyrics.0.lines.iter().map(count).sum::<usize>() as u32)
        .unwrap_or(0)
}

/// `0` is line timing, `1` is word timing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_quality(lyrics: *const AmlyricLyrics) -> u32 {
    match unsafe { lyrics.as_ref() }.map(|lyrics| lyrics.0.quality()) {
        Some(amlyric_core::Quality::Word) => 1,
        _ => 0,
    }
}

// MARK: - Cover

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_cover_new(
    width: u32,
    height: u32,
    rgba: *const u8,
) -> *mut AmlyricCover {
    if rgba.is_null() {
        return std::ptr::null_mut();
    }
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return std::ptr::null_mut();
    };
    if width == 0 || height == 0 {
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(rgba, len) }.to_vec();
    let cover = Cover::new(width, height, bytes);
    let palette = palette(&cover);
    Box::into_raw(Box::new(AmlyricCover { cover, palette }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_cover_free(cover: *mut AmlyricCover) {
    if !cover.is_null() {
        drop(unsafe { Box::from_raw(cover) });
    }
}

/// Writes four RGB swatches (12 floats) into `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_cover_palette(cover: *const AmlyricCover, out: *mut f32) {
    let Some(cover) = (unsafe { cover.as_ref() }) else {
        return;
    };
    if out.is_null() {
        return;
    }
    let values = cover.palette.as_flattened();
    unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len()) };
}

// MARK: - Tones

/// `cover` may be null, which yields the plain shared mesh.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_tones_new(
    cover: *const AmlyricCover,
    lyrics: *const AmlyricLyrics,
) -> *mut AmlyricTones {
    let (Some(lyrics), cover) = (unsafe { lyrics.as_ref() }, unsafe { cover.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let tones = VoiceTones::build(cover.map(|cover| &cover.cover), &lyrics.0);
    Box::into_raw(Box::new(AmlyricTones(tones)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_tones_free(tones: *mut AmlyricTones) {
    if !tones.is_null() {
        drop(unsafe { Box::from_raw(tones) });
    }
}

// MARK: - Plan

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_new(
    lyrics: *const AmlyricLyrics,
    width: f32,
    right: i32,
    tones: *const AmlyricTones,
) -> *mut AmlyricPlan {
    let Some(lyrics) = (unsafe { lyrics.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let tones = unsafe { tones.as_ref() }.map(|tones| &tones.0 as &dyn Tones);
    let plan = Plan::build(Arc::clone(&lyrics.0), width, right != 0, tones);
    Box::into_raw(Box::new(AmlyricPlan {
        plan,
        origin: Instant::now(),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_free(plan: *mut AmlyricPlan) {
    if !plan.is_null() {
        drop(unsafe { Box::from_raw(plan) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_configure(
    plan: *mut AmlyricPlan,
    width: f32,
    right: i32,
    measure: Option<AmlyricMeasure>,
    ctx: *mut c_void,
) {
    let (Some(plan), Some(measure)) = (unsafe { plan.as_mut() }, measure) else {
        return;
    };
    let engine = CallbackEngine { measure, ctx };
    plan.plan.configure(&engine, width, right != 0);
}

/// Fills `surfaces` up to `capacity` and always writes the full count in
/// `scene.count`. Returns the number of surfaces written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_update(
    plan: *mut AmlyricPlan,
    update: *const AmlyricUpdate,
    measure: Option<AmlyricMeasure>,
    ctx: *mut c_void,
    scene: *mut AmlyricScene,
    surfaces: *mut AmlyricSurface,
    capacity: usize,
) -> usize {
    let (Some(plan), Some(update), Some(scene), Some(measure)) = (
        unsafe { plan.as_mut() },
        unsafe { update.as_ref() },
        unsafe { scene.as_mut() },
        measure,
    ) else {
        return 0;
    };
    let engine = CallbackEngine { measure, ctx };
    let placement = Placement {
        anchor: emath::Pos2::new(update.x, update.y),
        direction: Direction {
            right: update.right != 0,
            bottom: update.bottom != 0,
        },
    };
    let frame = plan.plan.update(
        &engine,
        update.ms.round() as i64,
        at(plan.origin, update.now),
        placement,
        update.reduced != 0,
    );
    let cover = frame.cover;
    *scene = AmlyricScene {
        cover_x: cover.min.x,
        cover_y: cover.min.y,
        cover_w: cover.width(),
        cover_h: cover.height(),
        count: frame.surfaces.len(),
    };
    if surfaces.is_null() {
        return 0;
    }
    let written = frame.surfaces.len().min(capacity);
    for (index, surface) in frame.surfaces.iter().take(written).enumerate() {
        let content = surface.content.as_ref();
        unsafe {
            surfaces.add(index).write(AmlyricSurface {
                x: surface.rect.min.x,
                y: surface.rect.min.y,
                width: surface.rect.width(),
                height: surface.rect.height(),
                opacity: surface.opacity,
                role: match surface.role {
                    Role::Lead => ROLE_LEAD,
                    Role::Backing => ROLE_BACKING,
                    Role::Translation => ROLE_TRANSLATION,
                },
                tint: surface.tint,
                mesh: surface.mesh,
                voice: surface.voice.map_or(u32::MAX, |voice| voice as u32),
                text: content.map_or(std::ptr::null(), |content| content.text.as_ptr()),
                text_len: content.map_or(0, |content| content.text.len()),
                text_size: content.map_or(0.0, |content| content.size),
                max_width: content.map_or(0.0, |content| content.max_width),
                bold: content.is_some_and(|content| content.bold) as i32,
                hant: content.is_some_and(|content| content.hant) as i32,
                right: content.is_some_and(|content| content.right) as i32,
            });
        }
    }
    written
}

/// UTF-16 units already sung, with the fractional progress through the active
/// span. Matches the Windows `highlight_at` semantics.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_sung_units(
    plan: *const AmlyricPlan,
    voice: u32,
    ms: f64,
) -> f64 {
    let Some(plan) = (unsafe { plan.as_ref() }) else {
        return 0.0;
    };
    let Some(line) = plan.plan.voice(voice as usize) else {
        return 0.0;
    };
    let (start, end, progress) = line.highlight_at(ms.round() as i64);
    let start = line.text[..start].encode_utf16().count() as f64;
    let end = line.text[..end].encode_utf16().count() as f64;
    start + (end - start) * progress as f64
}

// MARK: - Background

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_new() -> *mut AmlyricBackground {
    Box::into_raw(Box::new(AmlyricBackground {
        state: Background::default(),
        origin: Instant::now(),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_free(background: *mut AmlyricBackground) {
    if !background.is_null() {
        drop(unsafe { Box::from_raw(background) });
    }
}

/// `palette` points at 12 floats (four RGB swatches). `audio` points at the 13
/// packed floats of `background::Audio` (bands, width, flux, centroid, novelty,
/// tempo, phase, confidence, frame) or is null when nothing is captured.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_advance(
    background: *mut AmlyricBackground,
    now: f64,
    palette: *const f32,
    level: f32,
    audio: *const f32,
    playing: i32,
) {
    let Some(background) = (unsafe { background.as_mut() }) else {
        return;
    };
    let palette = if palette.is_null() {
        NEUTRAL
    } else {
        let values = unsafe { std::slice::from_raw_parts(palette, 12) };
        std::array::from_fn(|i| [values[i * 3], values[i * 3 + 1], values[i * 3 + 2]])
    };
    let audio = if audio.is_null() {
        None
    } else {
        let values =
            unsafe { std::slice::from_raw_parts(audio, amlyric_core::background::AUDIO_FLOATS) };
        amlyric_core::background::Audio::from_floats(values)
    };
    background.state.advance(
        at(background.origin, now),
        palette,
        level,
        audio,
        playing != 0,
    );
}

/// Returns the required byte count. Copies only when `out` is non-null and
/// `capacity` is large enough.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_mesh(
    background: *const AmlyricBackground,
    columns: u32,
    rows: u32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(background) = (unsafe { background.as_ref() }) else {
        return 0;
    };
    if columns < 2 || rows < 2 {
        return 0;
    }
    let bytes = amlyric_core::background::mesh(
        background.state.palette(),
        &background.state.look(),
        columns as usize,
        rows as usize,
    );
    if !out.is_null() && capacity >= bytes.len() {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    }
    bytes.len()
}

/// Zoom and drift applied to every bubble's sampled window of the field.
/// Writes four floats (`zoom_x`, `zoom_y`, `drift_x`, `drift_y`) and returns the
/// count. Same transform the Windows overlay samples with.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_view(
    background: *const AmlyricBackground,
    out: *mut f32,
) -> usize {
    let Some(background) = (unsafe { background.as_ref() }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let view = background.state.look().view();
    let values = [view.zoom[0], view.zoom[1], view.drift[0], view.drift[1]];
    unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len()) };
    values.len()
}

/// Blurred, cover-fitted artwork as the shared field texture. `source` is
/// row-major unmultiplied sRGB at `width`x`height`; returns the required RGBA
/// byte count and copies only when `out` can hold it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_artwork_field(
    source: *const u8,
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if source.is_null() || width == 0 || height == 0 || columns < 2 || rows < 2 {
        return 0;
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(source, (width as usize) * (height as usize) * 4) };
    let field = amlyric_core::background::artwork_field(
        bytes,
        width,
        height,
        columns as usize,
        rows as usize,
    );
    if !out.is_null() && capacity >= field.len() {
        unsafe { std::ptr::copy_nonoverlapping(field.as_ptr(), out, field.len()) };
    }
    field.len()
}

// MARK: - Spectrum

/// Fixed 4096-point Hann FFT of pushed stereo samples. The platform owns the
/// capture (WASAPI loopback on Windows, a CoreAudio process tap on macOS); this
/// only turns samples into the three bands the flow consumes.
pub struct AmlyricSpectrum {
    analyzer: amlyric_core::spectrum::Analyzer,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_new() -> *mut AmlyricSpectrum {
    unsafe { amlyric_spectrum_new_rate(amlyric_core::spectrum::SAMPLE_RATE as u32) }
}

/// A tap or loopback may run at 44.1 kHz; the analyzer's band edges follow the
/// rate it is given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_new_rate(sample_rate: u32) -> *mut AmlyricSpectrum {
    Box::into_raw(Box::new(AmlyricSpectrum {
        analyzer: amlyric_core::spectrum::Analyzer::with_sample_rate(sample_rate as usize),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_free(spectrum: *mut AmlyricSpectrum) {
    if !spectrum.is_null() {
        drop(unsafe { Box::from_raw(spectrum) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_clear(spectrum: *mut AmlyricSpectrum) {
    if let Some(spectrum) = unsafe { spectrum.as_mut() } {
        spectrum.analyzer.clear();
    }
}

/// One interleaved stereo frame; non-finite or out-of-range values are clamped.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_push(
    spectrum: *mut AmlyricSpectrum,
    left: f32,
    right: f32,
) {
    if let Some(spectrum) = unsafe { spectrum.as_mut() } {
        spectrum.analyzer.push(left, right);
    }
}

/// Linear RMS per band (35–250 Hz, 250 Hz–2 kHz, 2–16 kHz).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_rms(
    spectrum: *const AmlyricSpectrum,
    out: *mut f32,
) -> usize {
    let Some(spectrum) = (unsafe { spectrum.as_ref() }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let rms = spectrum.analyzer.analysis().rms;
    unsafe { std::ptr::copy_nonoverlapping(rms.as_ptr(), out, rms.len()) };
    rms.len()
}

/// Same three bands mapped to 0..1 on a fixed dBFS scale, for the flow.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_visual(
    spectrum: *const AmlyricSpectrum,
    out: *mut f32,
) -> usize {
    let Some(spectrum) = (unsafe { spectrum.as_ref() }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    };
    let visual = spectrum.analyzer.analysis().visual();
    unsafe { std::ptr::copy_nonoverlapping(visual.as_ptr(), out, visual.len()) };
    visual.len()
}

/// The packed audio contract the visual consumes: 13 floats (bands, width,
/// flux, centroid, novelty, tempo, phase, confidence, frame). One call keeps the
/// two platforms on the same numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_frame(
    spectrum: *const AmlyricSpectrum,
    out: *mut f32,
) -> usize {
    let Some(spectrum) = (unsafe { spectrum.as_ref() }) else {
        return 0;
    };
    if out.is_null() {
        return 0;
    };
    let frame = amlyric_core::background::Audio::from(spectrum.analyzer.analysis()).to_floats();
    unsafe { std::ptr::copy_nonoverlapping(frame.as_ptr(), out, frame.len()) };
    frame.len()
}

// MARK: - Clock

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_clock_new() -> *mut AmlyricClock {
    Box::into_raw(Box::new(AmlyricClock {
        clock: PlaybackClock::new(),
        origin: Instant::now(),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_clock_free(clock: *mut AmlyricClock) {
    if !clock.is_null() {
        drop(unsafe { Box::from_raw(clock) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_clock_reset(clock: *mut AmlyricClock) {
    if let Some(clock) = unsafe { clock.as_mut() } {
        clock.clock.reset();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_clock_observe(
    clock: *mut AmlyricClock,
    raw_ms: i64,
    sampled_at: f64,
    playing: i32,
    track_key: *const u8,
    track_key_len: usize,
    now: f64,
) {
    let Some(clock) = (unsafe { clock.as_mut() }) else {
        return;
    };
    let key = if track_key.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(track_key, track_key_len) })
            .unwrap_or("")
    };
    clock.clock.observe(
        raw_ms,
        at(clock.origin, sampled_at),
        playing != 0,
        key,
        at(clock.origin, now),
    );
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_clock_tick(clock: *mut AmlyricClock, now: f64) -> i64 {
    let Some(clock) = (unsafe { clock.as_mut() }) else {
        return 0;
    };
    clock.clock.tick(at(clock.origin, now))
}

#[cfg(test)]
mod tests;
