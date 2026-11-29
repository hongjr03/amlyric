import { parseTtml } from '../wasmBridge';
import type { LyricCandidate, LyricLineItem } from './types';

interface AmllIndexRecord {
  id: string;
  metadata: [string, string[]][];
  rawLyricFile?: string;
}

interface LrcLibRecord {
  id: number;
  trackName?: string;
  artistName?: string;
  albumName?: string;
  duration?: number;
  syncedLyrics?: string | null;
  plainLyrics?: string | null;
}

const AMLL_BASES = [
  'https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main',
  'https://cdn.jsdelivr.net/gh/amll-dev/amll-ttml-db@main',
];

let cachedAmllIndex: AmllIndexRecord[] | null = null;
let amllIndexPromise: Promise<AmllIndexRecord[]> | null = null;

function makeLineId(idx: number): string {
  return `line-${idx}-${Math.random().toString(36).slice(2, 7)}`;
}

function defaultSelection(lines: Omit<LyricLineItem, 'selected'>[]): LyricLineItem[] {
  let count = 0;
  return lines.map((line) => {
    const pick = count < 4 && !line.text.startsWith('(') && line.text.trim().length > 0;
    if (pick) count += 1;
    return { ...line, selected: pick };
  });
}

export function ttmlToLineItems(xml: string): { lines: LyricLineItem[]; agents: string[] } | null {
  const parsed = parseTtml(xml);
  if (!parsed || parsed.lines.length === 0) return null;
  const items = defaultSelection(
    parsed.lines.map((line, idx) => ({
      id: makeLineId(idx),
      text: line.text.trim(),
      translation: line.translation?.trim() ?? '',
      agents: line.agents,
      beginMs: line.begin_ms,
    })),
  );
  return { lines: items, agents: parsed.agents };
}

export function parseLrcText(raw: string): LyricLineItem[] {
  const timestampRe = /^\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]\s*(.*)$/;
  const rows: { beginMs?: number; text: string }[] = [];

  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const match = trimmed.match(timestampRe);
    if (match) {
      const min = Number(match[1]);
      const sec = Number(match[2]);
      const frac = match[3] ? Number(match[3].padEnd(3, '0').slice(0, 3)) : 0;
      const body = match[4].trim();
      if (!body) continue;
      rows.push({ beginMs: min * 60_000 + sec * 1000 + frac, text: body });
    } else if (!/^\[[a-zA-Z]+:.*\]$/.test(trimmed)) {
      rows.push({ text: trimmed });
    }
  }

  // Collapse adjacent lines sharing identical timestamps into bilingual translation pairs.
  const merged: Omit<LyricLineItem, 'selected'>[] = [];
  for (let i = 0; i < rows.length; i += 1) {
    const curr = rows[i];
    const next = rows[i + 1];
    if (curr.beginMs !== undefined && next?.beginMs === curr.beginMs) {
      merged.push({
        id: makeLineId(merged.length),
        text: curr.text,
        translation: next.text,
        agents: [],
        beginMs: curr.beginMs,
      });
      i += 1;
    } else {
      merged.push({
        id: makeLineId(merged.length),
        text: curr.text,
        translation: '',
        agents: [],
        beginMs: curr.beginMs,
      });
    }
  }
  return defaultSelection(merged);
}

/**
 * Parses pasted TTML, LRC, `original || translation`, or plain lyric lines.
 */
export function parseFlexibleLyricsInput(raw: string): {
  lines: LyricLineItem[];
  rawTtml?: string;
  agents?: string[];
} {
  const trimmed = raw.trim();
  if (!trimmed) return { lines: [] };

  if (trimmed.startsWith('<')) {
    const ttml = ttmlToLineItems(trimmed);
    if (ttml) {
      return { lines: ttml.lines, rawTtml: trimmed, agents: ttml.agents };
    }
  }

  if (/\[\d{1,3}:\d{2}/.test(trimmed)) {
    return { lines: parseLrcText(trimmed) };
  }

  const plain: Omit<LyricLineItem, 'selected'>[] = [];
  for (const row of trimmed.split(/\r?\n/)) {
    const line = row.trim();
    if (!line) continue;
    const parts = line.split(/\s*\|\|\s*/);
    plain.push({
      id: makeLineId(plain.length),
      text: parts[0].trim(),
      translation: parts[1]?.trim() ?? '',
      agents: [],
    });
  }
  return { lines: defaultSelection(plain) };
}

async function fetchTextWithFallback(paths: string[]): Promise<string | null> {
  for (const base of AMLL_BASES) {
    for (const rel of paths) {
      try {
        const res = await fetch(`${base}/${rel}`);
        if (res.ok) {
          return await res.text();
        }
      } catch {
        // try next mirror/path
      }
    }
  }
  return null;
}

export async function fetchAmllByPlatformId(
  platform: 'apple' | 'ncm' | 'qq',
  id: string,
  labelPrefix = '',
): Promise<LyricCandidate | null> {
  const folder =
    platform === 'apple' ? 'am-lyrics' : platform === 'ncm' ? 'ncm-lyrics' : 'qq-lyrics';
  const xml = await fetchTextWithFallback([`${folder}/${encodeURIComponent(id)}.ttml`]);
  if (!xml) return null;
  const parsed = ttmlToLineItems(xml);
  if (!parsed) return null;
  return {
    id: `amll:${platform}:${id}`,
    source: 'amll',
    label: labelPrefix ? `${labelPrefix} · AMLL 逐词 TTML` : `AMLL ${folder}/${id}.ttml`,
    detail: `共 ${parsed.lines.length} 行${parsed.lines.some((l) => l.translation) ? ' · 含翻译' : ''}${parsed.agents.length > 1 ? ` · ${parsed.agents.length} 声部` : ''}`,
    lines: parsed.lines,
    rawTtml: xml,
    voiceAgents: parsed.agents,
  };
}

function metaValues(record: AmllIndexRecord, key: string): string[] {
  const found = record.metadata.find(([k]) => k === key);
  return found ? found[1] : [];
}

async function loadAmllIndex(): Promise<AmllIndexRecord[]> {
  if (cachedAmllIndex) return cachedAmllIndex;
  if (!amllIndexPromise) {
    amllIndexPromise = (async () => {
      const text = await fetchTextWithFallback(['am-lyrics/index.jsonl']);
      if (!text) return [];
      const records: AmllIndexRecord[] = [];
      for (const line of text.split('\n')) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        try {
          records.push(JSON.parse(trimmed) as AmllIndexRecord);
        } catch {
          // skip malformed line
        }
      }
      cachedAmllIndex = records;
      return records;
    })();
  }
  return amllIndexPromise;
}

export async function searchAmllLyrics(
  query: string,
  knownIds?: { appleId?: string; ncmId?: string; qqId?: string },
): Promise<LyricCandidate[]> {
  const results: LyricCandidate[] = [];

  if (knownIds?.appleId) {
    const direct = await fetchAmllByPlatformId('apple', knownIds.appleId, 'Apple ID 精确匹配');
    if (direct) results.push(direct);
  }
  if (knownIds?.ncmId) {
    const direct = await fetchAmllByPlatformId('ncm', knownIds.ncmId, '网易云 ID 精确匹配');
    if (direct) results.push(direct);
  }
  if (knownIds?.qqId) {
    const direct = await fetchAmllByPlatformId('qq', knownIds.qqId, 'QQ 音乐 ID 精确匹配');
    if (direct) results.push(direct);
  }

  const tokens = query
    .toLowerCase()
    .split(/\s+/)
    .map((t) => t.trim())
    .filter(Boolean);
  if (tokens.length === 0) return results;

  const index = await loadAmllIndex();
  const seen = new Set(results.map((r) => r.id));
  const matches: { score: number; rec: AmllIndexRecord; name: string; artists: string }[] = [];

  for (const rec of index) {
    const name = metaValues(rec, 'musicName')[0] ?? '';
    const artists = metaValues(rec, 'artists').join(' ');
    const album = metaValues(rec, 'album')[0] ?? '';
    const haystack = `${name} ${artists} ${album}`.toLowerCase();
    if (!tokens.every((t) => haystack.includes(t))) continue;

    let score = 1;
    if (name.toLowerCase() === tokens[0]) score += 3;
    if (tokens.some((t) => artists.toLowerCase().includes(t))) score += 2;
    matches.push({ score, rec, name, artists });
  }

  matches.sort((a, b) => b.score - a.score);
  for (const item of matches.slice(0, 6)) {
    const cid = `amll:apple:${item.rec.id}`;
    if (seen.has(cid)) continue;
    seen.add(cid);
    const paths = [`am-lyrics/${encodeURIComponent(item.rec.id)}.ttml`];
    if (item.rec.rawLyricFile) {
      paths.push(`raw-lyrics/${encodeURIComponent(item.rec.rawLyricFile)}`);
    }
    const xml = await fetchTextWithFallback(paths);
    if (!xml) continue;
    const parsed = ttmlToLineItems(xml);
    if (!parsed) continue;
    results.push({
      id: cid,
      source: 'amll',
      label: `${item.name || item.rec.id} — ${item.artists || 'AMLL'}`,
      detail: `AMLL TTML · ${parsed.lines.length} 行${parsed.lines.some((l) => l.translation) ? ' · 含翻译' : ''}`,
      lines: parsed.lines,
      rawTtml: xml,
      voiceAgents: parsed.agents,
    });
  }
  return results;
}

export async function searchLrcLibLyrics(query: string): Promise<LyricCandidate[]> {
  const clean = query.trim();
  if (!clean) return [];
  const res = await fetch(`https://lrclib.net/api/search?q=${encodeURIComponent(clean)}`);
  if (!res.ok) {
    throw new Error(`LRCLIB 查询失败 (${res.status})`);
  }
  const data = (await res.json()) as LrcLibRecord[];
  const out: LyricCandidate[] = [];
  for (const item of data.slice(0, 8)) {
    const raw = item.syncedLyrics || item.plainLyrics;
    if (!raw) continue;
    const lines = item.syncedLyrics ? parseLrcText(raw) : parseFlexibleLyricsInput(raw).lines;
    if (lines.length === 0) continue;
    out.push({
      id: `lrclib:${item.id}`,
      source: 'lrclib',
      label: `${item.trackName ?? 'Unknown'} — ${item.artistName ?? ''}`,
      detail: `${item.syncedLyrics ? '同步歌词' : '纯文本'} · ${lines.length} 行${item.albumName ? ` · ${item.albumName}` : ''}`,
      lines,
    });
  }
  return out;
}
