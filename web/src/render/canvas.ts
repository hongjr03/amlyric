import { innerStrokeRadius } from './design';
import type { CardScene, LyricBlockScene, RenderAssets } from './types';

function roundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  const radius = Math.min(r, w * 0.5, h * 0.5);
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, radius);
}

function rgbaToCanvas(bytes: Uint8Array, width: number, height: number): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) return canvas;
  const imageData = new ImageData(new Uint8ClampedArray(bytes), width, height);
  ctx.putImageData(imageData, 0, 0);
  return canvas;
}

function rgbArrayCss([r, g, b]: [number, number, number], alpha: number): string {
  return `rgba(${Math.round(r * 255)}, ${Math.round(g * 255)}, ${Math.round(b * 255)}, ${alpha})`;
}

function paintOuterFrame(ctx: CanvasRenderingContext2D, scene: CardScene) {
  if (scene.style.outerFrame === 'soft-dark') {
    const bg = ctx.createLinearGradient(0, 0, scene.width, scene.height);
    bg.addColorStop(0, '#090c14');
    bg.addColorStop(1, '#121826');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, scene.width, scene.height);
  } else if (scene.style.outerFrame === 'cover-tint') {
    const c0 = scene.palette.tones[0] ?? [0.18, 0.22, 0.34];
    const c1 = scene.palette.tones[3] ?? c0;
    const bg = ctx.createLinearGradient(0, 0, scene.width, scene.height);
    bg.addColorStop(0, rgbArrayCss(c0, 1));
    bg.addColorStop(1, rgbArrayCss(c1, 1));
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, scene.width, scene.height);
  }
}

function drawCoverWithGlow(
  ctx: CanvasRenderingContext2D,
  scene: CardScene,
  assets: RenderAssets,
  glowCanvas: HTMLCanvasElement,
) {
  const { cover } = scene;
  ctx.drawImage(
    glowCanvas,
    cover.x - cover.glowPad,
    cover.y - cover.glowPad,
    cover.size + cover.glowPad * 2,
    cover.size + cover.glowPad * 2,
  );

  ctx.save();
  roundedRectPath(ctx, cover.x, cover.y, cover.size, cover.size, cover.r);
  ctx.clip();
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(assets.cover.image, cover.x, cover.y, cover.size, cover.size);
  ctx.restore();

  const coverRim = ctx.createLinearGradient(cover.x, cover.y, cover.x, cover.y + cover.size);
  coverRim.addColorStop(0, 'rgba(255, 255, 255, 0.22)');
  coverRim.addColorStop(1, 'rgba(255, 255, 255, 0.04)');
  ctx.strokeStyle = coverRim;
  ctx.lineWidth = 1;
  roundedRectPath(
    ctx,
    cover.x + 0.5,
    cover.y + 0.5,
    cover.size - 1,
    cover.size - 1,
    innerStrokeRadius(cover.r, 0.5),
  );
  ctx.stroke();
}

function drawFloatingBubble(
  ctx: CanvasRenderingContext2D,
  block: LyricBlockScene,
  scene: CardScene,
  auroraCanvas: HTMLCanvasElement,
) {
  ctx.save();
  roundedRectPath(ctx, block.x, block.y, block.w, block.h, block.r);
  ctx.clip();

  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';

  // Place the full 1200×1000-proportioned `auroraBounds` relative to the clipped bubble,
  // matching `bubble.wgsl`'s continuous low-frequency field and ClampToEdge behavior.
  const { auroraBounds } = scene;
  ctx.drawImage(
    auroraCanvas,
    auroraBounds.x,
    auroraBounds.y,
    auroraBounds.w,
    auroraBounds.h,
  );

  // Subtle cover-side ambient glow wave matching `bubble.wgsl`.
  if (scene.style.glow > 0.01) {
    const waveGrad =
      block.coverSide === 'left'
        ? ctx.createLinearGradient(block.x, block.y, block.x + block.w * 0.65, block.y)
        : ctx.createLinearGradient(block.x + block.w, block.y, block.x + block.w * 0.35, block.y);
    waveGrad.addColorStop(0, `rgba(255, 255, 255, ${(0.06 * scene.style.glow).toFixed(3)})`);
    waveGrad.addColorStop(1, 'rgba(255, 255, 255, 0)');
    ctx.fillStyle = waveGrad;
    ctx.fillRect(block.x, block.y, block.w, block.h);
  }

  if (block.tint) {
    ctx.fillStyle = rgbArrayCss(block.tint, 0.28);
    ctx.fillRect(block.x, block.y, block.w, block.h);
  }
  if (block.subordinate) {
    ctx.fillStyle = 'rgba(0, 0, 0, 0.14)';
    ctx.fillRect(block.x, block.y, block.w, block.h);
  }
  ctx.restore();

  // Exact 1px top-highlighted edge rim matching `bubble.wgsl` lines 283-284 (`mix(0.14, 0.03, y) + 0.08 * glow`).
  const topAlpha = (0.14 + 0.08 * scene.style.glow).toFixed(3);
  const bubbleRim = ctx.createLinearGradient(block.x, block.y, block.x, block.y + block.h);
  bubbleRim.addColorStop(0, `rgba(255, 255, 255, ${topAlpha})`);
  bubbleRim.addColorStop(1, 'rgba(255, 255, 255, 0.03)');
  ctx.strokeStyle = bubbleRim;
  ctx.lineWidth = 1;
  roundedRectPath(
    ctx,
    block.x + 0.5,
    block.y + 0.5,
    block.w - 1,
    block.h - 1,
    innerStrokeRadius(block.r, 0.5),
  );
  ctx.stroke();
}

export function renderSceneToCanvas(
  canvas: HTMLCanvasElement,
  scene: CardScene,
  assets: RenderAssets,
  scale: number,
) {
  canvas.width = Math.round(scene.width * scale);
  canvas.height = Math.round(scene.height * scale);
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  ctx.save();
  ctx.scale(scale, scale);
  ctx.clearRect(0, 0, scene.width, scene.height);

  const auroraCanvas = rgbaToCanvas(
    assets.auroraFieldBytes,
    assets.auroraCols,
    assets.auroraRows,
  );
  const glowCanvas = rgbaToCanvas(
    assets.coverGlowBytes,
    assets.coverGlowSide,
    assets.coverGlowSide,
  );

  paintOuterFrame(ctx, scene);

  ctx.textBaseline = 'alphabetic';

  if (!scene.card) {
    // Transparent floating desktop bubble mode (no outer rectangular box!)
    drawCoverWithGlow(ctx, scene, assets, glowCanvas);

    for (const block of scene.lyricBlocks) {
      drawFloatingBubble(ctx, block, scene, auroraCanvas);
      for (const line of block.lines) {
        ctx.font = `${line.fontWeight} ${line.fontSize}px ${scene.fontFamily}`;
        ctx.textAlign = line.align ?? 'left';
        ctx.fillStyle = line.color;
        ctx.fillText(line.text, line.x, line.y);
      }
    }

    if (scene.footerLine) {
      ctx.font = `500 ${scene.footerLine.fontSize}px ${scene.fontFamily}`;
      ctx.fillStyle = scene.footerLine.color;
      ctx.textAlign = scene.footerLine.align;
      ctx.fillText(scene.footerLine.text, scene.footerLine.x, scene.footerLine.y);
    }

    ctx.restore();
    return;
  }

  // Poster full-card mode
  const { card, cover } = scene;
  ctx.save();
  roundedRectPath(ctx, card.x, card.y, card.w, card.h, card.r);
  ctx.clip();

  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(auroraCanvas, card.x, card.y, card.w, card.h);

  const veil = ctx.createLinearGradient(card.x, card.y, card.x, card.y + card.h);
  veil.addColorStop(0, 'rgba(10, 12, 18, 0.14)');
  veil.addColorStop(1, 'rgba(8, 10, 16, 0.36)');
  ctx.fillStyle = veil;
  ctx.fillRect(card.x, card.y, card.w, card.h);

  if (scene.style.glow > 0.01) {
    const gx = cover.x + cover.size * 0.5;
    const gy = cover.y + cover.size * 0.5;
    const reach = Math.max(card.w, card.h) * (0.45 + 0.35 * scene.style.glow);
    const wave = ctx.createRadialGradient(gx, gy, 0, gx, gy, reach);
    const tone = scene.palette.tones[0] ?? [0.65, 0.72, 0.9];
    wave.addColorStop(0, rgbArrayCss(tone, 0.28 * scene.style.glow));
    wave.addColorStop(1, 'rgba(0, 0, 0, 0)');
    ctx.fillStyle = wave;
    ctx.fillRect(card.x, card.y, card.w, card.h);
  }

  drawCoverWithGlow(ctx, scene, assets, glowCanvas);

  if (scene.dividerY !== undefined) {
    ctx.fillStyle = 'rgba(255, 255, 255, 0.12)';
    ctx.fillRect(card.x + 36, scene.dividerY, card.w - 72, 1);
  }

  ctx.textAlign = 'left';
  for (const line of scene.metaLines) {
    ctx.font = `${line.fontWeight} ${line.fontSize}px ${scene.fontFamily}`;
    ctx.fillStyle = line.color;
    ctx.fillText(line.text, line.x, line.y);
  }

  for (const block of scene.lyricBlocks) {
    for (const line of block.lines) {
      ctx.font = `${line.fontWeight} ${line.fontSize}px ${scene.fontFamily}`;
      ctx.textAlign = line.align ?? 'left';
      ctx.fillStyle = line.color;
      ctx.fillText(line.text, line.x, line.y);
    }
  }

  if (scene.footerLine) {
    ctx.font = `500 ${scene.footerLine.fontSize}px ${scene.fontFamily}`;
    ctx.fillStyle = scene.footerLine.color;
    ctx.textAlign = scene.footerLine.align;
    ctx.fillText(scene.footerLine.text, scene.footerLine.x, scene.footerLine.y);
  }

  ctx.restore();

  const cardRim = ctx.createLinearGradient(card.x, card.y, card.x, card.y + card.h);
  cardRim.addColorStop(0, 'rgba(255, 255, 255, 0.24)');
  cardRim.addColorStop(1, 'rgba(255, 255, 255, 0.05)');
  ctx.strokeStyle = cardRim;
  ctx.lineWidth = 1;
  roundedRectPath(
    ctx,
    card.x + 0.5,
    card.y + 0.5,
    card.w - 1,
    card.h - 1,
    innerStrokeRadius(card.r, 0.5),
  );
  ctx.stroke();

  ctx.restore();
}

export async function renderSceneToPngBlob(
  scene: CardScene,
  assets: RenderAssets,
  scale: number,
): Promise<Blob> {
  const offscreen = document.createElement('canvas');
  renderSceneToCanvas(offscreen, scene, assets, scale);
  return new Promise((resolve, reject) => {
    offscreen.toBlob((blob) => {
      if (blob) resolve(blob);
      else reject(new Error('PNG 导出失败'));
    }, 'image/png');
  });
}
