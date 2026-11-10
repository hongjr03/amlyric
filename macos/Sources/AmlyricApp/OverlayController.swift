import AppKit
import CoreGraphics
import AmlyricCore

/// Drives the shared plan and reconciles the returned scene with the window
/// pool. Owns no playback source and no window drawing details.
final class OverlayController {
    var state: PlaybackViewState = .idle {
        didSet { onStatus?(statusDescription) }
    }
    var onStatus: ((String) -> Void)?

    private let config: Config
    private let display: DisplayResolver
    private let pool: WindowPool
    private let measurer = AppKitTextMeasurer()
    private let audio = MusicAudioTap()
    private var audioState: MusicAudioTap.State = .idle
    private var wasPlaying = false
    private let clock = Clock()!
    private var plan: Plan?
    private var planLyrics: Lyrics?
    private var planWidth: CGFloat = 0
    private var planRight = false
    private var background = Background()!
    private var cover: Cover?
    private var coverImage: NSImage?
    private var artworkField: CGImage?
    private var palette: [RGB] = RGB.neutralPalette
    private var timer: Timer?
    private var lastSampledAt: TimeInterval?
    private var lastTrackKey = ""
    private var lastScene: CoreFFI.Scene?
    private var lastSurfaces: [Surface]?
    private var lastMesh: Data?
    private var direction: Direction
    private var dragging = false
    /// Where the press started: the anchor and the cursor at mouse-down. The
    /// anchor is derived absolutely from the live cursor, never by accumulating
    /// per-event deltas, so a dropped or coalesced event cannot drift.
    private var dragOrigin: (anchor: CGPoint, cursor: CGPoint)?
    private var lastSaved = Date.distantPast
    private var lastSavedAnchor: CGPoint?
    private var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    init(config: Config = .load()) {
        self.config = config
        let resolver = DisplayResolver(savedAnchor: config.anchor)
        resolver.clamp()
        display = resolver
        pool = WindowPool(display: resolver)
        direction = resolver.direction(for: resolver.localAnchor)

        pool.onDragStart = { [weak self] cursor in
            guard let self else { return }
            dragging = true
            dragOrigin = (display.anchorGlobal, cursor)
        }
        pool.onDrag = { [weak self] cursor in
            guard let self, let origin = dragOrigin else { return }
            let target = Drag.anchor(origin: origin.anchor, from: origin.cursor, to: cursor)
            let dx = target.x - display.anchorGlobal.x
            let dy = target.y - display.anchorGlobal.y
            display.setAnchor(target)
            // Follow the cursor on *this* event; do not wait for a timer tick.
            pool.translate(dx: dx, dy: dy)
        }
        pool.onDragEnd = { [weak self] in self?.endDrag() }
    }

    /// Ends the drag, re-aims the direction and persists. Also reachable from
    /// the tick, so a mouse-up that never arrives cannot leave the overlay
    /// pinned to `dragging` forever.
    private func endDrag() {
        guard dragging else { return }
        dragging = false
        dragOrigin = nil
        display.clamp()
        direction = display.direction(for: display.localAnchor)
        // Force one full content redraw at the new anchor (the mesh is a
        // shared global field, so it must be re-sampled after a move).
        lastScene = nil
        lastSurfaces = nil
        lastMesh = nil
        saveConfig()
    }

    func start() {
        // `.common` keeps the tick alive during menu/mouse tracking too.
        let repeating = Timer(timeInterval: 1 / 60, repeats: true) { [weak self] _ in
            self?.tick()
        }
        timer = repeating
        RunLoop.main.add(repeating, forMode: .common)
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        audio.stop()
        pool.closeAll()
    }

    // Diagnostic-only: exercise the whole drag path without synthetic HID events.
    func debugDrag(dx: CGFloat, dy: CGFloat) { pool.simulateDrag(dx: dx, dy: dy) }
    func debugFrames() -> [NSRect] { pool.debugFrames() }

    func debugGeometry() -> [String] { pool.debugGeometry() }

    var statusDescription: String {
        switch state.phase {
        case .noPlayer: return "等待「音乐」"
        case .sourceUnavailable(let reason): return "无法读取播放信息 (\(reason))"
        case .ready:
            let source = state.lyricMatch == .verifiedMetadata ? "客户端缓存·元数据校验" : "客户端缓存"
            return "歌词：\(source) · \(state.lyrics?.quality ?? "")" + audioSuffix
        case .noLyrics: return "仅封面（客户端尚无歌词资产）"
        }
    }

    /// Nothing drives the flow without the process's own audio, so say why it is
    /// still instead of leaving it a mystery.
    private var audioSuffix: String {
        switch audioState {
        case .running: return ""
        case .idle: return " · 音频分析启动中"
        case .unavailable("waiting_for_music"): return " · 等待「音乐」"
        case .unavailable("audio_permission_denied"): return " · 需要「音频录制」授权"
        case .unavailable(let reason): return " · 无音频分析 (\(reason))"
        }
    }

    private func bubbleWidth() -> CGFloat {
        let area = display.area
        let anchor = display.localAnchor
        let available = direction.right ? anchor.x + Layout.COVER : area.width - anchor.x
        let room = max(160, available - Layout.COVER - Layout.HORIZONTAL - 14)
        return min(config.bubbleWidth, room)
    }

    private func tick() {
        let now = nowSeconds()

        // Release watchdog: Windows ends the drag by polling the primary button,
        // which survives a swallowed mouse-up or a bubble that vanished under
        // the cursor mid-drag.
        if dragging, NSEvent.pressedMouseButtons & 1 == 0 { endDrag() }

        if let sample = state.sample {
            if lastSampledAt != sample.sampledAt {
                lastSampledAt = sample.sampledAt
                clock.observe(rawMs: Int((sample.positionSeconds * 1000).rounded()),
                              playing: sample.state == .playing,
                              sampledAt: sample.sampledAt,
                              trackKey: state.trackKey, now: now)
            }
        } else {
            clock.reset()
            lastSampledAt = nil
        }
        let durationMs = state.track.map { Int(($0.durationSeconds * 1000).rounded()) } ?? 0
        var ms = clock.tick(now)
        if durationMs > 0 { ms = min(ms, durationMs) }
        let playing = state.sample?.state == .playing

        if state.trackKey != lastTrackKey {
            lastTrackKey = state.trackKey
            plan = nil
            planLyrics = nil
            planWidth = 0
            planRight = false
            if let data = state.track?.artworkData {
                let decoded = CoverImage.decode(data)
                coverImage = decoded.image
                cover = decoded.cover
                artworkField = decoded.field
                palette = decoded.palette
            } else {
                coverImage = nil
                cover = nil
                artworkField = nil
                palette = RGB.neutralPalette
            }
            background = Background()!
            lastScene = nil
            lastSurfaces = nil
            lastMesh = nil
        }

        let placement = Placement(anchor: display.localAnchor, direction: direction)
        // Windows freezes the bubble width for the duration of a drag: the anchor
        // moves, so clamping it to the room left on screen would re-wrap every
        // line while the group is being dragged.
        let width = dragging && planWidth > 0 ? planWidth : bubbleWidth()
        var scene: CoreFFI.Scene
        if let lyrics = state.lyrics {
            if planLyrics !== lyrics {
                plan = Plan(lyrics: lyrics, width: width,
                            right: direction.right, cover: cover)
                planLyrics = lyrics
                planWidth = width
                planRight = direction.right
            }
            if let plan, width != planWidth || direction.right != planRight {
                plan.configure(width: width, right: direction.right, measurer: measurer)
                planWidth = width
                planRight = direction.right
            }
            scene = plan?.update(ms: ms, now: now, placement: placement,
                                 reduced: reduced, measurer: measurer)
                ?? CoreFFI.Scene(cover: coverRect(placement), surfaces: [])
        } else {
            plan = nil
            planLyrics = nil
            scene = CoreFFI.Scene(cover: coverRect(placement), surfaces: [])
        }

        var surfaces = scene.surfaces.map { surface in
            let sung = surface.voice != UInt32.max && surface.role != .translation
                ? (plan?.sungUnits(voice: surface.voice, ms: ms) ?? 0)
                : 0
            return Surface(
                id: surface.id,
                rect: surface.rect,
                opacity: surface.opacity,
                role: surface.role,
                tint: RGB(surface.tint),
                mesh: surface.mesh,
                content: surface.content.map {
                    TextContent(string: $0.text, size: $0.size, bold: $0.bold,
                                role: surface.role, sungUnits: sung,
                                right: $0.right, hant: $0.hant,
                                maxWidth: $0.maxWidth)
                })
        }
        if let message = statusMessage {
            let content = TextContent(string: message, size: 16, bold: false,
                                      role: .status, right: direction.right)
            let measured = measurer.measure(
                message, size: 16,
                maxWidth: bubbleWidth() - Layout.HORIZONTAL * 2,
                bold: false, hant: false)
            let size = CGSize(width: ceil(measured.width + Layout.HORIZONTAL * 2),
                              height: Layout.COVER)
            let x = direction.right
                ? scene.cover.minX - Layout.HORIZONTAL - size.width
                : scene.cover.maxX + Layout.HORIZONTAL
            let rect = CGRect(origin: CGPoint(x: x, y: scene.cover.minY), size: size)
            surfaces.append(Surface(id: "status", rect: rect, opacity: 1, role: .status,
                                    tint: .white, mesh: 1, content: content))
        }

        // Only 「音乐」's own audio moves the background: the tap is the macOS
        // counterpart of the Windows loopback, and there is no lyric-activity
        // stand-in any more.
        if playing && !wasPlaying { audio.restart() }
        wasPlaying = playing
        audio.startIfNeeded()
        let levels = audio.poll()
        audioState = audio.currentState
        let level = playing ? levels.peak.map { CGFloat(sqrt($0) * 0.9) } ?? 0 : 0
        background.advance(now: now, palette: palette.map(\.floats),
                           level: level, bands: levels.bands, playing: playing)
        let meshData = background.mesh(width: 64, height: 24)
        let wash = meshData.flatMap { MeshRenderer.image($0, width: 64, height: 24) }
        let view = background.view()

        // Keep the scene live while dragging: the windows are translated per
        // event, and this pass recomputes the same frames from the same anchor,
        // so text, fades and the mesh never freeze under the user's hand.
        if scene != lastScene || surfaces != lastSurfaces || meshData != lastMesh {
            lastScene = scene
            lastSurfaces = surfaces
            lastMesh = meshData
            pool.apply(scene: scene, surfaces: surfaces, wash: wash,
                       artwork: artworkField, view: view, coverImage: coverImage)
        }
        if !dragging, Date().timeIntervalSince(lastSaved) > 0.5 {
            lastSaved = Date()
            saveConfig()
        }
    }

    private func coverRect(_ placement: Placement) -> CGRect {
        CGRect(origin: placement.anchor,
               size: CGSize(width: Layout.COVER, height: Layout.COVER))
    }

    private var statusMessage: String? {
        switch state.phase {
        case .noPlayer: return "等待 Apple Music"
        case .sourceUnavailable: return "无法读取播放信息"
        case .noLyrics, .ready: return nil
        }
    }

    private func saveConfig() {
        let anchor = display.anchorGlobal
        if let previous = lastSavedAnchor,
           abs(previous.x - anchor.x) < 0.5, abs(previous.y - anchor.y) < 0.5 {
            return
        }
        lastSavedAnchor = anchor
        var updated = config
        updated.anchor = [anchor.x, anchor.y]
        Config.save(updated)
    }
}
