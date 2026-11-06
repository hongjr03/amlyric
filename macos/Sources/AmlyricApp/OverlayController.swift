import AppKit
import CoreGraphics
import AmlyricCore

/// Drives the pure layout engine and reconciles it with the window pool.
/// Owns no playback source and no window drawing details.
final class OverlayController {
    var state: PlaybackViewState = .idle {
        didSet { onStatus?(statusDescription) }
    }
    var onStatus: ((String) -> Void)?

    private let config: Config
    private let display: DisplayResolver
    private let pool: WindowPool
    private let layout = LayoutEngine()
    private let measurer = AppKitTextMeasurer()
    private var clock = PlaybackClock()
    private var timer: Timer?
    private var lastSampledAt: TimeInterval?
    private var lastFrame: TimeInterval = 0
    private var lastTrackKey = ""
    private var lastLyrics: Lyrics?
    private var palette: [RGB] = Palette.neutral
    private var coverImage: NSImage?
    private var flow = Flow()
    private var lastScene: Scene?
    private var lastFlow = Flow()
    private var direction: Direction
    private var dragging = false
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

        pool.onDragStart = { [weak self] in self?.dragging = true }
        pool.onDrag = { [weak self] dx, dy in
            guard let self else { return }
            display.move(dx: dx, dy: dy)
            // Follow the cursor on *this* event; do not wait for a timer tick.
            pool.translate(dx: dx, dy: dy)
        }
        pool.onDragEnd = { [weak self] in
            guard let self else { return }
            dragging = false
            display.clamp()
            direction = display.direction(for: display.localAnchor)
            // Force one full content redraw at the new anchor (the mesh is a
            // shared global field, so it must be re-sampled after a move).
            lastScene = nil
            lastFlow = Flow()
            saveConfig()
        }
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
        pool.closeAll()
    }

    // Diagnostic-only: exercise the whole drag path without synthetic HID events.
    func debugDrag(dx: CGFloat, dy: CGFloat) { pool.simulateDrag(dx: dx, dy: dy) }
    func debugFrames() -> [NSRect] { pool.debugFrames() }

    var statusDescription: String {
        switch state.phase {
        case .noPlayer: return "等待「音乐」"
        case .sourceUnavailable(let reason): return "无法读取播放信息 (\(reason))"
        case .ready:
            let source = state.lyricMatch == .verifiedMetadata ? "客户端缓存·元数据校验" : "客户端缓存"
            return "歌词：\(source) · \(state.lyrics?.quality.rawValue ?? "")"
        case .noLyrics: return "仅封面（客户端尚无歌词资产）"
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
        let dt = lastFrame == 0 ? 0 : min(max(now - lastFrame, 0), 0.1)
        lastFrame = now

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
            layout.clear()
            lastLyrics = nil
            let (image, colours) = state.track?.artworkData.map { Palette.cover(from: $0) }
                ?? (nil, Palette.neutral)
            coverImage = image
            palette = colours
            flow = Flow()
        }

        let placement = Placement(anchor: display.localAnchor, direction: direction)
        var scene: Scene
        if let lyrics = state.lyrics {
            if lyrics != lastLyrics {
                lastLyrics = lyrics
                layout.setDocument(lyrics, tones: Voices.build(palette: palette, lyrics: lyrics))
            }
            layout.configure(width: bubbleWidth(), right: direction.right, measurer: measurer)
            scene = layout.update(ms: ms, now: now, placement: placement, reduced: reduced)
        } else {
            layout.clear()
            lastLyrics = nil
            scene = Scene(cover: placement.cover)
        }

        if let message = statusMessage {
            scene.surfaces.append(statusSurface(message, cover: scene.cover))
        }

        flow.advance(dt: CGFloat(dt), level: layout.activity(at: ms), playing: playing)
        // While dragging, the windows are moved directly by `translate`, so
        // skip the expensive re-layout/redraw until the button is released.
        if !dragging, scene != lastScene || flow != lastFlow {
            lastScene = scene
            lastFlow = flow
            // One shared mesh texture per frame; every bubble clips its own
            // window onto the same field, so neighbours stay continuous.
            let mesh = MeshRenderer.image(palette: palette, flow: flow)
            pool.apply(scene: scene, palette: palette, mesh: mesh, coverImage: coverImage)
        }
        if !dragging, Date().timeIntervalSince(lastSaved) > 0.5 {
            lastSaved = Date()
            saveConfig()
        }
    }

    private var statusMessage: String? {
        switch state.phase {
        case .noPlayer: return "等待 Apple Music"
        case .sourceUnavailable: return "无法读取播放信息"
        case .noLyrics, .ready: return nil
        }
    }

    private func statusSurface(_ message: String, cover: CGRect) -> Surface {
        let content = TextContent(string: message, size: 16, bold: false,
                                  role: .status, right: direction.right)
        let measured = measurer.measure(content, width: bubbleWidth() - Layout.HORIZONTAL * 2)
        let size = CGSize(width: ceil(measured.width + Layout.HORIZONTAL * 2),
                          height: Layout.COVER)
        let x = direction.right
            ? cover.minX - Layout.HORIZONTAL - size.width
            : cover.maxX + Layout.HORIZONTAL
        return Surface(id: "status", rect: CGRect(origin: CGPoint(x: x, y: cover.minY), size: size),
                       opacity: 1, role: .status, content: content)
    }

    private func saveConfig() {
        let anchor = display.anchorGlobal
        // Only write when the anchor actually moved. Avoids needless disk IO
        // and stops two short-lived instances from overwriting each other.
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
