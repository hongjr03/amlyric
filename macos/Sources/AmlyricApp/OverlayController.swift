import AppKit
import CoreGraphics
import AmlyricCore

/// Drives the shared plan and reconciles the returned scene with the window
/// pool. Owns no playback source and no window drawing details.
final class OverlayController {
    private static let dockSnap: CGFloat = 10
    private static let peekMargin: CGFloat = 8
    // Strictly narrower than the 13pt gap between screen edge and tucked lyric bubble.
    private static let peekTriggerWidth: CGFloat = 12
    private static let peekKeepWidth: CGFloat = peekMargin + Layout.COVER + 10
    private static let peekLeaveGrace: TimeInterval = 0.22
    private static let coverMetaMaxWidth: CGFloat = 180
    private static let coverHoverLeaveGrace: TimeInterval = 0.20
    private static let relatedGap: CGFloat = 4

    var state: PlaybackViewState = .idle {
        didSet { onStatus?(statusDescription) }
    }
    var onStatus: ((String) -> Void)?

    private var config: Config
    private let display: DisplayResolver
    private let pool: WindowPool
    private let measurer = AppKitTextMeasurer()
    private let audio = MusicAudioTap()
    private var audioState: MusicAudioTap.State = .idle
    private var wasPlaying = false
    private var lastLevels: MusicAudioTap.Snapshot?
    private let clock = Clock()!
    private var plan: Plan?
    private var planLyrics: Lyrics?
    private var planWidth: CGFloat = 0
    private var planRight = false
    private var background = Background()!
    private var cover: Cover?
    private var coverImage: NSImage?
    private var lastFieldImage: CGImage?
    private var lastCoverGlowImage: CGImage?
    private var lastCoverGlowData: Data?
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
    private var dock: DockEdge?
    private var tuck: CGFloat
    private var edgePeek = false
    private var peekLeaveAt: TimeInterval?
    private var coverHover = false
    private var coverHoverLeaveAt: TimeInterval?
    private var coverHoverT: CGFloat = 0
    private var lastTickAt: TimeInterval
    private var lastVisualAnchorGlobal: CGPoint?
    private var wheelAccum: CGFloat = 0
    private var lastAudioWrite = Date.distantPast
    private var traceHandle: FileHandle?
    /// Hidden because the user asked, or because a full-screen app is in front.
    private var manuallyHidden = false
    private var hiddenNow = false
    private var frontmostIsFullScreen = false
    private var lastFullScreenCheck = Date.distantPast
    private var lastSaved = Date.distantPast
    private var lastSavedAnchor: CGPoint?
    private var lastSavedUIScale: CGFloat
    private var lastSavedDocked: DockEdge?
    private var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    init(config: Config = .load()) {
        self.config = config
        self.dock = config.docked
        self.tuck = config.docked != nil ? 1 : 0
        self.lastTickAt = nowSeconds()
        self.lastSavedUIScale = config.effectiveUIScale
        self.lastSavedDocked = config.docked
        let resolver = DisplayResolver(savedAnchor: config.anchor, uiScale: config.effectiveUIScale)
        resolver.clamp(dock: config.docked)
        display = resolver
        pool = WindowPool(display: resolver)
        direction = resolver.direction(for: resolver.localAnchor, dock: config.docked)

        pool.onDragStart = { [weak self] cursor in
            guard let self else { return }
            dragging = true
            peekLeaveAt = nil
            let startAnchor = lastVisualAnchorGlobal ?? display.anchorGlobal
            display.setAnchor(startAnchor)
            dragOrigin = (startAnchor, cursor)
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
        pool.onZoomScroll = { [weak self] delta in
            guard let self else { return }
            wheelAccum += delta
            let steps = Int(wheelAccum.rounded(.towardZero))
            wheelAccum -= CGFloat(steps)
            if steps != 0 {
                adjustUIScale(by: steps)
            }
        }
        pool.onZoomReset = { [weak self] in
            self?.resetUIScale()
        }
    }

    private func adjustUIScale(by steps: Int) {
        let next = Config.sanitizeUIScale(display.uiScale + CGFloat(steps) * Config.uiScaleStep)
        applyUIScale(next)
    }

    private func resetUIScale() {
        applyUIScale(1.0)
    }

    private func applyUIScale(_ next: CGFloat) {
        guard abs(next - display.uiScale) > 1e-4 else { return }
        display.applyUIScale(next, dock: dock)
        lastScene = nil
        lastSurfaces = nil
        lastMesh = nil
        lastCoverGlowData = nil
        saveConfig()
    }

    /// Ends the drag, snaps to left/right edge when close, re-aims and persists.
    /// Also reachable from the tick, so a swallowed mouse-up cannot leave the
    /// overlay pinned to `dragging` forever.
    private func endDrag() {
        guard dragging else { return }
        dragging = false
        dragOrigin = nil
        edgePeek = false
        peekLeaveAt = nil
        var local = display.localAnchor
        let bounds = display.area
        let span = Self.peekMargin + Layout.COVER + 1
        if local.x <= Self.dockSnap {
            dock = .left
            tuck = min(max((Self.peekMargin - local.x) / span, 0), 1)
        } else if local.x + Layout.COVER >= bounds.width - Self.dockSnap {
            dock = .right
            let peekX = bounds.width - Layout.COVER - Self.peekMargin
            tuck = min(max((local.x - peekX) / span, 0), 1)
        } else {
            dock = nil
            tuck = 0
        }
        local.y = min(
            max(local.y, DisplayResolver.edgeMargin),
            max(DisplayResolver.edgeMargin, bounds.height - Layout.COVER - DisplayResolver.edgeMargin)
        )
        display.setLocalAnchor(local)
        display.clamp(dock: dock)
        direction = display.direction(for: display.localAnchor, dock: dock)
        // Force one full content redraw at the new anchor (the mesh is a
        // shared global field, so it must be re-sampled after a move).
        lastScene = nil
        lastSurfaces = nil
        lastMesh = nil
        saveConfig()
    }

    // MARK: - Staying out of the way

    var isManuallyHidden: Bool { manuallyHidden }
    var hidesInFullScreen: Bool { config.hidesInFullScreen }

    /// Menu action: hide or show the overlay right now.
    func toggleManuallyHidden() {
        manuallyHidden.toggle()
        lastFullScreenCheck = .distantPast
        tick()
    }

    /// Menu action: whether a full-screen game hides the overlay.
    func toggleHideInFullScreen() {
        config.hideInFullScreen = !config.hidesInFullScreen
        Config.save(config)
        lastFullScreenCheck = .distantPast
        tick()
    }

    /// A game in front gets the whole screen: hide every bubble and stop
    /// capturing audio until it is gone.
    private func refreshHidden(_ now: TimeInterval) {
        if Date().timeIntervalSince(lastFullScreenCheck) >= 0.5 {
            lastFullScreenCheck = Date()
            frontmostIsFullScreen = config.hidesInFullScreen && Self.frontmostAppIsFullScreen()
        }
        let hidden = manuallyHidden || frontmostIsFullScreen
        guard hidden != hiddenNow else { return }
        hiddenNow = hidden
        pool.setHidden(hidden)
        if hidden {
            audio.stop()
        } else {
            // Everything was held back while hidden; redraw from scratch.
            lastScene = nil
            lastSurfaces = nil
            lastMesh = nil
        }
    }

    private static func frontmostAppIsFullScreen() -> Bool {
        guard let app = NSWorkspace.shared.frontmostApplication,
              app.processIdentifier != ProcessInfo.processInfo.processIdentifier,
              app.bundleIdentifier != "com.apple.Music",
              let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                    kCGNullWindowID) as? [[String: Any]],
              let main = NSScreen.screens.first else { return false }
        let screens = NSScreen.screens.map { FullScreen.cgRect($0.frame, mainHeight: main.frame.maxY) }
        for window in list {
            guard let owner = window[kCGWindowOwnerPID as String] as? pid_t,
                  owner == app.processIdentifier,
                  let layer = window[kCGWindowLayer as String] as? Int, layer == 0,
                  let bounds = window[kCGWindowBounds as String] as? [String: CGFloat],
                  let rect = CGRect(dictionaryRepresentation: bounds as CFDictionary)
            else { continue }
            if screens.contains(where: { FullScreen.covers(rect, screen: $0) }) { return true }
        }
        return false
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

    /// `AMLYRIC_TRACE` appends one line per tick: every window's frame and the
    /// origin of its text. Bubbles that "jitter" leave a trace here.
    private func trace(_ scene: CoreFFI.Scene? = nil) {
        guard let path = ProcessInfo.processInfo.environment["AMLYRIC_TRACE"],
              !path.isEmpty else { return }
        var line = String(format: "%.4f w=%.3f pw=%.3f d=%d|%@", nowSeconds(),
                          bubbleWidth(), planWidth, direction.right ? 1 : 0, pool.traceLine())
        if let scene {
            let rects = scene.surfaces.map { surface in
                String(format: "%@:%.3f,%.3f,%.1f,%.1f", surface.id,
                       surface.rect.minX, surface.rect.minY,
                       surface.rect.width, surface.rect.height)
            }.joined(separator: ";")
            line += "|" + rects
        }
        line += "\n"
        guard let data = line.data(using: .utf8) else { return }
        if let handle = traceHandle {
            handle.write(data)
        } else if let handle = FileHandle(forWritingAtPath: path) {
            traceHandle = handle
            handle.seekToEndOfFile()
            handle.write(data)
        } else {
            FileManager.default.createFile(atPath: path, contents: nil)
            traceHandle = FileHandle(forWritingAtPath: path)
            traceHandle?.write(data)
        }
    }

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

    private func updateEdgePeek(now: TimeInterval, dt: TimeInterval) {
        guard let dock else {
            edgePeek = false
            peekLeaveAt = nil
            tuck = 0
            return
        }
        let mouseLocal = display.localPoint(NSEvent.mouseLocation)
        let bounds = display.area
        let coverY = display.localAnchor.y
        let zoneW = edgePeek ? Self.peekKeepWidth : Self.peekTriggerWidth
        let inY = mouseLocal.y >= coverY - 12 && mouseLocal.y <= coverY + Layout.COVER + 12
        let inX = switch dock {
        case .left: mouseLocal.x >= -4 && mouseLocal.x <= zoneW
        case .right: mouseLocal.x <= bounds.width + 4 && mouseLocal.x >= bounds.width - zoneW
        }
        if inX && inY {
            edgePeek = true
            peekLeaveAt = nil
        } else if edgePeek && peekLeaveAt == nil {
            peekLeaveAt = now
        }
        if let leftAt = peekLeaveAt, now - leftAt >= Self.peekLeaveGrace {
            edgePeek = false
            peekLeaveAt = nil
        }
        let targetTuck: CGFloat = edgePeek ? 0 : 1
        if reduced {
            tuck = targetTuck
        } else {
            let rate: CGFloat = targetTuck < tuck ? 15 : 9
            tuck += (targetTuck - tuck) * (1 - exp(-CGFloat(dt) * rate))
            if abs(tuck - targetTuck) < 0.002 { tuck = targetTuck }
        }
    }

    private func updateCoverHover(now: TimeInterval, dt: TimeInterval, cover: CGRect) -> Bool {
        if dragging || hiddenNow {
            coverHover = false
            coverHoverLeaveAt = nil
        } else if tuck <= 0.35 {
            let mouseLocal = display.localPoint(NSEvent.mouseLocation)
            if cover.insetBy(dx: -2, dy: -2).contains(mouseLocal) {
                coverHover = true
                coverHoverLeaveAt = nil
            } else if coverHover && coverHoverLeaveAt == nil {
                coverHoverLeaveAt = now
            }
        } else if coverHover && coverHoverLeaveAt == nil {
            coverHoverLeaveAt = now
        }

        if let leftAt = coverHoverLeaveAt, now - leftAt >= Self.coverHoverLeaveGrace {
            coverHover = false
            coverHoverLeaveAt = nil
        }
        let target: CGFloat = (!dragging && !hiddenNow && tuck <= 0.35 && coverHover) ? 1 : 0
        if reduced {
            coverHoverT = target
        } else {
            let rate: CGFloat = target > coverHoverT ? 16 : 10
            coverHoverT += (target - coverHoverT) * (1 - exp(-CGFloat(dt) * rate))
            if abs(coverHoverT - target) < 0.002 { coverHoverT = target }
        }
        return coverHoverLeaveAt != nil || abs(coverHoverT - target) > 0.002
    }

    private func visualAnchorLocal() -> CGPoint {
        let canonical = display.localAnchor
        guard !dragging, let dock else { return canonical }
        let x: CGFloat = switch dock {
        case .left:
            Self.peekMargin + (-Layout.COVER - 1 - Self.peekMargin) * tuck
        case .right:
            {
                let peekX = display.area.width - Layout.COVER - Self.peekMargin
                let tuckX = display.area.width + 1
                return peekX + (tuckX - peekX) * tuck
            }()
        }
        return CGPoint(x: x, y: canonical.y)
    }

    private func tick() {
        let now = nowSeconds()
        let dt = min(max(now - lastTickAt, 0), 0.1)
        lastTickAt = now
        refreshHidden(now)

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

        // Hidden because a game is in front: the clock above stays honest, and
        // nothing else runs. Unhiding resets the scene so the next tick redraws.
        if hiddenNow { return }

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
                background.setCover(rgba: decoded.rgba128)
            } else {
                coverImage = nil
                cover = nil
                background.setCover(rgba: nil)
            }
            lastFieldImage = nil
            lastCoverGlowImage = nil
            lastCoverGlowData = nil
            lastScene = nil
            lastSurfaces = nil
            lastMesh = nil
        }

        if !dragging {
            updateEdgePeek(now: now, dt: dt)
        }
        let visualLocal = visualAnchorLocal()
        lastVisualAnchorGlobal = display.globalPoint(visualLocal)

        let placement = Placement(anchor: visualLocal, direction: direction)
        let coverAnimating = updateCoverHover(now: now, dt: dt, cover: coverRect(placement))
        // Freeze the bubble width for the duration of a drag so text never reflows under the hand.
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
            plan?.setVerticalBounds(
                minY: DisplayResolver.edgeMargin,
                maxY: max(DisplayResolver.edgeMargin, display.area.height - DisplayResolver.edgeMargin)
            )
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
                radius: surface.radius,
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

        if coverHoverT > 0.005, let track = state.track {
            let ease = coverHoverT * coverHoverT * (3 - 2 * coverHoverT)
            let below = direction.bottom
            let slideY = (1 - ease) * (below ? -6 : 6)
            let maxTextW = max(40, Self.coverMetaMaxWidth - Layout.HORIZONTAL * 2)
            let textRight: Bool = switch dock {
            case .left: false
            case .right: true
            case nil: !direction.right
            }
            let items: [(String, String, CGFloat, Bool)] = [
                ("meta-title", track.name, 14, false),
                ("meta-artist", track.artist, 13, false),
                ("meta-album", track.album, 12.5, false),
            ]
            let minY = DisplayResolver.edgeMargin
            let maxY = max(DisplayResolver.edgeMargin, display.area.height - DisplayResolver.edgeMargin)
            var metaCursor = below ? scene.cover.maxY + Self.relatedGap : scene.cover.minY - Self.relatedGap
            var metaSurfaces: [Surface] = []
            for (id, rawText, size, bold) in items {
                let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
                if trimmed.isEmpty { continue }
                let role: Role = id == "meta-title" ? .status : .translation
                let measured = measurer.measure(trimmed, size: size, maxWidth: maxTextW, bold: bold, hant: false)
                let bw = min(Self.coverMetaMaxWidth, ceil(measured.width + Layout.HORIZONTAL * 2))
                let bh = ceil(CGFloat(max(1, measured.lines)) * size * 1.4 + Layout.VERTICAL * 2)
                let bx = textRight ? scene.cover.maxX - bw : scene.cover.minX
                let by: CGFloat
                if below {
                    by = metaCursor
                    metaCursor = by + bh + Self.relatedGap
                } else {
                    by = metaCursor - bh
                    metaCursor = by - Self.relatedGap
                }
                if by < minY || by + bh > maxY { break }
                let content = TextContent(string: trimmed, size: size, bold: bold, role: role,
                                          right: textRight, maxWidth: maxTextW)
                metaSurfaces.append(Surface(id: id,
                                            rect: CGRect(x: bx, y: by + slideY, width: bw, height: bh),
                                            opacity: ease, role: role, tint: .white, mesh: 1, content: content))
            }
            if let dock, !metaSurfaces.isEmpty {
                for idx in surfaces.indices {
                    var existing = surfaces[idx]
                    var overlapLeft = CGFloat.infinity
                    var overlapRight = -CGFloat.infinity
                    var overlaps = false
                    for meta in metaSurfaces where meta.rect.minY < existing.rect.maxY && meta.rect.maxY > existing.rect.minY {
                        overlaps = true
                        overlapLeft = min(overlapLeft, meta.rect.minX)
                        overlapRight = max(overlapRight, meta.rect.maxX)
                    }
                    guard overlaps else { continue }
                    switch dock {
                    case .right:
                        let limitRight = overlapLeft - Layout.HORIZONTAL
                        if existing.rect.maxX > limitRight {
                            existing = Surface(id: existing.id,
                                               rect: existing.rect.offsetBy(dx: (limitRight - existing.rect.maxX) * ease, dy: 0),
                                               radius: existing.radius,
                                               opacity: existing.opacity, role: existing.role,
                                               tint: existing.tint, mesh: existing.mesh, content: existing.content)
                        }
                    case .left:
                        let limitLeft = overlapRight + Layout.HORIZONTAL
                        if existing.rect.minX < limitLeft {
                            existing = Surface(id: existing.id,
                                               rect: existing.rect.offsetBy(dx: (limitLeft - existing.rect.minX) * ease, dy: 0),
                                               radius: existing.radius,
                                               opacity: existing.opacity, role: existing.role,
                                               tint: existing.tint, mesh: existing.mesh, content: existing.content)
                        }
                    }
                    surfaces[idx] = existing
                }
            }
            surfaces.append(contentsOf: metaSurfaces)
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
        lastLevels = levels
        writeAudioState(playing: playing, level: level)
        let animating = background.advance(now: now, level: level,
                                           audio: levels.frame, playing: playing) || coverAnimating
        let meshChanged: Bool
        let fieldImage: CGImage?
        if animating || lastFieldImage == nil {
            let meshData = background.render(columns: MeshRenderer.meshColumns,
                                             rows: MeshRenderer.meshRows)
            meshChanged = meshData != lastMesh
            lastMesh = meshData
            fieldImage = meshData.flatMap {
                MeshRenderer.image($0, width: MeshRenderer.meshColumns,
                                   height: MeshRenderer.meshRows)
            }
            lastFieldImage = fieldImage
        } else {
            meshChanged = false
            fieldImage = lastFieldImage
        }

        let glowChanged: Bool
        let coverGlowImage: CGImage?
        if animating || lastCoverGlowImage == nil {
            let glowData = background.renderCoverGlow(
                side: MeshRenderer.coverGlowSide, hasCover: coverImage != nil
            )
            glowChanged = glowData != lastCoverGlowData
            lastCoverGlowData = glowData
            coverGlowImage = glowData.flatMap {
                MeshRenderer.image($0, width: MeshRenderer.coverGlowSide,
                                   height: MeshRenderer.coverGlowSide)
            }
            lastCoverGlowImage = coverGlowImage
        } else {
            glowChanged = false
            coverGlowImage = lastCoverGlowImage
        }

        // Keep the scene live while dragging or peeking so cover glow and text
        // stay responsive without freezing under the user's hand.
        if scene != lastScene || surfaces != lastSurfaces || meshChanged || glowChanged {
            lastScene = scene
            lastSurfaces = surfaces
            pool.apply(scene: scene, surfaces: surfaces, fieldImage: fieldImage,
                       coverImage: coverImage, coverGlowImage: coverGlowImage,
                       uiScale: display.uiScale, dockEdge: dock,
                       isTucked: !dragging && dock != nil && tuck > 0.5)
        }
        trace(scene)
        if !dragging, Date().timeIntervalSince(lastSaved) > 0.5 {
            lastSaved = Date()
            saveConfig()
        }
    }

    /// Diagnostic: `AMLYRIC_AUDIO_STATE` names a file that receives the tap's
    /// state and the last bands, so the running .app can be inspected without a
    /// debugger. Never used in production.
    private func writeAudioState(playing: Bool, level: CGFloat) {
        guard let path = ProcessInfo.processInfo.environment["AMLYRIC_AUDIO_STATE"],
              !path.isEmpty, Date().timeIntervalSince(lastAudioWrite) >= 1 else { return }
        lastAudioWrite = Date()
        var payload: [String: Any] = ["playing": playing, "level": Double(level)]
        switch audioState {
        case .idle: payload["tap"] = "idle"
        case .running: payload["tap"] = "running"
        case .unavailable(let reason): payload["tap"] = reason
        }
        payload["bands"] = lastLevels?.bands.map { $0.map { Double($0) } } as Any? ?? NSNull()
        payload["flux"] = lastLevels?.frame.map { Double($0[3]) } as Any? ?? NSNull()
        payload["kick"] = lastLevels?.frame.map { Double($0[4]) } as Any? ?? NSNull()

        payload["peak"] = lastLevels?.peak.map { Double($0) } as Any? ?? NSNull()
        payload["frames"] = lastLevels?.frames ?? 0
        payload["hidden"] = hiddenNow
        payload["callbacks"] = lastLevels?.callbacks ?? 0
        if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]) {
            try? data.write(to: URL(fileURLWithPath: path), options: .atomic)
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
           abs(previous.x - anchor.x) < 0.5, abs(previous.y - anchor.y) < 0.5,
           abs(lastSavedUIScale - display.uiScale) < 1e-4,
           lastSavedDocked == dock {
            return
        }
        lastSavedAnchor = anchor
        lastSavedUIScale = display.uiScale
        lastSavedDocked = dock
        var updated = config
        updated.anchor = [anchor.x, anchor.y]
        updated.uiScale = display.uiScale
        updated.docked = dock
        config = updated
        Config.save(updated)
    }
}
