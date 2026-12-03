import { renderAuroraFieldBytes, renderCoverGlowBytes } from '../wasmBridge';

function rgbaToDataUrl(bytes: Uint8Array, width: number, height: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';
  const imageData = new ImageData(new Uint8ClampedArray(bytes), width, height);
  ctx.putImageData(imageData, 0, 0);
  return canvas.toDataURL('image/png');
}

/**
 * Renders the 2D `amlyric-core` aurora field (`320×220`) to a PNG data URL
 * so interactive stage bubbles sample the exact opaque aurora artwork.
 */
export function renderAuroraDataUrl(blur128: Uint8Array, flow = 2.4): string {
  const bytes = renderAuroraFieldBytes(blur128, 320, 220, flow, 0, 0.22);
  return rgbaToDataUrl(bytes, 320, 220);
}

/**
 * Renders the 2D Gaussian halo (`render_cover_glow_straight`) for a cover square.
 */
export function renderCoverGlowDataUrl(blur128: Uint8Array, hasCover = true): string {
  const bytes = renderCoverGlowBytes(blur128, 128, hasCover, 0, 0.22);
  return rgbaToDataUrl(bytes, 128, 128);
}
