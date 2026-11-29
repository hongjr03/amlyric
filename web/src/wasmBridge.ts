import init, {
  blur_cover,
  extract_palette_json,
  neutral_blur,
  parse_ttml_json,
  render_aurora_field,
  render_cover_glow_straight,
  voice_tones_json,
} from './wasm/amlyric_wasm';

export interface CoverPalette {
  monochrome: boolean;
  tones: [number, number, number][];
}

export interface ParsedLine {
  begin_ms: number;
  end_ms: number;
  text: string;
  translation: string | null;
  key: string;
  agents: string[];
  is_background: boolean;
  background: ParsedLine[];
}

export interface ParsedLyrics {
  lang: string;
  agents: string[];
  lines: ParsedLine[];
}

export interface VoiceTonesMap {
  monochrome: boolean;
  map: Record<string, [number, number, number]>;
}

let readyPromise: Promise<void> | null = null;

export function ensureWasmReady(): Promise<void> {
  if (!readyPromise) {
    readyPromise = init().then(() => undefined);
  }
  return readyPromise;
}

export function blurCoverBytes(rgba128: Uint8Array, width: number, height: number): Uint8Array {
  return blur_cover(rgba128, width, height);
}

export function neutralBlurBytes(): Uint8Array {
  return neutral_blur();
}

export function renderAuroraFieldBytes(
  blurRgba: Uint8Array,
  columns: number,
  rows: number,
  flow: number,
  beat: number,
  energy: number,
): Uint8Array {
  return render_aurora_field(blurRgba, columns, rows, flow, beat, energy);
}

export function renderCoverGlowBytes(
  blurRgba: Uint8Array,
  side: number,
  hasCover: boolean,
  beat: number,
  energy: number,
): Uint8Array {
  return render_cover_glow_straight(blurRgba, side, hasCover, beat, energy);
}

export function extractCoverPalette(rgba64: Uint8Array, width: number, height: number): CoverPalette {
  const json = extract_palette_json(rgba64, width, height);
  return JSON.parse(json) as CoverPalette;
}

export function parseTtml(xml: string): ParsedLyrics | null {
  try {
    const json = parse_ttml_json(xml);
    return JSON.parse(json) as ParsedLyrics;
  } catch {
    return null;
  }
}

export function computeVoiceTones(
  rgba64: Uint8Array,
  width: number,
  height: number,
  ttmlXml: string,
): VoiceTonesMap {
  try {
    const json = voice_tones_json(rgba64, width, height, ttmlXml);
    return JSON.parse(json) as VoiceTonesMap;
  } catch {
    return { monochrome: false, map: {} };
  }
}
