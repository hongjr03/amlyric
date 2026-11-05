const { chromium } = require(
  process.env.AMLYRIC_PLAYWRIGHT ||
    require("node:path").join(
      require("node:os").tmpdir(),
      "amlyric-design-tools/node_modules/playwright-core",
    ),
);
const fs = require("node:fs");
(async () => {
  const anchor = process.argv[2] || "bl";
  const b = await chromium.launch({ channel: "msedge", headless: true });
  const p = await b.newPage({ viewport: { width: 1440, height: 1080 } });
  await p.goto(
    require("node:url").pathToFileURL(
      require("node:path").join(__dirname, "index.html"),
    ).href,
  );
  await p.evaluate(() => document.fonts.ready);
  await p.locator(`button[data-anchor=${anchor}]`).click();
  await p.evaluate(() => window.bubbleStudy.seek(0));
  await p.locator("#play").click();
  const trace = await p.evaluate(
    () =>
      new Promise((resolve) => {
        const samples = [];
        function tick() {
          const nodes = [...document.querySelectorAll(".bubble-group")].map(
            (e) => {
              const r = e.getBoundingClientRect();
              return {
                id: e.dataset.id,
                y: r.y,
                x: r.x,
                w: r.width,
                h: r.height,
                opacity: parseFloat(e.style.opacity),
              };
            },
          );
          const collisions = [];
          for (let i = 0; i < nodes.length; i++)
            for (let j = i + 1; j < nodes.length; j++) {
              const a = nodes[i],
                b = nodes[j];
              if (
                a.opacity > 0.5 &&
                b.opacity > 0.5 &&
                a.x < b.x + b.w - 1 &&
                b.x < a.x + a.w - 1 &&
                a.y < b.y + b.h - 1 &&
                b.y < a.y + a.h - 1
              )
                collisions.push([a.id, b.id]);
            }
          samples.push({ t: window.bubbleStudy.time, nodes, collisions });
          if (window.bubbleStudy.time >= 14.4) resolve(samples);
          else requestAnimationFrame(tick);
        }
        tick();
      }),
  );
  const collisions = trace.filter((s) => s.collisions.length);
  let maxStep = 0;
  for (let i = 1; i < trace.length; i++)
    for (const node of trace[i].nodes) {
      const previous = trace[i - 1].nodes.find((p) => p.id === node.id);
      if (previous && previous.opacity > 0.5 && node.opacity > 0.5)
        maxStep = Math.max(maxStep, Math.abs(node.y - previous.y));
    }
  const result = {
    anchor,
    frames: trace.length,
    collision_frames_above_half_opacity: collisions.length,
    max_visible_vertical_frame_step_px: maxStep,
    collision_examples: collisions.slice(0, 3),
  };
  const file = require("node:path").join(__dirname, "browser-check.json");
  const report = JSON.parse(fs.readFileSync(file));
  report.continuous_motion ??= {};
  report.continuous_motion[anchor] = result;
  fs.writeFileSync(file, JSON.stringify(report, null, 2) + "\n");
  console.log(JSON.stringify(result));
  await b.close();
  if (collisions.length) process.exitCode = 1;
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
