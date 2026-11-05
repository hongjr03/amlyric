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
  const page = await browser.newPage({
    viewport: { width: 1440, height: 1080 },
    deviceScaleFactor: 1,
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(
    require("node:url").pathToFileURL(
      require("node:path").join(__dirname, "index.html"),
    ).href,
  );
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(200);
  const reports = [];
  for (const anchor of ["tl", "tr", "bl", "br"]) {
    await page.locator(`button[data-anchor=${anchor}]`).click();
    for (const t of [1.5, 3.5, 5.8, 9.5, 11.6, 14.5]) {
      await page.evaluate((t) => window.bubbleStudy.seek(t), t);
      await page.waitForTimeout(100);
      const report = await page.evaluate(() => {
        const desktop = document
          .getElementById("desktop")
          .getBoundingClientRect();
        const nodes = [...document.querySelectorAll(".bubble-group")].map(
          (el) => {
            const r = el.getBoundingClientRect();
            const original = el
              .querySelector(".bubble")
              .getBoundingClientRect();
            const translation = el.querySelector(".translation");
            const tr = translation.hidden
              ? null
              : translation.getBoundingClientRect();
            const right = window.bubbleStudy.anchor.endsWith("r");
            return {
              originalHeight: original.height,
              originalTop: original.top - desktop.top,
              originalBottom: original.bottom - desktop.top,
              translationTop: tr ? tr.top - desktop.top : null,
              translationBottom: tr ? tr.bottom - desktop.top : null,
              alignedToGroupEdge:
                Math.abs(
                  right ? original.right - r.right : original.left - r.left,
                ) < 0.1 &&
                (!tr ||
                  Math.abs(right ? tr.right - r.right : tr.left - r.left) <
                    0.1),
              id: el.dataset.id,
              role: el.dataset.role,
              agent: el.dataset.agent,
              x: r.x - desktop.x,
              y: r.y - desktop.y,
              w: r.width,
              h: r.height,
              font: parseFloat(
                getComputedStyle(el.querySelector(".bubble")).fontSize,
              ),
              inBounds:
                r.left >= desktop.left - 1 &&
                r.right <= desktop.right + 1 &&
                r.top >= desktop.top - 1 &&
                r.bottom <= desktop.bottom + 1,
            };
          },
        );
        const overlaps = [];
        for (let i = 0; i < nodes.length; i++)
          for (let j = i + 1; j < nodes.length; j++) {
            const a = nodes[i],
              b = nodes[j];
            if (
              a.x < b.x + b.w &&
              b.x < a.x + a.w &&
              a.y < b.y + b.h &&
              b.y < a.y + a.h
            )
              overlaps.push([a.id, b.id]);
          }
        const bottom = window.bubbleStudy.anchor.startsWith("b");
        const nearest = [...nodes].sort((a, b) =>
          bottom ? b.y - a.y : a.y - b.y,
        )[0];
        const coverRect = document
          .getElementById("cover")
          .getBoundingClientRect();
        const baseline =
          (bottom ? coverRect.bottom : coverRect.top) - desktop.top;
        return {
          baseline,
          coverHeight: coverRect.height,
          coverHeightError: coverRect.height - 64,
          coverWidthError: coverRect.width - 64,
          singleLineTopError:
            nearest && nearest.role === "lead" && nearest.originalHeight <= 64.1
              ? nearest.originalTop - (coverRect.top - desktop.top)
              : 0,
          originalBaselineError: nearest
            ? (bottom ? nearest.originalBottom : nearest.originalTop) - baseline
            : 0,
          rootTranslationOutsideBaseline:
            !nearest ||
            nearest.translationTop === null ||
            (bottom
              ? nearest.translationTop > baseline
              : nearest.translationBottom < baseline),
          commonEdgeAligned:
            nodes.every((n) => n.alignedToGroupEdge) &&
            (nodes.length === 0 ||
              nodes.every(
                (n) =>
                  Math.abs(
                    window.bubbleStudy.anchor.endsWith("r")
                      ? n.x + n.w - nodes[0].x - nodes[0].w
                      : n.x - nodes[0].x,
                  ) < 0.1,
              )),
          anchor: window.bubbleStudy.anchor,
          time: window.bubbleStudy.time,
          nodes,
          overlaps,
          bodyOverflow: document.documentElement.scrollWidth > innerWidth,
        };
      });
      reports.push(report);
      if (
        report.nodes.some((n) => !n.inBounds) ||
        report.overlaps.length ||
        report.bodyOverflow ||
        Math.abs(report.originalBaselineError) > 0.1 ||
        Math.abs(report.coverHeightError) > 0.1 ||
        Math.abs(report.coverWidthError) > 0.1 ||
        Math.abs(report.singleLineTopError) > 0.1 ||
        !report.rootTranslationOutsideBaseline ||
        !report.commonEdgeAligned
      )
        throw new Error(JSON.stringify(report));
      if (t === 5.8)
        await page
          .locator("#desktop")
          .screenshot({ path: path.join(__dirname, `preview-${anchor}.png`) });
    }
  }
  await page.locator("button[data-anchor=bl]").click();
  await page.evaluate(() => window.bubbleStudy.seek(1.5));
  const before = await page
    .locator(".bubble-group[data-id=first] .bubble")
    .evaluate((el) => ({
      w: el.offsetWidth,
      h: el.offsetHeight,
      font: getComputedStyle(el).fontSize,
    }));
  await page.evaluate(() => window.bubbleStudy.seek(5.8));
  const after = await page
    .locator(".bubble-group[data-id=first] .bubble")
    .evaluate((el) => ({
      w: el.offsetWidth,
      h: el.offsetHeight,
      font: getComputedStyle(el).fontSize,
    }));
  if (JSON.stringify(before) !== JSON.stringify(after))
    throw Error("Lead dimensions changed " + JSON.stringify({ before, after }));
  await page.locator("#translations").uncheck();
  if (await page.locator(".translation:visible").count())
    throw Error("translation toggle failed");
  await page.locator("#translations").check();
  await page.evaluate(() => window.bubbleStudy.seek(2.95));
  await page.locator("#play").click();
  const motion = [];
  for (let i = 0; i < 12; i++) {
    motion.push(
      await page.locator(".bubble-group[data-id=first]").evaluate((el) => ({
        t: window.bubbleStudy.time,
        y: el.getBoundingClientRect().y,
        font: getComputedStyle(el.querySelector(".bubble")).fontSize,
      })),
    );
    await page.waitForTimeout(35);
  }
  await page.locator("#play").click();
  await page.locator("#motion").check();
  await page.evaluate(() => window.bubbleStudy.seek(9.05));
  if ((await page.locator(".bubble-group[data-id=third]").count()) !== 1)
    throw Error("post-vocal hold missing in reduced motion");
  await page.evaluate(() => window.bubbleStudy.seek(9.25));
  if (await page.locator(".bubble-group[data-id=third]").count())
    throw Error("ended lead retained after hold in reduced motion");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForTimeout(100);
  await page.locator("button[data-anchor=bl]").click();
  await page.evaluate(() => window.bubbleStudy.seek(5.8));
  await page.waitForTimeout(100);
  const mobile = await page.evaluate(() => {
    let d = document.getElementById("desktop").getBoundingClientRect();
    return {
      bodyOverflow: document.documentElement.scrollWidth > innerWidth,
      items: [...document.querySelectorAll(".bubble-group")].map((el) => {
        let r = el.getBoundingClientRect();
        return {
          id: el.dataset.id,
          inBounds:
            r.left >= d.left - 1 &&
            r.right <= d.right + 1 &&
            r.top >= d.top - 1 &&
            r.bottom <= d.bottom + 1,
        };
      }),
    };
  });
  if (mobile.bodyOverflow || mobile.items.some((n) => !n.inBounds))
    throw Error("mobile " + JSON.stringify(mobile));
  await page
    .locator("#desktop")
    .screenshot({ path: path.join(__dirname, "preview-mobile.png") });
  const reportPath = require("node:path").join(__dirname, "browser-check.json");
  fs.writeFileSync(
    reportPath,
    JSON.stringify(
      {
        errors,
        post_vocal_hold_ms: 240,
        fade_ms: 180,
        reduced_motion_hold_checked: true,
        cases: reports,
        lead_dimensions_stable: { before, after },
        motion_samples: motion,
        mobile,
        continuous_motion: {},
      },
      null,
      2,
    ) + "\n",
  );
  if (errors.length) throw Error(errors.join("\n"));
  console.log(
    JSON.stringify({
      cases: reports.length,
      errors,
      lead_dimensions_stable: true,
      motion_samples: motion.length,
      mobile,
    }),
  );
  await browser.close();
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
