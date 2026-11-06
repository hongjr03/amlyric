/* Synthetic comparison only. No player access, network or runtime dependency. */
(() => {
  "use strict";
  const P = window.VoicePalette;
  const $ = (id) => document.getElementById(id);
  const desktop = $("desktop"),
    container = $("bubbles");
  const samples = [
    ["风从窗边经过", "The wind passes by the window"],
    ["你听见了吗", "Can you hear it?"],
    ["有些声音还在回响", "Some voices are still echoing"],
    ["沿着夜色继续走", "Keep walking through the night"],
    ["让灯火留在身旁", "Keep the lights beside you"],
    ["每个声音都有来处", "Every voice comes from somewhere"],
  ];
  let anchor = "bl",
    mode = "identity",
    scenario = "mixed",
    rows = [],
    palette;
  let known = true,
    secondAway = false,
    transitionAt = -Infinity,
    phase = 0,
    lastFrame = performance.now(),
    coverGeneration = 0;
  const duration = 460;
  const assignments = () =>
    scenario === "same"
      ? [[0], [0], [0]]
      : scenario === "mixed"
        ? [[0], [1], [0]]
        : scenario === "six"
          ? [[0], [1], [2], [3], [4], [5]]
          : scenario === "joint"
            ? [[0], [0, 1], [1]]
            : [[], [], []];
  const declaredCount = () =>
    scenario === "same"
      ? 1
      : scenario === "six"
        ? 6
        : scenario === "unknown"
          ? 0
          : 2;
  const reduced = () => $("motion").checked;
  function fieldFor(agents) {
    return P.target(palette, agents, declaredCount(), mode, known);
  }
  function updateTargets(animate = true) {
    if (!palette) return;
    const now = performance.now();
    for (const row of rows) {
      row.from = row.current.map((rgb) => [...rgb]);
      row.target = fieldFor(row.agents);
      if (!animate || reduced())
        row.current = row.target.map((rgb) => [...rgb]);
    }
    transitionAt = animate && !reduced() ? now : -Infinity;
    legend();
    $("transition-state").textContent = known
      ? "整首歌内固定映射"
      : "暂用共同封面网格 · 尚未获得声部信息";
  }
  function legend() {
    if (!palette) return;
    const count = declaredCount();
    $("legend").replaceChildren();
    for (let i = 0; i < (count || 1); i++) {
      const element = document.createElement("span"),
        swatch = document.createElement("i");
      swatch.setAttribute("aria-hidden", "true");
      const field =
        count > 1 && known && mode === "identity"
          ? palette.voices[i].field
          : palette.field;
      swatch.style.setProperty(
        "--swatch",
        `linear-gradient(100deg,${P.css(field[0])},${P.css(field[2])})`,
      );
      element.append(
        swatch,
        document.createTextNode(count ? `声部 ${i + 1}` : "封面网格"),
      );
      $("legend").append(element);
    }
    $("palette-note").textContent = palette.neutralCover
      ? "这张封面接近单色：保留中性基底，补低饱和协调色。六声部时颜色辨认仍有上限。"
      : "先取封面的代表色，再补足有距离的协调色；明度压在深色范围，保障原文与翻译可读。";
  }
  function surface(className, text, hidden = false) {
    const element = document.createElement("div");
    element.className = className;
    element.hidden = hidden;
    const canvas = document.createElement("canvas");
    canvas.className = "surface-background";
    canvas.width = 40;
    canvas.height = 16;
    canvas.setAttribute("aria-hidden", "true");
    const content = document.createElement("span");
    content.className =
      className === "bubble" ? "lyric-text" : "translation-text";
    content.textContent = text;
    element.append(canvas, content);
    return {
      element,
      canvas,
      context: canvas.getContext("2d"),
      translation: className === "translation",
    };
  }
  function render() {
    container.replaceChildren();
    rows = assignments().map((agents, i) => {
      const group = document.createElement("div");
      group.className = "bubble-group";
      group.dataset.agents = agents.join(" ");
      const original = surface("bubble", samples[i][0]);
      const translated = surface(
        "translation",
        samples[i][1],
        scenario === "six",
      );
      group.append(original.element, translated.element);
      container.append(group);
      const field = fieldFor(agents);
      return {
        group,
        bubble: original.element,
        translation: translated.element,
        agents,
        surfaces: [original, translated],
        from: field,
        target: field,
        current: field.map((rgb) => [...rgb]),
      };
    });
    secondAway = false;
    $("toggle-second").setAttribute("aria-pressed", "false");
    $("toggle-second").disabled = scenario !== "mixed";
    $("explanation").textContent = {
      same: "这份歌词只有一个声部：三句重叠仍使用同一份封面网格，不因为出现多行就拆出不同颜色。",
      mixed:
        "这份歌词预先标注两位主唱：第一句和第三句始终同色，第二句用另一种协调色；第二位暂离，第一位也不变回共同网格。",
      six: "六个声部在同一封面色板内分配色调和明度，不再按奇偶重复两种白色；六色辨识的实际效果需要目视比较。",
      joint:
        "多人同句使用参与声部色板的混合网格，只有一份文字和容器，不随机选一位作为归属。混合色不能精确编码所有参与者。",
      unknown:
        "没有 agent 标注时保留封面网格，不按行号或同时出现的句数推测声部。",
    }[scenario];
    layout();
    updateTargets(false);
  }
  function layout() {
    const right = anchor.endsWith("r"),
      bottom = anchor.startsWith("b");
    const width = Math.min(400, desktop.clientWidth - 134),
      coverX = right ? desktop.clientWidth - 92 : 28;
    for (const row of rows) row.group.style.width = `${width}px`;
    desktop.dataset.anchor = anchor;
    const translation = rows[0]?.translation;
    const trHeight =
      translation && !translation.hidden
        ? translation.getBoundingClientRect().height + 4
        : 0;
    const coverY = bottom
      ? desktop.clientHeight - 64 - Math.max(44, trHeight + 28)
      : Math.max(100, trHeight + 40);
    $("cover").style.transform = `translate(${coverX}px,${coverY}px)`;
    $("mode-caption").textContent =
      mode === "identity" ? "封面声部色板" : "共同封面网格";
    let cursor;
    const visible = rows.filter((row) => !row.group.hidden);
    visible.forEach((row, i) => {
      const h = row.group.getBoundingClientRect().height,
        originalH = row.bubble.getBoundingClientRect().height;
      const trH = row.translation.hidden ? 0 : h - originalH;
      const x = right ? coverX - 14 - width : coverX + 78;
      const y =
        cursor === undefined
          ? bottom
            ? coverY + 64 - originalH
            : coverY - trH
          : bottom
            ? cursor - h
            : cursor;
      row.group.style.transform = `translate(${x}px,${y}px)`;
      const next = visible[i + 1];
      const same =
        row.agents.length &&
        next &&
        row.agents.join(" ") === next.agents.join(" ");
      const gap = mode === "identity" && same ? 4 : 10;
      cursor = bottom ? y - gap : y + h + gap;
    });
    for (const button of document.querySelectorAll("button[data-anchor]"))
      button.setAttribute(
        "aria-pressed",
        String(button.dataset.anchor === anchor),
      );
  }
  function paint(now) {
    const dt = Math.min((now - lastFrame) / 1000, 0.1);
    lastFrame = now;
    if (!reduced() && $("flow").checked) phase += dt * 0.28;
    const progress = Math.min(1, Math.max(0, (now - transitionAt) / duration));
    const eased = progress * progress * (3 - 2 * progress);
    for (const row of rows) {
      row.current =
        progress >= 1 || reduced()
          ? row.target.map((rgb) => [...rgb])
          : row.from.map((rgb, i) => P.mix(rgb, row.target[i], eased));
      if (row.group.hidden) continue;
      for (const surface of row.surfaces) {
        if (surface.element.hidden) continue;
        const { canvas, context } = surface;
        const image = context.createImageData(canvas.width, canvas.height);
        for (let y = 0; y < canvas.height; y++)
          for (let x = 0; x < canvas.width; x++) {
            let rgb = P.sample(
              row.current,
              x / (canvas.width - 1),
              y / (canvas.height - 1),
              phase,
            );
            if (surface.translation) rgb = rgb.map((v) => v * 0.88);
            const index = (y * canvas.width + x) * 4;
            rgb.forEach((v, c) => {
              image.data[index + c] = Math.round(v * 255);
            });
            image.data[index + 3] = 255;
          }
        context.putImageData(image, 0, 0);
      }
    }
    requestAnimationFrame(paint);
  }
  async function loadCover() {
    const generation = ++coverGeneration;
    const choice = $("cover-choice").value;
    const image = $("cover-image");
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(window.studyCovers[choice])}`;
    try {
      await image.decode();
    } catch (error) {
      if (generation !== coverGeneration) return;
      throw error;
    }
    if (generation !== coverGeneration) return;
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 48;
    const context = canvas.getContext("2d");
    context.drawImage(image, 0, 0, 48, 48);
    palette = P.create(context.getImageData(0, 0, 48, 48).data, 48, 48, 6);
    if (!rows.length) render();
    else updateTargets();
  }
  for (const button of document.querySelectorAll("button[data-mode]"))
    button.addEventListener("click", () => {
      mode = button.dataset.mode;
      for (const b of document.querySelectorAll("button[data-mode]"))
        b.setAttribute("aria-pressed", String(b === button));
      layout();
      updateTargets();
    });
  for (const button of document.querySelectorAll("button[data-scenario]"))
    button.addEventListener("click", () => {
      scenario = button.dataset.scenario;
      known = true;
      for (const b of document.querySelectorAll("button[data-scenario]"))
        b.setAttribute("aria-pressed", String(b === button));
      render();
    });
  for (const button of document.querySelectorAll("button[data-anchor]"))
    button.addEventListener("click", () => {
      anchor = button.dataset.anchor;
      layout();
    });
  $("cover-choice").addEventListener("change", loadCover);
  $("late-agents").addEventListener("click", () => {
    if (declaredCount() <= 1) {
      $("explanation").textContent =
        "请先切换到两位或六位主唱，比较信息补全时的过渡。";
      return;
    }
    known = false;
    updateTargets(false);
    const generation = coverGeneration,
      originalScenario = scenario;
    setTimeout(() => {
      if (generation === coverGeneration && originalScenario === scenario) {
        known = true;
        updateTargets();
      }
    }, 600);
  });
  $("toggle-second").addEventListener("click", () => {
    secondAway = !secondAway;
    rows[1].group.hidden = secondAway;
    $("toggle-second").setAttribute("aria-pressed", String(secondAway));
    $("toggle-second").textContent = secondAway ? "第二位回来" : "第二位暂离";
    layout(); // Color targets deliberately stay fixed when active voices change.
  });
  $("monochrome").addEventListener("change", (e) =>
    desktop.classList.toggle("monochrome", e.target.checked),
  );
  $("motion").checked = matchMedia("(prefers-reduced-motion: reduce)").matches;
  desktop.classList.toggle("reduced", reduced());
  $("motion").addEventListener("change", () => {
    desktop.classList.toggle("reduced", reduced());
    updateTargets(false);
  });
  window.addEventListener("resize", layout);
  window.voiceStudy = {
    get ready() {
      return Boolean(palette);
    },
    get state() {
      return {
        mode,
        scenario,
        known,
        declaredCount: declaredCount(),
        phase,
        transitioning: performance.now() < transitionAt + duration,
        neutralCover: palette?.neutralCover,
        rows: rows.map((row) => ({
          agents: row.agents,
          current: row.current,
          target: row.target,
          visible: !row.group.hidden,
        })),
        palette,
      };
    },
  };
  document.fonts.ready.then(loadCover);
  requestAnimationFrame(paint);
})();
