import type { CoverAssets, LyricLineItem } from '../providers/types';
import type { CoverPalette } from '../wasmBridge';

export type CardTemplate = 'bubbles' | 'poster';
export type OuterFrameMode = 'transparent' | 'soft-dark' | 'cover-tint';
export type SvgBgMode = 'aurora-embed' | 'vector-mesh';
export type CoverSide = 'left' | 'right';
export type CoverAlign = 'top' | 'center' | 'bottom';
export type PreviewBackdrop = 'checker' | 'dark' | 'light';

export interface CardStyleConfig {
  template: CardTemplate;
  coverSide: CoverSide;
  coverAlign: CoverAlign;
  splitTranslationBubble: boolean;
  showTrackInfo: boolean;
  metaMaxWidth: number;
  bubbleMaxWidth: number;
  flow: number;
  energy: number;
  glow: number;
  fontScale: number;
  radius: number;
  showTranslation: boolean;
  showAlbum: boolean;
  showFooter: boolean;
  footerText: string;
  outerFrame: OuterFrameMode;
  svgBgMode: SvgBgMode;
  previewBackdrop: PreviewBackdrop;
  exportScale: 1 | 2 | 3;
}

export interface CardMetadata {
  title: string;
  artist: string;
  album: string;
}

export interface PositionedTextLine {
  text: string;
  x: number;
  y: number; // baseline Y in logical px
  fontSize: number;
  fontWeight: number;
  color: string;
  align?: 'left' | 'right';
}

export interface LyricBlockScene {
  x: number;
  y: number;
  w: number;
  h: number;
  r: number;
  uvRect: [number, number, number, number];
  tint?: [number, number, number];
  drawBubble: boolean;
  subordinate?: boolean;
  coverSide: CoverSide;
  lines: PositionedTextLine[];
}

export interface CardScene {
  width: number;
  height: number;
  card?: { x: number; y: number; w: number; h: number; r: number };
  auroraBounds: { x: number; y: number; w: number; h: number };
  cover: { x: number; y: number; size: number; r: number; glowPad: number };
  dividerY?: number;
  metaLines: PositionedTextLine[];
  lyricBlocks: LyricBlockScene[];
  footerLine?: {
    text: string;
    x: number;
    y: number;
    fontSize: number;
    align: 'left' | 'right';
    color: string;
  };
  fontFamily: string;
  palette: CoverPalette;
  style: CardStyleConfig;
}

export interface RenderAssets {
  cover: CoverAssets;
  auroraFieldBytes: Uint8Array;
  auroraCols: number;
  auroraRows: number;
  coverGlowBytes: Uint8Array;
  coverGlowSide: number;
}

export interface LayoutInput {
  meta: CardMetadata;
  lines: LyricLineItem[];
  palette: CoverPalette;
  voiceToneMap: Record<string, [number, number, number]>;
  style: CardStyleConfig;
}
