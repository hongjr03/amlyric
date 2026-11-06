import Foundation

/// Monotonic seconds. `ProcessInfo.systemUptime` is unaffected by wall-clock
/// changes and is the same clock used for Apple Event sample timestamps.
public func nowSeconds() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

/// Interpolates Music.app's authoritative `player position` between samples.
///
/// Unlike the Windows reader, AppleScript returns a live player position, not a
/// stale cache field. We still interpolate (Apple Events cost tens of
/// milliseconds) and still refuse to extrapolate forever if the player stops
/// reporting progress. Pause and seek re-anchor immediately.
public struct PlaybackClock {
    private var trackKey = ""
    private var positionMs: Double = 0
    private var lastTick: TimeInterval = 0
    private var lastProgressAt: TimeInterval = 0
    private var lastRawMs: Int = 0
    private var playing = false
    private var initialized = false

    public init() {}

    public mutating func reset() { initialized = false }

    public mutating func observe(rawMs: Int, playing: Bool, sampledAt: TimeInterval,
                                 trackKey: String, now: TimeInterval) {
        _ = tick(now)
        let age = playing ? max(0, now - sampledAt) * 1000 : 0
        let target = Double(rawMs) + age
        let changed = !initialized || self.trackKey != trackKey || self.playing != playing
        let fresh = rawMs != lastRawMs
        let error = target - positionMs
        if changed || !playing || (fresh && (rawMs < lastRawMs || abs(error) > 500)) {
            positionMs = target
        } else if fresh {
            positionMs += min(max(error, -100), 100) * 0.25
        }
        if changed || rawMs != lastRawMs { lastProgressAt = now }
        self.trackKey = trackKey
        lastRawMs = rawMs
        self.playing = playing
        initialized = true
        lastTick = now
    }

    public mutating func tick(_ now: TimeInterval) -> Int {
        guard initialized else { return 0 }
        if playing {
            let limit = lastProgressAt + 3
            let until = min(now, limit)
            positionMs += max(0, until - lastTick) * 1000
        }
        lastTick = now
        return Int(positionMs.rounded())
    }
}
