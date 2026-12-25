//! C ABI over `amlyric-core`.
//!
//! - Every `Amlyric*` pointer is owned by the caller and freed with its matching `_free` function.
//! - `AmlyricSurface.text` borrows plan-owned storage until the next `amlyric_plan_update` or
//!   `amlyric_plan_configure` call on that plan, or until the plan is freed.
//! - `measure` is called during update/configure only, never retained.
#![allow(clippy::missing_safety_doc)]

use amlyric_core::{
    Lyrics, LyricsFormat,
    aurora::{Aurora, AuroraUniforms, blur_cover},
    clock::PlaybackClock,
    cover::Cover,
    design,
    geom::Point,
    layout::{Direction, Placement, Plan, Role, TextContent, TextEngine, TextMetrics, Tones},
    spectrum::{AUDIO_FLOATS, Analysis, Analyzer, Audio, SAMPLE_RATE},
    tones::VoiceTones,
};
use std::{
    ffi::c_void,
    sync::Arc,
    time::{Duration, Instant},
};

pub struct AmlyricLyrics(Arc<Lyrics>);
pub struct AmlyricCover(Cover);
pub struct AmlyricTones(VoiceTones);
pub struct AmlyricPlan {
    plan: Plan,
    origin: Instant,
}
pub struct AmlyricBackground {
    state: Aurora,
    origin: Instant,
}
pub struct AmlyricClock {
    clock: PlaybackClock,
    origin: Instant,
}
pub struct AmlyricSpectrum {
    analyzer: Analyzer,
}

pub const AMLYRIC_ROLE_LEAD: u32 = 0;
pub const AMLYRIC_ROLE_BACKING: u32 = 1;
pub const AMLYRIC_ROLE_TRANSLATION: u32 = 2;

pub const AMLYRIC_FORMAT_TTML: u32 = 0;
pub const AMLYRIC_FORMAT_LRC: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricMetrics {
    pub width: f32,
    pub lines: u32,
}

/// Measures one wrapped text block: widest line advance and wrapped line count.
/// Box height uses the shared `1.4em` line-box contract.
pub type AmlyricMeasure = Option<
    unsafe extern "C" fn(
        ctx: *mut c_void,
        text: *const u8,
        len: usize,
        size: f32,
        max_width: f32,
        bold: i32,
        hant: i32,
    ) -> AmlyricMetrics,
>;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricUpdate {
    /// Cover top-left x in screen-local coordinates.
    pub x: f32,
    /// Cover top-left y in screen-local coordinates.
    pub y: f32,
    /// Non-zero when bubbles grow leftwards from the cover.
    pub right: i32,
    /// Non-zero when bubbles anchor at the bottom edge of the cover and grow upwards.
    pub bottom: i32,
    /// Playback position in milliseconds.
    pub ms: f64,
    /// Monotonic timestamp in seconds on the same clock as previous calls.
    pub now: f64,
    /// Non-zero when reduced motion is enabled.
    pub reduced: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricScene {
    pub cover_x: f32,
    pub cover_y: f32,
    pub cover_w: f32,
    pub cover_h: f32,
    pub cover_radius: f32,
    /// Total number of surfaces in the scene (even if `capacity` was smaller).
    pub count: usize,
}

/// `text` borrows plan-owned storage until the next `amlyric_plan_update`/`configure`
/// or `amlyric_plan_free`. `voice` is `UINT32_MAX` for app-owned surfaces.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AmlyricSurface {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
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
            radius: design::COVER_RADIUS,
            opacity: 0.0,
            role: AMLYRIC_ROLE_LEAD,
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

/// Shared 64-byte aurora fluid parameter block matching `amlyric_core::aurora::AuroraUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AmlyricAuroraParams {
    pub state: [f32; 4],
    pub vortex_a: [f32; 4],
    pub vortex_b: [f32; 4],
    pub drift: [f32; 4],
}

impl From<AuroraUniforms> for AmlyricAuroraParams {
    fn from(u: AuroraUniforms) -> Self {
        Self {
            state: u.state,
            vortex_a: u.vortex_a,
            vortex_b: u.vortex_b,
            drift: u.drift,
        }
    }
}

struct CallbackEngine {
    measure: unsafe extern "C" fn(
        ctx: *mut c_void,
        text: *const u8,
        len: usize,
        size: f32,
        max_width: f32,
        bold: i32,
        hant: i32,
    ) -> AmlyricMetrics,
    ctx: *mut c_void,
}

impl TextEngine for CallbackEngine {
    fn measure(&self, content: &TextContent) -> TextMetrics {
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

// MARK: - Design

/// Proportional corner radius for a bubble surface (`width × height` in logical points).
#[unsafe(no_mangle)]
pub extern "C" fn amlyric_design_surface_radius(width: f32, height: f32) -> f32 {
    design::surface_radius(width, height)
}

/// Sublinear corner radius for square album artwork (`side` in logical points).
#[unsafe(no_mangle)]
pub extern "C" fn amlyric_design_artwork_radius(side: f32) -> f32 {
    design::artwork_radius(side)
}

// MARK: - Lyrics

/// Parses the client's TTML document. Returns NULL when invalid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_parse(ttml: *const u8, len: usize) -> *mut AmlyricLyrics {
    unsafe { amlyric_lyrics_parse_format(AMLYRIC_FORMAT_TTML, ttml, len) }
}

/// Parses a lyric document in the specified `AMLYRIC_FORMAT_*`. Returns NULL when invalid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_parse_format(
    format: u32,
    data: *const u8,
    len: usize,
) -> *mut AmlyricLyrics {
    if data.is_null() {
        return std::ptr::null_mut();
    }
    let fmt = match format {
        AMLYRIC_FORMAT_TTML => LyricsFormat::Ttml,
        AMLYRIC_FORMAT_LRC => LyricsFormat::Lrc,
        _ => return std::ptr::null_mut(),
    };
    let Ok(text) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }) else {
        return std::ptr::null_mut();
    };
    match amlyric_core::parse_format(fmt, text) {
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

/// Returns `0` for line timing, `1` for word timing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_lyrics_quality(lyrics: *const AmlyricLyrics) -> u32 {
    match unsafe { lyrics.as_ref() }.map(|lyrics| lyrics.0.quality()) {
        Some(amlyric_core::Quality::Word) => 1,
        _ => 0,
    }
}

// MARK: - Cover & Tones

/// Stores canonical RGBA pixels for voice tone derivation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_cover_new(
    width: u32,
    height: u32,
    rgba: *const u8,
) -> *mut AmlyricCover {
    if rgba.is_null() || width == 0 || height == 0 {
        return std::ptr::null_mut();
    }
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return std::ptr::null_mut();
    };
    let bytes = unsafe { std::slice::from_raw_parts(rgba, len) }.to_vec();
    Box::into_raw(Box::new(AmlyricCover(Cover::new(width, height, bytes))))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_cover_free(cover: *mut AmlyricCover) {
    if !cover.is_null() {
        drop(unsafe { Box::from_raw(cover) });
    }
}

/// Builds fixed per-voice tones from `cover` (nullable) and `lyrics`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_tones_new(
    cover: *const AmlyricCover,
    lyrics: *const AmlyricLyrics,
) -> *mut AmlyricTones {
    let (Some(lyrics), cover) = (unsafe { lyrics.as_ref() }, unsafe { cover.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let tones = VoiceTones::build(cover.map(|c| &c.0), &lyrics.0);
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
    measure: AmlyricMeasure,
    ctx: *mut c_void,
) {
    let (Some(plan), Some(measure)) = (unsafe { plan.as_mut() }, measure) else {
        return;
    };
    let engine = CallbackEngine { measure, ctx };
    plan.plan.configure(&engine, width, right != 0);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_set_vertical_bounds(
    plan: *mut AmlyricPlan,
    min_y: f32,
    max_y: f32,
) {
    if let Some(plan) = unsafe { plan.as_mut() } {
        plan.plan.set_vertical_bounds(min_y, max_y);
    }
}

/// Fills `surfaces` up to `capacity` and writes the full count in `scene.count`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_plan_update(
    plan: *mut AmlyricPlan,
    update: *const AmlyricUpdate,
    measure: AmlyricMeasure,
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
        anchor: Point::new(update.x, update.y),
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
        cover_radius: design::artwork_radius(cover.width()),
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
                radius: surface.radius,
                opacity: surface.opacity,
                role: match surface.role {
                    Role::Lead => AMLYRIC_ROLE_LEAD,
                    Role::Backing => AMLYRIC_ROLE_BACKING,
                    Role::Translation => AMLYRIC_ROLE_TRANSLATION,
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

/// UTF-16 units already sung with fractional progress through the active span.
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

// MARK: - Background (Aurora)

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_new() -> *mut AmlyricBackground {
    Box::into_raw(Box::new(AmlyricBackground {
        state: Aurora::new(),
        origin: Instant::now(),
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_free(background: *mut AmlyricBackground) {
    if !background.is_null() {
        drop(unsafe { Box::from_raw(background) });
    }
}

/// Blurs `rgba` (`width × height` unmultiplied sRGB) into the active aurora cover
/// and initiates a smooth crossfade. Passing NULL resets to the neutral ambient gradient.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_set_cover(
    background: *mut AmlyricBackground,
    rgba: *const u8,
    width: u32,
    height: u32,
) {
    let Some(background) = (unsafe { background.as_mut() }) else {
        return;
    };
    if rgba.is_null() || width == 0 || height == 0 {
        background.state.set_cover(None);
        return;
    }
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        background.state.set_cover(None);
        return;
    };
    let bytes = unsafe { std::slice::from_raw_parts(rgba, len) };
    let blurred = blur_cover(bytes, width, height);
    background.state.set_cover(Some(Arc::from(blurred)));
}

/// Advances fluid physics. `audio` points to 5 floats (`[low, mid, high, flux, kick]`)
/// or NULL when no audio is captured. Returns `1` while animating, `0` when settled.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_advance(
    background: *mut AmlyricBackground,
    now: f64,
    level: f32,
    audio: *const f32,
    playing: i32,
) -> i32 {
    let Some(background) = (unsafe { background.as_mut() }) else {
        return 0;
    };
    let audio = if audio.is_null() {
        None
    } else {
        let values = unsafe { std::slice::from_raw_parts(audio, AUDIO_FLOATS) };
        Audio::from_floats(values)
    };
    background
        .state
        .advance(at(background.origin, now), level, audio, playing != 0);
    i32::from(background.state.is_animating())
}

/// Renders the beat-reactive fluid artwork field (`columns × rows` RGBA bytes).
/// Returns the required byte count; copies only when `out` is non-null and `capacity` suffices.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_render(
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
    let bytes = background
        .state
        .render_field(columns as usize, rows as usize);
    if !out.is_null() && capacity >= bytes.len() {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    }
    bytes.len()
}

/// Renders the centered 2D Gaussian album-cover backlight (`side × side` premultiplied RGBA bytes).
/// Returns the required byte count; copies only when `out` is non-null and `capacity` suffices.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_render_cover_glow(
    background: *const AmlyricBackground,
    side: u32,
    has_cover: i32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(background) = (unsafe { background.as_ref() }) else {
        return 0;
    };
    if side < 2 {
        return 0;
    }
    let bytes = background
        .state
        .render_cover_glow(side as usize, has_cover != 0);
    if !out.is_null() && capacity >= bytes.len() {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    }
    bytes.len()
}

/// Writes the current 64-byte aurora uniform block into `out`. Returns `1` on success.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_background_params(
    background: *const AmlyricBackground,
    out: *mut AmlyricAuroraParams,
) -> i32 {
    let (Some(background), Some(out)) = (unsafe { background.as_ref() }, unsafe { out.as_mut() })
    else {
        return 0;
    };
    *out = AmlyricAuroraParams::from(background.state.uniforms());
    1
}

// MARK: - Spectrum

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_new() -> *mut AmlyricSpectrum {
    unsafe { amlyric_spectrum_new_rate(SAMPLE_RATE as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn amlyric_spectrum_new_rate(sample_rate: u32) -> *mut AmlyricSpectrum {
    Box::into_raw(Box::new(AmlyricSpectrum {
        analyzer: Analyzer::with_sample_rate(sample_rate as usize),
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

/// Linear RMS per band (`[35–250 Hz, 250 Hz–2 kHz, 2–16 kHz]`).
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

/// Three dBFS-mapped band energies (`0..1`).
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
    }
    let visual = spectrum.analyzer.analysis().visual();
    unsafe { std::ptr::copy_nonoverlapping(visual.as_ptr(), out, visual.len()) };
    visual.len()
}

/// Packed audio contract: 5 floats (`[low, mid, high, flux, kick]`).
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
    }
    let frame = Audio::from(spectrum.analyzer.analysis()).to_floats();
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

// Ensure `Analysis` remains directly accessible for cbindgen or callers if needed.
const _: usize = std::mem::size_of::<Analysis>();

#[cfg(test)]
mod tests;
