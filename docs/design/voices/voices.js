/* Synthetic comparison only. No player access, network or runtime dependency. */
(() => {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const desktop = $("desktop");
  const container = $("bubbles");
  const palette = [
    ["#30443b", "#41544a", "#c6dccb"],
    ["#35434e", "#45535e", "#c6d9e9"],
    ["#4d3937", "#5a4845", "#e4c7bf"],
    ["#494331", "#58523f", "#e0d2ac"],
    ["#3e3c4b", "#4e4c5a", "#d5cede"],
    ["#304748", "#405757", "#b8d9d7"],
  ];
  const shapes = [
    '<circle cx="3" cy="4" r="2.7"/>',
    '<path d="M.3 1h5.4v6H.3z"/>',
    '<path d="m3 .3 3 3.7-3 3.7L0 4z"/>',
    '<path d="M3 .5 6 7H0z"/>',
    '<path d="M0 1h6v2H0zm0 4h6v2H0z"/>',
    '<path d="M1 0h4v2h2v4H5v2H1V6h-2V2h2z" transform="translate(.5 0) scale(.75 1)"/>',
  ];
  const samples = [
    ["风从窗边经过", "The wind passes by the window"],
    ["你听见了吗", "Can you hear it?"],
    ["有些声音还在回响", "Some voices are still echoing"],
    ["沿着夜色继续走", "Keep walking through the night"],
    ["让灯火留在身旁", "Keep the lights beside you"],
    ["每个声音都有来处", "Every voice comes from somewhere"],
  ];
  let anchor = "bl";
  let mode = "identity";
  let scenario = "mixed";
  let rows = [];
  const svg = (agent) =>
    `<svg viewBox="0 0 6 8" aria-hidden="true">${shapes[agent]}</svg>`;
  const assignments = () => {
    if (scenario === "same") return [[0], [0], [0]];
    if (scenario === "mixed") return [[0], [1], [0]];
    if (scenario === "six") return [[0], [1], [2], [3], [4], [5]];
    if (scenario === "joint") return [[0], [0, 1], [1]];
    return [[], [], []];
  };
  function render() {
    container.replaceChildren();
    rows = assignments().map((agents, i) => {
      const group = document.createElement("div");
      group.className = "bubble-group";
      group.dataset.agents = agents.join(" ");
      group.dataset.parity = agents.length === 1 ? String(agents[0] % 2) : "0";
      const colors =
        agents.length === 1
          ? palette[agents[0]]
          : ["#31403d", "#3e514c", "#c6d9cc"];
      ["--voice-bg", "--translation-bg", "--voice-mark"].forEach((key, j) =>
        group.style.setProperty(key, colors[j]),
      );
      const bubble = document.createElement("div");
      bubble.className = "bubble";
      const marks = document.createElement("span");
      marks.className = "identity-marks";
      for (const agent of agents) {
        const mark = document.createElement("span");
        mark.style.color = palette[agent][2];
        mark.innerHTML = svg(agent);
        marks.append(mark);
      }
      const text = document.createElement("span");
      text.className = "lyric-text";
      text.textContent = samples[i][0];
      bubble.append(marks, text);
      const translation = document.createElement("div");
      translation.className = "translation";
      translation.textContent = samples[i][1];
      translation.hidden = scenario === "six";
      group.append(bubble, translation);
      group.setAttribute(
        "aria-label",
        `${agents.length ? agents.map((a) => `声部 ${a + 1}`).join("与") : "未标注声部"}：${samples[i][0]}`,
      );
      container.append(group);
      return { group, bubble, translation, agents };
    });
    const used = [...new Set(rows.flatMap((row) => row.agents))];
    $("legend").innerHTML = used.length
      ? used.map((a) => `<span>${svg(a)}声部 ${a + 1}</span>`).join("")
      : "无 agent 标注 · 保持中性";
    $("explanation").textContent = {
      same: "三句都属于同一位主唱：相同色调与圆点标识。相邻句之间用 4 px 间距维持归属感。",
      mixed:
        "第一句和第三句属于同一位主唱，第二句属于另一位：相同圆点跨句保留，另一位使用方形与冷色调，出场顺序不改变身份。",
      six: "六个声部有六种稳定标识，不再按奇偶重复两种近白色。形状提供单色条件下的区分；这份研究先验证前六个声部。",
      joint:
        "多人共同演唱一句时保留两个标识，不随意归给其中一位，也不把它画成伴唱。",
      unknown:
        "歌词未提供 agent 信息时，界面保持中性；不按交替行、左右位置、音色或同时出现的句数推测歌手。",
    }[scenario];
    layout();
  }
  function layout() {
    const right = anchor.endsWith("r");
    const bottom = anchor.startsWith("b");
    const width = Math.min(400, desktop.clientWidth - 134);
    const coverX = right ? desktop.clientWidth - 28 - 64 : 28;
    for (const row of rows) row.group.style.width = `${width}px`;
    desktop.dataset.anchor = anchor;
    desktop.dataset.mode = mode;
    const rootTranslation = rows[0]?.translation;
    const translationHeight =
      rootTranslation && !rootTranslation.hidden
        ? rootTranslation.getBoundingClientRect().height + 4
        : 0;
    const coverY = bottom
      ? desktop.clientHeight - 64 - Math.max(44, translationHeight + 28)
      : Math.max(100, translationHeight + 40);
    $("cover").style.transform = `translate(${coverX}px,${coverY}px)`;
    $("mode-caption").textContent =
      mode === "identity" ? "稳定声部标识" : "当前效果：相近的两种白色";
    let cursor;
    rows.forEach((row, i) => {
      row.group.style.width = `${width}px`;
      const h = row.group.getBoundingClientRect().height;
      const originalH = row.bubble.getBoundingClientRect().height;
      const trH = row.translation.hidden ? 0 : h - originalH;
      const x = right ? coverX - 14 - width : coverX + 64 + 14;
      const y =
        cursor === undefined
          ? bottom
            ? coverY + 64 - originalH
            : coverY - trH
          : bottom
            ? cursor - h
            : cursor;
      row.group.style.transform = `translate(${x}px,${y}px)`;
      const next = rows[i + 1];
      const same =
        row.agents.length > 0 &&
        next &&
        row.agents.join(" ") === next.agents.join(" ");
      const gap = mode === "identity" && same ? 4 : 10;
      cursor = bottom ? y - gap : y + h + gap;
    });
    for (const button of document.querySelectorAll("[data-anchor]"))
      if (button.tagName === "BUTTON")
        button.setAttribute(
          "aria-pressed",
          String(button.dataset.anchor === anchor),
        );
  }
  for (const button of document.querySelectorAll("button[data-mode]"))
    button.addEventListener("click", () => {
      mode = button.dataset.mode;
      for (const b of document.querySelectorAll("button[data-mode]"))
        b.setAttribute("aria-pressed", String(b === button));
      layout();
    });
  for (const button of document.querySelectorAll("button[data-scenario]"))
    button.addEventListener("click", () => {
      scenario = button.dataset.scenario;
      for (const b of document.querySelectorAll("button[data-scenario]"))
        b.setAttribute("aria-pressed", String(b === button));
      render();
    });
  for (const button of document.querySelectorAll("button[data-anchor]"))
    button.addEventListener("click", () => {
      anchor = button.dataset.anchor;
      layout();
    });
  $("monochrome").addEventListener("change", (e) =>
    desktop.classList.toggle("monochrome", e.target.checked),
  );
  $("motion").checked = matchMedia("(prefers-reduced-motion: reduce)").matches;
  desktop.classList.toggle("reduced", $("motion").checked);
  $("motion").addEventListener("change", (e) =>
    desktop.classList.toggle("reduced", e.target.checked),
  );
  window.addEventListener("resize", layout);
  document.fonts.ready.then(render);
})();
