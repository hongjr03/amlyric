//! Cover-anchored voice tones.
//!
//! Every agent in one song gets a fixed tone derived from the cover, so A/B/A keeps
//! its colour and late metadata never re-shuffles earlier voices. The eight tones
//! are assigned with an exact max-min search over the pairs of agents that actually
//! sing at the same time, because only those pairs must be told apart.
//!
//! Colour difference uses CIEDE2000. Lightness stays in a band that keeps warm
//! white lyric text above 7:1 contrast. A near-monochrome cover has no hue to
//! spread, so the tones become a lightness ladder and voices additionally differ
//! by mesh scale, which is texture rather than a symbol.
use crate::lyrics::{Line, Lyrics};
use egui::ColorImage;
use std::collections::HashMap;

const MAX_VOICES: usize = 8;
/// Mesh-scale ladder used only on near-monochrome covers.
const MESH: [f32; 8] = [1.0, 0.82, 1.22, 0.92, 1.12, 0.76, 1.32, 0.88];

#[derive(Clone, Default)]
pub struct Voices {
    index: HashMap<String, usize>,
    tones: Vec<[f32; 3]>,
    mesh: Vec<f32>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub monochrome: bool,
}

impl Voices {
    /// Builds the fixed tone per agent. `cover` is the current artwork image.
    pub fn build(cover: Option<&ColorImage>, lyrics: &Lyrics) -> Self {
        let agents = agents_of(lyrics);
        // One voice keeps the plain cover mesh: there is nothing to tell apart,
        // and the common case must not change colour.
        if agents.len() < 2 {
            return Self::default();
        }
        let (families, monochrome) = cover.map(analyse).unwrap_or((Vec::new(), true));
        let candidates = candidates(&families, monochrome);
        let overlaps = co_active(lyrics, &agents);
        let assignment = assign(&candidates, agents.len(), &overlaps);
        let tones = assignment.iter().map(|&i| candidates[i]).collect();
        let mesh = if monochrome {
            (0..agents.len()).map(|i| MESH[i % MESH.len()]).collect()
        } else {
            vec![1.0; agents.len()]
        };
        Self {
            index: agents
                .iter()
                .enumerate()
                .map(|(i, a)| (a.clone(), i))
                .collect(),
            tones,
            mesh,
            monochrome,
        }
    }

    /// Average of every participating agent, so joint lines keep all members.
    pub fn tone(&self, agents: &[String]) -> Option<([f32; 3], f32)> {
        let mut tone = [0.0; 3];
        let mut mesh = 0.0;
        let mut count = 0.0;
        for agent in agents {
            if let Some(&slot) = self.index.get(agent) {
                for (channel, value) in tone.iter_mut().enumerate() {
                    *value += self.tones[slot][channel];
                }
                mesh += self.mesh[slot];
                count += 1.0;
            }
        }
        (count > 0.0).then(|| (tone.map(|v| v / count), mesh / count))
    }
}

impl amlyric_core::layout::Tones for Voices {
    fn tone(&self, agents: &[String]) -> Option<([f32; 3], f32)> {
        Voices::tone(self, agents)
    }
}

/// Stable document order: declared agents first, then any newly seen id.
fn agents_of(lyrics: &Lyrics) -> Vec<String> {
    let mut agents = lyrics.agents.clone();
    fn walk(lines: &[Line], agents: &mut Vec<String>) {
        for line in lines {
            for agent in &line.agents {
                if !agents.contains(agent) {
                    agents.push(agent.clone());
                }
            }
            walk(&line.background, agents);
        }
    }
    walk(&lyrics.lines, &mut agents);
    agents.truncate(MAX_VOICES);
    agents
}

/// Pairs of agents that ever sing at the same time; only these need contrast.
fn co_active(lyrics: &Lyrics, agents: &[String]) -> Vec<(usize, usize)> {
    fn collect(lines: &[Line], spans: &mut Vec<(i64, i64, Vec<String>)>) {
        for line in lines {
            spans.push((line.begin_ms, line.end_ms, line.agents.clone()));
            collect(&line.background, spans);
        }
    }
    let mut spans = Vec::new();
    collect(&lyrics.lines, &mut spans);
    spans.sort_by_key(|s| s.0);
    let mut pairs = Vec::new();
    for i in 0..spans.len() {
        for j in (i + 1)..spans.len() {
            if spans[j].0 >= spans[i].1 {
                break;
            }
            for a in &spans[i].2 {
                for b in &spans[j].2 {
                    if a == b {
                        continue;
                    }
                    let (Some(x), Some(y)) = (
                        agents.iter().position(|v| v == a),
                        agents.iter().position(|v| v == b),
                    ) else {
                        continue;
                    };
                    let pair = (x.min(y), x.max(y));
                    if !pairs.contains(&pair) {
                        pairs.push(pair);
                    }
                }
            }
        }
    }
    pairs
}

/// Hue families of the cover, and whether it is effectively monochrome.
fn analyse(image: &ColorImage) -> (Vec<f32>, bool) {
    let mut buckets = [0.0_f64; 24];
    let mut chroma_total = 0.0;
    let mut weight_total = 0.0;
    for pixel in &image.pixels {
        let alpha = pixel.a() as f64 / 255.0;
        if alpha < 0.5 {
            continue;
        }
        let rgb = [
            pixel.r() as f64 / 255.0,
            pixel.g() as f64 / 255.0,
            pixel.b() as f64 / 255.0,
        ];
        let [_, a, b] = to_lab(rgb);
        let chroma = (a * a + b * b).sqrt();
        chroma_total += chroma * alpha;
        weight_total += alpha;
        if chroma < 0.02 {
            continue;
        }
        let hue = b.atan2(a).rem_euclid(std::f64::consts::TAU);
        let bucket = ((hue / std::f64::consts::TAU) * 24.0) as usize % 24;
        buckets[bucket] += chroma * alpha;
    }
    let mean = if weight_total > 0.0 {
        chroma_total / weight_total
    } else {
        0.0
    };
    let mut families: Vec<(usize, f64)> = buckets
        .iter()
        .enumerate()
        .map(|(i, w)| (i, *w))
        .filter(|(_, w)| *w > 0.02)
        .collect();
    families.sort_by(|a, b| b.1.total_cmp(&a.1));
    families.truncate(4);
    let hues = families
        .iter()
        .map(|(i, _)| ((*i as f64 + 0.5) / 24.0 * std::f64::consts::TAU) as f32)
        .collect();
    (hues, mean < 0.025)
}

/// Eight tones, all traceable to the cover: its own hues, its own lightness band.
fn candidates(families: &[f32], monochrome: bool) -> Vec<[f32; 3]> {
    let mut tones = Vec::new();
    if monochrome || families.is_empty() {
        for i in 0..MAX_VOICES {
            let l = 0.20 + 0.24 * i as f64 / (MAX_VOICES - 1) as f64;
            tones.push(lab_to_rgb(l, 0.0, 0.0));
        }
        return tones;
    }
    if families.len() >= 2 {
        for hue in families.iter().take(4) {
            for (l, c, tilt) in [(0.32, 0.075, -0.10), (0.41, 0.055, 0.10)] {
                tones.push(lab_to_rgb(l, c, *hue as f64 + tilt));
            }
        }
        while tones.len() < MAX_VOICES {
            let i = tones.len();
            let l = 0.24 + 0.20 * (i % 4) as f64 / 3.0;
            tones.push(lab_to_rgb(l, 0.070, families[i % families.len()] as f64));
        }
        tones.truncate(MAX_VOICES);
        return tones;
    }
    // One hue family: the cover's own colour, separated by lightness.
    for i in 0..MAX_VOICES {
        let t = i as f64 / (MAX_VOICES - 1) as f64;
        let l = 0.26 + 0.18 * t;
        let c = 0.085 - 0.030 * t;
        tones.push(lab_to_rgb(l, c, families[0] as f64));
    }
    tones
}

/// Exact max-min assignment: maximise the smallest ΔE00 between co-active voices,
/// then the total separation. Exhaustive for up to eight voices.
fn assign(candidates: &[[f32; 3]], count: usize, pairs: &[(usize, usize)]) -> Vec<usize> {
    let count = count.min(candidates.len());
    if count == 0 {
        return Vec::new();
    }
    let labs: Vec<[f64; 3]> = candidates.iter().map(|&c| to_lab(rgb_f64(c))).collect();
    let score = |slots: &[usize]| -> (f64, f64) {
        if pairs.is_empty() {
            return (f64::INFINITY, 0.0);
        }
        let mut min = f64::INFINITY;
        let mut sum = 0.0;
        for &(a, b) in pairs {
            if a >= slots.len() || b >= slots.len() {
                continue;
            }
            let d = delta_e00(labs[slots[a]], labs[slots[b]]);
            min = min.min(d);
            sum += d;
        }
        (min, sum)
    };
    if count > 9 {
        // Far-point greedy keeps the cost bounded for unusually large documents.
        let mut slots = vec![0];
        while slots.len() < count {
            let next = (0..candidates.len())
                .filter(|i| !slots.contains(i))
                .max_by(|&a, &b| {
                    let da = slots
                        .iter()
                        .map(|&s| delta_e00(labs[a], labs[s]))
                        .fold(f64::INFINITY, f64::min);
                    let db = slots
                        .iter()
                        .map(|&s| delta_e00(labs[b], labs[s]))
                        .fold(f64::INFINITY, f64::min);
                    da.total_cmp(&db)
                })
                .unwrap_or(0);
            slots.push(next);
        }
        return slots;
    }
    let mut best = (f64::NEG_INFINITY, f64::NEG_INFINITY, (0..count).collect());
    let mut slots = vec![0usize; count];
    let mut used = [false; 8];
    fn walk(
        depth: usize,
        count: usize,
        candidates: usize,
        slots: &mut Vec<usize>,
        used: &mut [bool; 8],
        score: &impl Fn(&[usize]) -> (f64, f64),
        best: &mut (f64, f64, Vec<usize>),
    ) {
        if depth == count {
            let value = score(slots);
            if value.0 > best.0 || (value.0 == best.0 && value.1 > best.1) {
                *best = (value.0, value.1, slots.clone());
            }
            return;
        }
        for i in 0..candidates {
            if used[i] {
                continue;
            }
            used[i] = true;
            slots[depth] = i;
            walk(depth + 1, count, candidates, slots, used, score, best);
            used[i] = false;
        }
    }
    walk(
        0,
        count,
        candidates.len(),
        &mut slots,
        &mut used,
        &score,
        &mut best,
    );
    best.2
}

fn rgb_f64(rgb: [f32; 3]) -> [f64; 3] {
    rgb.map(|v| v as f64)
}

fn linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn gamma(v: f64) -> f64 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(linear);
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = 0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b;
    let f = |t: f64| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (841.0 / 108.0) * t + 4.0 / 29.0
        }
    };
    let (fx, fy, fz) = (f(x / 0.950_47), f(y), f(z / 1.088_83));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn lab_to_rgb(l: f64, chroma: f64, hue: f64) -> [f32; 3] {
    // OKLab lightness/chroma/hue, kept in the dark band that preserves 7:1 text.
    let a = chroma * hue.cos();
    let b = chroma * hue.sin();
    let ll = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let mm = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let ss = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * ll - 3.307_711_591_3 * mm + 0.230_969_929_2 * ss,
        -1.268_438_004_6 * ll + 2.609_757_401_1 * mm - 0.341_319_396_5 * ss,
        -0.004_196_086_3 * ll - 0.703_418_614_7 * mm + 1.707_614_701 * ss,
    ]
    .map(|v| gamma(v.clamp(0.0, 1.0)) as f32)
}

/// CIEDE2000 colour difference (kL = kC = kH = 1).
pub fn delta_e00(one: [f64; 3], two: [f64; 3]) -> f64 {
    let [l1, a1, b1] = one;
    let [l2, a2, b2] = two;
    let c1 = (a1 * a1 + b1 * b1).sqrt();
    let c2 = (a2 * a2 + b2 * b2).sqrt();
    let cb = (c1 + c2) / 2.0;
    let g = 0.5 * (1.0 - (cb.powi(7) / (cb.powi(7) + 25f64.powi(7))).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = (a1p * a1p + b1 * b1).sqrt();
    let c2p = (a2p * a2p + b2 * b2).sqrt();
    let h1p = b1.atan2(a1p).to_degrees().rem_euclid(360.0);
    let h2p = b2.atan2(a2p).to_degrees().rem_euclid(360.0);
    let dl = l2 - l1;
    let dc = c2p - c1p;
    let dh = if c1p * c2p == 0.0 {
        0.0
    } else {
        let d = h2p - h1p;
        if d > 180.0 {
            d - 360.0
        } else if d < -180.0 {
            d + 360.0
        } else {
            d
        }
    };
    let d_big_h = 2.0 * (c1p * c2p).sqrt() * (dh.to_radians() / 2.0).sin();
    let lb = (l1 + l2) / 2.0;
    let cbp = (c1p + c2p) / 2.0;
    let hbp = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (hbp - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hbp).to_radians().cos()
        + 0.32 * (3.0 * hbp + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hbp - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((hbp - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (cbp.powi(7) / (cbp.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + (0.015 * (lb - 50.0).powi(2)) / (20.0 + (lb - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cbp;
    let sh = 1.0 + 0.015 * cbp * t;
    let rt = -(2.0 * d_theta).to_radians().sin() * rc;
    ((dl / sl).powi(2)
        + (dc / sc).powi(2)
        + (d_big_h / sh).powi(2)
        + rt * (dc / sc) * (d_big_h / sh))
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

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
    fn cover(rgb: [u8; 3]) -> ColorImage {
        ColorImage::filled([16, 16], Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
    }

    #[test]
    fn co_active_pairs_stay_clearly_apart_on_a_tinted_cover() {
        let lyrics = lyrics(
            &["v1", "v2", "v3"],
            &[(0, 5000, "v1"), (1000, 6000, "v2"), (7000, 9000, "v3")],
        );
        let voices = Voices::build(Some(&cover([120, 60, 30])), &lyrics);
        let a = voices.tone(&["v1".into()]).unwrap().0;
        let b = voices.tone(&["v2".into()]).unwrap().0;
        let distance = delta_e00(to_lab(rgb_f64(a)), to_lab(rgb_f64(b)));
        assert!(distance >= 10.0, "co-active pair only {distance:.2}");
        assert!(!voices.monochrome);
    }

    #[test]
    fn monochrome_cover_falls_back_to_lightness_and_mesh_scale() {
        let lyrics = lyrics(&["v1", "v2"], &[(0, 5000, "v1"), (1000, 6000, "v2")]);
        let voices = Voices::build(Some(&cover([128, 128, 128])), &lyrics);
        assert!(voices.monochrome);
        let (one, mesh_one) = voices.tone(&["v1".into()]).unwrap();
        let (two, mesh_two) = voices.tone(&["v2".into()]).unwrap();
        assert!(delta_e00(to_lab(rgb_f64(one)), to_lab(rgb_f64(two))) >= 6.0);
        assert!((mesh_one - mesh_two).abs() > 0.1, "mesh must differ");
    }

    #[test]
    fn a_single_voice_song_keeps_the_shared_cover_mesh() {
        let lyrics = lyrics(&["solo"], &[(0, 5000, "solo")]);
        let voices = Voices::build(Some(&cover([120, 60, 30])), &lyrics);
        assert!(voices.tone(&["solo".into()]).is_none());
    }

    #[test]
    fn assignment_keeps_every_agent_and_joint_lines_average_members() {
        let lyrics = lyrics(
            &["a", "b"],
            &[(0, 4000, "a"), (1000, 5000, "b"), (6000, 9000, "a b")],
        );
        let voices = Voices::build(Some(&cover([40, 90, 140])), &lyrics);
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
            let voices = Voices::build(Some(&cover(rgb)), &lyrics);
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
}
