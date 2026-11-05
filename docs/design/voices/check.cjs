const { chromium } = require(
  process.env.AMLYRIC_PLAYWRIGHT ||
    require("node:path").join(
      require("node:os").tmpdir(),
      "amlyric-design-tools/node_modules/playwright-core",
    ),
);
const fs = require("node:fs");
const path = require("node:path");
(async () => {
  const browser = await chromium.launch({ channel: "msedge", headless: true });
  try {
    const page = await browser.newPage({
      viewport: { width: 1440, height: 1080 },
    });
    const errors = [],
      requests = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("request", (request) => {
      if (request.url().startsWith("http")) requests.push(request.url());
    });
    await page.goto(
      require("node:url").pathToFileURL(path.join(__dirname, "index.html"))
        .href,
    );
    await page.evaluate(() => document.fonts.ready);
    await page.locator("#motion").check();
    const cases = [];
    for (const scenario of ["same", "mixed", "six", "joint", "unknown"]) {
      await page.locator(`button[data-scenario=${scenario}]`).click();
      for (const anchor of ["tl", "tr", "bl", "br"]) {
        await page.locator(`button[data-anchor=${anchor}]`).click();
        const result = await page.evaluate(() => {
          const desktop = document
            .getElementById("desktop")
            .getBoundingClientRect();
          const cover = document
            .getElementById("cover")
            .getBoundingClientRect();
          const right = document
            .getElementById("desktop")
            .dataset.anchor.endsWith("r");
          const nodes = [...document.querySelectorAll(".bubble-group")].map(
            (group) => {
              const bubble = group.querySelector(".bubble"),
                translation = group.querySelector(".translation");
              const original = bubble.getBoundingClientRect(),
                rect = group.getBoundingClientRect();
              const style = getComputedStyle(bubble);
              return {
                agents: group.dataset.agents,
                x: rect.left,
                y: rect.top,
                right: rect.right,
                bottom: rect.bottom,
                original_top: original.top,
                original_bottom: original.bottom,
                font: parseFloat(style.fontSize),
                mark_shapes: [
                  ...group.querySelectorAll(".identity-marks svg"),
                ].map((svg) => svg.innerHTML),
                markers_inside_original: [
                  ...group.querySelectorAll(".identity-marks svg"),
                ].every((svg) => {
                  const mark = svg.getBoundingClientRect();
                  return (
                    mark.left >= original.left &&
                    mark.right <= original.right &&
                    mark.top >= original.top &&
                    mark.bottom <= original.bottom
                  );
                }),
                background: style.backgroundColor,
                within_desktop:
                  rect.left >= desktop.left - 1 &&
                  rect.right <= desktop.right + 1 &&
                  rect.top >= desktop.top - 1 &&
                  rect.bottom <= desktop.bottom + 1,
                original_translation_common_edge:
                  translation.hidden ||
                  Math.abs(
                    (right ? original.right : original.left) -
                      (right
                        ? translation.getBoundingClientRect().right
                        : translation.getBoundingClientRect().left),
                  ) < 0.1,
                text_inset: style.paddingInlineStart,
              };
            },
          );
          const collisions = nodes.flatMap((a, i) =>
            nodes
              .slice(i + 1)
              .filter(
                (b) =>
                  a.x < b.right &&
                  b.x < a.right &&
                  a.y < b.bottom &&
                  b.y < a.bottom,
              ),
          );
          const bottom = document
            .getElementById("desktop")
            .dataset.anchor.startsWith("b");
          return {
            nodes,
            collisions: collisions.length,
            cover_size: [cover.width, cover.height],
            original_edge_matches_cover:
              Math.abs(
                (bottom ? nodes[0].original_bottom : nodes[0].original_top) -
                  (bottom ? cover.bottom : cover.top),
              ) < 0.1,
          };
        });
        if (
          result.collisions ||
          !result.original_edge_matches_cover ||
          result.nodes.some(
            (node) =>
              !node.within_desktop ||
              node.font !== 29 ||
              !node.original_translation_common_edge ||
              !node.markers_inside_original ||
              node.text_inset !== "14px",
          )
        )
          throw Error(JSON.stringify({ scenario, anchor, result }));
        if (result.cover_size.some((size) => size !== 64))
          throw Error("cover resized");
        if (
          scenario === "same" &&
          new Set(result.nodes.map((node) => JSON.stringify(node.mark_shapes)))
            .size !== 1
        )
          throw Error("same agent changed marker");
        if (
          scenario === "mixed" &&
          (JSON.stringify(result.nodes[0].mark_shapes) !==
            JSON.stringify(result.nodes[2].mark_shapes) ||
            JSON.stringify(result.nodes[0].mark_shapes) ===
              JSON.stringify(result.nodes[1].mark_shapes))
        )
          throw Error("agent follows row order");
        if (
          scenario === "six" &&
          new Set(result.nodes.map((node) => JSON.stringify(node.mark_shapes)))
            .size !== 6
        )
          throw Error("six agents repeat shapes");
        if (scenario === "joint" && result.nodes[1].mark_shapes.length !== 2)
          throw Error("joint assignment lost");
        if (
          scenario === "unknown" &&
          result.nodes.some((node) => node.mark_shapes.length)
        )
          throw Error("invented agent");
        cases.push({ scenario, anchor, passed: true });
      }
    }
    await page.locator("button[data-scenario=mixed]").click();
    await page.locator("button[data-anchor=bl]").click();
    const identity = await page.locator(".lyric-text").allTextContents();
    await page.locator("button[data-mode=current]").click();
    const current = await page.locator(".lyric-text").allTextContents();
    if (JSON.stringify(current) !== JSON.stringify(identity))
      throw Error("comparison changed lyrics");
    await page.locator("button[data-mode=identity]").click();
    await page.waitForTimeout(320);
    await page
      .locator("#desktop")
      .screenshot({ path: path.join(__dirname, "preview-mixed.png") });
    await page.locator("#monochrome").check();
    if ((await page.locator(".identity-marks svg").count()) !== 3)
      throw Error("monochrome lost shape signals");
    await page
      .locator("#desktop")
      .screenshot({ path: path.join(__dirname, "preview-monochrome.png") });
    await page.setViewportSize({ width: 390, height: 1000 });
    for (const scenario of ["same", "mixed", "six", "joint", "unknown"]) {
      await page.locator(`button[data-scenario=${scenario}]`).click();
      for (const anchor of ["tl", "tr", "bl", "br"]) {
        await page.locator(`button[data-anchor=${anchor}]`).click();
        const bounded = await page.evaluate(() => {
          const d = document.getElementById("desktop").getBoundingClientRect();
          return (
            document.documentElement.scrollWidth <= innerWidth &&
            [...document.querySelectorAll(".bubble-group")].every((group) => {
              const r = group.getBoundingClientRect();
              return (
                r.left >= d.left - 1 &&
                r.right <= d.right + 1 &&
                r.top >= d.top - 1 &&
                r.bottom <= d.bottom + 1
              );
            })
          );
        });
        if (!bounded) throw Error(`mobile overflow: ${scenario}/${anchor}`);
      }
    }
    const result = {
      desktop_cases: cases,
      mobile_cases: 20,
      fixed_main_font_px: 29,
      fixed_cover_px: 64,
      same_agent_stable_across_nonadjacent_lines: true,
      six_distinct_shapes: true,
      joint_and_unknown_preserved: true,
      comparison_text_unchanged: true,
      monochrome_shapes_present: true,
      external_network_requests: requests.length,
      errors,
      human_visual_acceptance: false,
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
