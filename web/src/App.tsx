import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { parseMusicLink } from './providers/links';
import {
  fetchAmllByPlatformId,
  parseFlexibleLyricsInput,
  searchAmllLyrics,
  searchLrcLibLyrics,
  ttmlToLineItems,
} from './providers/lyrics';
import {
  createDemoCoverAssets,
  loadCoverAssetsFromBlob,
  loadCoverAssetsFromUrl,
  lookupItunesTrack,
  searchItunesTracks,
  searchMusicBrainzCovers,
} from './providers/tracks';
import type {
  CoverAssets,
  LyricCandidate,
  LyricLineItem,
  LyricSourceKind,
  Storefront,
  TrackResult,
  TrackSourceKind,
} from './providers/types';
import { renderSceneToCanvas, renderSceneToPngBlob } from './render/canvas';
import { computeCardScene } from './render/layout';
import { buildSceneSvg } from './render/svg';
import type {
  CardMetadata,
  CardStyleConfig,
  CardTemplate,
  CoverAlign,
  CoverSide,
  OuterFrameMode,
  PreviewBackdrop,
  SvgBgMode,
} from './render/types';
import {
  computeVoiceTones,
  ensureWasmReady,
  extractCoverPalette,
  renderAuroraFieldBytes,
  renderCoverGlowBytes,
  type CoverPalette,
} from './wasmBridge';

const DEMO_TTML = `<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
  <head><metadata>
    <ttm:agent type="person" xml:id="v1"/>
    <ttm:agent type="person" xml:id="v2"/>
  </metadata></head>
  <body>
    <p begin="0s" end="4s" ttm:agent="v1">夜の海に溶けてゆく淡い光<span ttm:role="x-translation" xml:lang="zh-CN">消融在夜海里的微弱光芒</span></p>
    <p begin="4s" end="8s" ttm:agent="v1">指先が覚えている夏の温度<span ttm:role="x-translation" xml:lang="zh-CN">指尖依然记得那年夏天的温度</span></p>
    <p begin="8s" end="12s" ttm:agent="v2">声にならない想いだけ空へ浮かぶ<span ttm:role="x-translation" xml:lang="zh-CN">唯有无法言说的心意浮向夜空</span></p>
    <p begin="12s" end="16s" ttm:agent="v1">同じ星を見上げていた<span ttm:role="x-translation" xml:lang="zh-CN">我们曾仰望着同一颗星</span></p>
  </body>
</tt>`;

const DEFAULT_STYLE: CardStyleConfig = {
  template: 'bubbles',
  coverSide: 'left',
  coverAlign: 'top',
  splitTranslationBubble: true,
  showTrackInfo: true,
  metaMaxWidth: 180,
  bubbleMaxWidth: 400,
  flow: 2.4,
  energy: 0.45,
  glow: 0.35,
  fontScale: 1.0,
  radius: 14,
  showTranslation: true,
  showAlbum: true,
  showFooter: false,
  footerText: 'Apple Music · amlyric',
  outerFrame: 'transparent',
  svgBgMode: 'aurora-embed',
  previewBackdrop: 'checker',
  exportScale: 2,
};

function rgbToHex([r, g, b]: [number, number, number]): string {
  const ch = (v: number) =>
    Math.max(0, Math.min(255, Math.round(v * 255)))
      .toString(16)
      .padStart(2, '0');
  return `#${ch(r)}${ch(g)}${ch(b)}`;
}

function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function safeFilename(title: string, artist: string, ext: string): string {
  const raw = [title.trim(), artist.trim()].filter(Boolean).join('-') || 'amlyric-card';
  const base = raw.replace(/[\\/:*?"<>|]/g, '_').trim() || 'amlyric-card';
  return `${base}.${ext}`;
}

export default function App() {
  const [wasmReady, setWasmReady] = useState(false);
  const [wasmError, setWasmError] = useState<string | null>(null);

  const [query, setQuery] = useState('');
  const [storefront, setStorefront] = useState<Storefront>('cn');
  const [trackSource, setTrackSource] = useState<TrackSourceKind>('apple');
  const [searchingTracks, setSearchingTracks] = useState(false);
  const [trackResults, setTrackResults] = useState<TrackResult[]>([]);

  const [meta, setMeta] = useState<CardMetadata>({
    title: '夜海と夏の名残',
    artist: 'amlyric Studio',
    album: 'Aurora Acoustics',
  });
  const [coverAssets, setCoverAssets] = useState<CoverAssets | null>(null);
  const [loadingCover, setLoadingCover] = useState(false);

  const [lyricSource, setLyricSource] = useState<LyricSourceKind>('amll');
  const [searchingLyrics, setSearchingLyrics] = useState(false);
  const [candidates, setCandidates] = useState<LyricCandidate[]>([]);
  const [activeCandidateId, setActiveCandidateId] = useState<string>('');
  const [lines, setLines] = useState<LyricLineItem[]>([]);
  const [rawTtml, setRawTtml] = useState<string>(DEMO_TTML);
  const [manualText, setManualText] = useState(
    '夜の海に溶けてゆく淡い光 || 消融在夜海里的微弱光芒\n指先が覚えている夏の温度 || 指尖依然记得那年夏天的温度\n声にならない想いだけ空へ浮かぶ || 唯有无法言说的心意浮向夜空\n同じ星を見上げていた || 我们曾仰望着同一颗星',
  );

  const [style, setStyle] = useState<CardStyleConfig>(DEFAULT_STYLE);
  const [statusMsg, setStatusMsg] = useState<string>('');
  const [notice, setNotice] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);

  const previewCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const coverInputRef = useRef<HTMLInputElement | null>(null);
  const lyricFileInputRef = useRef<HTMLInputElement | null>(null);
  const knownIdsRef = useRef<{ appleId?: string; ncmId?: string; qqId?: string }>({});

  const flashNotice = useCallback((kind: 'ok' | 'err', text: string) => {
    setNotice({ kind, text });
  }, []);

  useEffect(() => {
    if (!notice) return;
    const id = window.setTimeout(() => setNotice(null), 3500);
    return () => window.clearTimeout(id);
  }, [notice]);

  // Initialize WASM engine + demo artwork & demo TTML lyrics
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        await ensureWasmReady();
        const demoCover = await createDemoCoverAssets();
        const parsed = ttmlToLineItems(DEMO_TTML);
        if (cancelled) return;
        setCoverAssets(demoCover);
        if (parsed) {
          setLines(parsed.lines);
        }
        setWasmReady(true);
      } catch (err) {
        if (!cancelled) {
          setWasmError(err instanceof Error ? err.message : 'WASM 初始化失败');
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Global clipboard paste support for local cover images (zero CORS!)
  useEffect(() => {
    const onPaste = async (e: ClipboardEvent) => {
      const items = e.clipboardData?.items;
      if (!items) return;
      for (const item of items) {
        if (item.type.startsWith('image/')) {
          const blob = item.getAsFile();
          if (!blob) continue;
          try {
            const next = await loadCoverAssetsFromBlob(blob);
            setCoverAssets(next);
            flashNotice('ok', '已从剪贴板导入封面并重新计算 OKLab 配色');
          } catch (err) {
            flashNotice('err', err instanceof Error ? err.message : '剪贴板图片解析失败');
          }
          break;
        }
      }
    };
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
  }, [flashNotice]);

  const palette: CoverPalette = useMemo(() => {
    if (!wasmReady || !coverAssets) {
      return {
        monochrome: false,
        tones: [
          [0.24, 0.28, 0.42],
          [0.2, 0.34, 0.46],
          [0.36, 0.25, 0.34],
          [0.18, 0.22, 0.32],
          [0.28, 0.3, 0.4],
          [0.16, 0.2, 0.28],
          [0.32, 0.28, 0.36],
          [0.14, 0.17, 0.24],
        ],
      };
    }
    return extractCoverPalette(coverAssets.rgba64, 64, 64);
  }, [wasmReady, coverAssets]);

  const voiceToneMap = useMemo(() => {
    if (!wasmReady || !coverAssets || !rawTtml.trim()) return {};
    return computeVoiceTones(coverAssets.rgba64, 64, 64, rawTtml).map;
  }, [wasmReady, coverAssets, rawTtml]);

  const renderAssets = useMemo(() => {
    if (!wasmReady || !coverAssets) return null;
    const auroraCols = style.template === 'bubbles' ? 240 : 120;
    const auroraRows = style.template === 'bubbles' ? 200 : 140;
    const coverGlowSide = 128;
    const auroraFieldBytes = renderAuroraFieldBytes(
      coverAssets.blur128,
      auroraCols,
      auroraRows,
      style.flow,
      style.glow * 0.85,
      style.energy,
    );
    const coverGlowBytes = renderCoverGlowBytes(
      coverAssets.blur128,
      coverGlowSide,
      coverAssets.hasCover,
      style.glow * 0.85,
      style.energy,
    );
    return {
      cover: coverAssets,
      auroraFieldBytes,
      auroraCols,
      auroraRows,
      coverGlowBytes,
      coverGlowSide,
    };
  }, [wasmReady, coverAssets, style.template, style.flow, style.glow, style.energy]);

  const scene = useMemo(() => {
    return computeCardScene({
      meta,
      lines,
      palette,
      voiceToneMap,
      style,
    });
  }, [meta, lines, palette, voiceToneMap, style]);

  // Repaint live preview canvas whenever scene/assets change
  useEffect(() => {
    const canvas = previewCanvasRef.current;
    if (!canvas || !renderAssets) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    renderSceneToCanvas(canvas, scene, renderAssets, dpr);
  }, [scene, renderAssets]);

  const applyCandidate = useCallback((cand: LyricCandidate) => {
    setActiveCandidateId(cand.id);
    setLines(cand.lines);
    setRawTtml(cand.rawTtml ?? '');
    setManualText(
      cand.lines
        .map((l) => (l.translation ? `${l.text} || ${l.translation}` : l.text))
        .join('\n'),
    );
  }, []);

  const runLyricSearch = useCallback(
    async (
      source: LyricSourceKind,
      searchTerm: string,
      ids?: { appleId?: string; ncmId?: string; qqId?: string },
    ) => {
      if (source === 'manual') return;
      setSearchingLyrics(true);
      setStatusMsg(source === 'amll' ? '正在查询 AMLL TTML 歌词库…' : '正在查询 LRCLIB…');
      try {
        const found =
          source === 'amll'
            ? await searchAmllLyrics(searchTerm, ids)
            : await searchLrcLibLyrics(searchTerm);
        setCandidates(found);
        if (found.length > 0) {
          applyCandidate(found[0]);
          flashNotice('ok', `找到 ${found.length} 份歌词候选（已加载首选）`);
        } else {
          flashNotice(
            'err',
            source === 'amll'
              ? 'AMLL 暂无匹配，可切换 LRCLIB 或手动粘贴歌词'
              : 'LRCLIB 暂无匹配，可切换 AMLL 或手动粘贴歌词',
          );
        }
      } catch (err) {
        flashNotice('err', err instanceof Error ? err.message : '歌词检索失败');
      } finally {
        setSearchingLyrics(false);
        setStatusMsg('');
      }
    },
    [applyCandidate, flashNotice],
  );

  const selectTrack = useCallback(
    async (track: TrackResult) => {
      setMeta({
        title: track.title,
        artist: track.artist,
        album: track.album,
      });
      knownIdsRef.current = {
        appleId: track.appleId,
        ncmId: track.ncmId,
        qqId: track.qqId,
      };
      if (track.artworkUrl) {
        setLoadingCover(true);
        try {
          const assets = await loadCoverAssetsFromUrl(track.artworkUrl);
          setCoverAssets(assets);
        } catch (err) {
          flashNotice('err', err instanceof Error ? err.message : '封面加载受限，可粘贴本地封面');
        } finally {
          setLoadingCover(false);
        }
      }
      if (lyricSource !== 'manual') {
        await runLyricSearch(
          lyricSource,
          `${track.title} ${track.artist}`,
          knownIdsRef.current,
        );
      }
    },
    [flashNotice, lyricSource, runLyricSearch],
  );

  const handleTrackSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = query.trim();
    if (!raw) return;

    const parsedLink = parseMusicLink(raw);
    setSearchingTracks(true);
    setStatusMsg('正在解析歌曲信息…');
    try {
      if (parsedLink) {
        if (parsedLink.platform === 'apple') {
          const sf = (parsedLink.country as Storefront) || storefront;
          const track = await lookupItunesTrack(parsedLink.id, sf);
          if (track) {
            setTrackResults([track]);
            await selectTrack(track);
            return;
          }
          knownIdsRef.current = { appleId: parsedLink.id };
          const direct = await fetchAmllByPlatformId('apple', parsedLink.id, 'Apple Music 链接');
          if (direct) {
            setCandidates([direct]);
            applyCandidate(direct);
            flashNotice('ok', '已从 AMLL 加载该 Apple Music 链接对应 TTML 歌词');
          } else {
            flashNotice('err', '未在 iTunes/AMLL 找到该链接曲目');
          }
          return;
        }

        // Netease / QQ link -> direct AMLL TTML lookup by track ID
        knownIdsRef.current =
          parsedLink.platform === 'ncm'
            ? { ncmId: parsedLink.id }
            : { qqId: parsedLink.id };
        const direct = await fetchAmllByPlatformId(
          parsedLink.platform,
          parsedLink.id,
          parsedLink.platform === 'ncm' ? '网易云音乐' : 'QQ 音乐',
        );
        if (direct) {
          setLyricSource('amll');
          setCandidates([direct]);
          applyCandidate(direct);
          flashNotice(
            'ok',
            '已直连 AMLL 拉取到该链接的 TTML 歌词（封面可通过下方搜索或粘贴图片补充）',
          );
        } else {
          flashNotice('err', 'AMLL 暂无此链接 ID 对应的逐词文件，可改用歌名搜索或手动粘贴');
        }
        return;
      }

      const list =
        trackSource === 'apple'
          ? await searchItunesTracks(raw, storefront, 10)
          : await searchMusicBrainzCovers(raw, 8);
      setTrackResults(list);
      if (list.length === 0) {
        flashNotice('err', '未搜到匹配歌曲/封面，可切换曲库地区或直接搜索歌词');
      } else {
        await selectTrack(list[0]);
      }
    } catch (err) {
      flashNotice('err', err instanceof Error ? err.message : '搜索失败');
    } finally {
      setSearchingTracks(false);
      setStatusMsg('');
    }
  };

  const handleUploadCover = async (file?: File) => {
    if (!file) return;
    setLoadingCover(true);
    try {
      const next = await loadCoverAssetsFromBlob(file);
      setCoverAssets(next);
      flashNotice('ok', '已载入本地封面，OKLab 配色与极光已同步更新');
    } catch (err) {
      flashNotice('err', err instanceof Error ? err.message : '封面读取失败');
    } finally {
      setLoadingCover(false);
    }
  };

  const handleUploadLyricFile = async (file?: File) => {
    if (!file) return;
    const text = await file.text();
    const parsed = parseFlexibleLyricsInput(text);
    setLyricSource('manual');
    setManualText(text);
    setLines(parsed.lines);
    setRawTtml(parsed.rawTtml ?? '');
    flashNotice('ok', `已导入 ${file.name}（解析出 ${parsed.lines.length} 行）`);
  };

  const handleApplyManualLyrics = (nextText: string) => {
    setManualText(nextText);
    const parsed = parseFlexibleLyricsInput(nextText);
    setLines(parsed.lines);
    setRawTtml(parsed.rawTtml ?? '');
  };

  const toggleLine = (id: string) => {
    setLines((prev) =>
      prev.map((item) => (item.id === id ? { ...item, selected: !item.selected } : item)),
    );
  };

  const selectRange = (mode: 'top4' | 'all' | 'none') => {
    setLines((prev) => {
      let kept = 0;
      return prev.map((item) => {
        if (mode === 'all') return { ...item, selected: true };
        if (mode === 'none') return { ...item, selected: false };
        const pick = kept < 4 && !item.text.startsWith('(') && item.text.trim().length > 0;
        if (pick) kept += 1;
        return { ...item, selected: pick };
      });
    });
  };

  const handleExportPng = async () => {
    if (!renderAssets) return;
    try {
      const blob = await renderSceneToPngBlob(scene, renderAssets, style.exportScale);
      downloadBlob(blob, safeFilename(meta.title, meta.artist, 'png'));
      flashNotice('ok', `已导出 ${style.exportScale}x 透明气泡 PNG`);
    } catch (err) {
      flashNotice('err', err instanceof Error ? err.message : 'PNG 导出失败');
    }
  };

  const handleCopyPng = async () => {
    if (!renderAssets) return;
    try {
      const blob = await renderSceneToPngBlob(scene, renderAssets, style.exportScale);
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
      flashNotice('ok', `已复制 ${style.exportScale}x PNG 到剪贴板`);
    } catch {
      flashNotice('err', '当前浏览器环境限制剪贴板写入，请使用「导出 PNG」');
    }
  };

  const handleExportSvg = () => {
    if (!renderAssets) return;
    const svg = buildSceneSvg(scene, renderAssets);
    const blob = new Blob([svg], { type: 'image/svg+xml;charset=utf-8' });
    downloadBlob(blob, safeFilename(meta.title, meta.artist, 'svg'));
    flashNotice('ok', '已导出独立自包含 SVG 文件');
  };

  return (
    <div className="studio-shell">
      <header className="topbar">
        <div className="brand">
          <span className="brand-dot" />
          <div>
            <h1>amlyric Studio</h1>
            <p>纯前端 Apple Music 歌词分享图生成器 · PNG / SVG 导出</p>
          </div>
        </div>
        <div className="topbar-meta">
          <span className={`pill ${wasmReady ? 'pill-ready' : 'pill-warn'}`}>
            {wasmError ? `WASM 错误: ${wasmError}` : wasmReady ? 'amlyric-core WASM 已就绪' : '正在加载 WASM…'}
          </span>
          {statusMsg && <span className="pill pill-busy">{statusMsg}</span>}
        </div>
      </header>

      {notice && (
        <div className={`toast ${notice.kind === 'err' ? 'toast-err' : 'toast-ok'}`}>
          {notice.text}
        </div>
      )}

      <main className="workspace">
        <section className="controls-column">
          {/* 1. Track & Cover */}
          <div className="panel">
            <div className="panel-head">
              <h2>1. 歌曲与专辑封面</h2>
              <div className="segmented compact">
                <button
                  type="button"
                  className={trackSource === 'apple' ? 'active' : ''}
                  onClick={() => setTrackSource('apple')}
                >
                  Apple Music
                </button>
                <button
                  type="button"
                  className={trackSource === 'musicbrainz' ? 'active' : ''}
                  onClick={() => setTrackSource('musicbrainz')}
                >
                  Cover Art Archive
                </button>
              </div>
            </div>

            <form className="search-row" onSubmit={handleTrackSearch}>
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="搜歌名/歌手，或贴 Apple / 网易云 / QQ 音乐链接…"
              />
              {trackSource === 'apple' && (
                <select
                  value={storefront}
                  onChange={(e) => setStorefront(e.target.value as Storefront)}
                  aria-label="Apple Music 曲库地区"
                >
                  <option value="cn">CN</option>
                  <option value="hk">HK</option>
                  <option value="tw">TW</option>
                  <option value="jp">JP</option>
                  <option value="us">US</option>
                </select>
              )}
              <button type="submit" className="btn-primary" disabled={searchingTracks}>
                {searchingTracks ? '搜索中…' : '搜索'}
              </button>
            </form>

            {trackResults.length > 0 && (
              <div className="track-strip">
                {trackResults.map((track) => (
                  <button
                    key={track.id}
                    type="button"
                    className={`track-chip ${meta.title === track.title && meta.artist === track.artist ? 'active' : ''}`}
                    onClick={() => selectTrack(track)}
                  >
                    {track.artworkUrl && (
                      <img src={track.artworkUrl} alt="" crossOrigin="anonymous" />
                    )}
                    <span>
                      <strong>{track.title}</strong>
                      <small>{track.artist}</small>
                    </span>
                  </button>
                ))}
              </div>
            )}

            <div className="meta-grid">
              <label>
                <span>歌名</span>
                <input
                  type="text"
                  value={meta.title}
                  onChange={(e) => setMeta((m) => ({ ...m, title: e.target.value }))}
                />
              </label>
              <label>
                <span>歌手</span>
                <input
                  type="text"
                  value={meta.artist}
                  onChange={(e) => setMeta((m) => ({ ...m, artist: e.target.value }))}
                />
              </label>
              <label>
                <span>专辑</span>
                <input
                  type="text"
                  value={meta.album}
                  onChange={(e) => setMeta((m) => ({ ...m, album: e.target.value }))}
                />
              </label>
            </div>

            <div className="cover-actions">
              <input
                ref={coverInputRef}
                type="file"
                accept="image/*"
                hidden
                onChange={(e) => handleUploadCover(e.target.files?.[0])}
              />
              <button
                type="button"
                className="btn-ghost"
                disabled={loadingCover}
                onClick={() => coverInputRef.current?.click()}
              >
                {loadingCover ? '封面处理中…' : '上传本地封面'}
              </button>
              <span className="hint">也支持直接 Ctrl+V 粘贴剪贴板图片</span>
            </div>
          </div>

          {/* 2. Lyrics Source & Picker */}
          <div className="panel">
            <div className="panel-head">
              <h2>2. 歌词来源与选句</h2>
              <div className="segmented compact">
                <button
                  type="button"
                  className={lyricSource === 'amll' ? 'active' : ''}
                  onClick={() => {
                    setLyricSource('amll');
                    const q = query.trim() || `${meta.title} ${meta.artist}`;
                    runLyricSearch('amll', q, knownIdsRef.current);
                  }}
                >
                  AMLL TTML
                </button>
                <button
                  type="button"
                  className={lyricSource === 'lrclib' ? 'active' : ''}
                  onClick={() => {
                    setLyricSource('lrclib');
                    const q = query.trim() || `${meta.title} ${meta.artist}`;
                    runLyricSearch('lrclib', q);
                  }}
                >
                  LRCLIB
                </button>
                <button
                  type="button"
                  className={lyricSource === 'manual' ? 'active' : ''}
                  onClick={() => setLyricSource('manual')}
                >
                  手动 / 文件
                </button>
              </div>
            </div>

            {lyricSource !== 'manual' && (
              <div className="lyric-search-bar">
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={searchingLyrics}
                  onClick={() =>
                    runLyricSearch(
                      lyricSource,
                      query.trim() || `${meta.title} ${meta.artist}`,
                      knownIdsRef.current,
                    )
                  }
                >
                  {searchingLyrics ? '检索歌词中…' : `用当前歌名重新搜索 ${lyricSource.toUpperCase()}`}
                </button>
                {candidates.length > 0 && (
                  <div className="candidate-list">
                    {candidates.map((cand) => (
                      <button
                        key={cand.id}
                        type="button"
                        className={`cand-pill ${activeCandidateId === cand.id ? 'active' : ''}`}
                        onClick={() => applyCandidate(cand)}
                      >
                        <strong>{cand.label}</strong>
                        <span>{cand.detail}</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}

            {lyricSource === 'manual' && (
              <div className="manual-box">
                <div className="manual-toolbar">
                  <span className="hint">支持直接粘贴 TTML、LRC，或「原文 || 翻译」</span>
                  <input
                    ref={lyricFileInputRef}
                    type="file"
                    accept=".ttml,.xml,.lrc,.txt"
                    hidden
                    onChange={(e) => handleUploadLyricFile(e.target.files?.[0])}
                  />
                  <button
                    type="button"
                    className="btn-ghost"
                    onClick={() => lyricFileInputRef.current?.click()}
                  >
                    导入 .ttml / .lrc
                  </button>
                </div>
                <textarea
                  rows={6}
                  value={manualText}
                  onChange={(e) => handleApplyManualLyrics(e.target.value)}
                  placeholder="每行一句，可用 || 分隔翻译，例如：&#10;夜の海に溶けてゆく淡い光 || 消融在夜海里的微弱光芒"
                />
              </div>
            )}

            <div className="picker-bar">
              <span>已选 {lines.filter((l) => l.selected).length} / {lines.length} 句</span>
              <div className="picker-actions">
                <button type="button" onClick={() => selectRange('top4')}>前 4 句</button>
                <button type="button" onClick={() => selectRange('all')}>全选</button>
                <button type="button" onClick={() => selectRange('none')}>清空</button>
              </div>
            </div>

            <div className="lyric-picker">
              {lines.map((line) => (
                <button
                  key={line.id}
                  type="button"
                  className={`lyric-row ${line.selected ? 'selected' : ''}`}
                  onClick={() => toggleLine(line.id)}
                >
                  <span className="check-indicator">{line.selected ? '✓' : ''}</span>
                  <div className="lyric-row-text">
                    <div>
                      {line.text}
                      {line.agents.length > 0 && (
                        <em className="agent-badge">{line.agents.join(',')}</em>
                      )}
                    </div>
                    {line.translation && <small>{line.translation}</small>}
                  </div>
                </button>
              ))}
            </div>
          </div>

          {/* 3. Visual & Layout Tuning */}
          <div className="panel">
            <div className="panel-head">
              <h2>3. 气泡版式与极光视觉</h2>
              <div className="segmented compact">
                {(['bubbles', 'poster'] as CardTemplate[]).map((tpl) => (
                  <button
                    key={tpl}
                    type="button"
                    className={style.template === tpl ? 'active' : ''}
                    onClick={() =>
                      setStyle((s) => ({
                        ...s,
                        template: tpl,
                        radius: tpl === 'bubbles' ? 14 : 28,
                      }))
                    }
                  >
                    {tpl === 'bubbles' ? '透明气泡（桌面同款）' : '极光海报卡'}
                  </button>
                ))}
              </div>
            </div>

            {style.template === 'bubbles' && (
              <div className="bubble-subbar">
                <div className="segmented compact">
                  {(['left', 'right'] as CoverSide[]).map((side) => (
                    <button
                      key={side}
                      type="button"
                      className={style.coverSide === side ? 'active' : ''}
                      onClick={() => setStyle((s) => ({ ...s, coverSide: side }))}
                    >
                      {side === 'left' ? '封面在左' : '封面在右'}
                    </button>
                  ))}
                </div>
                <div className="segmented compact">
                  {(['top', 'center', 'bottom'] as CoverAlign[]).map((align) => (
                    <button
                      key={align}
                      type="button"
                      className={style.coverAlign === align ? 'active' : ''}
                      onClick={() => setStyle((s) => ({ ...s, coverAlign: align }))}
                    >
                      {align === 'top' ? '顶对齐' : align === 'center' ? '居中' : '底对齐'}
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="slider-grid">
              <label>
                <div className="slider-head">
                  <span>极光旋转 Flow ({style.flow.toFixed(2)})</span>
                  <button
                    type="button"
                    className="mini-btn"
                    onClick={() =>
                      setStyle((s) => ({ ...s, flow: Number((Math.random() * 14).toFixed(2)) }))
                    }
                  >
                    随机一帧
                  </button>
                </div>
                <input
                  type="range"
                  min={0}
                  max={14}
                  step={0.05}
                  value={style.flow}
                  onChange={(e) => setStyle((s) => ({ ...s, flow: Number(e.target.value) }))}
                />
              </label>

              <label>
                <span>封面背光与辉光 ({Math.round(style.glow * 100)}%)</span>
                <input
                  type="range"
                  min={0}
                  max={1}
                  step={0.02}
                  value={style.glow}
                  onChange={(e) => setStyle((s) => ({ ...s, glow: Number(e.target.value) }))}
                />
              </label>

              <label>
                <span>字号缩放 ({Math.round(style.fontScale * 100)}%)</span>
                <input
                  type="range"
                  min={0.8}
                  max={1.35}
                  step={0.02}
                  value={style.fontScale}
                  onChange={(e) => setStyle((s) => ({ ...s, fontScale: Number(e.target.value) }))}
                />
              </label>

              {style.template === 'bubbles' ? (
                <>
                  <label>
                    <span>歌词气泡最大宽度 ({style.bubbleMaxWidth}px)</span>
                    <input
                      type="range"
                      min={280}
                      max={600}
                      step={10}
                      value={style.bubbleMaxWidth}
                      onChange={(e) =>
                        setStyle((s) => ({ ...s, bubbleMaxWidth: Number(e.target.value) }))
                      }
                    />
                  </label>
                  <label>
                    <span>曲目信息气泡宽度 ({style.metaMaxWidth}px)</span>
                    <input
                      type="range"
                      min={120}
                      max={260}
                      step={5}
                      value={style.metaMaxWidth}
                      onChange={(e) =>
                        setStyle((s) => ({ ...s, metaMaxWidth: Number(e.target.value) }))
                      }
                    />
                  </label>
                </>
              ) : (
                <label>
                  <span>卡片圆角 ({style.radius}px)</span>
                  <input
                    type="range"
                    min={12}
                    max={44}
                    step={1}
                    value={style.radius}
                    onChange={(e) => setStyle((s) => ({ ...s, radius: Number(e.target.value) }))}
                  />
                </label>
              )}
            </div>

            <div className="toggle-row">
              <label className="check-label">
                <input
                  type="checkbox"
                  checked={style.showTranslation}
                  onChange={(e) => setStyle((s) => ({ ...s, showTranslation: e.target.checked }))}
                />
                <span>显示翻译</span>
              </label>
              {style.template === 'bubbles' && (
                <>
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={style.splitTranslationBubble}
                      onChange={(e) =>
                        setStyle((s) => ({ ...s, splitTranslationBubble: e.target.checked }))
                      }
                    />
                    <span>独立翻译小气泡</span>
                  </label>
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={style.showTrackInfo}
                      onChange={(e) => setStyle((s) => ({ ...s, showTrackInfo: e.target.checked }))}
                    />
                    <span>封面侧曲目三联气泡</span>
                  </label>
                </>
              )}
              <label className="check-label">
                <input
                  type="checkbox"
                  checked={style.showAlbum}
                  onChange={(e) => setStyle((s) => ({ ...s, showAlbum: e.target.checked }))}
                />
                <span>显示专辑名</span>
              </label>
              <label className="check-label">
                <input
                  type="checkbox"
                  checked={style.showFooter}
                  onChange={(e) => setStyle((s) => ({ ...s, showFooter: e.target.checked }))}
                />
                <span>底部落款</span>
              </label>
            </div>

            <div className="select-grid">
              <label>
                <span>导出背景</span>
                <select
                  value={style.outerFrame}
                  onChange={(e) =>
                    setStyle((s) => ({ ...s, outerFrame: e.target.value as OuterFrameMode }))
                  }
                >
                  <option value="transparent">纯透明 PNG / SVG 底</option>
                  <option value="soft-dark">附带深夜渐变底色</option>
                  <option value="cover-tint">附带封面 OKLab 色调底</option>
                </select>
              </label>

              <label>
                <span>SVG 背景模式</span>
                <select
                  value={style.svgBgMode}
                  onChange={(e) =>
                    setStyle((s) => ({ ...s, svgBgMode: e.target.value as SvgBgMode }))
                  }
                >
                  <option value="aurora-embed">内嵌同款极光底图（推荐）</option>
                  <option value="vector-mesh">纯矢量 Mesh 渐变（更小体积）</option>
                </select>
              </label>

              {style.showFooter && (
                <label className="full-span">
                  <span>落款文案</span>
                  <input
                    type="text"
                    value={style.footerText}
                    onChange={(e) => setStyle((s) => ({ ...s, footerText: e.target.value }))}
                  />
                </label>
              )}
            </div>
          </div>
        </section>

        {/* Right: Live Preview + Export Bar */}
        <aside className="preview-column">
          <div className="preview-sticky">
            <div className="export-bar">
              <div className="scale-group">
                <span>导出倍率</span>
                <div className="segmented compact">
                  {([1, 2, 3] as const).map((sc) => (
                    <button
                      key={sc}
                      type="button"
                      className={style.exportScale === sc ? 'active' : ''}
                      onClick={() => setStyle((s) => ({ ...s, exportScale: sc }))}
                    >
                      {sc}x
                    </button>
                  ))}
                </div>
                <div className="segmented compact">
                  {(['checker', 'dark', 'light'] as PreviewBackdrop[]).map((bg) => (
                    <button
                      key={bg}
                      type="button"
                      className={style.previewBackdrop === bg ? 'active' : ''}
                      onClick={() => setStyle((s) => ({ ...s, previewBackdrop: bg }))}
                    >
                      {bg === 'checker' ? '透明底' : bg === 'dark' ? '深底预览' : '浅底预览'}
                    </button>
                  ))}
                </div>
              </div>
              <div className="export-buttons">
                <button
                  type="button"
                  className="btn-primary"
                  disabled={!renderAssets}
                  onClick={handleExportPng}
                >
                  导出 PNG
                </button>
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={!renderAssets}
                  onClick={handleCopyPng}
                >
                  复制 PNG
                </button>
                <button
                  type="button"
                  className="btn-ghost"
                  disabled={!renderAssets}
                  onClick={handleExportSvg}
                >
                  导出 SVG
                </button>
              </div>
            </div>

            <div className={`stage-checkerboard stage-${style.previewBackdrop}`}>
              <canvas
                ref={previewCanvasRef}
                className="preview-canvas"
                aria-label="透明歌词气泡实时预览"
              />
            </div>

            <div className="palette-strip">
              <span className="palette-label">
                OKLab 提取色调 ({palette.monochrome ? '单色阶梯' : '彩色簇'})
              </span>
              <div className="swatches">
                {palette.tones.map((tone, idx) => {
                  const hex = rgbToHex(tone);
                  return (
                    <span
                      key={idx}
                      className="swatch"
                      style={{ backgroundColor: hex }}
                      title={hex}
                    />
                  );
                })}
              </div>
              <span className="dims-badge">
                {scene.width} × {scene.height} pt · {scene.width * style.exportScale} ×{' '}
                {scene.height * style.exportScale} px
              </span>
            </div>
          </div>
        </aside>
      </main>
    </div>
  );
}
