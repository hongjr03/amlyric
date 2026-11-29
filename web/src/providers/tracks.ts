import { blurCoverBytes } from '../wasmBridge';
import type { CoverAssets, Storefront, TrackResult } from './types';

interface ItunesSong {
  trackId?: number;
  trackName?: string;
  artistName?: string;
  collectionName?: string;
  artworkUrl100?: string;
  trackTimeMillis?: number;
}

interface MusicBrainzRelease {
  id: string;
  title: string;
  'artist-credit'?: { name?: string }[];
  'release-group'?: { title?: string };
}

function upgradeItunesArtwork(url?: string, size = 1000): string | undefined {
  if (!url) return undefined;
  return url.replace(/\d+x\d+bb\.(jpg|png|webp)$/i, `${size}x${size}bb.jpg`);
}

async function queryItunesStore(
  clean: string,
  country: Storefront,
  limit: number,
): Promise<TrackResult[]> {
  const url = `https://itunes.apple.com/search?term=${encodeURIComponent(clean)}&country=${country}&entity=song&limit=${limit}`;
  const res = await fetch(url);
  if (!res.ok) {
    throw new Error(`iTunes 搜索失败 (${res.status})`);
  }
  const data = (await res.json()) as { results?: ItunesSong[] };
  return (data.results ?? [])
    .filter((item) => item.trackId && item.trackName)
    .map((item) => {
      const appleId = String(item.trackId);
      return {
        id: `apple:${appleId}`,
        platform: 'apple',
        title: item.trackName ?? '',
        artist: item.artistName ?? '',
        album: item.collectionName ?? '',
        durationSec: item.trackTimeMillis ? Math.round(item.trackTimeMillis / 1000) : undefined,
        artworkUrl: upgradeItunesArtwork(item.artworkUrl100),
        appleId,
      };
    });
}

export async function searchItunesTracks(
  term: string,
  country: Storefront = 'cn',
  limit = 10,
): Promise<TrackResult[]> {
  const clean = term.trim();
  if (!clean) return [];
  const primary = await queryItunesStore(clean, country, limit);
  if (primary.length > 0) return primary;

  // Fallback across JP / US storefronts so J-Pop / anime / global releases work on first click.
  const fallbacks: Storefront[] = ['jp', 'us'].filter((c): c is Storefront => c !== country);
  for (const fb of fallbacks) {
    const next = await queryItunesStore(clean, fb, limit);
    if (next.length > 0) return next;
  }
  return [];
}

export async function lookupItunesTrack(
  appleId: string,
  country: Storefront = 'cn',
): Promise<TrackResult | null> {
  const url = `https://itunes.apple.com/lookup?id=${encodeURIComponent(appleId)}&country=${country}&entity=song`;
  const res = await fetch(url);
  if (!res.ok) return null;
  const data = (await res.json()) as { results?: ItunesSong[] };
  const item = (data.results ?? []).find((entry) => entry.trackName);
  if (!item) return null;
  const id = String(item.trackId ?? appleId);
  return {
    id: `apple:${id}`,
    platform: 'apple',
    title: item.trackName ?? '',
    artist: item.artistName ?? '',
    album: item.collectionName ?? '',
    durationSec: item.trackTimeMillis ? Math.round(item.trackTimeMillis / 1000) : undefined,
    artworkUrl: upgradeItunesArtwork(item.artworkUrl100),
    appleId: id,
  };
}

export async function searchMusicBrainzCovers(query: string, limit = 8): Promise<TrackResult[]> {
  const clean = query.trim();
  if (!clean) return [];
  const url = `https://musicbrainz.org/ws/2/release/?query=${encodeURIComponent(clean)}&fmt=json&limit=${limit}`;
  const res = await fetch(url, { headers: { Accept: 'application/json' } });
  if (!res.ok) {
    throw new Error(`MusicBrainz 搜索失败 (${res.status})`);
  }
  const data = (await res.json()) as { releases?: MusicBrainzRelease[] };
  return (data.releases ?? []).map((rel) => {
    const artist = (rel['artist-credit'] ?? [])
      .map((a) => a.name ?? '')
      .filter(Boolean)
      .join(', ');
    return {
      id: `mb:${rel.id}`,
      platform: 'musicbrainz',
      title: rel.title,
      artist: artist || 'Unknown Artist',
      album: rel['release-group']?.title || rel.title,
      artworkUrl: `https://coverartarchive.org/release/${rel.id}/front-500`,
    };
  });
}

function loadCorsImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.decoding = 'async';
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('封面加载失败或受到跨域限制，可直接拖入/粘贴本地图片'));
    img.src = src;
  });
}

function drawCroppedSquare(
  source: CanvasImageSource,
  srcW: number,
  srcH: number,
  side: number,
): CanvasRenderingContext2D {
  const canvas = document.createElement('canvas');
  canvas.width = side;
  canvas.height = side;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) {
    throw new Error('无法创建离屏 Canvas 上下文');
  }
  const scale = Math.max(side / Math.max(1, srcW), side / Math.max(1, srcH));
  const dw = srcW * scale;
  const dh = srcH * scale;
  const dx = (side - dw) * 0.5;
  const dy = (side - dh) * 0.5;
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(source, dx, dy, dw, dh);
  return ctx;
}

export function buildCoverAssetsFromImage(img: HTMLImageElement, hasCover = true): CoverAssets {
  const w = img.naturalWidth || img.width || 512;
  const h = img.naturalHeight || img.height || 512;

  const ctx64 = drawCroppedSquare(img, w, h, 64);
  const rgba64 = new Uint8Array(ctx64.getImageData(0, 0, 64, 64).data.buffer);

  const ctx128 = drawCroppedSquare(img, w, h, 128);
  const rgba128 = new Uint8Array(ctx128.getImageData(0, 0, 128, 128).data.buffer);
  const blur128 = blurCoverBytes(rgba128, 128, 128);

  const exportSide = Math.min(1000, Math.max(w, h, 512));
  const ctxData = drawCroppedSquare(img, w, h, exportSide);
  const dataUrl = ctxData.canvas.toDataURL('image/png');

  return {
    image: img,
    dataUrl,
    rgba64,
    blur128,
    hasCover,
  };
}

export async function loadCoverAssetsFromUrl(url: string): Promise<CoverAssets> {
  const img = await loadCorsImage(url);
  return buildCoverAssetsFromImage(img, true);
}

export async function loadCoverAssetsFromBlob(blob: Blob): Promise<CoverAssets> {
  const objectUrl = URL.createObjectURL(blob);
  try {
    const img = await loadCorsImage(objectUrl);
    return buildCoverAssetsFromImage(img, true);
  } finally {
    URL.revokeObjectURL(objectUrl);
  }
}

/**
 * Generates an organic dark-indigo/amber procedural demo cover without external network requests.
 */
export async function createDemoCoverAssets(): Promise<CoverAssets> {
  const side = 512;
  const canvas = document.createElement('canvas');
  canvas.width = side;
  canvas.height = side;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas unavailable');

  const base = ctx.createLinearGradient(0, 0, side, side);
  base.addColorStop(0, '#0f1b38');
  base.addColorStop(0.48, '#263868');
  base.addColorStop(1, '#12192c');
  ctx.fillStyle = base;
  ctx.fillRect(0, 0, side, side);

  const warm = ctx.createRadialGradient(side * 0.72, side * 0.28, 18, side * 0.72, side * 0.28, 280);
  warm.addColorStop(0, 'rgba(255, 166, 98, 0.92)');
  warm.addColorStop(0.45, 'rgba(232, 88, 132, 0.52)');
  warm.addColorStop(1, 'rgba(20, 32, 68, 0)');
  ctx.fillStyle = warm;
  ctx.fillRect(0, 0, side, side);

  const cool = ctx.createRadialGradient(side * 0.28, side * 0.76, 12, side * 0.28, side * 0.76, 290);
  cool.addColorStop(0, 'rgba(84, 214, 255, 0.85)');
  cool.addColorStop(0.55, 'rgba(72, 114, 232, 0.42)');
  cool.addColorStop(1, 'rgba(15, 22, 42, 0)');
  ctx.fillStyle = cool;
  ctx.fillRect(0, 0, side, side);

  // Minimal vinyl horizon ring
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.22)';
  ctx.lineWidth = 2;
  ctx.beginPath();
  ctx.arc(side * 0.5, side * 0.5, side * 0.31, 0, Math.PI * 2);
  ctx.stroke();

  ctx.fillStyle = 'rgba(255, 255, 255, 0.14)';
  ctx.beginPath();
  ctx.arc(side * 0.5, side * 0.5, side * 0.11, 0, Math.PI * 2);
  ctx.fill();

  const dataUrl = canvas.toDataURL('image/png');
  const img = await loadCorsImage(dataUrl);
  return buildCoverAssetsFromImage(img, true);
}
