import type { LyricLineItem } from '../providers/types';
import { artworkRadius, DESIGN_TOKENS, surfaceRadius } from './design';
import type {
  CardScene,
  LayoutInput,
  LyricBlockScene,
  PositionedTextLine,
} from './types';

export const CARD_FONT_FAMILY =
  '"IBM Plex Sans", "IBM Plex Sans SC", "IBM Plex Sans TC", "SF Pro Display", "SF Pro Text", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif';

let measureCtx: CanvasRenderingContext2D | null = null;

function getMeasureContext(): CanvasRenderingContext2D {
  if (!measureCtx) {
    const canvas = document.createElement('canvas');
    measureCtx = canvas.getContext('2d');
  }
  if (!measureCtx) {
    throw new Error('Canvas 2D measurement context unavailable');
  }
  return measureCtx;
}

function measureWrappedBlock(
  text: string,
  maxWidth: number,
  fontSize: number,
  fontWeight: number,
): { lines: string[]; maxLineWidth: number } {
  const clean = text.trim();
  if (!clean) return { lines: [], maxLineWidth: 0 };
  const ctx = getMeasureContext();
  ctx.font = `${fontWeight} ${fontSize}px ${CARD_FONT_FAMILY}`;

  const tokens = clean.match(/(\s+|[^\s\u3000-\u9fff\uac00-\ud7af]+|.)/gu) ?? [clean];
  const lines: string[] = [];
  let current = '';

  for (const token of tokens) {
    const candidate = current ? `${current}${token}` : token.trimStart();
    if (ctx.measureText(candidate).width <= maxWidth) {
      current = candidate;
      continue;
    }
    if (current.trim()) {
      lines.push(current.trimEnd());
      current = token.trimStart();
      if (ctx.measureText(current).width <= maxWidth) {
        continue;
      }
    }
    let piece = '';
    for (const ch of Array.from(token.trimStart())) {
      if (piece && ctx.measureText(piece + ch).width > maxWidth) {
        lines.push(piece);
        piece = ch;
      } else {
        piece += ch;
      }
    }
    current = piece;
  }

  if (current.trim()) {
    lines.push(current.trimEnd());
  }

  const finalLines = lines.length > 0 ? lines : [clean];
  let maxLineWidth = 0;
  for (const l of finalLines) {
    maxLineWidth = Math.max(maxLineWidth, ctx.measureText(l).width);
  }
  return { lines: finalLines, maxLineWidth: Math.ceil(maxLineWidth) };
}

function resolveTint(
  line: LyricLineItem,
  voiceToneMap: Record<string, [number, number, number]>,
): [number, number, number] | undefined {
  if (!line.agents.length) return undefined;
  let sumR = 0;
  let sumG = 0;
  let sumB = 0;
  let count = 0;
  for (const agent of line.agents) {
    const tone = voiceToneMap[agent];
    if (tone) {
      sumR += tone[0];
      sumG += tone[1];
      sumB += tone[2];
      count += 1;
    }
  }
  if (count === 0) return undefined;
  return [sumR / count, sumG / count, sumB / count];
}

function leadTextColor(tint?: [number, number, number]): string {
  const t = tint ?? [1.0, 1.0, 1.0];
  const r = Math.round((0.98 * 0.85 + t[0] * 0.15) * 255);
  const g = Math.round((0.98 * 0.85 + t[1] * 0.15) * 255);
  const b = Math.round((0.98 * 0.85 + t[2] * 0.15) * 255);
  return `rgb(${r}, ${g}, ${b})`;
}

const TRANSLATION_TEXT_COLOR = 'rgb(184, 191, 199)'; // [0.72, 0.75, 0.78]
const TITLE_META_COLOR = 'rgb(225, 230, 238)'; // [0.88, 0.90, 0.93]
const SUB_META_COLOR = 'rgb(194, 201, 209)'; // [0.76, 0.79, 0.82]

function centeredBaselines(
  blockY: number,
  blockH: number,
  lines: string[],
  fontSize: number,
): number[] {
  const lineHeight = fontSize * 1.4;
  const topY = blockY + (blockH - lines.length * lineHeight) * 0.5;
  return lines.map((_, idx) => topY + (idx + 0.5) * lineHeight + fontSize * 0.35);
}

function activeLinesOrPlaceholder(
  lines: LyricLineItem[],
  showTranslation: boolean,
): LyricLineItem[] {
  const active = lines.filter((l) => l.selected && l.text.trim().length > 0);
  if (active.length > 0) return active;
  return [
    {
      id: 'placeholder',
      text: '请在左侧勾选或粘贴想导出的歌词',
      translation: showTranslation ? 'Select or paste lyric lines on the left' : '',
      agents: [],
      selected: true,
    },
  ];
}

function computeFloatingBubblesScene(input: LayoutInput): CardScene {
  const { meta, lines, palette, voiceToneMap, style } = input;
  const fs = style.fontScale;

  // Shared tokens mirrored from `crates/core/src/design.rs`
  const COVER = DESIGN_TOKENS.coverSize * fs;
  const HORIZONTAL = DESIGN_TOKENS.padX * fs;
  const VERTICAL = DESIGN_TOKENS.padY * fs;
  const RELATED_GAP = DESIGN_TOKENS.relatedGap * fs;
  const GROUP_GAP = DESIGN_TOKENS.groupGap * fs;
  const GLOW_PAD = Math.ceil(COVER * (DESIGN_TOKENS.coverGlowPad / DESIGN_TOKENS.coverSize));
  const radiusRatio = style.radius / DESIGN_TOKENS.coverRadius;
  const bubbleRadius = (w: number, h: number) =>
    Math.min(surfaceRadius(w, h, fs) * radiusRatio, Math.min(w, h) * 0.5);
  const coverR = Math.min(artworkRadius(COVER) * radiusRatio, COVER * 0.5);
  const maxWidth = style.bubbleMaxWidth * fs;
  const maxTextW = Math.max(120, maxWidth - HORIZONTAL * 2);

  const leadSize = DESIGN_TOKENS.typeLead * fs;
  const leadLineH = leadSize * DESIGN_TOKENS.lineHeightRatio;
  const transSize = DESIGN_TOKENS.typeTranslation * fs;
  const transLineH = transSize * DESIGN_TOKENS.lineHeightRatio;

  const chosen = activeLinesOrPlaceholder(lines, style.showTranslation);

  interface DraftLyric {
    w: number;
    h: number;
    r: number;
    y: number;
    subordinate: boolean;
    tint?: [number, number, number];
    lines: string[];
    fontSize: number;
    fontWeight: number;
    color: string;
    extraTrans?: string[];
  }

  const orderedChosen = style.coverAlign === 'top' ? [...chosen].reverse() : chosen;
  const translationAboveLead = style.coverAlign === 'top';

  const lyricDrafts: DraftLyric[] = [];
  let cursorY = 0;
  let firstLeadTop = 0;
  let hasFirstLeadTop = false;
  let lastLeadBottom = COVER;

  orderedChosen.forEach((item, idx) => {
    const mainWrapped = measureWrappedBlock(item.text, maxTextW, leadSize, 600);
    const transWrapped =
      style.showTranslation && item.translation.trim()
        ? measureWrappedBlock(item.translation, maxTextW, transSize, 400)
        : { lines: [], maxLineWidth: 0 };
    const tint = resolveTint(item, voiceToneMap);
    const leadColor = leadTextColor(tint);

    if (style.splitTranslationBubble || transWrapped.lines.length === 0) {
      const mainW = Math.ceil(mainWrapped.maxLineWidth + HORIZONTAL * 2);
      const mainH = Math.max(COVER, Math.ceil(mainWrapped.lines.length * leadLineH + VERTICAL * 2));

      const pushTranslation = () => {
        if (transWrapped.lines.length === 0) return;
        const trW = Math.ceil(transWrapped.maxLineWidth + HORIZONTAL * 2);
        const trH = Math.ceil(transWrapped.lines.length * transLineH + VERTICAL * 2);
        lyricDrafts.push({
          w: trW,
          h: trH,
          r: bubbleRadius(trW, trH),
          y: cursorY,
          subordinate: true,
          tint,
          lines: transWrapped.lines,
          fontSize: transSize,
          fontWeight: 400,
          color: TRANSLATION_TEXT_COLOR,
        });
        cursorY += trH;
      };

      const pushLead = () => {
        if (!hasFirstLeadTop) {
          firstLeadTop = cursorY;
          hasFirstLeadTop = true;
        }
        lyricDrafts.push({
          w: mainW,
          h: mainH,
          r: bubbleRadius(mainW, mainH),
          y: cursorY,
          subordinate: false,
          tint,
          lines: mainWrapped.lines,
          fontSize: leadSize,
          fontWeight: 600,
          color: leadColor,
        });
        lastLeadBottom = cursorY + mainH;
        cursorY += mainH;
      };

      if (translationAboveLead && transWrapped.lines.length > 0) {
        pushTranslation();
        cursorY += RELATED_GAP;
        pushLead();
      } else {
        pushLead();
        if (transWrapped.lines.length > 0) {
          cursorY += RELATED_GAP;
          pushTranslation();
        }
      }
    } else {
      const combW = Math.ceil(
        Math.max(mainWrapped.maxLineWidth, transWrapped.maxLineWidth) + HORIZONTAL * 2,
      );
      const combH = Math.max(
        COVER,
        Math.ceil(
          mainWrapped.lines.length * leadLineH +
            RELATED_GAP +
            transWrapped.lines.length * transLineH +
            VERTICAL * 2,
        ),
      );
      if (!hasFirstLeadTop) {
        firstLeadTop = cursorY;
        hasFirstLeadTop = true;
      }
      lyricDrafts.push({
        w: combW,
        h: combH,
        r: bubbleRadius(combW, combH),
        y: cursorY,
        subordinate: false,
        tint,
        lines: mainWrapped.lines,
        fontSize: leadSize,
        fontWeight: 600,
        color: leadColor,
        extraTrans: transWrapped.lines,
      });
      lastLeadBottom = cursorY + combH;
      cursorY += combH;
    }

    if (idx < orderedChosen.length - 1) {
      cursorY += GROUP_GAP;
    }
  });

  const stackH = Math.max(COVER, cursorY);
  const maxBubbleW = lyricDrafts.reduce((m, d) => Math.max(m, d.w), 120);

  // Desktop placement: cover.top aligns with top Lead top (`top`), or cover.bottom aligns with bottom Lead bottom (`bottom`)
  const rawCoverY =
    style.coverAlign === 'top'
      ? firstLeadTop
      : style.coverAlign === 'center'
        ? Math.round((stackH - COVER) * 0.5)
        : Math.max(0, lastLeadBottom - COVER);

  // Build up to 3 cover-side metadata bubbles (歌名 / 歌手名 / 专辑名) on the same vertical side as translation.
  // Aligned flush to the cover edge along the 14pt spine and growing outward away from lyrics.
  interface DraftMeta {
    w: number;
    h: number;
    y: number;
    lines: string[];
    fontSize: number;
    fontWeight: number;
    color: string;
  }
  const metaDrafts: DraftMeta[] = [];
  if (style.showTrackInfo) {
    const metaMaxW = Math.max(100, style.metaMaxWidth * fs);
    const metaTextMaxW = Math.max(60, metaMaxW - HORIZONTAL * 2);
    const entries: { text: string; fontSize: number; fontWeight: number; color: string }[] = [];
    if (meta.title.trim()) {
      entries.push({
        text: meta.title.trim(),
        fontSize: 14 * fs,
        fontWeight: 400,
        color: TITLE_META_COLOR,
      });
    }
    if (meta.artist.trim()) {
      entries.push({
        text: meta.artist.trim(),
        fontSize: 13 * fs,
        fontWeight: 400,
        color: SUB_META_COLOR,
      });
    }
    if (style.showAlbum && meta.album.trim()) {
      entries.push({
        text: meta.album.trim(),
        fontSize: 12.5 * fs,
        fontWeight: 400,
        color: SUB_META_COLOR,
      });
    }

    const metaBelow = style.coverAlign === 'bottom';
    let metaCursor = metaBelow ? rawCoverY + COVER + RELATED_GAP : rawCoverY - RELATED_GAP;
    for (const item of entries) {
      const wrapped = measureWrappedBlock(item.text, metaTextMaxW, item.fontSize, item.fontWeight);
      const w = Math.min(metaMaxW, Math.ceil(wrapped.maxLineWidth + HORIZONTAL * 2));
      const h = Math.ceil(wrapped.lines.length * item.fontSize * 1.4 + VERTICAL * 2);
      const y = metaBelow ? metaCursor : metaCursor - h;
      metaCursor = metaBelow ? y + h + RELATED_GAP : y - RELATED_GAP;
      metaDrafts.push({
        w,
        h,
        y,
        lines: wrapped.lines,
        fontSize: item.fontSize,
        fontWeight: item.fontWeight,
        color: item.color,
      });
    }
  }

  const maxMetaW = metaDrafts.reduce((m, d) => Math.max(m, d.w), 0);
  const metaMinY = metaDrafts.reduce((m, d) => Math.min(m, d.y), rawCoverY);
  const metaMaxY = metaDrafts.reduce((m, d) => Math.max(m, d.y + d.h), rawCoverY + COVER);

  // Raw coordinates centered with cover at x = 0..COVER when coverSide === 'left', or lyric stack 0..maxBubbleW when 'right'.
  const marginEdge = style.outerFrame === 'transparent' ? 12 : 28;
  let rawCoverX = 0;
  let rawBubbleLeft = 0;
  let rawBubbleRight = 0;
  if (style.coverSide === 'left') {
    rawCoverX = 0;
    rawBubbleLeft = COVER + HORIZONTAL;
    rawBubbleRight = rawBubbleLeft + maxBubbleW;
  } else {
    rawBubbleLeft = 0;
    rawBubbleRight = maxBubbleW;
    rawCoverX = rawBubbleRight + HORIZONTAL;
  }

  // Raw horizontal span accounting for outward metadata overhang + cover glow halo
  const rawLeft = Math.min(
    rawCoverX - GLOW_PAD,
    style.coverSide === 'left' ? rawCoverX + COVER - maxMetaW : rawBubbleLeft,
  );
  const rawRight = Math.max(
    rawCoverX + COVER + GLOW_PAD,
    style.coverSide === 'right' ? rawCoverX + maxMetaW : rawBubbleRight,
  );
  const rawTop = Math.min(0, rawCoverY - GLOW_PAD, metaMinY);
  const rawBottom = Math.max(stackH, rawCoverY + COVER + GLOW_PAD, metaMaxY);

  const shiftX = -rawLeft + marginEdge;
  const shiftY = -rawTop + marginEdge;

  const coverX = rawCoverX + shiftX;
  const coverY = rawCoverY + shiftY;
  const bubbleAnchorLeft = rawBubbleLeft + shiftX;
  const bubbleAnchorRight = rawBubbleRight + shiftX;

  const width = rawRight - rawLeft + marginEdge * 2;
  const footerPad = style.showFooter ? 26 : 0;
  const height = rawBottom - rawTop + marginEdge * 2 + footerPad;

  // Exact desktop `1200×1000` aurora field anchored to `cover.min`,
  // expanding symmetrically if tall multi-line exports extend past 500pt so Canvas/SVG never hit an image edge.
  const minRightSpan =
    style.coverSide === 'left' ? bubbleAnchorLeft + maxBubbleW - coverX : Math.max(COVER, maxMetaW);
  const minLeftSpan = style.coverSide === 'left' ? maxMetaW - COVER : coverX - bubbleAnchorLeft;
  const maxContentBottomSpan = Math.max(stackH + shiftY - coverY, metaMaxY + shiftY - coverY);
  const maxContentTopSpan = Math.max(coverY - shiftY, coverY - (metaMinY + shiftY));
  const halfW = Math.max(600 * fs, minRightSpan + 64, minLeftSpan + 64);
  const halfH = Math.max(500 * fs, maxContentBottomSpan + 64, maxContentTopSpan + 64);
  const auroraBounds = {
    x: coverX - halfW,
    y: coverY - halfH,
    w: halfW * 2,
    h: halfH * 2,
  };

  const lyricAlign: 'left' | 'right' = style.coverSide === 'right' ? 'right' : 'left';
  const lyricBlocks: LyricBlockScene[] = lyricDrafts.map((d) => {
    const bx = style.coverSide === 'left' ? bubbleAnchorLeft : bubbleAnchorRight - d.w;
    const by = d.y + shiftY;
    const tx = lyricAlign === 'right' ? bx + d.w - HORIZONTAL : bx + HORIZONTAL;

    let textLines: PositionedTextLine[];
    if (d.extraTrans && d.extraTrans.length > 0) {
      const totalH = d.lines.length * leadLineH + RELATED_GAP + d.extraTrans.length * transLineH;
      const topY = by + (d.h - totalH) * 0.5;
      if (translationAboveLead) {
        const transBlockH = d.extraTrans.length * transLineH;
        textLines = [
          ...d.extraTrans.map((t, i) => ({
            text: t,
            x: tx,
            y: topY + (i + 0.5) * transLineH + transSize * 0.35,
            fontSize: transSize,
            fontWeight: 400,
            color: TRANSLATION_TEXT_COLOR,
            align: lyricAlign,
          })),
          ...d.lines.map((t, i) => ({
            text: t,
            x: tx,
            y: topY + transBlockH + RELATED_GAP + (i + 0.5) * leadLineH + d.fontSize * 0.35,
            fontSize: d.fontSize,
            fontWeight: d.fontWeight,
            color: d.color,
            align: lyricAlign,
          })),
        ];
      } else {
        textLines = [
          ...d.lines.map((t, i) => ({
            text: t,
            x: tx,
            y: topY + (i + 0.5) * leadLineH + d.fontSize * 0.35,
            fontSize: d.fontSize,
            fontWeight: d.fontWeight,
            color: d.color,
            align: lyricAlign,
          })),
          ...d.extraTrans.map((t, i) => ({
            text: t,
            x: tx,
            y:
              topY +
              d.lines.length * leadLineH +
              RELATED_GAP +
              (i + 0.5) * transLineH +
              transSize * 0.35,
            fontSize: transSize,
            fontWeight: 400,
            color: TRANSLATION_TEXT_COLOR,
            align: lyricAlign,
          })),
        ];
      }
    } else {
      const baselines = centeredBaselines(by, d.h, d.lines, d.fontSize);
      textLines = d.lines.map((t, i) => ({
        text: t,
        x: tx,
        y: baselines[i],
        fontSize: d.fontSize,
        fontWeight: d.fontWeight,
        color: d.color,
        align: lyricAlign,
      }));
    }

    return {
      x: bx,
      y: by,
      w: d.w,
      h: d.h,
      r: d.r,
      uvRect: [
        (bx - auroraBounds.x) / auroraBounds.w,
        (by - auroraBounds.y) / auroraBounds.h,
        (bx + d.w - auroraBounds.x) / auroraBounds.w,
        (by + d.h - auroraBounds.y) / auroraBounds.h,
      ],
      tint: d.tint,
      drawBubble: true,
      subordinate: d.subordinate,
      coverSide: style.coverSide,
      lines: textLines,
    };
  });

  // Add the 3 cover-side metadata bubbles growing outward along the 14pt spine
  const metaAlign: 'left' | 'right' = style.coverSide === 'left' ? 'right' : 'left';
  for (const m of metaDrafts) {
    const bx = style.coverSide === 'left' ? coverX + COVER - m.w : coverX;
    const by = m.y + shiftY;
    const tx = metaAlign === 'right' ? bx + m.w - HORIZONTAL : bx + HORIZONTAL;
    const baselines = centeredBaselines(by, m.h, m.lines, m.fontSize);
    lyricBlocks.push({
      x: bx,
      y: by,
      w: m.w,
      h: m.h,
      r: bubbleRadius(m.w, m.h),
      uvRect: [
        (bx - auroraBounds.x) / auroraBounds.w,
        (by - auroraBounds.y) / auroraBounds.h,
        (bx + m.w - auroraBounds.x) / auroraBounds.w,
        (by + m.h - auroraBounds.y) / auroraBounds.h,
      ],
      drawBubble: true,
      subordinate: true,
      coverSide: style.coverSide,
      lines: m.lines.map((t, i) => ({
        text: t,
        x: tx,
        y: baselines[i],
        fontSize: m.fontSize,
        fontWeight: m.fontWeight,
        color: m.color,
        align: metaAlign,
      })),
    });
  }

  const footerLine = style.showFooter
    ? {
        text: style.footerText.trim() || 'Apple Music · amlyric',
        x: style.coverSide === 'left' ? bubbleAnchorLeft : bubbleAnchorRight,
        y: Math.max(stackH, metaMaxY) + shiftY + 18,
        fontSize: 11.5,
        align: lyricAlign,
        color: 'rgba(255, 255, 255, 0.45)',
      }
    : undefined;

  return {
    width,
    height,
    card: undefined,
    auroraBounds,
    cover: {
      x: coverX,
      y: coverY,
      size: COVER,
      r: coverR,
      glowPad: GLOW_PAD,
    },
    metaLines: [],
    lyricBlocks,
    footerLine,
    fontFamily: CARD_FONT_FAMILY,
    palette,
    style,
  };
}

function computePosterCardScene(input: LayoutInput): CardScene {
  const { meta, lines, palette, voiceToneMap, style } = input;
  const fs = style.fontScale;
  const outerPad = style.outerFrame === 'transparent' ? 0 : 32;

  const cardW = 520;
  const padX = 38;
  const padY = 38;
  const coverSize = 88;
  const contentW = cardW - padX * 2;

  const titleSize = Math.round(19 * fs);
  const artistSize = Math.round(14 * fs);
  const lyricSize = Math.round(25 * fs);
  const transSize = Math.round(14.5 * fs);
  const blockGap = Math.round(18 * fs);

  const metaMaxW = contentW - coverSize - 18;
  const titleLines = measureWrappedBlock(
    meta.title || '未命名曲目',
    metaMaxW,
    titleSize,
    700,
  ).lines;
  const artistText =
    style.showAlbum && meta.album.trim()
      ? `${meta.artist || '未知歌手'} · ${meta.album}`
      : meta.artist || '未知歌手';
  const artistLines = measureWrappedBlock(artistText, metaMaxW, artistSize, 500).lines;

  const chosen = activeLinesOrPlaceholder(lines, style.showTranslation);
  const runs = chosen.map((item) => ({
    item,
    main: measureWrappedBlock(item.text, contentW, lyricSize, 600).lines,
    trans:
      style.showTranslation && item.translation.trim()
        ? measureWrappedBlock(item.translation, contentW, transSize, 400).lines
        : [],
  }));

  const headerH = Math.max(
    coverSize,
    titleLines.length * Math.round(titleSize * 1.25) +
      artistLines.length * Math.round(artistSize * 1.35) +
      6,
  );
  const dividerOffset = 22;
  const lyricStartGap = 24;

  const lyricHeights = runs.map((run) => {
    const mainH = run.main.length * Math.round(lyricSize * 1.36);
    const transH = run.trans.length > 0 ? 6 + run.trans.length * Math.round(transSize * 1.36) : 0;
    return mainH + transH;
  });
  const lyricsH =
    lyricHeights.reduce((a, b) => a + b, 0) + Math.max(0, lyricHeights.length - 1) * blockGap;
  const footerSpace = style.showFooter ? 42 : 0;

  const cardH = Math.max(
    640,
    padY * 2 + headerH + dividerOffset + lyricStartGap + lyricsH + footerSpace,
  );

  const cardX = outerPad;
  const cardY = outerPad;
  const coverX = cardX + padX;
  const coverY = cardY + padY;
  const metaX = coverX + coverSize + 18;

  const totalMetaTextH =
    titleLines.length * Math.round(titleSize * 1.25) +
    artistLines.length * Math.round(artistSize * 1.35);
  let metaY = coverY + Math.max(titleSize, (coverSize - totalMetaTextH) * 0.5 + titleSize * 0.85);
  const metaLines: PositionedTextLine[] = [];
  for (const l of titleLines) {
    metaLines.push({
      text: l,
      x: metaX,
      y: metaY,
      fontSize: titleSize,
      fontWeight: 700,
      color: 'rgba(255, 252, 248, 0.96)',
      align: 'left',
    });
    metaY += Math.round(titleSize * 1.25);
  }
  metaY += 3;
  for (const l of artistLines) {
    metaLines.push({
      text: l,
      x: metaX,
      y: metaY,
      fontSize: artistSize,
      fontWeight: 500,
      color: 'rgba(244, 244, 250, 0.70)',
      align: 'left',
    });
    metaY += Math.round(artistSize * 1.35);
  }

  const dividerY = coverY + headerH + dividerOffset;
  const availableLyricArea = cardY + cardH - padY - footerSpace - (dividerY + lyricStartGap);
  const topPadInArea = Math.max(0, (availableLyricArea - lyricsH) * 0.42);
  let ly = dividerY + lyricStartGap + topPadInArea;

  const lyricBlocks: LyricBlockScene[] = runs.map((run, idx) => {
    const bh = lyricHeights[idx];
    const tint = resolveTint(run.item, voiceToneMap);
    const textLines: PositionedTextLine[] = [];
    let cy = ly + lyricSize * 0.92;
    for (const l of run.main) {
      textLines.push({
        text: l,
        x: cardX + padX,
        y: cy,
        fontSize: lyricSize,
        fontWeight: 600,
        color: leadTextColor(tint),
        align: 'left',
      });
      cy += Math.round(lyricSize * 1.36);
    }
    if (run.trans.length > 0) {
      cy += 4;
      for (const tl of run.trans) {
        textLines.push({
          text: tl,
          x: cardX + padX,
          y: cy,
          fontSize: transSize,
          fontWeight: 400,
          color: TRANSLATION_TEXT_COLOR,
          align: 'left',
        });
        cy += Math.round(transSize * 1.36);
      }
    }
    const block: LyricBlockScene = {
      x: cardX + padX,
      y: ly,
      w: contentW,
      h: bh,
      r: 0,
      uvRect: [0, 0, 1, 1],
      tint,
      drawBubble: false,
      coverSide: 'left',
      lines: textLines,
    };
    ly += bh + blockGap;
    return block;
  });

  const footerLine = style.showFooter
    ? {
        text: style.footerText.trim() || 'Apple Music · amlyric',
        x: cardX + cardW - padX,
        y: cardY + cardH - padY + 6,
        fontSize: 12,
        align: 'right' as const,
        color: 'rgba(255, 255, 255, 0.46)',
      }
    : undefined;

  return {
    width: cardW + outerPad * 2,
    height: cardH + outerPad * 2,
    card: { x: cardX, y: cardY, w: cardW, h: cardH, r: style.radius },
    auroraBounds: { x: cardX, y: cardY, w: cardW, h: cardH },
    cover: {
      x: coverX,
      y: coverY,
      size: coverSize,
      r: artworkRadius(coverSize),
      glowPad: Math.round(coverSize * (DESIGN_TOKENS.coverGlowPad / DESIGN_TOKENS.coverSize)),
    },
    dividerY,
    metaLines,
    lyricBlocks,
    footerLine,
    fontFamily: CARD_FONT_FAMILY,
    palette,
    style,
  };
}

export function computeCardScene(input: LayoutInput): CardScene {
  if (input.style.template === 'poster') {
    return computePosterCardScene(input);
  }
  return computeFloatingBubblesScene(input);
}
