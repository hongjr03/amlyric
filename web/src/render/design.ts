/**
 * Shared design tokens and proportional corner radius helpers mirroring
 * `crates/core/src/design.rs`.
 */
export const DESIGN_TOKENS = {
  coverSize: 64,
  coverGlowPad: 26,
  padX: 14,
  padY: 8,
  relatedGap: 4,
  groupGap: 10,
  edgeMargin: 14,
  metaMaxWidth: 180,

  lineHeightRatio: 1.4,
  typeLead: 29,
  typeBacking: 18,
  typeStatus: 16,
  typeTranslation: 14,
  typeBackingTranslation: 12,
  typeMetaTitle: 14,
  typeMetaArtist: 13,
  typeMetaAlbum: 12.5,

  cornerRatio: 0.22,
  radiusMin: 6,
  bubbleRadiusMax: 16,
  artworkRadiusMax: 28,
  coverRadius: 14,
} as const;

export function surfaceRadius(width: number, height: number, scale = 1): number {
  const safeScale = Math.max(scale, 0.25);
  const minSide = Math.max(Math.min(width, height), 0);
  const minR = DESIGN_TOKENS.radiusMin * safeScale;
  const maxR = DESIGN_TOKENS.bubbleRadiusMax * safeScale;
  const raw = Math.round(minSide * DESIGN_TOKENS.cornerRatio);
  return Math.min(Math.max(raw, minR), maxR, minSide * 0.5);
}

export function artworkRadius(side: number): number {
  const clamped = Math.max(side, 0);
  const raw = Math.min(
    clamped * DESIGN_TOKENS.cornerRatio,
    DESIGN_TOKENS.coverRadius + Math.max(clamped - DESIGN_TOKENS.coverSize, 0) * 0.065,
  );
  return Math.min(
    Math.max(Math.round(raw), DESIGN_TOKENS.radiusMin),
    DESIGN_TOKENS.artworkRadiusMax,
    clamped * 0.5,
  );
}

export function concentricRadius(outerRadius: number, inset: number): number {
  return Math.max(outerRadius - inset, DESIGN_TOKENS.radiusMin);
}

export function innerStrokeRadius(outerRadius: number, strokeInset = 0.5): number {
  return Math.max(outerRadius - strokeInset, 1);
}
