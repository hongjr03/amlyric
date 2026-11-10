import Foundation
import AmlyricCore

/// `amlyric status --seconds 8`: metadata and structure only. Never prints
/// lyric text, artwork bytes, file paths or any credential.
enum StatusCommand {
    static func run(seconds: Int) {
        let source = AppleScriptMusicSource()
        let cache = ClientCache()
        let controller = PlaybackController(source: source, cache: cache, deliverOnMain: false)
        // The same plan the overlay runs, so `status` can show the geometry the
        // bubbles actually get: rects, roles and opacity, never the text.
        let measurer = AppKitTextMeasurer()
        var plan: Plan?
        var planLyrics: Lyrics?
        var lastPrinted = Date.distantPast
        // Diagnostics may need a finer sample than the default 2 Hz.
        let interval = Double(ProcessInfo.processInfo.environment["AMLYRIC_STATUS_INTERVAL"] ?? "") ?? 0.5
        controller.onState = { state in
            let now = Date()
            guard now.timeIntervalSince(lastPrinted) >= interval else { return }
            lastPrinted = now
            let phase: String
            switch state.phase {
            case .noPlayer: phase = "no_player"
            case .sourceUnavailable: phase = "source_unavailable"
            case .noLyrics: phase = "no_lyrics"
            case .ready: phase = "ready"
            }
            var surfaces: [[String: Any]] = []
            if let lyrics = state.lyrics {
                if planLyrics !== lyrics {
                    plan = CoreFFI.Plan(lyrics: lyrics, width: 400, right: false, cover: nil)
                    planLyrics = lyrics
                }
                let ms = state.sample.map { Int(($0.positionSeconds * 1000).rounded()) } ?? 0
                let placement = Placement(anchor: CGPoint(x: 40, y: 100),
                                          direction: Direction(right: false, bottom: true))
                let scene = plan?.update(ms: ms, now: nowSeconds(), placement: placement,
                                         reduced: true, measurer: measurer)
                for surface in scene?.surfaces ?? [] {
                    surfaces.append([
                        "id": surface.id,
                        "role": surface.role.rawValue,
                        "voice": surface.voice == UInt32.max ? -1 : Int(surface.voice),
                        "x": Int(surface.rect.minX.rounded()),
                        "y": Int(surface.rect.minY.rounded()),
                        "w": Int(surface.rect.width.rounded()),
                        "h": Int(surface.rect.height.rounded()),
                        "opacity": Int((surface.opacity * 100).rounded()),
                    ])
                }
            }
            var payload: [String: Any] = [
                "scene": surfaces,
                "phase": phase,
                "source": "music_app_scripting",
                "persistent_id": state.sample?.persistentID as Any? ?? NSNull(),
                "catalog_id": state.track?.descriptor.catalogID as Any? ?? NSNull(),
                "resolved_catalog_id": state.resolvedCatalogID as Any? ?? NSNull(),
                "playing": state.sample?.state.rawValue as Any? ?? NSNull(),
                "position_ms": state.sample.map { Int(($0.positionSeconds * 1000).rounded()) } as Any? ?? NSNull(),
                "duration_ms": state.track.map { Int(($0.durationSeconds * 1000).rounded()) } as Any? ?? NSNull(),
                "quality": state.lyrics?.quality as Any? ?? NSNull(),
                "lines": state.lyrics?.lineCount as Any? ?? NSNull(),
                "timed_units": state.lyrics?.timedUnitCount as Any? ?? NSNull(),
                "lyric_source": state.lyricSource as Any? ?? NSNull(),
                "lyric_match": state.lyricMatch.map { "\($0)" } as Any? ?? NSNull(),
                "artwork": state.track?.artworkData != nil,
                "cache_assets": cache.assetCount(),
                "unavailable_reason": state.unavailableReason as Any? ?? NSNull(),
            ]
            if case .sourceUnavailable(let reason) = state.phase {
                payload["reason"] = reason
            }
            guard let data = try? JSONSerialization.data(withJSONObject: payload,
                                                         options: [.sortedKeys]),
                  let line = String(data: data, encoding: .utf8) else { return }
            // Write directly: Swift's `print` buffers when stdout is a pipe,
            // which would silently lose diagnostics in `amlyric status | jq`.
            FileHandle.standardOutput.write(Data((line + "\n").utf8))
        }
        controller.start()
        // All observation work (and, for this command, all callbacks) runs on
        // the controller's serial queue; the main thread only holds the process.
        Thread.sleep(forTimeInterval: Double(seconds))
        controller.stop()
    }
}
