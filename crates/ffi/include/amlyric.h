#ifndef AMLYRIC_H
#define AMLYRIC_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Opaque handles. Every pointer is owned by the caller and must be released
 * with its matching _free function.
 */
typedef struct AmlyricLyrics AmlyricLyrics;
typedef struct AmlyricCover AmlyricCover;
typedef struct AmlyricTones AmlyricTones;
typedef struct AmlyricPlan AmlyricPlan;
typedef struct AmlyricBackground AmlyricBackground;
typedef struct AmlyricClock AmlyricClock;
typedef struct AmlyricSpectrum AmlyricSpectrum;

enum {
    AMLYRIC_ROLE_LEAD = 0,
    AMLYRIC_ROLE_BACKING = 1,
    AMLYRIC_ROLE_TRANSLATION = 2,
};

typedef struct AmlyricMetrics {
    float width;
    uint32_t lines;
} AmlyricMetrics;

/*
 * Measures one wrapped text block: the widest line's advance and the wrapped
 * line count. The box height is the shared 1.4em line-box contract, so no
 * ink or font metric is returned. `bold` and `hant` select the platform font;
 * `max_width` is the wrap width.
 */
typedef AmlyricMetrics (*AmlyricMeasure)(void *ctx, const uint8_t *text, size_t len,
                                         float size, float max_width,
                                         int32_t bold, int32_t hant);

typedef struct AmlyricUpdate {
    float x;          /* cover top-left, screen-local, top-left origin */
    float y;
    int32_t right;    /* bubbles grow leftwards */
    int32_t bottom;   /* bubbles grow downwards */
    double ms;        /* playback position */
    double now;       /* monotonic seconds, same clock as the previous call */
    int32_t reduced;  /* reduced motion */
} AmlyricUpdate;

typedef struct AmlyricScene {
    float cover_x;
    float cover_y;
    float cover_w;
    float cover_h;
    size_t count;     /* total surfaces, even if the buffer was too small */
} AmlyricScene;

/*
 * `text` borrows plan-owned storage. It stays valid until the next
 * amlyric_plan_update/amlyric_plan_configure on that plan, or until the plan
 * is freed. Copy it before then. `voice` is UINT32_MAX for app-owned surfaces.
 */
typedef struct AmlyricSurface {
    float x;
    float y;
    float width;
    float height;
    float opacity;
    uint32_t role;
    float tint[3];
    float mesh;
    uint32_t voice;
    const uint8_t *text;
    size_t text_len;
    float text_size;
    float max_width;
    int32_t bold;
    int32_t hant;
    int32_t right;
} AmlyricSurface;

/* Lyrics: parse the client's own TTML. Returns NULL when the document is invalid. */
AmlyricLyrics *amlyric_lyrics_parse(const uint8_t *ttml, size_t len);
void amlyric_lyrics_free(AmlyricLyrics *lyrics);
uint32_t amlyric_lyrics_line_count(const AmlyricLyrics *lyrics);
uint32_t amlyric_lyrics_timed_unit_count(const AmlyricLyrics *lyrics);
uint32_t amlyric_lyrics_quality(const AmlyricLyrics *lyrics); /* 0 line, 1 word */

/* Cover: canonical RGBA pixels, copied. `out` receives 12 floats. */
AmlyricCover *amlyric_cover_new(uint32_t width, uint32_t height, const uint8_t *rgba);
void amlyric_cover_free(AmlyricCover *cover);
void amlyric_cover_palette(const AmlyricCover *cover, float *out);

/* Tones: `cover` may be NULL. The plan copies the tones, so free this after. */
AmlyricTones *amlyric_tones_new(const AmlyricCover *cover, const AmlyricLyrics *lyrics);
void amlyric_tones_free(AmlyricTones *tones);

AmlyricPlan *amlyric_plan_new(const AmlyricLyrics *lyrics, float width, int32_t right,
                              const AmlyricTones *tones);
void amlyric_plan_free(AmlyricPlan *plan);
void amlyric_plan_configure(AmlyricPlan *plan, float width, int32_t right,
                            AmlyricMeasure measure, void *ctx);
float amlyric_plan_activity(const AmlyricPlan *plan, double ms);
size_t amlyric_plan_update(AmlyricPlan *plan, const AmlyricUpdate *update,
                           AmlyricMeasure measure, void *ctx,
                           AmlyricScene *scene, AmlyricSurface *surfaces,
                           size_t capacity);
double amlyric_plan_sung_units(const AmlyricPlan *plan, uint32_t voice, double ms);

AmlyricBackground *amlyric_background_new(void);
void amlyric_background_free(AmlyricBackground *background);
void amlyric_background_advance(AmlyricBackground *background, double now,
                                const float *palette, float level,
                                const float *bands, int32_t playing);
size_t amlyric_background_mesh(const AmlyricBackground *background,
                               uint32_t columns, uint32_t rows,
                               uint8_t *out, size_t capacity);
/* Sampling transform of the shared field: [zoom_x, zoom_y, drift_x, drift_y]. */
size_t amlyric_background_view(const AmlyricBackground *background, float *out);
/* Blurred, cover-fitted artwork field (RGBA). Returns the required byte count. */
size_t amlyric_artwork_field(const uint8_t *source, uint32_t width, uint32_t height,
                             uint32_t columns, uint32_t rows,
                             uint8_t *out, size_t capacity);

/* Spectrum: 4096-point Hann FFT of pushed stereo samples, three bands. */
AmlyricSpectrum *amlyric_spectrum_new(void);
AmlyricSpectrum *amlyric_spectrum_new_rate(uint32_t sample_rate);
void amlyric_spectrum_free(AmlyricSpectrum *spectrum);
void amlyric_spectrum_clear(AmlyricSpectrum *spectrum);
void amlyric_spectrum_push(AmlyricSpectrum *spectrum, float left, float right);
size_t amlyric_spectrum_rms(const AmlyricSpectrum *spectrum, float *out);
size_t amlyric_spectrum_visual(const AmlyricSpectrum *spectrum, float *out);

AmlyricClock *amlyric_clock_new(void);
void amlyric_clock_free(AmlyricClock *clock);
void amlyric_clock_reset(AmlyricClock *clock);
void amlyric_clock_observe(AmlyricClock *clock, int64_t raw_ms, double sampled_at,
                           int32_t playing, const uint8_t *track_key,
                           size_t track_key_len, double now);
int64_t amlyric_clock_tick(AmlyricClock *clock, double now);

#ifdef __cplusplus
}
#endif

#endif
