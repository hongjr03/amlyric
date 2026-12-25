import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import { motion, useMotionValue, useMotionValueEvent, useSpring } from 'motion/react';
import type { CoverAssets, LyricLineItem } from '../providers/types';
import { artworkRadius, DESIGN_TOKENS, surfaceRadius } from '../render/design';
import type { CardMetadata, CoverSide } from '../render/types';

export type VerticalDirection = 'top' | 'bottom';

interface LyricWheelStageProps {
  meta: CardMetadata;
  cover: CoverAssets;
  coverGlowUrl: string;
  auroraUrl: string;
  lines: LyricLineItem[];
  selRange: { start: number; end: number };
  snapNonce: number;
  onSelectLine: (index: number) => void;
  coverSide: CoverSide;
  coverAlign: VerticalDirection;
  onChangeDirection: (side: CoverSide, align: VerticalDirection) => void;
  onCoverTap: () => void;
  showTrackInfo: boolean;
  voiceToneMap: Record<string, [number, number, number]>;
  loadingLyrics: boolean;
  previewExportOnly: boolean;
}

const COVER_SIZE = DESIGN_TOKENS.coverSize;
const GLOW_PAD = DESIGN_TOKENS.coverGlowPad;
const SPINE_GAP = DESIGN_TOKENS.padX;
const RELATED_GAP = DESIGN_TOKENS.relatedGap;
const LINE_GAP = DESIGN_TOKENS.groupGap;
const COVER_RADIUS = artworkRadius(COVER_SIZE);
const LEAD_RADIUS = surfaceRadius(300, COVER_SIZE);
const TRANS_RADIUS = surfaceRadius(
  200,
  Math.ceil(DESIGN_TOKENS.typeTranslation * DESIGN_TOKENS.lineHeightRatio + DESIGN_TOKENS.padY * 2),
);
const META_RADIUS = surfaceRadius(
  180,
  Math.ceil(DESIGN_TOKENS.typeMetaTitle * DESIGN_TOKENS.lineHeightRatio + DESIGN_TOKENS.padY * 2),
);
const AURORA_W = 1200;
const AURORA_H = 1000;

function resolveTint(
  line: LyricLineItem,
  voiceToneMap: Record<string, [number, number, number]>,
): [number, number, number] | undefined {
  if (!line.agents.length) return undefined;
  let r = 0;
  let g = 0;
  let b = 0;
  let count = 0;
  for (const agent of line.agents) {
    const tone = voiceToneMap[agent];
    if (tone) {
      r += tone[0];
      g += tone[1];
      b += tone[2];
      count += 1;
    }
  }
  return count > 0 ? [r / count, g / count, b / count] : undefined;
}

function rgbCss([r, g, b]: [number, number, number], alpha: number): string {
  return `rgba(${Math.round(r * 255)}, ${Math.round(g * 255)}, ${Math.round(b * 255)}, ${alpha})`;
}

function leadTextColor(tint?: [number, number, number]): string {
  const t = tint ?? [1, 1, 1];
  const r = Math.round((0.98 * 0.85 + t[0] * 0.15) * 255);
  const g = Math.round((0.98 * 0.85 + t[1] * 0.15) * 255);
  const b = Math.round((0.98 * 0.85 + t[2] * 0.15) * 255);
  return `rgb(${r}, ${g}, ${b})`;
}

export function LyricWheelStage({
  meta,
  cover,
  coverGlowUrl,
  auroraUrl,
  lines,
  selRange,
  snapNonce,
  onSelectLine,
  coverSide,
  coverAlign,
  onChangeDirection,
  onCoverTap,
  showTrackInfo,
  voiceToneMap,
  loadingLyrics,
  previewExportOnly,
}: LyricWheelStageProps) {
  const stageRef = useRef<HTMLDivElement | null>(null);
  const wheelViewportRef = useRef<HTMLDivElement | null>(null);
  const trackRef = useRef<HTMLDivElement | null>(null);
  const metaStackRef = useRef<HTMLDivElement | null>(null);
  const itemRefs = useRef<(HTMLDivElement | null)[]>([]);
  const leadRefs = useRef<(HTMLDivElement | null)[]>([]);
  const transRefs = useRef<(HTMLDivElement | null)[]>([]);
  const metaElRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const flipSnapshotRef = useRef<{
    items: Map<string, DOMRect>;
    metas: Map<string, DOMRect>;
  } | null>(null);
  const activeFlipAnimsRef = useRef<Animation[]>([]);

  const [stageSize, setStageSize] = useState(() => ({
    width: typeof window !== 'undefined' ? window.innerWidth : 1280,
    height: typeof window !== 'undefined' ? window.innerHeight : 820,
  }));
  const [itemBoxes, setItemBoxes] = useState<
    { top: number; height: number; leadTop: number; leadBottom: number; transTop: number }[]
  >([]);
  const [metaHeights, setMetaHeights] = useState<number[]>([]);
  const [trackHeight, setTrackHeight] = useState(0);

  // Measure viewport stage box synchronously on resize so cover, metadata, and lyrics move together
  useLayoutEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const update = () => {
      const rect = el.getBoundingClientRect();
      setStageSize({ width: rect.width, height: rect.height });
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    window.addEventListener('resize', update);
    return () => {
      ro.disconnect();
      window.removeEventListener('resize', update);
    };
  }, []);

  // Stage-anchored desktop composition geometry
  const centerX = stageSize.width * 0.5;
  const maxContentW = Math.min(400, Math.max(220, stageSize.width - 220));
  const compositionHalf = Math.min(240, stageSize.width * 0.5 - 32);

  const coverX =
    coverSide === 'left'
      ? Math.max(28, Math.round(centerX - compositionHalf))
      : Math.min(stageSize.width - COVER_SIZE - 28, Math.round(centerX + compositionHalf - COVER_SIZE));

  const coverY =
    coverAlign === 'top'
      ? Math.max(72, Math.round(stageSize.height * 0.30))
      : Math.min(stageSize.height - 150 - COVER_SIZE, Math.round(stageSize.height * 0.62 - COVER_SIZE));

  const lyricColLeft = coverSide === 'left' ? coverX + COVER_SIZE + SPINE_GAP : coverX - SPINE_GAP - maxContentW;
  const auroraOriginX = coverX - AURORA_W * 0.5;
  const auroraOriginY = coverY - AURORA_H * 0.5;

  // Motion value + spring for the iPhone-style picker wheel offset
  const rawWheelY = useMotionValue(coverY);
  const springWheelY = useSpring(rawWheelY, { stiffness: 360, damping: 36, mass: 0.72 });

  useMotionValueEvent(springWheelY, 'change', (latest) => {
    const node = trackRef.current;
    if (!node) return;
    node.style.transform = `translate3d(0, ${latest.toFixed(2)}px, 0)`;
    node.style.setProperty('--wheel-y', `${latest.toFixed(2)}px`);
  });

  const displayIndices = useMemo(() => {
    const indices = lines.map((_, i) => i);
    return coverAlign === 'top' ? indices.reverse() : indices;
  }, [lines, coverAlign]);

  // Measure lyric items & metadata bubbles whenever content/direction changes
  useLayoutEffect(() => {
    const boxes: {
      top: number;
      height: number;
      leadTop: number;
      leadBottom: number;
      transTop: number;
    }[] = [];
    for (let i = 0; i < lines.length; i += 1) {
      const itemEl = itemRefs.current[i];
      const leadEl = leadRefs.current[i];
      const transEl = transRefs.current[i];
      if (!itemEl) {
        boxes.push({ top: 0, height: 64, leadTop: 0, leadBottom: 64, transTop: 0 });
        continue;
      }
      const top = itemEl.offsetTop;
      const height = itemEl.offsetHeight;
      const leadTop = leadEl ? top + leadEl.offsetTop : top;
      const leadH = leadEl ? leadEl.offsetHeight : height;
      const transTop = transEl ? top + transEl.offsetTop : top;
      boxes.push({ top, height, leadTop, leadBottom: leadTop + leadH, transTop });
    }
    setItemBoxes(boxes);
    setTrackHeight(trackRef.current?.offsetHeight ?? 0);

    const metaStack = metaStackRef.current;
    if (metaStack) {
      setMetaHeights(Array.from(metaStack.children).map((c) => (c as HTMLElement).offsetHeight));
    } else {
      setMetaHeights([]);
    }
  }, [lines, selRange.start, selRange.end, coverSide, coverAlign, showTrackInfo, meta, stageSize.width]);

  const clampWheelY = useCallback(
    (candidate: number) => {
      const totalH = trackRef.current?.offsetHeight ?? trackHeight;
      if (totalH <= 0) return coverY;
      const minY = coverY + COVER_SIZE - totalH - 40;
      const maxY = coverY + 40;
      return Math.max(minY, Math.min(maxY, candidate));
    },
    [coverY, trackHeight],
  );

  const lastSnapCauseRef = useRef<{
    snapNonce: number;
    coverSide: CoverSide;
    coverAlign: VerticalDirection;
  }>({
    snapNonce,
    coverSide,
    coverAlign,
  });

  // Snap selected head/tail cleanly to cover, AND run smooth WAAPI FLIP on quadrant switches
  useLayoutEffect(() => {
    const prev = lastSnapCauseRef.current;
    const isSnapAction = prev.snapNonce !== snapNonce;
    const isQuadrantFlip = prev.coverSide !== coverSide || prev.coverAlign !== coverAlign;
    lastSnapCauseRef.current = { snapNonce, coverSide, coverAlign };

    let nextY = coverY;
    if (lines.length > 0) {
      const startIdx = Math.max(0, Math.min(lines.length - 1, selRange.start));
      const endIdx = Math.max(startIdx, Math.min(lines.length - 1, selRange.end));
      const anchorItemEl = itemRefs.current[endIdx];
      const anchorLeadEl = leadRefs.current[endIdx];
      if (anchorItemEl) {
        const leadTop = anchorItemEl.offsetTop + (anchorLeadEl ? anchorLeadEl.offsetTop : 0);
        const leadH = anchorLeadEl ? anchorLeadEl.offsetHeight : anchorItemEl.offsetHeight;
        const target =
          coverAlign === 'bottom'
            ? coverY + COVER_SIZE - (leadTop + leadH)
            : coverY - leadTop;
        const totalH = trackRef.current?.offsetHeight ?? 0;
        if (totalH > 0) {
          const minY = coverY + COVER_SIZE - totalH - 40;
          const maxY = coverY + 40;
          nextY = Math.max(minY, Math.min(maxY, target));
        } else {
          nextY = target;
        }
      }
    }

    if (isSnapAction && !isQuadrantFlip) {
      rawWheelY.set(nextY);
    } else {
      // On window resize or quadrant FLIP, sync track Y immediately before paint (so FLIP measures final rect cleanly)
      rawWheelY.jump(nextY);
      springWheelY.jump(nextY);
      const node = trackRef.current;
      if (node) {
        node.style.transform = `translate3d(0, ${nextY.toFixed(2)}px, 0)`;
        node.style.setProperty('--wheel-y', `${nextY.toFixed(2)}px`);
      }
    }

    const flipSnap = flipSnapshotRef.current;
    if (isQuadrantFlip && flipSnap) {
      flipSnapshotRef.current = null;
      for (const anim of activeFlipAnimsRef.current) {
        anim.cancel();
      }
      activeFlipAnimsRef.current = [];

      const nextAnims: Animation[] = [];
      for (let i = 0; i < lines.length; i += 1) {
        const el = itemRefs.current[i];
        const before = flipSnap.items.get(lines[i].id);
        if (!el || !before) continue;
        const after = el.getBoundingClientRect();
        const dx = before.left - after.left;
        const dy = before.top - after.top;
        if (Math.hypot(dx, dy) > 0.5) {
          nextAnims.push(
            el.animate(
              [
                { transform: `translate3d(${dx}px, ${dy}px, 0)` },
                { transform: 'translate3d(0, 0, 0)' },
              ],
              { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
            ),
          );
        }
      }

      const metaBaseTransform = coverSide === 'left' ? 'translateX(-100%)' : 'translateX(0px)';
      for (const [key, before] of flipSnap.metas.entries()) {
        const el = metaElRefs.current[key];
        if (!el) continue;
        const after = el.getBoundingClientRect();
        const dx = before.left - after.left;
        const dy = before.top - after.top;
        if (Math.hypot(dx, dy) > 0.5) {
          nextAnims.push(
            el.animate(
              [
                { transform: `translate3d(${dx}px, ${dy}px, 0) ${metaBaseTransform}` },
                { transform: `translate3d(0, 0, 0) ${metaBaseTransform}` },
              ],
              { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
            ),
          );
        }
      }
      activeFlipAnimsRef.current = nextAnims;
    }
  }, [
    snapNonce,
    coverSide,
    coverAlign,
    coverY,
    lines,
    rawWheelY,
    springWheelY,
    selRange.start,
    selRange.end,
  ]);

  // Native non-passive wheel listener on the stage so trackpad/mousewheel glides smoothly
  useEffect(() => {
    const el = wheelViewportRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (lines.length === 0) return;
      e.preventDefault();
      const next = clampWheelY(rawWheelY.get() - e.deltaY * 0.92);
      rawWheelY.set(next);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [lines.length, clampWheelY, rawWheelY]);

  // Touch / pointer drag scrolling on the lyric wheel
  const wheelDragRef = useRef<{ active: boolean; startY: number; startWheelY: number; moved: boolean }>({
    active: false,
    startY: 0,
    startWheelY: 0,
    moved: false,
  });

  const handleWheelPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || lines.length === 0) return;
    wheelDragRef.current = {
      active: true,
      startY: e.clientY,
      startWheelY: rawWheelY.get(),
      moved: false,
    };
  };

  const handleWheelPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const state = wheelDragRef.current;
    if (!state.active) return;
    const dy = e.clientY - state.startY;
    if (!state.moved && Math.abs(dy) >= 6) {
      state.moved = true;
    }
    if (state.moved) {
      rawWheelY.set(clampWheelY(state.startWheelY + dy));
    }
  };

  const handleWheelPointerEnd = () => {
    wheelDragRef.current.active = false;
    setTimeout(() => {
      wheelDragRef.current.moved = false;
    }, 0);
  };

  // Act 5: Direct manipulation — drag cover into any of 4 quadrants to switch text & vertical direction
  const [coverDrag, setCoverDrag] = useState<{
    dragging: boolean;
    x: number;
    y: number;
  }>({ dragging: false, x: 0, y: 0 });
  const [anchorGlide, setAnchorGlide] = useState(false);
  const glideTimerRef = useRef<number | null>(null);

  const triggerGlide = useCallback(() => {
    if (glideTimerRef.current !== null) {
      window.clearTimeout(glideTimerRef.current);
    }
    setAnchorGlide(true);
    glideTimerRef.current = window.setTimeout(() => {
      glideTimerRef.current = null;
      setAnchorGlide(false);
    }, 320);
  }, []);

  const captureFlipSnapshot = useCallback(() => {
    const items = new Map<string, DOMRect>();
    for (let i = 0; i < lines.length; i += 1) {
      const el = itemRefs.current[i];
      if (el) {
        items.set(lines[i].id, el.getBoundingClientRect());
      }
    }
    const metas = new Map<string, DOMRect>();
    for (const [key, el] of Object.entries(metaElRefs.current)) {
      if (el) {
        metas.set(key, el.getBoundingClientRect());
      }
    }
    flipSnapshotRef.current = { items, metas };
  }, [lines]);

  const coverCallbacksRef = useRef({
    onChangeDirection,
    onCoverTap,
    triggerGlide,
    captureFlipSnapshot,
  });
  coverCallbacksRef.current = {
    onChangeDirection,
    onCoverTap,
    triggerGlide,
    captureFlipSnapshot,
  };

  const coverDragRef = useRef<{
    active: boolean;
    dragging: boolean;
    pointerId: number;
    startClientX: number;
    startClientY: number;
    grabOffsetX: number;
    grabOffsetY: number;
    side: CoverSide;
    align: VerticalDirection;
    cleanup: (() => void) | null;
  }>({
    active: false,
    dragging: false,
    pointerId: -1,
    startClientX: 0,
    startClientY: 0,
    grabOffsetX: 0,
    grabOffsetY: 0,
    side: coverSide,
    align: coverAlign,
    cleanup: null,
  });

  useEffect(() => {
    return () => {
      coverDragRef.current.cleanup?.();
      coverDragRef.current.cleanup = null;
      if (glideTimerRef.current !== null) {
        window.clearTimeout(glideTimerRef.current);
      }
    };
  }, []);

  const handleCoverPointerDown = (e: ReactPointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();

    coverDragRef.current.cleanup?.();

    const dragState = {
      active: true,
      dragging: false,
      pointerId: e.pointerId,
      startClientX: e.clientX,
      startClientY: e.clientY,
      grabOffsetX: e.clientX - coverX,
      grabOffsetY: e.clientY - coverY,
      side: coverSide,
      align: coverAlign,
      cleanup: null as (() => void) | null,
    };

    const onWindowPointerMove = (ev: PointerEvent) => {
      const state = coverDragRef.current;
      if (!state.active || ev.pointerId !== state.pointerId) return;

      const dist = Math.hypot(ev.clientX - state.startClientX, ev.clientY - state.startClientY);
      if (!state.dragging && dist < 5) return;

      state.dragging = true;
      setCoverDrag({
        dragging: true,
        x: ev.clientX - state.grabOffsetX,
        y: ev.clientY - state.grabOffsetY,
      });

      const stageEl = stageRef.current;
      if (!stageEl) return;
      const rect = stageEl.getBoundingClientRect();
      const relX = ev.clientX - rect.left;
      const relY = ev.clientY - rect.top;
      const midX = rect.width * 0.5;
      const midY = rect.height * 0.5;
      const deadband = 18;

      let nextSide = state.side;
      if (relX < midX - deadband) nextSide = 'left';
      else if (relX > midX + deadband) nextSide = 'right';

      let nextAlign = state.align;
      if (relY < midY - deadband) nextAlign = 'top';
      else if (relY > midY + deadband) nextAlign = 'bottom';

      if (nextSide !== state.side || nextAlign !== state.align) {
        state.side = nextSide;
        state.align = nextAlign;
        coverCallbacksRef.current.captureFlipSnapshot();
        coverCallbacksRef.current.triggerGlide();
        coverCallbacksRef.current.onChangeDirection(nextSide, nextAlign);
      }
    };

    const finishDrag = (isTapEligible: boolean, evPointerId?: number) => {
      const state = coverDragRef.current;
      if (!state.active) return;
      if (evPointerId !== undefined && evPointerId !== state.pointerId) return;

      const wasDragging = state.dragging;
      state.active = false;
      state.dragging = false;
      state.cleanup?.();
      state.cleanup = null;
      if (wasDragging) {
        coverCallbacksRef.current.triggerGlide();
      }
      setCoverDrag({ dragging: false, x: 0, y: 0 });

      if (isTapEligible && !wasDragging) {
        coverCallbacksRef.current.onCoverTap();
      }
    };

    const onWindowPointerUp = (ev: PointerEvent) => finishDrag(true, ev.pointerId);
    const onWindowPointerCancel = (ev: PointerEvent) => finishDrag(false, ev.pointerId);
    const onWindowBlur = () => finishDrag(false);

    window.addEventListener('pointermove', onWindowPointerMove);
    window.addEventListener('pointerup', onWindowPointerUp);
    window.addEventListener('pointercancel', onWindowPointerCancel);
    window.addEventListener('blur', onWindowBlur);

    dragState.cleanup = () => {
      window.removeEventListener('pointermove', onWindowPointerMove);
      window.removeEventListener('pointerup', onWindowPointerUp);
      window.removeEventListener('pointercancel', onWindowPointerCancel);
      window.removeEventListener('blur', onWindowBlur);
    };

    coverDragRef.current = dragState;
  };

  const metaEntries = useMemo(() => {
    if (!showTrackInfo) return [];
    const list: { key: string; text: string; fontSize: number; color: string }[] = [];
    if (meta.title.trim()) {
      list.push({
        key: 'title',
        text: meta.title.trim(),
        fontSize: 14,
        color: 'rgb(225, 230, 238)',
      });
    }
    if (meta.artist.trim()) {
      list.push({
        key: 'artist',
        text: meta.artist.trim(),
        fontSize: 13,
        color: 'rgb(194, 201, 209)',
      });
    }
    if (meta.album.trim()) {
      list.push({
        key: 'album',
        text: meta.album.trim(),
        fontSize: 12.5,
        color: 'rgb(194, 201, 209)',
      });
    }
    return list;
  }, [meta.album, meta.artist, meta.title, showTrackInfo]);

  // Compute y-coordinates for cover-side metadata bubbles on the same vertical side as translations
  // (below cover when `coverAlign === 'bottom'`, above cover when `coverAlign === 'top'`)
  const metaBubbleYOffsets = useMemo(() => {
    const out: number[] = [];
    const metaBelow = coverAlign === 'bottom';
    if (metaBelow) {
      let cursor = coverY + COVER_SIZE + RELATED_GAP;
      for (let i = 0; i < metaEntries.length; i += 1) {
        out.push(cursor);
        cursor += (metaHeights[i] ?? 36) + RELATED_GAP;
      }
    } else {
      let cursor = coverY - RELATED_GAP;
      for (let i = 0; i < metaEntries.length; i += 1) {
        const h = metaHeights[i] ?? 36;
        cursor -= h;
        out.push(cursor);
        cursor -= RELATED_GAP;
      }
    }
    return out;
  }, [coverAlign, coverY, metaEntries.length, metaHeights]);

  const metaEdgeLeft = coverSide === 'left' ? coverX + COVER_SIZE - 180 : coverX;

  return (
    <div ref={stageRef} className="lyric-stage">
      {/* Subtle 4-quadrant guide overlay visible only while dragging the locked cover */}
      <motion.div
        className="quadrant-guides"
        initial={false}
        animate={{ opacity: coverDrag.dragging ? 1 : 0 }}
        transition={{ duration: 0.18 }}
        aria-hidden="true"
      >
        <div
          className={`quadrant-cell ${
            coverSide === 'left' && coverAlign === 'top' ? 'is-active' : ''
          }`}
        />
        <div
          className={`quadrant-cell ${
            coverSide === 'right' && coverAlign === 'top' ? 'is-active' : ''
          }`}
        />
        <div
          className={`quadrant-cell ${
            coverSide === 'left' && coverAlign === 'bottom' ? 'is-active' : ''
          }`}
        />
        <div
          className={`quadrant-cell ${
            coverSide === 'right' && coverAlign === 'bottom' ? 'is-active' : ''
          }`}
        />
        <div className="quadrant-axis-x" />
        <div className="quadrant-axis-y" />
      </motion.div>

      {/* Scrollable iPhone-style lyric picker wheel beside the locked cover */}
      <div
        ref={wheelViewportRef}
        className="wheel-viewport"
        onPointerDown={handleWheelPointerDown}
        onPointerMove={handleWheelPointerMove}
        onPointerUp={handleWheelPointerEnd}
        onPointerCancel={handleWheelPointerEnd}
      >
        <div
          ref={trackRef}
          className={`wheel-track ${coverSide === 'right' ? 'is-right' : 'is-left'}`}
          style={{
            left: `${lyricColLeft}px`,
            width: `${maxContentW}px`,
          }}
        >
          {lines.length === 0 ? (
            <div
              className="aurora-bubble wheel-empty-bubble"
              style={
                {
                  borderRadius: `${LEAD_RADIUS}px`,
                  backgroundImage: auroraUrl ? `url("${auroraUrl}")` : undefined,
                  backgroundSize: `${AURORA_W}px ${AURORA_H}px`,
                  backgroundPosition: `${auroraOriginX - lyricColLeft}px ${auroraOriginY - coverY}px`,
                } as CSSProperties
              }
            >
              <span className="wheel-empty-text">
                {loadingLyrics ? '正在匹配逐词歌词…' : '暂无可用歌词，可在底部点「手动」粘贴'}
              </span>
            </div>
          ) : (
            displayIndices.map((idx) => {
              const line = lines[idx];
              const selected = idx >= selRange.start && idx <= selRange.end;
              const dist = selected
                ? 0
                : idx < selRange.start
                  ? selRange.start - idx
                  : idx - selRange.end;
              const mutedOpacity = previewExportOnly
                ? 0.04
                : Math.max(0.14, 0.44 - Math.min(dist, 5) * 0.055);
              const tint = resolveTint(line, voiceToneMap);
              const box = itemBoxes[idx];
              const leadTopPx = box?.leadTop ?? box?.top ?? idx * 74;
              const transTopPx = box?.transTop ?? leadTopPx;
              const translationAbove = coverAlign === 'top';

              if (selected) {
                const leadBubble = (
                  <div
                    key="lead"
                    ref={(el) => {
                      leadRefs.current[idx] = el;
                    }}
                    className={`aurora-bubble lead-bubble ${
                      coverSide === 'left' ? 'glow-left' : 'glow-right'
                    }`}
                    style={
                      {
                        borderRadius: `${LEAD_RADIUS}px`,
                        backgroundImage: auroraUrl ? `url("${auroraUrl}")` : undefined,
                        backgroundSize: `${AURORA_W}px ${AURORA_H}px`,
                        backgroundPosition: `${auroraOriginX - lyricColLeft}px calc(${auroraOriginY - leadTopPx}px - var(--wheel-y, ${coverY}px))`,
                        '--tint-overlay': tint ? rgbCss(tint, 0.28) : 'transparent',
                        color: leadTextColor(tint),
                      } as CSSProperties
                    }
                  >
                    <span>{line.text}</span>
                  </div>
                );

                const transBubble = line.translation.trim() ? (
                  <div
                    key="trans"
                    ref={(el) => {
                      transRefs.current[idx] = el;
                    }}
                    className={`aurora-bubble trans-bubble is-subordinate ${
                      coverSide === 'left' ? 'glow-left' : 'glow-right'
                    }`}
                    style={
                      {
                        marginTop: translationAbove ? 0 : `${RELATED_GAP}px`,
                        marginBottom: translationAbove ? `${RELATED_GAP}px` : 0,
                        borderRadius: `${TRANS_RADIUS}px`,
                        backgroundImage: auroraUrl ? `url("${auroraUrl}")` : undefined,
                        backgroundSize: `${AURORA_W}px ${AURORA_H}px`,
                        backgroundPosition: `${auroraOriginX - lyricColLeft}px calc(${auroraOriginY - transTopPx}px - var(--wheel-y, ${coverY}px))`,
                        '--tint-overlay': tint ? rgbCss(tint, 0.28) : 'transparent',
                      } as CSSProperties
                    }
                  >
                    <span>{line.translation}</span>
                  </div>
                ) : null;

                return (
                  <div
                    key={line.id}
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    className={`wheel-item is-selected ${coverSide === 'right' ? 'is-right' : 'is-left'}`}
                    style={{ marginBottom: `${LINE_GAP}px` }}
                    onClick={() => {
                      if (!wheelDragRef.current.moved) onSelectLine(idx);
                    }}
                  >
                    {translationAbove ? (
                      <>
                        {transBubble}
                        {leadBubble}
                      </>
                    ) : (
                      <>
                        {leadBubble}
                        {transBubble}
                      </>
                    )}
                  </div>
                );
              }

              return (
                <button
                  key={line.id}
                  type="button"
                  ref={(el) => {
                    itemRefs.current[idx] = el as unknown as HTMLDivElement | null;
                    leadRefs.current[idx] = null;
                    transRefs.current[idx] = null;
                  }}
                  className={`wheel-item wheel-unselected ${coverSide === 'right' ? 'is-right' : 'is-left'}`}
                  style={{
                    marginBottom: `${LINE_GAP}px`,
                    opacity: mutedOpacity,
                  }}
                  onClick={() => {
                    if (!wheelDragRef.current.moved) onSelectLine(idx);
                  }}
                >
                  {translationAbove && line.translation.trim() && (
                    <span className="wheel-unselected-trans" style={{ marginTop: 0, marginBottom: '2px' }}>
                      {line.translation}
                    </span>
                  )}
                  <span className="wheel-unselected-lead">{line.text}</span>
                  {!translationAbove && line.translation.trim() && (
                    <span className="wheel-unselected-trans">{line.translation}</span>
                  )}
                </button>
              );
            })
          )}
        </div>
      </div>

      {/* Cover-side 3 metadata bubbles aligned flush along the 14pt spine */}
      {metaEntries.length > 0 && (
        <div
          ref={metaStackRef}
          className={`meta-bubble-stack ${coverSide === 'right' ? 'is-right' : 'is-left'}`}
          style={{
            left: `${metaEdgeLeft}px`,
            width: '180px',
            pointerEvents: 'none',
          }}
        >
          {metaEntries.map((entry, idx) => {
            const by = metaBubbleYOffsets[idx] ?? coverY + COVER_SIZE + RELATED_GAP + idx * 38;
            return (
              <div
                key={entry.key}
                ref={(el) => {
                  metaElRefs.current[entry.key] = el;
                }}
                className={`aurora-bubble meta-bubble is-subordinate ${
                  coverSide === 'left' ? 'glow-left' : 'glow-right'
                }`}
                style={
                  {
                    position: 'fixed',
                    top: `${by}px`,
                    left: `${coverSide === 'left' ? coverX + COVER_SIZE : coverX}px`,
                    transform: coverSide === 'left' ? 'translateX(-100%)' : 'none',
                    maxWidth: '180px',
                    borderRadius: `${META_RADIUS}px`,
                    fontSize: `${entry.fontSize}px`,
                    color: entry.color,
                    backgroundImage: auroraUrl ? `url("${auroraUrl}")` : undefined,
                    backgroundSize: `${AURORA_W}px ${AURORA_H}px`,
                    backgroundPosition: `${auroraOriginX - (coverSide === 'left' ? coverX + COVER_SIZE - 140 : coverX)}px ${auroraOriginY - by}px`,
                    transition: 'none',
                  } as CSSProperties
                }
              >
                <span>{entry.text}</span>
              </div>
            );
          })}
        </div>
      )}

      {/* Locked 64×64 rounded cover + 2D WASM cover glow (tap = search, drag = switch quadrant) */}
      <div
        className={`stage-cover-anchor ${coverDrag.dragging ? 'is-dragging' : anchorGlide ? 'is-gliding' : ''}`}
        style={{
          left: `${coverDrag.dragging ? coverDrag.x : coverX}px`,
          top: `${coverDrag.dragging ? coverDrag.y : coverY}px`,
        }}
      >
        {coverGlowUrl && (
          <img
            src={coverGlowUrl}
            alt=""
            className="stage-cover-glow"
            style={{
              left: -GLOW_PAD,
              top: -GLOW_PAD,
              width: COVER_SIZE + GLOW_PAD * 2,
              height: COVER_SIZE + GLOW_PAD * 2,
            }}
            draggable={false}
          />
        )}
        <button
          type="button"
          className={`stage-cover-button ${coverDrag.dragging ? 'is-dragging' : ''}`}
          style={{
            width: COVER_SIZE,
            height: COVER_SIZE,
            borderRadius: COVER_RADIUS,
          }}
          onPointerDown={handleCoverPointerDown}
          onDragStart={(e) => e.preventDefault()}
          aria-label="轻点返回搜索，拖动到四角切换排版方向"
          title="轻点换歌 · 拖动到四角切换排版方向"
        >
          <img src={cover.dataUrl} alt={meta.title} className="stage-cover-img" draggable={false} />
        </button>
      </div>
    </div>
  );
}
