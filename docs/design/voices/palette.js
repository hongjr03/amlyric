/* Deterministic cover palette study. Shared by the page and its numeric checks. */
((root) => {
  "use strict";
  const clamp = (x, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, x));
  const linear = (s) =>
    s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  const gamma = (s) =>
    s <= 0.0031308 ? 12.92 * s : 1.055 * s ** (1 / 2.4) - 0.055;
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
  const distance = (a, b) => Math.hypot(...a.map((v, i) => v - b[i]));
  function toLab(rgb) {
    const [r, g, b] = rgb.map(linear);
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    return [
      0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
      1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
      0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ];
  }
  function toRgb([L, a, b]) {
    const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [
      4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ].map(gamma);
  }
  function lch(L, C, h) {
    let lab;
    for (let i = 0; i < 24; i++) {
      lab = [L, C * Math.cos(h), C * Math.sin(h)];
      const rgb = toRgb(lab);
      if (rgb.every((v) => v >= 0 && v <= 1)) return rgb;
      C *= 0.88;
    }
    return toRgb(lab).map((v) => clamp(v));
  }
  const chroma = (lab) => Math.hypot(lab[1], lab[2]);
  const hue = (lab) => Math.atan2(lab[2], lab[1]);
  function dark(rgb) {
    const lab = toLab(rgb);
    return lch(
      clamp(0.26 + lab[0] * 0.16, 0.27, 0.42),
      clamp(chroma(lab) * 0.65, 0, 0.075),
      hue(lab),
    );
  }
  function extract(rgba, width, height) {
    const bins = new Map();
    const quadrants = Array.from({ length: 4 }, () => ({
      sum: [0, 0, 0],
      weight: 0,
    }));
    for (let y = 0; y < height; y++)
      for (let x = 0; x < width; x++) {
        const index = (y * width + x) * 4,
          alpha = rgba[index + 3] / 255;
        if (alpha < 0.5) continue;
        const rgb = [0, 1, 2].map((c) => rgba[index + c] / 255);
        const lab = toLab(rgb),
          C = chroma(lab);
        const weight = alpha * (0.3 + Math.min(C, 0.25) * 2);
        const q =
          quadrants[Number(x >= width / 2) + 2 * Number(y >= height / 2)];
        rgb.forEach((v, c) => {
          q.sum[c] += v * weight;
        });
        q.weight += weight;
        // Quantize in perceptual space so typography highlights do not dominate.
        const key = [
          Math.round(lab[0] * 10),
          Math.round(lab[1] * 14),
          Math.round(lab[2] * 14),
        ].join(":");
        const bin = bins.get(key) || { sum: [0, 0, 0], weight: 0 };
        lab.forEach((v, c) => {
          bin.sum[c] += v * weight;
        });
        bin.weight += weight;
        bins.set(key, bin);
      }
    const neutral = [0.25, 0.29, 0.27];
    const field = quadrants.map((q) =>
      q.weight ? dark(q.sum.map((v) => v / q.weight)) : neutral,
    );
    const candidates = [...bins.values()]
      .map((bin) => ({
        lab: bin.sum.map((v) => v / bin.weight),
        weight: bin.weight,
      }))
      .sort((a, b) => b.weight - a.weight);
    const seeds = [];
    for (const candidate of candidates) {
      if (
        candidate.lab[0] < 0.08 ||
        candidate.lab[0] > 0.94 ||
        chroma(candidate.lab) < 0.025
      )
        continue;
      if (seeds.every((seed) => distance(candidate.lab, seed) > 0.1))
        seeds.push(candidate.lab);
      if (seeds.length === 5) break;
    }
    const fallbackLab = toLab(
      quadrants[0].weight
        ? quadrants[0].sum.map((v) => v / quadrants[0].weight)
        : neutral,
    );
    return { field, seeds, neutralCover: seeds.length === 0, fallbackLab };
  }
  function create(rgba, width, height, count = 6) {
    const cover = extract(rgba, width, height);
    const rootHue = cover.seeds.length
      ? hue(cover.seeds[0])
      : chroma(cover.fallbackLab) > 0.006
        ? hue(cover.fallbackLab)
        : (135 * Math.PI) / 180;
    const candidates = [];
    // Prefer cover hues. Add quiet companion hues when the image has too little range.
    const hues = [
      ...cover.seeds.map(hue),
      ...[-120, -60, 60, 120, 180, 0].map((d) => rootHue + (d * Math.PI) / 180),
    ];
    for (const [source, h] of hues.entries())
      for (const L of [0.3, 0.36, 0.41]) {
        const C = cover.neutralCover ? 0.045 : 0.075;
        const rgb = lch(L, C, h);
        candidates.push({
          rgb,
          lab: toLab(rgb),
          source: source < cover.seeds.length ? "cover" : "companion",
          h,
        });
      }
    const selected = [];
    // Identity 1 is locked to the dominant cover hue, even before identity 2 sings.
    selected.push(
      candidates[0] || {
        rgb: lch(0.36, 0.045, rootHue),
        source: "companion",
        h: rootHue,
      },
    );
    while (selected.length < count) {
      const ranked = candidates
        .filter((c) => !selected.includes(c))
        .map((c) => ({
          c,
          score:
            Math.min(...selected.map((s) => distance(c.lab, toLab(s.rgb)))) +
            (c.source === "cover" ? 0.006 : 0),
        }))
        .sort((a, b) => b.score - a.score);
      selected.push(ranked[0].c);
    }
    const voices = selected.map((tone) => {
      const lab = toLab(tone.rgb),
        C = chroma(lab),
        h = hue(lab);
      return {
        center: tone.rgb,
        source: tone.source,
        field: [
          lch(lab[0] - 0.018, C * 0.9, h - 0.13),
          lch(lab[0] + 0.012, C, h + 0.12),
          lch(lab[0] + 0.022, C * 0.85, h - 0.08),
          lch(lab[0] - 0.008, C * 0.95, h + 0.08),
        ],
      };
    });
    return { ...cover, voices };
  }
  function target(palette, agents, declaredCount, mode, known = true) {
    if (mode === "current" || declaredCount <= 1 || !known || !agents.length)
      return palette.field;
    return Array.from({ length: 4 }, (_, corner) =>
      agents
        .map((id) => palette.voices[id].field[corner])
        .reduce(
          (sum, rgb) => sum.map((v, c) => v + rgb[c] / agents.length),
          [0, 0, 0],
        ),
    );
  }
  function sample(field, x, y, phase = 0) {
    const centers = [0, 1, 2, 3].map((i) => [
      0.5 +
        0.36 * Math.cos([3.9, 5.5, 2.4, 0.8][i] + phase * (0.42 + i * 0.08)),
      0.5 +
        0.33 * Math.sin([3.9, 5.5, 2.4, 0.8][i] + phase * (0.42 + i * 0.08)),
    ]);
    const weights = centers.map(([cx, cy]) =>
      Math.exp(-((x - cx) ** 2 * 1.2 + (y - cy) ** 2 * 0.65) * 7),
    );
    const sum = weights.reduce((a, b) => a + b, 0);
    return [0, 1, 2].map((c) =>
      field.reduce((v, rgb, i) => v + (rgb[c] * weights[i]) / sum, 0),
    );
  }
  const luminance = (rgb) =>
    rgb.map(linear).reduce((v, c, i) => v + c * [0.2126, 0.7152, 0.0722][i], 0);
  const contrast = (a, b) =>
    (Math.max(luminance(a), luminance(b)) + 0.05) /
    (Math.min(luminance(a), luminance(b)) + 0.05);
  const css = (rgb) =>
    `rgb(${rgb.map((v) => Math.round(clamp(v) * 255)).join(" ")})`;
  const api = { create, target, sample, mix, toLab, distance, contrast, css };
  if (typeof module === "object") module.exports = api;
  else root.VoicePalette = api;
})(typeof window === "object" ? window : globalThis);
