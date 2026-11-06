const { chromium } = require(
  process.env.AMLYRIC_PLAYWRIGHT ||
    require("node:path").join(
      require("node:os").tmpdir(),
      "amlyric-design-tools/node_modules/playwright-core",
    ),
);
const fs = require("node:fs"),
  path = require("node:path");
(async () => {
  const browser = await chromium.launch({ channel: "msedge", headless: true });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 1160 },
    });
    const errors = [],
      requests = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("request", (r) => {
      if (r.url().startsWith("http")) requests.push(r.url());
    });
    await page.goto(
      require("node:url").pathToFileURL(path.join(__dirname, "index.html"))
        .href,
    );
    await page.waitForFunction(() => window.voiceStudy?.ready);
    await page.locator("#motion").check();
    const covers = [],
      cases = [];
    for (const cover of ["warm", "cool", "mono", "light"]) {
      await page.locator("#cover-choice").selectOption(cover);
      await page.waitForTimeout(120);
      const stats = await page.evaluate(() => {
        const { palette } = voiceStudy.state,
          P = VoicePalette;
        const text = [250 / 255, 246 / 255, 238 / 255];
        const fields = [palette.field, ...palette.voices.map((v) => v.field)];
        const minContrast = Math.min(
          ...fields.flatMap((f) => f.map((rgb) => P.contrast(rgb, text))),
        );
        const centers = palette.voices.map((v) =>
          P.toLab(P.sample(v.field, 0.5, 0.5)),
        );
        const pairDistance = Math.min(
          ...centers.flatMap((a, i) =>
            centers.slice(i + 1).map((b) => P.distance(a, b)),
          ),
        );
        const inGamut = fields
          .flat(2)
          .every((v) => Number.isFinite(v) && v >= 0 && v <= 1);
        return {
          minimum_text_contrast_at_palette_corners: minContrast,
          minimum_six_voice_oklab_distance: pairDistance,
          all_colors_in_srgb: inGamut,
          neutral_cover: palette.neutralCover,
          sources: palette.voices.map((v) => v.source),
          field: palette.field,
          tones: palette.voices.map((v) => v.center),
        };
      });
      if (
        stats.minimum_text_contrast_at_palette_corners < 7 ||
        stats.minimum_six_voice_oklab_distance < 0.06 ||
        !stats.all_colors_in_srgb
      )
        throw Error(JSON.stringify({ cover, stats }));
      covers.push({ cover, ...stats });
      for (const scenario of ["same", "mixed", "six", "joint", "unknown"]) {
        await page.locator(`button[data-scenario=${scenario}]`).click();
        for (const anchor of ["tl", "tr", "bl", "br"]) {
          await page.locator(`button[data-anchor=${anchor}]`).click();
          const result = await page.evaluate(() => {
            const d = document
                .getElementById("desktop")
                .getBoundingClientRect(),
              c = document.getElementById("cover").getBoundingClientRect();
            const anchor = document.getElementById("desktop").dataset.anchor,
              right = anchor.endsWith("r"),
              bottom = anchor.startsWith("b");
            const nodes = [...document.querySelectorAll(".bubble-group")]
              .filter((g) => !g.hidden)
              .map((g) => {
                const b = g.querySelector(".bubble"),
                  t = g.querySelector(".translation"),
                  r = g.getBoundingClientRect(),
                  o = b.getBoundingClientRect(),
                  tr = t.getBoundingClientRect();
                return {
                  x: r.left,
                  y: r.top,
                  right: r.right,
                  bottom: r.bottom,
                  font: parseFloat(getComputedStyle(b).fontSize),
                  inset: getComputedStyle(b).paddingInlineStart,
                  bounded:
                    r.left >= d.left - 1 &&
                    r.right <= d.right + 1 &&
                    r.top >= d.top - 1 &&
                    r.bottom <= d.bottom + 1,
                  edge:
                    t.hidden ||
                    Math.abs(
                      (right ? o.right : o.left) - (right ? tr.right : tr.left),
                    ) < 0.1,
                  originalEdge: bottom ? o.bottom : o.top,
                };
              });
            const collision = nodes.some((a, i) =>
              nodes
                .slice(i + 1)
                .some(
                  (b) =>
                    a.x < b.right &&
                    b.x < a.right &&
                    a.y < b.bottom &&
                    b.y < a.bottom,
                ),
            );
            const { rows, palette, scenario } = voiceStudy.state;
            const fields = rows.map((r) => JSON.stringify(r.target));
            const single = JSON.stringify(palette.field);
            return {
              nodes,
              collision,
              coverFixed: c.width === 64 && c.height === 64,
              baseline:
                Math.abs(nodes[0].originalEdge - (bottom ? c.bottom : c.top)) <
                0.1,
              noSymbolMarkers:
                document.querySelectorAll(".identity-marks, .bubble svg")
                  .length === 0,
              fields,
              single,
              scenario,
            };
          });
          if (
            result.collision ||
            !result.coverFixed ||
            !result.baseline ||
            !result.noSymbolMarkers ||
            result.nodes.some(
              (n) =>
                !n.bounded || !n.edge || n.font !== 29 || n.inset !== "14px",
            )
          )
            throw Error(JSON.stringify({ cover, scenario, anchor, result }));
          if (
            ["same", "unknown"].includes(scenario) &&
            result.fields.some((f) => f !== result.single)
          )
            throw Error("single/unknown lost cover mesh");
          if (
            scenario === "mixed" &&
            (result.fields[0] !== result.fields[2] ||
              result.fields[0] === result.fields[1])
          )
            throw Error("agent color follows row");
          if (scenario === "six" && new Set(result.fields).size !== 6)
            throw Error("six colors repeat");
          if (scenario === "joint") {
            const preserved = await page.evaluate(() => {
              const { rows, palette } = voiceStudy.state;
              return (
                JSON.stringify(rows[1].agents) === "[0,1]" &&
                rows[1].target.every((rgb, i) =>
                  rgb.every(
                    (v, c) =>
                      Math.abs(
                        v -
                          (palette.voices[0].field[i][c] +
                            palette.voices[1].field[i][c]) /
                            2,
                      ) < 1e-10,
                  ),
                )
              );
            });
            if (!preserved)
              throw Error("joint-agent field discarded a participant");
          }
          cases.push({ cover, scenario, anchor, passed: true });
        }
      }
    }
    await page.locator("#cover-choice").selectOption("warm");
    await page.waitForTimeout(100);
    await page.locator("button[data-scenario=mixed]").click();
    await page.locator("button[data-anchor=bl]").click();
    const before = await page.evaluate(() =>
      JSON.stringify(voiceStudy.state.rows[0].target),
    );
    await page.locator("#toggle-second").click();
    const after = await page.evaluate(() =>
      JSON.stringify(voiceStudy.state.rows[0].target),
    );
    if (before !== after)
      throw Error("voice 1 changed color when voice 2 stopped");
    await page.locator("#toggle-second").click();
    await page.locator("#flow").check();
    await page.locator("#motion").uncheck();
    const phaseStart = await page.evaluate(() => voiceStudy.state.phase);
    await page.waitForTimeout(120);
    const phaseMoving = await page.evaluate(() => voiceStudy.state.phase);
    if (phaseMoving <= phaseStart) throw Error("mesh is not flowing");
    await page.locator("#motion").check();
    const frozen = await page.evaluate(() => voiceStudy.state.phase);
    await page.waitForTimeout(100);
    if ((await page.evaluate(() => voiceStudy.state.phase)) !== frozen)
      throw Error("reduced motion did not freeze mesh");
    await page.locator("#late-agents").click();
    await page.waitForFunction(() => voiceStudy.state.known);
    if (
      !(await page.evaluate(() =>
        voiceStudy.state.rows.every(
          (r) => JSON.stringify(r.current) === JSON.stringify(r.target),
        ),
      ))
    )
      throw Error("reduced transition did not settle");
    const originalText = await page.locator(".lyric-text").allTextContents();
    await page.locator("button[data-mode=current]").click();
    await page.locator("button[data-mode=identity]").click();
    if (
      JSON.stringify(originalText) !==
      JSON.stringify(await page.locator(".lyric-text").allTextContents())
    )
      throw Error("mode changed text");
    await page.locator("#motion").uncheck();
    await page.locator("#flow").uncheck();
    await page.locator("#late-agents").click();
    await page.waitForFunction(
      () => voiceStudy.state.known && voiceStudy.state.transitioning,
    );
    const transition = await page.evaluate(
      () =>
        new Promise((resolve) => {
          const trace = [],
            end = performance.now() + 580;
          function sample() {
            trace.push({
              time: performance.now(),
              field: voiceStudy.state.rows[0].current,
              phase: voiceStudy.state.phase,
            });
            if (performance.now() < end) requestAnimationFrame(sample);
            else resolve(trace);
          }
          sample();
        }),
    );
    const metrics = await page.evaluate((trace) => {
      const P = VoicePalette;
      let max = 0;
      for (let i = 1; i < trace.length; i++)
        for (let j = 0; j < 4; j++)
          max = Math.max(
            max,
            P.distance(
              P.toLab(trace[i - 1].field[j]),
              P.toLab(trace[i].field[j]),
            ),
          );
      return {
        samples: trace.length,
        maximum_frame_oklab_step: max,
        phase_frozen_with_flow_off: trace.every(
          (s) => s.phase === trace[0].phase,
        ),
        end_matches_target:
          JSON.stringify(voiceStudy.state.rows[0].current) ===
          JSON.stringify(voiceStudy.state.rows[0].target),
      };
    }, transition);
    if (
      metrics.maximum_frame_oklab_step > 0.04 ||
      !metrics.phase_frozen_with_flow_off ||
      !metrics.end_matches_target
    )
      throw Error(JSON.stringify(metrics));
    await page.locator("#motion").check();
    for (const [scenario, file] of [
      ["mixed", "preview-mixed.png"],
      ["same", "preview-single.png"],
      ["six", "preview-six.png"],
    ]) {
      await page.locator(`button[data-scenario=${scenario}]`).click();
      await page.waitForTimeout(80);
      await page
        .locator("#desktop")
        .screenshot({ path: path.join(__dirname, file) });
    }
    await page.locator("button[data-scenario=mixed]").click();
    await page.locator("#monochrome").check();
    await page.waitForTimeout(80);
    await page
      .locator("#desktop")
      .screenshot({ path: path.join(__dirname, "preview-monochrome.png") });
    await page.setViewportSize({ width: 390, height: 1100 });
    for (const scenario of ["same", "mixed", "six", "joint", "unknown"]) {
      await page.locator(`button[data-scenario=${scenario}]`).click();
      for (const anchor of ["tl", "tr", "bl", "br"]) {
        await page.locator(`button[data-anchor=${anchor}]`).click();
        const bounded = await page.evaluate(() => {
          const d = document.getElementById("desktop").getBoundingClientRect();
          return (
            document.documentElement.scrollWidth <= innerWidth &&
            [...document.querySelectorAll(".bubble-group")].every((g) => {
              const r = g.getBoundingClientRect();
              return (
                r.left >= d.left - 1 &&
                r.right <= d.right + 1 &&
                r.top >= d.top - 1 &&
                r.bottom <= d.bottom + 1
              );
            })
          );
        });
        if (!bounded) throw Error(`mobile overflow ${scenario}/${anchor}`);
      }
    }
    const result = {
      desktop_cases: cases.length,
      mobile_cases: 20,
      covers,
      single_voice_retains_cover_mesh: true,
      same_agent_color_stable: true,
      remaining_voice_color_unchanged_on_other_exit: true,
      no_symbol_markers: true,
      joint_agent_fields_preserved: true,
      mesh_flows_and_reduced_motion_freezes: true,
      transition: metrics,
      external_network_requests: requests.length,
      errors,
      human_visual_acceptance: false,
      color_vision_distinguishability_proven: false,
    };
    if (errors.length || requests.length) throw Error(JSON.stringify(result));
    fs.writeFileSync(
      path.join(__dirname, "browser-check.json"),
      JSON.stringify(result, null, 2) + "\n",
    );
    console.log(JSON.stringify(result));
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
