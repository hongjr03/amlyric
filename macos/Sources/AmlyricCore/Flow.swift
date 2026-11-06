import Foundation
import CoreGraphics

/// Slow cover-coloured motion behind the bubbles.
///
/// The Windows build drove this with WASAPI process-loopback FFT bands. macOS
/// has a public per-process audio tap, but it needs a capture permission prompt
/// and a private audio graph for pure decoration. Here the same flow is driven
/// by lyric activity (which the Windows build already used as its fallback),
/// so no audio is captured, no permission is requested and nothing is stored.
public struct Flow: Equatable {
    private var phase: CGFloat = 0
    private var turn: CGFloat = 0
    private var fast: CGFloat = 0
    private var body: CGFloat = 0
    private var bed: CGFloat = 0
    private var variation: CGFloat = 0
    private var impulse: CGFloat = 0
    private var previous: CGFloat = 0
    private var cooldown: CGFloat = 0

    public init() {}

    /// Parameters the shared mesh needs (the FFT band terms are absent on
    /// macOS because no audio is captured; their contribution is zero).
    public var meshParameters: (phase: CGFloat, turn: CGFloat, body: CGFloat,
                                impulse: CGFloat, variation: CGFloat) {
        (phase, turn, body, impulse, variation)
    }

    private static func approach(_ value: inout CGFloat, _ target: CGFloat,
                                 _ dt: CGFloat, _ rate: CGFloat) {
        value += (target - value) * (1 - exp(-dt * rate))
    }

    public mutating func advance(dt: CGFloat, level: CGFloat, playing: Bool) {
        guard playing else { return }
        let dt = min(max(dt, 0.001), 0.1)
        let level = min(max(level.isFinite ? level : 0, 0), 1)
        let change = level - previous
        previous = level
        cooldown = max(cooldown - dt, 0)
        Flow.approach(&fast, level, dt, level > fast ? 14 : 3.5)
        Flow.approach(&body, level, dt, 1.6)
        Flow.approach(&bed, level, dt, 0.35)
        Flow.approach(&variation, min(abs(change) / dt * 0.12, 1), dt, 2)
        impulse *= exp(-dt * 3.2)
        if change > 0.055, level > body + 0.04, cooldown == 0 {
            impulse = min(change * 2 + max(0, fast - body), 1)
            cooldown = 0.18
        }
        phase = (phase + dt * (0.28 + bed * 0.35 + variation * 0.25))
            .truncatingRemainder(dividingBy: .pi * 2000)
        turn = (turn + dt * (variation * 0.12 + impulse * 0.9))
            .truncatingRemainder(dividingBy: .pi * 2)
    }

    public func center(_ index: Int, scale: CGFloat = 1) -> CGPoint {
        let bases: [CGFloat] = [3.9, 5.5, 2.4, 0.8]
        let angle = bases[index % 4]
            + phase * (0.42 + CGFloat(index) * 0.08)
            + turn * (index.isMultiple(of: 2) ? 0.7 : -0.55)
        let radiusX = (0.34 + body * 0.025) / scale
        let radiusY = (0.32 + fast * 0.03) / scale
        return CGPoint(x: 0.5 + radiusX * cos(angle), y: 0.5 + radiusY * sin(angle))
    }
}
