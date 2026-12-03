import { useEffect, useRef } from 'react';
import { neutralBlurBytes, renderAuroraFieldBytes } from '../wasmBridge';

interface AuroraBackdropProps {
  blur128: Uint8Array | null;
  wasmReady: boolean;
}

const COLS = 96;
const ROWS = 64;
const CROSSFADE_MS = 850;
const FRAME_INTERVAL_MS = 58; // ~17fps gentle ambient drift

function smoothstep(x: number): number {
  const t = Math.max(0, Math.min(1, x));
  return t * t * (3 - 2 * t);
}

function makeFieldCanvas(): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = COLS;
  c.height = ROWS;
  return c;
}

function paintField(
  canvas: HTMLCanvasElement,
  blur: Uint8Array,
  flow: number,
  energy: number,
) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const bytes = renderAuroraFieldBytes(blur, COLS, ROWS, flow, 0, energy);
  ctx.putImageData(new ImageData(new Uint8ClampedArray(bytes), COLS, ROWS), 0, 0);
}

/**
 * Full-screen living aurora canvas powered by `amlyric-wasm::render_aurora_field`.
 * Crossfades smoothly (`0.85s` smoothstep) whenever the active cover changes.
 */
export function AuroraBackdrop({ blur128, wasmReady }: AuroraBackdropProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const currBlurRef = useRef<Uint8Array | null>(null);
  const prevCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const currCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const fadeStartRef = useRef<number>(0);
  const isFadingRef = useRef<boolean>(false);
  const flowRef = useRef<number>(2.1);

  useEffect(() => {
    if (!wasmReady) return;
    const targetBlur = blur128 ?? neutralBlurBytes();
    if (currBlurRef.current === targetBlur) return;

    if (!currCanvasRef.current) {
      currCanvasRef.current = makeFieldCanvas();
    }
    if (!prevCanvasRef.current) {
      prevCanvasRef.current = makeFieldCanvas();
    }

    if (currBlurRef.current) {
      const prevCtx = prevCanvasRef.current.getContext('2d');
      if (prevCtx) {
        prevCtx.clearRect(0, 0, COLS, ROWS);
        prevCtx.drawImage(currCanvasRef.current, 0, 0);
      }
      isFadingRef.current = true;
      fadeStartRef.current = performance.now();
    }

    currBlurRef.current = targetBlur;
    paintField(currCanvasRef.current, targetBlur, flowRef.current, 0.28);
  }, [blur128, wasmReady]);

  useEffect(() => {
    const display = canvasRef.current;
    if (!display || !wasmReady) return;

    const reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    let rafId = 0;
    let lastDrawAt = 0;

    const draw = (now: number) => {
      rafId = requestAnimationFrame(draw);
      const isFading = isFadingRef.current && !reducedMotion;
      if (!isFading && now - lastDrawAt < FRAME_INTERVAL_MS) {
        return;
      }
      lastDrawAt = now;

      const blur = currBlurRef.current ?? neutralBlurBytes();
      if (!currCanvasRef.current) {
        currCanvasRef.current = makeFieldCanvas();
      }
      if (!reducedMotion) {
        flowRef.current += 0.008;
      }
      paintField(currCanvasRef.current, blur, flowRef.current, 0.28);

      const ctx = display.getContext('2d');
      if (!ctx) return;
      const { width: dw, height: dh } = display;

      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = 'high';
      ctx.clearRect(0, 0, dw, dh);

      if (isFading && prevCanvasRef.current) {
        const progress = (now - fadeStartRef.current) / CROSSFADE_MS;
        if (progress >= 1) {
          isFadingRef.current = false;
          ctx.globalAlpha = 1;
          ctx.drawImage(currCanvasRef.current, 0, 0, dw, dh);
        } else {
          const alpha = smoothstep(progress);
          ctx.globalAlpha = 1 - alpha;
          ctx.drawImage(prevCanvasRef.current, 0, 0, dw, dh);
          ctx.globalAlpha = alpha;
          ctx.drawImage(currCanvasRef.current, 0, 0, dw, dh);
          ctx.globalAlpha = 1;
        }
      } else {
        ctx.globalAlpha = 1;
        ctx.drawImage(currCanvasRef.current, 0, 0, dw, dh);
      }

      if (reducedMotion && !isFading) {
        cancelAnimationFrame(rafId);
      }
    };

    rafId = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(rafId);
    };
  }, [wasmReady]);

  return (
    <>
      <canvas
        ref={canvasRef}
        width={384}
        height={256}
        className="aurora-backdrop"
        aria-hidden="true"
      />
      <div className="aurora-vignette" aria-hidden="true" />
    </>
  );
}
