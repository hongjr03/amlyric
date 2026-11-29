export type Storefront = 'cn' | 'hk' | 'tw' | 'jp' | 'us';

export type TrackSourceKind = 'apple' | 'musicbrainz';

export type LyricSourceKind = 'amll' | 'lrclib' | 'manual';

export interface TrackResult {
  id: string;
  platform: 'apple' | 'ncm' | 'qq' | 'musicbrainz';
  title: string;
  artist: string;
  album: string;
  durationSec?: number;
  artworkUrl?: string;
  appleId?: string;
  ncmId?: string;
  qqId?: string;
}

export interface CoverAssets {
  image: HTMLImageElement;
  dataUrl: string;
  rgba64: Uint8Array;
  blur128: Uint8Array;
  hasCover: boolean;
}

export interface LyricLineItem {
  id: string;
  text: string;
  translation: string;
  agents: string[];
  beginMs?: number;
  selected: boolean;
}

export interface LyricCandidate {
  id: string;
  source: LyricSourceKind;
  label: string;
  detail: string;
  lines: LyricLineItem[];
  rawTtml?: string;
  voiceAgents?: string[];
}
