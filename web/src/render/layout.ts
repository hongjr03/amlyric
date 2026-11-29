import type { LyricLineItem } from '../providers/types';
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
const STATUS_TEXT_COLOR = 'rgb(194, 201, 209)'; // [0.76, 0.79, 0.82]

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

  // Exact constants from `crates/core/src/layout.rs`
  const COVER = 64 * fs;
  const HORIZONTAL = 14 * fs;
  const VERTICAL = 8 * fs;
  const RELATED_GAP = 4 * fs;
  const GROUP_GAP = 10 * fs;
  const GLOW_PAD = Math.ceil(COVER * (26 / 64));
  const radius = style.radius;
  const maxWidth = style.bubbleMaxWidth * fs;
  const maxTextW = Math.max(120, maxWidth - HORIZONTAL * 2);

  const leadSize = 29 * fs;
  const leadLineH = leadSize * 1.4;
  const transSize = 14 * fs;
  const transLineH = transSize * 1.4;

  const chosen = activeLinesOrPlaceholder(lines, style.showTranslation);

  interface DraftBubble {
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
    isLead: boolean;
  }

  const drafts: DraftBubble[] = [];
  let cursorY = 0;
  let lastLeadBottom = COVER;

  chosen.forEach((item, idx) => {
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
      drafts.push({
        w: mainW,
        h: mainH,
        r: radius,
        y: cursorY,
        subordinate: false,
        tint,
        lines: mainWrapped.lines,
        fontSize: leadSize,
        fontWeight: 600,
        color: leadColor,
        isLead: true,
      });
      lastLeadBottom = cursorY + mainH;
      cursorY += mainH;

      if (transWrapped.lines.length > 0) {
        cursorY += RELATED_GAP;
        const trW = Math.ceil(transWrapped.maxLineWidth + HORIZONTAL * 2);
        const trH = Math.ceil(transWrapped.lines.length * transLineH + VERTICAL * 2);
        drafts.push({
          w: trW,
          h: trH,
          r: radius,
          y: cursorY,
          subordinate: true,
          tint,
          lines: transWrapped.lines,
          fontSize: transSize,
          fontWeight: 400,
          color: TRANSLATION_TEXT_COLOR,
          isLead: false,
        });
        cursorY += trH;
      }
    } else {
      // Combined lead + translation inside one desktop-proportioned bubble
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
      drafts.push({
        w: combW,
        h: combH,
        r: radius,
        y: cursorY,
        subordinate: false,
        tint,
        lines: mainWrapped.lines,
        fontSize: leadSize,
        fontWeight: 600,
        color: leadColor,
        isLead: true,
      });
      // Append translation lines right beneath lead lines inside the same block by overriding yOff later
      const combDraft = drafts[drafts.length - 1];
      (combDraft as DraftBubble & { extraTrans?: string[] }).extraTrans = transWrapped.lines;
      lastLeadBottom = cursorY + combH;
      cursorY += combH;
    }

    if (idx < chosen.length - 1) {
      cursorY += GROUP_GAP;
    }
  });

  if (style.showTrackPill) {
    cursorY += GROUP_GAP;
    const parts = [meta.title.trim() || '未命名曲目'];
    if (meta.artist.trim()) parts.push(meta.artist.trim());
    const trackText =
      style.showAlbum && meta.album.trim()
        ? `${parts.join(' — ')} · ${meta.album.trim()}`
        : parts.join(' — ');
    const wrapped = measureWrappedBlock(trackText, maxTextW, transSize, 400);
    const w = Math.ceil(wrapped.maxLineWidth + HORIZONTAL * 2);
    const h = Math.ceil(wrapped.lines.length * transLineH + VERTICAL * 2);
    drafts.push({
      w,
      h,
      r: radius,
      y: cursorY,
      subordinate: true,
      lines: wrapped.lines,
      fontSize: transSize,
      fontWeight: 400,
      color: STATUS_TEXT_COLOR,
      isLead: false,
    });
    cursorY += h;
  }

  const stackH = Math.max(COVER, cursorY);
  const maxBubbleW = drafts.reduce((m, d) => Math.max(m, d.w), 120);
  const marginEdge = style.outerFrame === 'transparent' ? 12 : 28;

  // Desktop placement: cover.top aligns with Line 1 top (`top`), or cover.bottom aligns with last Lead bottom (`bottom`)
  const rawCoverY =
    style.coverAlign === 'top'
      ? 0
      : style.coverAlign === 'center'
        ? Math.round((stackH - COVER) * 0.5)
        : Math.max(0, lastLeadBottom - COVER);

  const rawTop = Math.min(-marginEdge, rawCoverY - GLOW_PAD);
  const rawBottom = Math.max(stackH + marginEdge, rawCoverY + COVER + GLOW_PAD);

  const shiftX = style.coverSide === 'left' ? Math.max(GLOW_PAD, marginEdge) : marginEdge;
  const shiftY = -rawTop;

  const coverX = style.coverSide === 'left' ? shiftX : shiftX + maxBubbleW + HORIZONTAL;
  const coverY = rawCoverY + shiftY;
  const bubbleAnchorRight = shiftX + maxBubbleW;
  const bubbleAnchorLeft = coverX + COVER + HORIZONTAL;

  const width =
    style.coverSide === 'left'
      ? bubbleAnchorLeft + maxBubbleW + marginEdge
      : coverX + COVER + Math.max(GLOW_PAD, marginEdge);
  const baseHeight = rawBottom - rawTop;
  const footerPad = style.showFooter ? 24 : 0;
  const height = baseHeight + footerPad;

  // Exact desktop `1200×1000` aurora field anchored to `cover.min` (`bubble.rs` line 330).
  const auroraBounds = {
    x: coverX - 600 * fs,
    y: coverY - 500 * fs,
    w: 1200 * fs,
    h: 1000 * fs,
  };

  const textAlign = style.coverSide === 'right' ? 'right' : 'left';
  const lyricBlocks: LyricBlockScene[] = drafts.map((d) => {
    const bx = style.coverSide === 'left' ? bubbleAnchorLeft : bubbleAnchorRight - d.w;
    const by = d.y + shiftY;
    const tx = textAlign === 'right' ? bx + d.w - HORIZONTAL : bx + HORIZONTAL;
    const extraTrans = (d as DraftBubble & { extraTrans?: string[] }).extraTrans;

    let textLines: PositionedTextLine[];
    if (extraTrans && extraTrans.length > 0) {
      const totalH = d.lines.length * leadLineH + RELATED_GAP + extraTrans.length * transLineH;
      const topY = by + (d.h - totalH) * 0.5;
      textLines = [
        ...d.lines.map((t, i) => ({
          text: t,
          x: tx,
          y: topY + (i + 0.5) * leadLineH + d.fontSize * 0.35,
          fontSize: d.fontSize,
          fontWeight: d.fontWeight,
          color: d.color,
          align: textAlign as 'left' | 'right',
        })),
        ...extraTrans.map((t, i) => ({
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
          align: textAlign as 'left' | 'right',
        })),
      ];
    } else {
      const baselines = centeredBaselines(by, d.h, d.lines, d.fontSize);
      textLines = d.lines.map((t, i) => ({
        text: t,
        x: tx,
        y: baselines[i],
        fontSize: d.fontSize,
        fontWeight: d.fontWeight,
        color: d.color,
        align: textAlign as 'left' | 'right',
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

  const footerLine = style.showFooter
    ? {
        text: style.footerText.trim() || 'Apple Music · amlyric',
        x: style.coverSide === 'left' ? bubbleAnchorLeft : bubbleAnchorRight,
        y: shiftY + cursorY + 18,
        fontSize: 11.5,
        align: textAlign as 'left' | 'right',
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
      r: radius,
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
      r: Math.round(coverSize * 0.16),
      glowPad: Math.round(coverSize * (26 / 64)),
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
