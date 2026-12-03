import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type DragEvent,
  type FormEvent,
  type WheelEvent as ReactWheelEvent,
} from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { AuroraBackdrop } from './components/AuroraBackdrop';
import {
  ArrowLeftIcon,
  CheckIcon,
  CopyIcon,
  DownloadIcon,
  ImageUpIcon,
  MusicNoteIcon,
  SearchIcon,
  XIcon,
} from './components/Icons';
import { LyricWheelStage, type VerticalDirection } from './components/LyricWheelStage';
import { parseMusicLink } from './providers/links';
import {
  fetchAmllByPlatformId,
  parseFlexibleLyricsInput,
  searchAmllLyrics,
  searchLrcLibLyrics,
} from './providers/lyrics';
import {
  createDemoCoverAssets,
  createProceduralCoverAssets,
  fetchShowcaseAlbumArtwork,
  loadCoverAssetsFromBlob,
  loadCoverAssetsFromUrl,
  lookupItunesTrack,
  searchItunesTracks,
  searchMusicBrainzCovers,
  SHOWCASE_ALBUMS,
  type ShowcaseAlbumMeta,
} from './providers/tracks';
import type {
  CoverAssets,
  LyricLineItem,
  LyricSourceKind,
  Storefront,
  TrackResult,
} from './providers/types';
import { renderAuroraDataUrl, renderCoverGlowDataUrl } from './render/auroraSurface';
import { renderSceneToPngBlob } from './render/canvas';
import { computeCardScene } from './render/layout';
import { buildSceneSvg } from './render/svg';
import type { CardMetadata, CardStyleConfig, CoverSide, RenderAssets } from './render/types';
import {
  computeVoiceTones,
  ensureWasmReady,
  extractCoverPalette,
  renderAuroraFieldBytes,
  renderCoverGlowBytes,
  type CoverPalette,
} from './wasmBridge';

type Stage = 'carousel' | 'search' | 'results' | 'compose';

interface ShowcaseSlot {
  meta: ShowcaseAlbumMeta;
  artworkUrl?: string;
  coverAssets: CoverAssets | null;
  coverGlowUrl: string;
}

const EXPORT_BASE_STYLE: CardStyleConfig = {
  template: 'bubbles',
  coverSide: 'left',
  coverAlign: 'bottom',
  splitTranslationBubble: true,
  showTrackInfo: true,
  metaMaxWidth: 180,
  bubbleMaxWidth: 400,
  flow: 2.4,
  energy: 0.22,
  glow: 0.22,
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

function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1200);
}

function safeFilename(title: string, artist: string, ext: string): string {
  const raw = [title.trim(), artist.trim()].filter(Boolean).join('-') || 'amlyric-card';
  const cleaned = raw.replace(/[\\/:*?"<>|]/g, '-').slice(0, 64);
  return `${cleaned}.${ext}`;
}

export default function App() {
  const [wasmReady, setWasmReady] = useState(false);
  const [stage, setStage] = useState<Stage>('carousel');

  // Act 1: 6 built-in Apple Music / iTunes showcase albums carousel
  const [showcase, setShowcase] = useState<ShowcaseSlot[]>(() =>
    SHOWCASE_ALBUMS.map((meta) => ({
      meta,
      coverAssets: null,
      coverGlowUrl: '',
    })),
  );
  const [carouselIndex, setCarouselIndex] = useState(0);

  // Act 2 & 3: Search card back & horizontal album wall results
  const [searchQuery, setSearchQuery] = useState('');
  const [storefront, setStorefront] = useState<Storefront>('cn');
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [searchResults, setSearchResults] = useState<TrackResult[]>([]);
  const [pickingTrackId, setPickingTrackId] = useState<string | null>(null);

  // Act 4 & 5: Locked cover + iPhone picker wheel + 4-quadrant direction
  const [activeTrack, setActiveTrack] = useState<TrackResult | null>(null);
  const [meta, setMeta] = useState<CardMetadata>({ title: '', artist: '', album: '' });
  const [activeCover, setActiveCover] = useState<CoverAssets | null>(null);
  const [activePalette, setActivePalette] = useState<CoverPalette>({
    monochrome: false,
    tones: [[0.55, 0.65, 0.85]],
  });
  const [auroraUrl, setAuroraUrl] = useState('');
  const [coverGlowUrl, setCoverGlowUrl] = useState('');

  const [lines, setLines] = useState<LyricLineItem[]>([]);
  const [voiceToneMap, setVoiceToneMap] = useState<Record<string, [number, number, number]>>({});
  const [lyricSource, setLyricSource] = useState<LyricSourceKind>('amll');
  const [loadingLyrics, setLoadingLyrics] = useState(false);
  const [selRange, setSelRange] = useState<{ start: number; end: number }>({ start: 0, end: 0 });
  const [snapNonce, setSnapNonce] = useState(0);

  const [coverSide, setCoverSide] = useState<CoverSide>('left');
  const [coverAlign, setCoverAlign] = useState<VerticalDirection>('bottom');
  const [showTrackInfo, setShowTrackInfo] = useState(true);
  const [previewExportOnly, setPreviewExportOnly] = useState(false);

  // Manual lyric edit sheet & subtle toast feedback
  const [manualOpen, setManualOpen] = useState(false);
  const [manualText, setManualText] = useState('');
  const [copiedNotice, setCopiedNotice] = useState(false);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const albumWallRef = useRef<HTMLDivElement | null>(null);
  const lyricsRequestId = useRef(0);

  // Initialize WASM engine & progressively load the 6 showcase covers
  useEffect(() => {
    let cancelled = false;

    ensureWasmReady().then(async () => {
      if (cancelled) return;
      setWasmReady(true);

      // Seed procedural fallback covers first so Act 1 appears instantaneously
      const seeded = await Promise.all(
        SHOWCASE_ALBUMS.map(async (item) => {
          const fallback = await createProceduralCoverAssets(item.accent);
          return {
            meta: item,
            coverAssets: fallback,
            coverGlowUrl: renderCoverGlowDataUrl(fallback.blur128, true),
          } satisfies ShowcaseSlot;
        }),
      );
      if (cancelled) return;
      setShowcase(seeded);

      // Fetch real 1000×1000 iTunes album artwork URLs in the background
      try {
        const resolved = await fetchShowcaseAlbumArtwork();
        if (cancelled) return;

        resolved.forEach(async (entry, idx) => {
          if (!entry.artworkUrl) return;
          try {
            const assets = await loadCoverAssetsFromUrl(entry.artworkUrl);
            if (cancelled) return;
            const glow = renderCoverGlowDataUrl(assets.blur128, true);
            setShowcase((prev) =>
              prev.map((slot, sIdx) =>
                sIdx === idx
                  ? {
                      meta: entry,
                      artworkUrl: entry.artworkUrl,
                      coverAssets: assets,
                      coverGlowUrl: glow,
                    }
                  : slot,
              ),
            );
          } catch {
            // Keep procedural fallback if single artwork CDN request fails
          }
        });
      } catch {
        // Offline fallback already seeded cleanly
      }
    });

    return () => {
      cancelled = true;
    };
  }, []);

  // Auto-advance the idle showcase carousel every 4.8s
  useEffect(() => {
    if (stage !== 'carousel') return;
    const timer = window.setInterval(() => {
      setCarouselIndex((i) => (i + 1) % SHOWCASE_ALBUMS.length);
    }, 4800);
    return () => window.clearInterval(timer);
  }, [stage]);

  // Auto-focus search input when flipping card to back
  useEffect(() => {
    if (stage !== 'search') return;
    const id = window.setTimeout(() => {
      searchInputRef.current?.focus();
      searchInputRef.current?.select();
    }, 220);
    return () => window.clearTimeout(id);
  }, [stage]);

  // Escape closes search/manual overlay cleanly
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (manualOpen) {
        setManualOpen(false);
      } else if (stage === 'search') {
        setStage(activeTrack ? 'compose' : 'carousel');
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [stage, manualOpen, activeTrack]);

  const applyCoverAssets = useCallback((cover: CoverAssets, rawTtml?: string) => {
    setActiveCover(cover);
    setActivePalette(extractCoverPalette(cover.rgba64, 64, 64));
    setAuroraUrl(renderAuroraDataUrl(cover.blur128, 2.4));
    setCoverGlowUrl(renderCoverGlowDataUrl(cover.blur128, cover.hasCover));
    if (rawTtml) {
      setVoiceToneMap(computeVoiceTones(cover.rgba64, 64, 64, rawTtml).map);
    } else {
      setVoiceToneMap({});
    }
  }, []);

  const currentShowcase = showcase[carouselIndex] ?? showcase[0];

  const backdropBlur = useMemo(() => {
    if (stage === 'compose' || (stage === 'search' && activeCover)) {
      return activeCover?.blur128 ?? currentShowcase?.coverAssets?.blur128 ?? null;
    }
    return currentShowcase?.coverAssets?.blur128 ?? activeCover?.blur128 ?? null;
  }, [stage, activeCover, currentShowcase]);

  const flashNotice = useCallback((msg: string) => {
    setStatusNotice(msg);
    window.setTimeout(() => {
      setStatusNotice((curr) => (curr === msg ? null : curr));
    }, 2400);
  }, []);

  const loadLyricsForTrack = useCallback(
    async (
      track: TrackResult,
      coverForTones: CoverAssets,
      preferredSource: 'amll' | 'lrclib',
    ) => {
      const reqId = ++lyricsRequestId.current;
      setLoadingLyrics(true);

      try {
        const query = `${track.title} ${track.artist}`.trim();
        let nextLines: LyricLineItem[] = [];
        let resolvedSource: LyricSourceKind = preferredSource;
        let rawTtml: string | undefined;

        if (preferredSource === 'amll') {
          const amll = await searchAmllLyrics(query, {
            appleId: track.appleId,
            ncmId: track.ncmId,
            qqId: track.qqId,
          });
          if (amll.length > 0) {
            nextLines = amll[0].lines;
            rawTtml = amll[0].rawTtml;
            resolvedSource = 'amll';
          } else {
            const lrc = await searchLrcLibLyrics(query);
            if (lrc.length > 0) {
              nextLines = lrc[0].lines;
              resolvedSource = 'lrclib';
            }
          }
        } else {
          const lrc = await searchLrcLibLyrics(query);
          if (lrc.length > 0) {
            nextLines = lrc[0].lines;
            resolvedSource = 'lrclib';
          } else {
            const amll = await searchAmllLyrics(query, {
              appleId: track.appleId,
              ncmId: track.ncmId,
              qqId: track.qqId,
            });
            if (amll.length > 0) {
              nextLines = amll[0].lines;
              rawTtml = amll[0].rawTtml;
              resolvedSource = 'amll';
            }
          }
        }

        if (reqId !== lyricsRequestId.current) return;

        setLyricSource(resolvedSource);
        setLines(nextLines);
        const initialEnd = nextLines.length > 1 ? 1 : 0;
        setSelRange({ start: 0, end: Math.max(0, initialEnd) });
        setSnapNonce((n) => n + 1);

        if (rawTtml) {
          setVoiceToneMap(computeVoiceTones(coverForTones.rgba64, 64, 64, rawTtml).map);
        } else {
          setVoiceToneMap({});
        }
        setManualText(
          nextLines
            .map((l) => (l.translation ? `${l.text} || ${l.translation}` : l.text))
            .join('\n'),
        );
      } catch {
        if (reqId !== lyricsRequestId.current) return;
        setLines([]);
      } finally {
        if (reqId === lyricsRequestId.current) {
          setLoadingLyrics(false);
        }
      }
    },
    [],
  );

  // Act 3 -> Act 4: Select an album cover from the album wall
  const handlePickTrack = useCallback(
    async (track: TrackResult, preferredSource: 'amll' | 'lrclib' = 'amll') => {
      if (!wasmReady) return;
      setPickingTrackId(track.id);
      try {
        let cover: CoverAssets;
        if (track.artworkUrl) {
          try {
            cover = await loadCoverAssetsFromUrl(track.artworkUrl);
          } catch {
            cover = await createDemoCoverAssets();
          }
        } else {
          cover = await createDemoCoverAssets();
        }

        setActiveTrack(track);
        setMeta({
          title: track.title,
          artist: track.artist,
          album: track.album,
        });
        applyCoverAssets(cover);
        setManualOpen(false);
        setStage('compose');
        void loadLyricsForTrack(track, cover, preferredSource);
      } finally {
        setPickingTrackId(null);
      }
    },
    [applyCoverAssets, loadLyricsForTrack, wasmReady],
  );

  // Act 2 -> Act 3: Execute search from card back
  const handleSearchSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const clean = searchQuery.trim();
    if (!clean || searching || !wasmReady) return;

    setSearching(true);
    setSearchError(null);

    try {
      const link = parseMusicLink(clean);
      if (link) {
        if (link.platform === 'apple') {
          const track = await lookupItunesTrack(
            link.id,
            (link.country as Storefront | undefined) ?? storefront,
          );
          if (track) {
            await handlePickTrack(track, 'amll');
            return;
          }
        } else {
          const direct = await fetchAmllByPlatformId(link.platform, link.id);
          if (direct) {
            const cover = activeCover ?? (await createDemoCoverAssets());
            setActiveTrack({
              id: `${link.platform}:${link.id}`,
              platform: link.platform,
              title: activeTrack?.title || `${link.platform.toUpperCase()} #${link.id}`,
              artist: activeTrack?.artist || '',
              album: activeTrack?.album || '',
              ncmId: link.platform === 'ncm' ? link.id : undefined,
              qqId: link.platform === 'qq' ? link.id : undefined,
            });
            setLines(direct.lines);
            setLyricSource('amll');
            setSelRange({ start: 0, end: direct.lines.length > 1 ? 1 : 0 });
            setSnapNonce((n) => n + 1);
            applyCoverAssets(cover, direct.rawTtml);
            setStage('compose');
            return;
          }
        }
      }

      let found = await searchItunesTracks(clean, storefront, 14);
      if (found.length === 0) {
        found = await searchMusicBrainzCovers(clean, 10);
      }
      if (found.length === 0) {
        setSearchError('未找到相关曲目，换个关键词试试');
        return;
      }

      setSearchResults(found);
      setStage('results');
    } catch (err) {
      setSearchError(err instanceof Error ? err.message : '搜索失败，请稍后重试');
    } finally {
      setSearching(false);
    }
  };

  // Replace cover with local dropped/pasted/selected image
  const handleCoverFileBlob = useCallback(
    async (blob: Blob) => {
      if (!wasmReady) return;
      try {
        const cover = await loadCoverAssetsFromBlob(blob);
        applyCoverAssets(cover);
        if (!activeTrack) {
          const customTrack: TrackResult = {
            id: `local:${Date.now()}`,
            platform: 'apple',
            title: meta.title || '自定义曲目',
            artist: meta.artist || '',
            album: meta.album || '',
          };
          setActiveTrack(customTrack);
          setMeta({ title: customTrack.title, artist: customTrack.artist, album: customTrack.album });
          setManualOpen(true);
          setStage('compose');
        }
        flashNotice('已更换本地封面');
      } catch (err) {
        flashNotice(err instanceof Error ? err.message : '图片读取失败');
      }
    },
    [activeTrack, applyCoverAssets, flashNotice, meta.album, meta.artist, meta.title, wasmReady],
  );

  const handleFileInput = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) void handleCoverFileBlob(file);
    e.target.value = '';
  };

  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      const items = e.clipboardData?.items;
      if (!items) return;
      for (const item of items) {
        if (item.type.startsWith('image/')) {
          const blob = item.getAsFile();
          if (blob) {
            void handleCoverFileBlob(blob);
            return;
          }
        }
      }
    };
    window.addEventListener('paste', onPaste);
    return () => window.removeEventListener('paste', onPaste);
  }, [handleCoverFileBlob]);

  const handleDrop = (e: DragEvent<HTMLDivElement>) => {
    const file = e.dataTransfer?.files?.[0];
    if (file && file.type.startsWith('image/')) {
      e.preventDefault();
      void handleCoverFileBlob(file);
    }
  };

  // Act 4 contiguous-only selection handler
  const handleSelectLine = useCallback(
    (idx: number) => {
      if (lines.length === 0) return;
      setSelRange((prev) => {
        if (idx === prev.start - 1) {
          return { start: idx, end: prev.end };
        }
        if (idx === prev.end + 1) {
          return { start: prev.start, end: idx };
        }
        if (prev.end > prev.start && idx === prev.start) {
          return { start: idx + 1, end: prev.end };
        }
        if (prev.end > prev.start && idx === prev.end) {
          return { start: prev.start, end: idx - 1 };
        }
        // Non-adjacent line starts a fresh contiguous head and snaps it cleanly to the cover
        setSnapNonce((n) => n + 1);
        return { start: idx, end: idx };
      });
    },
    [lines.length],
  );

  const handleSwitchSource = (next: LyricSourceKind) => {
    if (next === 'manual') {
      setManualOpen((open) => !open);
      return;
    }
    setManualOpen(false);
    if (activeTrack && activeCover) {
      void loadLyricsForTrack(activeTrack, activeCover, next);
    }
  };

  const applyManualEdits = () => {
    const parsed = parseFlexibleLyricsInput(manualText);
    setLyricSource('manual');
    setLines(parsed.lines);
    setSelRange({ start: 0, end: parsed.lines.length > 1 ? 1 : 0 });
    setSnapNonce((n) => n + 1);
    if (parsed.rawTtml && activeCover) {
      setVoiceToneMap(computeVoiceTones(activeCover.rgba64, 64, 64, parsed.rawTtml).map);
    }
    setManualOpen(false);
  };

  const buildExportBundle = useCallback(() => {
    if (!activeCover) return null;
    const style: CardStyleConfig = {
      ...EXPORT_BASE_STYLE,
      coverSide,
      coverAlign,
      showTrackInfo,
    };
    const markedLines = lines.map((l, idx) => ({
      ...l,
      selected: idx >= selRange.start && idx <= selRange.end,
    }));
    const scene = computeCardScene({
      meta,
      lines: markedLines,
      palette: activePalette,
      voiceToneMap,
      style,
    });
    const assets: RenderAssets = {
      cover: activeCover,
      auroraFieldBytes: renderAuroraFieldBytes(
        activeCover.blur128,
        320,
        220,
        style.flow,
        0,
        style.energy,
      ),
      auroraCols: 320,
      auroraRows: 220,
      coverGlowBytes: renderCoverGlowBytes(
        activeCover.blur128,
        128,
        activeCover.hasCover,
        0,
        style.glow,
      ),
      coverGlowSide: 128,
    };
    return { scene, assets, scale: style.exportScale };
  }, [activeCover, activePalette, coverAlign, coverSide, lines, meta, selRange, showTrackInfo, voiceToneMap]);

  const handleExportPng = async () => {
    const bundle = buildExportBundle();
    if (!bundle) return;
    const blob = await renderSceneToPngBlob(bundle.scene, bundle.assets, bundle.scale);
    downloadBlob(blob, safeFilename(meta.title, meta.artist, 'png'));
  };

  const handleCopyPng = async () => {
    const bundle = buildExportBundle();
    if (!bundle) return;
    try {
      const blob = await renderSceneToPngBlob(bundle.scene, bundle.assets, bundle.scale);
      if (navigator.clipboard && 'ClipboardItem' in window) {
        await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
        setCopiedNotice(true);
        window.setTimeout(() => setCopiedNotice(false), 1800);
        return;
      }
      downloadBlob(blob, safeFilename(meta.title, meta.artist, 'png'));
    } catch {
      flashNotice('剪贴板写入受限，请直接下载 PNG');
    }
  };

  const handleExportSvg = () => {
    const bundle = buildExportBundle();
    if (!bundle) return;
    const svgText = buildSceneSvg(bundle.scene, bundle.assets);
    const blob = new Blob([svgText], { type: 'image/svg+xml;charset=utf-8' });
    downloadBlob(blob, safeFilename(meta.title, meta.artist, 'svg'));
  };

  // Horizontal mouse-wheel scrolling in Act 3 album wall
  const handleAlbumWallWheel = (e: ReactWheelEvent<HTMLDivElement>) => {
    const el = albumWallRef.current;
    if (!el || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
    el.scrollLeft += e.deltaY;
  };

  const showFlipCard = stage === 'carousel' || stage === 'search';
  const heroCoverUrl =
    stage === 'search' && activeCover
      ? activeCover.dataUrl
      : currentShowcase?.coverAssets?.dataUrl ?? '';
  const heroGlowUrl =
    stage === 'search' && activeCover ? coverGlowUrl : currentShowcase?.coverGlowUrl ?? '';

  return (
    <div
      className="studio-viewport"
      onDragOver={(e) => e.preventDefault()}
      onDrop={handleDrop}
    >
      <AuroraBackdrop blur128={backdropBlur} wasmReady={wasmReady} />

      <input
        ref={fileInputRef}
        type="file"
        accept="image/*"
        className="visually-hidden"
        onChange={handleFileInput}
      />

      {/* Backdrop click closes Act 2 search card */}
      {stage === 'search' && (
        <div
          className="search-scrim"
          onClick={() => setStage(activeTrack ? 'compose' : 'carousel')}
          aria-hidden="true"
        />
      )}

      {/* Act 1 & Act 2: Single Centered Rounded Cover <-> 3D Flipped Search Back */}
      <AnimatePresence>
        {showFlipCard && (
          <motion.div
            key="hero-stage"
            className="hero-center-stage"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.25 }}
          >
            <div className="flip-perspective">
              <motion.div
                layoutId="flip-card-hero"
                className={`flip-card ${stage === 'search' ? 'is-flipped' : ''}`}
                initial={false}
                animate={{
                  rotateY: stage === 'search' ? 180 : 0,
                  width: stage === 'search' ? 348 : 248,
                  height: stage === 'search' ? 348 : 248,
                }}
                transition={{
                  type: 'spring',
                  stiffness: 290,
                  damping: 28,
                  mass: 0.78,
                }}
              >
                {/* Cover Glow Halo strictly outside the clipped artwork frame */}
                {heroGlowUrl && (
                  <img
                    src={heroGlowUrl}
                    alt=""
                    className="hero-cover-glow"
                    draggable={false}
                  />
                )}

                {/* FRONT FACE: Single rounded album cover with inner Gaussian blur crossfade */}
                <div
                  className="card-face card-face-front"
                  onClick={() => stage === 'carousel' && setStage('search')}
                  role="button"
                  tabIndex={stage === 'carousel' ? 0 : -1}
                  aria-label="点击封面翻面搜索歌曲或专辑"
                  onKeyDown={(e) => {
                    if (stage === 'carousel' && (e.key === 'Enter' || e.key === ' ')) {
                      e.preventDefault();
                      setStage('search');
                    }
                  }}
                >
                  <div className="hero-cover-frame">
                    <AnimatePresence mode="sync" initial={false}>
                      {heroCoverUrl && (
                        <motion.img
                          key={
                            stage === 'search' && activeCover
                              ? `active-${activeTrack?.id ?? 'custom'}`
                              : `${currentShowcase.meta.collectionId}-${currentShowcase.artworkUrl ? 'hd' : 'seed'}`
                          }
                          src={heroCoverUrl}
                          alt={currentShowcase?.meta.title ?? ''}
                          className="hero-cover-img"
                          draggable={false}
                          initial={{ opacity: 0, filter: 'blur(22px)', scale: 1.07 }}
                          animate={{ opacity: 1, filter: 'blur(0px)', scale: 1 }}
                          exit={{ opacity: 0, filter: 'blur(22px)', scale: 1.05 }}
                          transition={{ duration: 0.95, ease: [0.22, 1, 0.36, 1] }}
                        />
                      )}
                    </AnimatePresence>
                    <div className="hero-cover-rim" aria-hidden="true" />
                  </div>
                </div>

                {/* BACK FACE: Clean frosted search surface */}
                <div className="card-face card-face-back">
                  <form className="back-search-form" onSubmit={handleSearchSubmit}>
                    <div className="back-top-row">
                      <span className="back-kicker">SEARCH</span>
                      <div className="back-storefronts" role="group" aria-label="区域商店">
                        {(['cn', 'us', 'jp'] as Storefront[]).map((region) => (
                          <button
                            key={region}
                            type="button"
                            className={`region-dot ${storefront === region ? 'is-active' : ''}`}
                            onClick={() => setStorefront(region)}
                          >
                            {region.toUpperCase()}
                          </button>
                        ))}
                      </div>
                    </div>

                    <div className="back-input-wrap">
                      <SearchIcon className="back-input-icon" />
                      <input
                        ref={searchInputRef}
                        type="text"
                        value={searchQuery}
                        onChange={(e) => setSearchQuery(e.target.value)}
                        placeholder="歌名、歌手、专辑，或音乐链接"
                        className="back-input"
                        disabled={searching}
                      />
                      {searchQuery && !searching && (
                        <button
                          type="button"
                          className="back-clear-btn"
                          onClick={() => setSearchQuery('')}
                          aria-label="清空输入"
                        >
                          <XIcon />
                        </button>
                      )}
                    </div>

                    {searchError && <p className="back-error">{searchError}</p>}

                    <div className="back-footer-row">
                      <button
                        type="button"
                        className="back-subtle-btn"
                        onClick={() => fileInputRef.current?.click()}
                      >
                        <ImageUpIcon />
                        <span>本地封面</span>
                      </button>

                      <button
                        type="submit"
                        className="back-submit-btn"
                        disabled={searching || !searchQuery.trim()}
                      >
                        {searching ? '查找中…' : '搜索'}
                      </button>
                    </div>
                  </form>
                </div>
              </motion.div>
            </div>

            {/* Quiet caption beneath the carousel cover in Act 1 */}
            <AnimatePresence mode="wait">
              {stage === 'carousel' && currentShowcase && (
                <motion.div
                  key={currentShowcase.meta.collectionId}
                  className="hero-caption"
                  initial={{ opacity: 0, y: 6 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, y: -4 }}
                  transition={{ duration: 0.5 }}
                >
                  <span className="hero-caption-title">{currentShowcase.meta.title}</span>
                  <span className="hero-caption-sep">·</span>
                  <span className="hero-caption-artist">{currentShowcase.meta.artist}</span>
                </motion.div>
              )}
            </AnimatePresence>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Act 3: Recede + Flip Back as #1 & Unfurl Horizontal Album Wall */}
      <AnimatePresence>
        {stage === 'results' && (
          <motion.div
            key="album-wall-stage"
            className="album-wall-stage"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.28 }}
          >
            <motion.button
              type="button"
              className="wall-back-pill"
              initial={{ opacity: 0, y: -12 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: 0.12 }}
              onClick={() => setStage('search')}
            >
              <ArrowLeftIcon />
              <span>{searchQuery || '重新搜索'}</span>
            </motion.button>

            <div
              ref={albumWallRef}
              className="album-wall-track"
              onWheel={handleAlbumWallWheel}
            >
              {searchResults.map((track, idx) => {
                const isFirst = idx === 0;
                const isLoadingThis = pickingTrackId === track.id;
                return (
                  <motion.button
                    key={track.id}
                    type="button"
                    className={`album-tile ${isLoadingThis ? 'is-loading' : ''}`}
                    initial={
                      isFirst
                        ? { rotateY: 180, scale: 1.18, opacity: 0.9 }
                        : { opacity: 0, x: -32, scale: 0.88 }
                    }
                    animate={
                      isFirst
                        ? { rotateY: 0, scale: 1, opacity: 1 }
                        : { opacity: 1, x: 0, scale: 1 }
                    }
                    transition={
                      isFirst
                        ? { duration: 0.72, ease: [0.22, 1, 0.36, 1] }
                        : {
                            delay: 0.12 + Math.min(idx, 10) * 0.045,
                            type: 'spring',
                            stiffness: 320,
                            damping: 28,
                          }
                    }
                    onClick={() => void handlePickTrack(track, 'amll')}
                  >
                    <motion.div
                      layoutId={
                        pickingTrackId === track.id ? 'active-cover' : `wall-cover-${track.id}`
                      }
                      className="album-tile-art"
                    >
                      {track.artworkUrl ? (
                        <img
                          src={track.artworkUrl}
                          alt={track.title}
                          draggable={false}
                        />
                      ) : (
                        <div className="album-tile-fallback">
                          <MusicNoteIcon />
                        </div>
                      )}
                      <div className="hero-cover-rim" aria-hidden="true" />
                    </motion.div>
                    <div className="album-tile-meta">
                      <span className="album-tile-title">{track.title}</span>
                      <span className="album-tile-artist">{track.artist}</span>
                    </div>
                  </motion.button>
                );
              })}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Act 4 & 5: Locked Cover + iPhone Picker Wheel + 4-Quadrant Cover Drag */}
      {stage === 'compose' && activeCover && (
        <>
          <LyricWheelStage
            meta={meta}
            cover={activeCover}
            coverGlowUrl={coverGlowUrl}
            auroraUrl={auroraUrl}
            lines={lines}
            selRange={selRange}
            snapNonce={snapNonce}
            onSelectLine={handleSelectLine}
            coverSide={coverSide}
            coverAlign={coverAlign}
            onChangeDirection={(side, align) => {
              setCoverSide(side);
              setCoverAlign(align);
            }}
            onCoverTap={() => setStage('search')}
            showTrackInfo={showTrackInfo}
            voiceToneMap={voiceToneMap}
            loadingLyrics={loadingLyrics}
            previewExportOnly={previewExportOnly}
          />

          {/* Floating manual edit popover if `手动` is toggled */}
          <AnimatePresence>
            {manualOpen && (
              <motion.div
                className="manual-sheet"
                initial={{ opacity: 0, y: 16, scale: 0.96 }}
                animate={{ opacity: 1, y: 0, scale: 1 }}
                exit={{ opacity: 0, y: 12, scale: 0.97 }}
                transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
              >
                <div className="manual-meta-grid">
                  <input
                    type="text"
                    value={meta.title}
                    onChange={(e) => setMeta((m) => ({ ...m, title: e.target.value }))}
                    placeholder="歌名"
                    className="manual-field"
                  />
                  <input
                    type="text"
                    value={meta.artist}
                    onChange={(e) => setMeta((m) => ({ ...m, artist: e.target.value }))}
                    placeholder="歌手"
                    className="manual-field"
                  />
                  <input
                    type="text"
                    value={meta.album}
                    onChange={(e) => setMeta((m) => ({ ...m, album: e.target.value }))}
                    placeholder="专辑"
                    className="manual-field"
                  />
                </div>
                <textarea
                  value={manualText}
                  onChange={(e) => setManualText(e.target.value)}
                  placeholder={'粘贴 TTML / LRC 或每行一句（可用 || 隔开翻译）'}
                  className="manual-textarea"
                  rows={5}
                />
                <div className="manual-actions">
                  <button
                    type="button"
                    className="manual-btn-ghost"
                    onClick={() => fileInputRef.current?.click()}
                  >
                    <ImageUpIcon />
                    <span>换封面</span>
                  </button>
                  <div className="manual-actions-right">
                    <button
                      type="button"
                      className="manual-btn-ghost"
                      onClick={() => setManualOpen(false)}
                    >
                      取消
                    </button>
                    <button type="button" className="manual-btn-primary" onClick={applyManualEdits}>
                      应用
                    </button>
                  </div>
                </div>
              </motion.div>
            )}
          </AnimatePresence>

          {/* Whisper-quiet bottom export pill */}
          <motion.div
            className="compose-dock"
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: 0.16, duration: 0.32 }}
          >
            <div className="dock-group" role="group" aria-label="歌词源">
              {(
                [
                  { id: 'amll', label: 'AMLL' },
                  { id: 'lrclib', label: 'LRCLIB' },
                  { id: 'manual', label: '手动' },
                ] as { id: LyricSourceKind; label: string }[]
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`dock-seg ${
                    (item.id === 'manual' ? manualOpen || lyricSource === 'manual' : lyricSource === item.id && !manualOpen)
                      ? 'is-active'
                      : ''
                  }`}
                  onClick={() => handleSwitchSource(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>

            <span className="dock-divider" aria-hidden="true" />

            <button
              type="button"
              className={`dock-toggle ${showTrackInfo ? 'is-active' : ''}`}
              onClick={() => setShowTrackInfo((v) => !v)}
            >
              曲目
            </button>

            <span className="dock-divider" aria-hidden="true" />

            <div
              className="dock-group"
              onMouseEnter={() => setPreviewExportOnly(true)}
              onMouseLeave={() => setPreviewExportOnly(false)}
            >
              <button
                type="button"
                className="dock-action"
                onClick={() => void handleCopyPng()}
                disabled={lines.length === 0}
              >
                {copiedNotice ? <CheckIcon /> : <CopyIcon />}
                <span>{copiedNotice ? '已复制' : '复制'}</span>
              </button>
              <button
                type="button"
                className="dock-action dock-primary"
                onClick={() => void handleExportPng()}
                disabled={lines.length === 0}
              >
                <DownloadIcon />
                <span>PNG</span>
              </button>
              <button
                type="button"
                className="dock-action"
                onClick={handleExportSvg}
                disabled={lines.length === 0}
              >
                <span>SVG</span>
              </button>
            </div>
          </motion.div>
        </>
      )}

      {/* Minimal ephemeral status notice */}
      <AnimatePresence>
        {statusNotice && (
          <motion.div
            className="status-toast"
            initial={{ opacity: 0, y: -10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -8 }}
          >
            {statusNotice}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
