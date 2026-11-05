/* Synthetic timing only. This prototype never contacts Apple Music or controls playback. */
(() => {
  "use strict";
  const duration = 15;
  const lines = [
    {
      id: "first",
      begin: 0.7,
      end: 7.6,
      text: "风从窗边经过",
      translation: "The wind passes by the window",
      agent: "main",
    },
    {
      id: "echo",
      begin: 3,
      end: 6.7,
      text: "慢一点，慢一点",
      role: "backing",
      parent: "first",
      agent: "main",
    },
    {
      id: "second",
      begin: 4.3,
      end: 8.5,
      text: "你听见了吗",
      translation: "Can you hear it?",
      agent: "alternate",
    },
    {
      id: "third",
      begin: 5.2,
      end: 9,
      text: "有些声音还在回响",
      translation: "Some voices are still echoing",
      agent: "main",
    },
    {
      id: "last-echo",
      begin: 7.7,
      end: 10.1,
      text: "还在回响",
      role: "backing",
      parent: "third",
      agent: "main",
    },
    {
      id: "long",
      begin: 10.6,
      end: 13.8,
      text: "沿着没有名字的街道，把远处的灯光带回身旁",
      translation: "Along an unnamed street, bring the distant light back home",
      agent: "main",
    },
  ];
  const events = [
    [0, "等待开唱"],
    [0.7, "主唱与翻译一起出现"],
    [3, "伴唱加入，主唱平滑让位"],
    [4.3, "第二位主唱加入"],
    [5.2, "三句主唱与伴唱同时在场"],
    [6.7, "伴唱结束，空位平滑收拢"],
    [7.6, "第一句主唱结束即退场"],
    [7.7, "新的伴唱独立进入"],
    [8.5, "第二句主唱结束"],
    [9, "主唱结束，伴唱继续"],
    [10.1, "全部结束，只留下封面"],
    [10.6, "长句自然换行，字号保持"],
    [13.8, "唱完即退出，不留历史"],
  ];
  const $ = (id) => document.getElementById(id);
  const desktop = $("desktop");
  const container = $("bubbles");
  const cover = $("cover");
  const controls = {
    play: $("play"),
    seek: $("seek"),
    time: $("time"),
    translations: $("translations"),
    motion: $("motion"),
    speed: $("speed"),
  };
  const nodes = new Map();
  let anchor = "bl";
  let anchorPosition = { x: 0, y: 0 };
  let coverSize = 64;
  let targetCoverSize = 64;
  let time = 1.5;
  let playing = false;
  let lastFrame = performance.now();
  let dragging = null;
  let wasPlayingBeforeSeek = false;
  let reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  controls.motion.checked = reduced;
  const fade = 0.18;
  const clamp = (x, a, b) => Math.max(a, Math.min(b, x));
  const ease = (x) => {
    x = clamp(x, 0, 1);
    return x * x * (3 - 2 * x);
  };
  const isRight = () => anchor.endsWith("r");
  const isBottom = () => anchor.startsWith("b");
  const laneWidth = () => Math.min(400, desktop.clientWidth - 118);
  const format = (n) =>
    `${String(Math.floor(n / 60)).padStart(2, "0")}:${(n % 60).toFixed(2).padStart(5, "0")}`;

  function syncPlay() {
    $("play-label").textContent = playing ? "暂停" : "播放";
    controls.play.setAttribute("aria-label", playing ? "暂停演示" : "播放演示");
    $("play-icon").setAttribute(
      "d",
      playing ? "M6 5h4v14H6zM14 5h4v14h-4z" : "m8 5 11 7-11 7z",
    );
  }
  function setPlay(value) {
    playing = value;
    lastFrame = performance.now();
    syncPlay();
  }
  function presetPosition() {
    const padX = 28;
    anchorPosition = {
      x: isRight() ? desktop.clientWidth - padX - 64 : padX,
      y: isBottom() ? desktop.clientHeight - 100 - 64 : 100,
    };
  }
  function updateAnchorLabel() {
    desktop.dataset.anchor = anchor;
    $("direction-caption").textContent =
      `封面底边为基准 · ${isRight() ? "右" : "左"}对齐 · 向${isBottom() ? "上" : "下"}生长`;
    document
      .querySelectorAll("[data-anchor]")
      .forEach((b) =>
        b.setAttribute("aria-pressed", String(b.dataset.anchor === anchor)),
      );
  }
  function setAnchor(value, preservePosition = false) {
    anchor = value;
    if (!preservePosition) presetPosition();
    updateAnchorLabel();
    // Anchor changes are deliberate relocation, not a lyric lifecycle transition.
    layout(!preservePosition);
  }
  function createNode(line) {
    const group = document.createElement("div");
    group.className = "bubble-group";
    group.dataset.id = line.id;
    group.dataset.role = line.role || "lead";
    group.dataset.agent = line.agent;
    const bubble = document.createElement("div");
    bubble.className = "bubble";
    const words = Array.from(line.text).map((character) => {
      const span = document.createElement("span");
      span.className = "word singing";
      span.textContent = character;
      bubble.append(span);
      return span;
    });
    group.append(bubble);
    const translation = document.createElement("div");
    translation.className = "translation";
    translation.textContent = line.translation || "";
    group.append(translation);
    container.append(group);
    const node = {
      line,
      group,
      bubble,
      translation,
      words,
      x: 0,
      y: 0,
      tx: 0,
      ty: 0,
      width: 0,
      height: 0,
      opacity: 0,
      initialized: false,
    };
    nodes.set(line.id, node);
    return node;
  }
  function visibleLines() {
    return lines.filter(
      (line) => time >= line.begin && time < line.end + (reduced ? 0 : fade),
    );
  }
  function order(linesInView) {
    const leads = linesInView
      .filter((l) => l.role !== "backing")
      .sort((a, b) => b.begin - a.begin);
    const result = [];
    const used = new Set();
    for (const lead of leads) {
      result.push(lead);
      used.add(lead.id);
      for (const backing of linesInView.filter((l) => l.parent === lead.id)) {
        result.push(backing);
        used.add(backing.id);
      }
    }
    for (const line of linesInView) if (!used.has(line.id)) result.push(line);
    return result;
  }
  function layout(snap = false) {
    const active = visibleLines();
    const ids = new Set(active.map((l) => l.id));
    for (const [id, node] of nodes)
      if (!ids.has(id)) {
        node.group.remove();
        nodes.delete(id);
      }
    let width = laneWidth();
    const ordered = order(active);
    const primary = ordered.find((line) => line.role !== "backing");
    const coverGap = 14;
    targetCoverSize = 64;
    // Reserve the square cover's actual width when a wrapped primary grows.
    for (let pass = 0; pass < 4; pass++) {
      if (primary) {
        const node = nodes.get(primary.id) || createNode(primary);
        node.group.style.width = `${measureWidth(primary, width)}px`;
        targetCoverSize = node.bubble.offsetHeight;
      }
      const outerLeft = isRight()
        ? anchorPosition.x + 64 - targetCoverSize
        : anchorPosition.x;
      const available = isRight()
        ? outerLeft - coverGap - 14
        : desktop.clientWidth - outerLeft - targetCoverSize - coverGap - 14;
      const nextWidth = Math.min(width, Math.max(120, available));
      if (nextWidth === width) break;
      width = nextWidth;
    }
    if (primary) {
      const node = nodes.get(primary.id);
      node.group.style.width = `${measureWidth(primary, width)}px`;
      targetCoverSize = node.bubble.offsetHeight;
    }
    if (snap || reduced) coverSize = targetCoverSize;
    const coverLeft = isRight()
      ? anchorPosition.x + 64 - targetCoverSize
      : anchorPosition.x;
    let cursor = null;
    const baseX = isRight()
      ? coverLeft - coverGap - width
      : coverLeft + targetCoverSize + coverGap;
    const baseline = anchorPosition.y + 64;
    for (const [index, line] of ordered.entries()) {
      const node = nodes.get(line.id) || createNode(line);
      const maxWidth = width;
      const fixedWidth = Math.min(maxWidth, measureWidth(line, maxWidth));
      node.group.style.width = `${fixedWidth}px`;
      node.translation.hidden =
        !controls.translations.checked || !line.translation;
      // Text dimensions are fixed for a line until an explicit viewport/translation setting change.
      node.width = fixedWidth;
      node.height = node.group.offsetHeight;
      const exiting = time >= line.end;
      const leave = exiting
        ? reduced
          ? 1
          : ease((time - line.end) / fade)
        : 0;
      node.opacity = exiting
        ? 1 - leave
        : reduced
          ? 1
          : ease((time - line.begin) / 0.24);
      node.tx = baseX + (isRight() ? width - node.width : 0);
      // Anchor the original bubble, not the original-plus-translation group.
      // Translation always extends below the cover's bottom reference line.
      node.ty =
        cursor === null
          ? baseline - node.bubble.offsetHeight
          : isBottom()
            ? cursor - node.height
            : cursor;
      const slotY = node.ty;
      node.ty += (isBottom() ? -1 : 1) * leave * 9;
      if (!node.initialized || snap || reduced) {
        node.x =
          node.tx +
          (!node.initialized && !snap && !reduced ? (isRight() ? 14 : -14) : 0);
        node.y = node.ty;
        node.initialized = true;
      }
      // Let the outgoing shape finish fading before releasing its slot. This
      // keeps a still-visible main vocal from being crossed by its backing.
      const next = ordered[index + 1];
      const related =
        next &&
        (next.parent === line.id ||
          line.parent === next.id ||
          (line.parent && line.parent === next.parent));
      const gap = related ? 4 : 10;
      cursor = isBottom() ? slotY - gap : slotY + node.height + gap;
    }
    paintCover();
  }
  function paintCover() {
    const x = isRight() ? anchorPosition.x + 64 - coverSize : anchorPosition.x;
    const y = anchorPosition.y + 64 - coverSize;
    cover.style.borderRadius = `${(14 * 64) / coverSize}px`;
    cover.style.transform = `translate(${x}px, ${y}px) scale(${coverSize / 64})`;
  }
  const measured = new Map();
  function measureWidth(line, maxWidth) {
    const key = `${line.id}/${maxWidth}/${controls.translations.checked}`;
    if (measured.has(key)) return measured.get(key);
    // Measure once using the exact presentation fonts, then keep the shape stable.
    const node = nodes.get(line.id);
    node.group.style.width = `${maxWidth}px`;
    node.translation.hidden =
      !controls.translations.checked || !line.translation;
    const originalWidth = node.bubble.getBoundingClientRect().width;
    const translationWidth = node.translation.hidden
      ? 0
      : node.translation.getBoundingClientRect().width;
    const width = Math.ceil(
      Math.min(maxWidth, Math.max(originalWidth, translationWidth)),
    );
    measured.set(key, width);
    return width;
  }
  let lastEvent = "";
  function paint(dt) {
    layout(false);
    const response = reduced ? 1 : 1 - Math.exp(-dt * 20);
    coverSize += (targetCoverSize - coverSize) * response;
    paintCover();
    for (const node of nodes.values()) {
      node.x += (node.tx - node.x) * response;
      node.y += (node.ty - node.y) * response;
      node.group.style.transform = `translate(${node.x.toFixed(3)}px,${node.y.toFixed(3)}px)`;
      node.group.style.opacity = String(node.opacity);
      node.group.style.visibility = node.opacity < 0.001 ? "hidden" : "visible";
      const fraction = clamp(
        (time - node.line.begin) / (node.line.end - node.line.begin),
        0,
        1,
      );
      for (let i = 0; i < node.words.length; i++)
        node.words[i].style.setProperty(
          "--fill",
          `${clamp(fraction * node.words.length - i, 0, 1) * 100}%`,
        );
      if (!reduced) {
        node.bubble.style.setProperty(
          "--mesh-x",
          `${Math.sin(time * 0.38) * 12}px`,
        );
        node.bubble.style.setProperty(
          "--mesh-y",
          `${Math.cos(time * 0.31) * 12}px`,
        );
      }
    }
    controls.seek.value = String(time);
    controls.seek.setAttribute("aria-valuetext", `${time.toFixed(2)} 秒`);
    controls.time.textContent = `${format(time)} / 00:15.00`;
    const event = [...events].reverse().find(([at]) => at <= time)[1];
    if (event !== lastEvent) {
      $("event-caption").textContent = event;
      lastEvent = event;
    }
    let latest = -1;
    document.querySelectorAll("[data-time]").forEach((b, i) => {
      if (Number(b.dataset.time) <= time) latest = i;
    });
    document
      .querySelectorAll("[data-time]")
      .forEach((b, i) => b.setAttribute("aria-current", String(i === latest)));
  }
  function seek(value) {
    time = clamp(value, 0, duration);
    layout(true);
    paint(1);
  }
  function frame(now) {
    const dt = Math.min((now - lastFrame) / 1000, 0.05);
    lastFrame = now;
    if (playing && !document.hidden) {
      time = Math.min(duration, time + dt * Number(controls.speed.value));
      if (time >= duration) setPlay(false);
    }
    paint(dt);
    requestAnimationFrame(frame);
  }
  controls.play.addEventListener("click", () => {
    if (time >= duration) seek(0);
    setPlay(!playing);
  });
  $("restart").addEventListener("click", () => {
    seek(0);
    setPlay(true);
  });
  controls.seek.addEventListener("pointerdown", () => {
    wasPlayingBeforeSeek = playing;
    setPlay(false);
  });
  controls.seek.addEventListener("input", (e) => seek(Number(e.target.value)));
  controls.seek.addEventListener("change", () => {
    if (wasPlayingBeforeSeek) setPlay(true);
    wasPlayingBeforeSeek = false;
  });
  controls.translations.addEventListener("change", () => {
    measured.clear();
    layout(false);
  });
  controls.motion.addEventListener("change", () => {
    reduced = controls.motion.checked;
    layout(true);
  });
  document
    .querySelectorAll("button[data-anchor]")
    .forEach((b) =>
      b.addEventListener("click", () => setAnchor(b.dataset.anchor)),
    );
  document.querySelectorAll("[data-time]").forEach((b) =>
    b.addEventListener("click", () => {
      setPlay(false);
      seek(Number(b.dataset.time));
    }),
  );
  function startDrag(e) {
    if (e.button !== 0 || !e.target.closest(".cover,.bubble,.translation"))
      return;
    dragging = {
      id: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      start: { ...anchorPosition },
    };
    desktop.setPointerCapture(e.pointerId);
    e.preventDefault();
  }
  desktop.addEventListener("pointerdown", startDrag);
  desktop.addEventListener("pointermove", (e) => {
    if (!dragging || e.pointerId !== dragging.id) return;
    const width = laneWidth();
    const minX = isRight() ? width + 26 : 12;
    const maxX = isRight()
      ? desktop.clientWidth - 76
      : desktop.clientWidth - width - 96;
    anchorPosition.x = clamp(
      dragging.start.x + e.clientX - dragging.x,
      Math.min(minX, maxX),
      maxX,
    );
    anchorPosition.y = clamp(
      dragging.start.y + e.clientY - dragging.y,
      54,
      desktop.clientHeight - 106,
    );
    layout(true);
  });
  function finishDrag(e) {
    if (!dragging || e.pointerId !== dragging.id) return;
    dragging = null;
    if (desktop.hasPointerCapture(e.pointerId))
      desktop.releasePointerCapture(e.pointerId);
    const next = `${anchorPosition.y + 32 > desktop.clientHeight / 2 ? "b" : "t"}${anchorPosition.x + 32 > desktop.clientWidth / 2 ? "r" : "l"}`;
    setAnchor(next, true);
  }
  desktop.addEventListener("pointerup", finishDrag);
  desktop.addEventListener("pointercancel", finishDrag);
  cover.addEventListener("keydown", (e) => {
    const movement = {
      ArrowLeft: [-10, 0],
      ArrowRight: [10, 0],
      ArrowUp: [0, -10],
      ArrowDown: [0, 10],
    }[e.key];
    if (!movement) return;
    e.preventDefault();
    anchorPosition.x = clamp(
      anchorPosition.x + movement[0],
      12,
      desktop.clientWidth - 76,
    );
    anchorPosition.y = clamp(
      anchorPosition.y + movement[1],
      54,
      desktop.clientHeight - 106,
    );
    setAnchor(
      `${anchorPosition.y + 32 > desktop.clientHeight / 2 ? "b" : "t"}${anchorPosition.x + 32 > desktop.clientWidth / 2 ? "r" : "l"}`,
      true,
    );
  });
  new ResizeObserver(() => {
    measured.clear();
    presetPosition();
    layout(true);
  }).observe(desktop);
  document.addEventListener("visibilitychange", () => {
    lastFrame = performance.now();
  });
  document.fonts.ready.then(() => {
    measured.clear();
    presetPosition();
    layout(true);
  });
  presetPosition();
  updateAnchorLabel();
  syncPlay();
  requestAnimationFrame(frame);
  // Read-only observations for browser checks and review; no playback integration.
  window.bubbleStudy = {
    seek,
    get time() {
      return time;
    },
    get playing() {
      return playing;
    },
    get anchor() {
      return anchor;
    },
    get lines() {
      return structuredClone(lines);
    },
  };
})();
