import { innerStrokeRadius } from './design';
import type { CardScene, RenderAssets } from './types';

function escapeXml(value: string): string {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&apos;');
}

function rgbaBytesToPngDataUrl(bytes: Uint8Array, width: number, height: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';
  ctx.putImageData(new ImageData(new Uint8ClampedArray(bytes), width, height), 0, 0);
  return canvas.toDataURL('image/png');
}

function rgbCss([r, g, b]: [number, number, number]): string {
  return `rgb(${Math.round(r * 255)}, ${Math.round(g * 255)}, ${Math.round(b * 255)})`;
}

export function buildSceneSvg(scene: CardScene, assets: RenderAssets): string {
  const { width, height, card, auroraBounds, cover } = scene;
  const coverHref = escapeXml(assets.cover.dataUrl);
  const glowHref = escapeXml(
    rgbaBytesToPngDataUrl(assets.coverGlowBytes, assets.coverGlowSide, assets.coverGlowSide),
  );
  const auroraHref =
    scene.style.svgBgMode === 'aurora-embed'
      ? escapeXml(
          rgbaBytesToPngDataUrl(assets.auroraFieldBytes, assets.auroraCols, assets.auroraRows),
        )
      : '';

  const tones = scene.palette.tones;
  const t0 = rgbCss(tones[0] ?? [0.16, 0.2, 0.34]);
  const t1 = rgbCss(tones[2] ?? [0.22, 0.18, 0.32]);
  const t2 = rgbCss(tones[5] ?? [0.12, 0.16, 0.24]);
  const t3 = rgbCss(tones[7] ?? [0.1, 0.12, 0.18]);
  const glowStopAlpha = (0.06 * scene.style.glow).toFixed(3);
  const rimTopAlpha = (0.14 + 0.08 * scene.style.glow).toFixed(3);

  const defs: string[] = [
    `<clipPath id="coverClip"><rect x="${cover.x}" y="${cover.y}" width="${cover.size}" height="${cover.size}" rx="${cover.r}" ry="${cover.r}"/></clipPath>`,
    `<linearGradient id="coverRim" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ffffff" stop-opacity="0.10"/><stop offset="100%" stop-color="#ffffff" stop-opacity="0.03"/></linearGradient>`,
    `<linearGradient id="bubbleRim" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ffffff" stop-opacity="${rimTopAlpha}"/><stop offset="100%" stop-color="#ffffff" stop-opacity="0.03"/></linearGradient>`,
    `<linearGradient id="waveLeft" x1="0" y1="0" x2="0.65" y2="0"><stop offset="0%" stop-color="#ffffff" stop-opacity="${glowStopAlpha}"/><stop offset="100%" stop-color="#ffffff" stop-opacity="0"/></linearGradient>`,
    `<linearGradient id="waveRight" x1="1" y1="0" x2="0.35" y2="0"><stop offset="0%" stop-color="#ffffff" stop-opacity="${glowStopAlpha}"/><stop offset="100%" stop-color="#ffffff" stop-opacity="0"/></linearGradient>`,
    `<linearGradient id="cardVeil" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#0a0c12" stop-opacity="0.14"/><stop offset="100%" stop-color="#080a10" stop-opacity="0.36"/></linearGradient>`,
    `<linearGradient id="frameDark" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#090c14"/><stop offset="100%" stop-color="#121826"/></linearGradient>`,
    `<linearGradient id="frameTint" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${t0}"/><stop offset="100%" stop-color="${t2}"/></linearGradient>`,
  ];

  if (card) {
    defs.push(
      `<clipPath id="cardClip"><rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" rx="${card.r}" ry="${card.r}"/></clipPath>`,
    );
  }

  if (scene.style.svgBgMode === 'vector-mesh') {
    defs.push(
      `<radialGradient id="meshA" cx="25%" cy="22%" r="72%"><stop offset="0%" stop-color="${t0}" stop-opacity="0.95"/><stop offset="100%" stop-color="${t0}" stop-opacity="0"/></radialGradient>`,
      `<radialGradient id="meshB" cx="82%" cy="32%" r="68%"><stop offset="0%" stop-color="${t1}" stop-opacity="0.88"/><stop offset="100%" stop-color="${t1}" stop-opacity="0"/></radialGradient>`,
      `<radialGradient id="meshC" cx="42%" cy="84%" r="74%"><stop offset="0%" stop-color="${t2}" stop-opacity="0.9"/><stop offset="100%" stop-color="${t2}" stop-opacity="0"/></radialGradient>`,
      `<filter id="meshBlur" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="32"/></filter>`,
    );
  }

  const bubbleDefs: string[] = [];
  const bubbleEls: string[] = [];

  scene.lyricBlocks.forEach((block, index) => {
    if (block.drawBubble) {
      const clipId = `bubbleClip${index}`;
      bubbleDefs.push(
        `<clipPath id="${clipId}"><rect x="${block.x}" y="${block.y}" width="${block.w}" height="${block.h}" rx="${block.r}" ry="${block.r}"/></clipPath>`,
      );
      const fillBg = auroraHref
        ? `<image href="${auroraHref}" x="${auroraBounds.x}" y="${auroraBounds.y}" width="${auroraBounds.w}" height="${auroraBounds.h}" preserveAspectRatio="none"/>`
        : `<g filter="url(#meshBlur)"><rect x="${auroraBounds.x}" y="${auroraBounds.y}" width="${auroraBounds.w}" height="${auroraBounds.h}" fill="${t3}"/><rect x="${auroraBounds.x}" y="${auroraBounds.y}" width="${auroraBounds.w}" height="${auroraBounds.h}" fill="url(#meshA)"/><rect x="${auroraBounds.x}" y="${auroraBounds.y}" width="${auroraBounds.w}" height="${auroraBounds.h}" fill="url(#meshB)"/><rect x="${auroraBounds.x}" y="${auroraBounds.y}" width="${auroraBounds.w}" height="${auroraBounds.h}" fill="url(#meshC)"/></g>`;

      const waveGradId = block.coverSide === 'left' ? 'waveLeft' : 'waveRight';
      const waveEl = `<rect x="${block.x}" y="${block.y}" width="${block.w}" height="${block.h}" fill="url(#${waveGradId})"/>`;
      const tintEl = block.tint
        ? `<rect x="${block.x}" y="${block.y}" width="${block.w}" height="${block.h}" fill="${rgbCss(block.tint)}" fill-opacity="0.28"/>`
        : '';
      const subEl = block.subordinate
        ? `<rect x="${block.x}" y="${block.y}" width="${block.w}" height="${block.h}" fill="#000000" fill-opacity="0.14"/>`
        : '';

      const rimR = innerStrokeRadius(block.r, 0.5);
      bubbleEls.push(
        `<g clip-path="url(#${clipId})">${fillBg}${waveEl}${tintEl}${subEl}</g>`,
        `<rect x="${block.x + 0.5}" y="${block.y + 0.5}" width="${block.w - 1}" height="${block.h - 1}" rx="${rimR}" ry="${rimR}" fill="none" stroke="url(#bubbleRim)" stroke-width="1"/>`,
      );
    }

    for (const line of block.lines) {
      const anchor = line.align === 'right' ? ' text-anchor="end"' : '';
      bubbleEls.push(
        `<text x="${line.x}" y="${line.y}" font-size="${line.fontSize}" font-weight="${line.fontWeight}"${anchor} fill="${escapeXml(line.color)}">${escapeXml(line.text)}</text>`,
      );
    }
  });

  const outerRect =
    scene.style.outerFrame === 'soft-dark'
      ? `<rect width="${width}" height="${height}" fill="url(#frameDark)"/>`
      : scene.style.outerFrame === 'cover-tint'
        ? `<rect width="${width}" height="${height}" fill="url(#frameTint)"/>`
        : '';

  const coverRimR = innerStrokeRadius(cover.r, 0.5);
  const coverBlock = [
    `<image href="${glowHref}" x="${cover.x - cover.glowPad}" y="${cover.y - cover.glowPad}" width="${cover.size + cover.glowPad * 2}" height="${cover.size + cover.glowPad * 2}" preserveAspectRatio="none"/>`,
    `<image href="${coverHref}" x="${cover.x}" y="${cover.y}" width="${cover.size}" height="${cover.size}" clip-path="url(#coverClip)" preserveAspectRatio="xMidYMid slice"/>`,
    `<rect x="${cover.x + 0.5}" y="${cover.y + 0.5}" width="${cover.size - 1}" height="${cover.size - 1}" rx="${coverRimR}" ry="${coverRimR}" fill="none" stroke="url(#coverRim)" stroke-width="1"/>`,
  ].join('');

  const footerEl = scene.footerLine
    ? `<text x="${scene.footerLine.x}" y="${scene.footerLine.y}" font-size="${scene.footerLine.fontSize}" font-weight="500" text-anchor="${scene.footerLine.align === 'right' ? 'end' : 'start'}" fill="${escapeXml(scene.footerLine.color)}">${escapeXml(scene.footerLine.text)}</text>`
    : '';

  if (!card) {
    return [
      `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">`,
      `<defs>${defs.join('')}${bubbleDefs.join('')}</defs>`,
      outerRect,
      `<g font-family="${escapeXml(scene.fontFamily)}">`,
      coverBlock,
      bubbleEls.join(''),
      footerEl,
      `</g>`,
      `</svg>`,
    ]
      .filter(Boolean)
      .join('\n');
  }

  const cardBackground =
    scene.style.svgBgMode === 'aurora-embed'
      ? `<image href="${auroraHref}" x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" preserveAspectRatio="none"/>`
      : `<g filter="url(#meshBlur)"><rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" fill="${t3}"/><rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" fill="url(#meshA)"/><rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" fill="url(#meshB)"/><rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" fill="url(#meshC)"/></g>`;

  const metaEls = scene.metaLines.map(
    (line) =>
      `<text x="${line.x}" y="${line.y}" font-size="${line.fontSize}" font-weight="${line.fontWeight}" fill="${escapeXml(line.color)}">${escapeXml(line.text)}</text>`,
  );

  const dividerEl =
    scene.dividerY !== undefined
      ? `<rect x="${card.x + 36}" y="${scene.dividerY}" width="${card.w - 72}" height="1" fill="#ffffff" fill-opacity="0.12"/>`
      : '';

  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">`,
    `<defs>${defs.join('')}${bubbleDefs.join('')}</defs>`,
    outerRect,
    `<g clip-path="url(#cardClip)" font-family="${escapeXml(scene.fontFamily)}">`,
    cardBackground,
    `<rect x="${card.x}" y="${card.y}" width="${card.w}" height="${card.h}" fill="url(#cardVeil)"/>`,
    coverBlock,
    dividerEl,
    metaEls.join(''),
    bubbleEls.join(''),
    footerEl,
    `</g>`,
    `<rect x="${card.x + 0.5}" y="${card.y + 0.5}" width="${card.w - 1}" height="${card.h - 1}" rx="${innerStrokeRadius(card.r, 0.5)}" ry="${innerStrokeRadius(card.r, 0.5)}" fill="none" stroke="url(#coverRim)" stroke-width="1"/>`,
    `</svg>`,
  ]
    .filter(Boolean)
    .join('\n');
}
