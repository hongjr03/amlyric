import AmlyricCore
import Foundation

/// `amlyric audio [--seconds 6]`: is 「音乐」's own audio being analysed, and what
/// do the three bands look like? Prints one JSON line per 100 ms. No audio is
/// kept, and nothing outside the Music process is captured.
enum AudioCommand {
    /// `pid` taps another process instead of 「音乐」, so the capture path can be
    /// exercised with `afplay` without touching the user's playback.
    static func run(seconds: Int, pid: pid_t? = nil) {
        let tap = MusicAudioTap(pid: pid)
        let deadline = Date().addingTimeInterval(Double(seconds))
        var lastPrinted = Date.distantPast
        while Date() < deadline {
            tap.startIfNeeded()
            let levels = tap.poll()
            let now = Date()
            if now.timeIntervalSince(lastPrinted) >= 0.1 {
                lastPrinted = now
                var payload: [String: Any] = ["status": levels.status,
                                              "frames": levels.frames,
                                              "callbacks": levels.callbacks]
                payload["peak"] = levels.peak.map { Double($0) } as Any? ?? NSNull()
                payload["bands"] = levels.bands.map { $0.map { Double($0) } } as Any? ?? NSNull()
                payload["width"] = levels.frame.map {
                    $0.dropFirst(3).prefix(3).map { Double($0) }
                } as Any? ?? NSNull()
                payload["flux"] = levels.frame.map { Double($0[6]) } as Any? ?? NSNull()
                payload["bpm"] = levels.frame.map { Double(60.0 / max($0[9], 0.01)) } as Any? ?? NSNull()
                payload["beatPhase"] = levels.frame.map { Double($0[10]) } as Any? ?? NSNull()
                payload["beatConfidence"] = levels.frame.map { Double($0[11]) } as Any? ?? NSNull()
                if let data = try? JSONSerialization.data(withJSONObject: payload,
                                                          options: [.sortedKeys]),
                   let line = String(data: data, encoding: .utf8) {
                    FileHandle.standardOutput.write(Data((line + "\n").utf8))
                }
            }
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        tap.stop()
    }
}
