import Foundation

public enum PlaybackPhase {
    case noPlayer
    case sourceUnavailable(String)
    case ready
    case noLyrics
}

public struct PlaybackViewState {
    public var phase: PlaybackPhase
    public var trackKey: String
    public var sample: FastSample?
    public var track: TrackInfo?
    public var lyrics: Lyrics?
    public var lyricMatch: LyricMatch?
    public var lyricSource: String?
    /// Adam ID of the matched client asset, even when the track had no local
    /// `cnID` atom (streaming-only tracks).
    public var resolvedCatalogID: String?
    public var unavailableReason: String?

    public init(phase: PlaybackPhase, trackKey: String, sample: FastSample?,
                track: TrackInfo?, lyrics: Lyrics?, lyricMatch: LyricMatch?,
                lyricSource: String?, resolvedCatalogID: String? = nil,
                unavailableReason: String?) {
        self.phase = phase
        self.trackKey = trackKey
        self.sample = sample
        self.track = track
        self.lyrics = lyrics
        self.lyricMatch = lyricMatch
        self.lyricSource = lyricSource
        self.resolvedCatalogID = resolvedCatalogID
        self.unavailableReason = unavailableReason
    }

    public static let idle = PlaybackViewState(
        phase: .noPlayer, trackKey: "", sample: nil, track: nil,
        lyrics: nil, lyricMatch: nil, lyricSource: nil, unavailableReason: nil)
}

/// Owns the observation loop: official Apple Events for identity/time, the
/// client's own disk cache for lyrics, bounded retries for a document the
/// client has not fetched yet. All callbacks are delivered on the main queue.
public final class PlaybackController {
    private let source: MusicSource
    private let lyricProviders: [any LyricProvider]
    private let queue = DispatchQueue(label: "amlyric.playback", qos: .utility)
    /// CLI tools without an NSApplication run loop cannot drain the GCD main
    /// queue, so `status` opts into direct delivery on the observation queue.
    private let deliverOnMain: Bool
    private var running = false

    private var track: TrackInfo?
    private var lyrics: Lyrics?
    private var match: LyricMatch?
    private var lyricSource: String?
    private var resolvedID: String?
    private var lookupStarted = Date.distantPast
    private var lookupAttempts = 0
    private var lastLookup = Date.distantPast
    private var reason: String?

    /// Lookup is cheap (bounded directory read) and stops for a genuinely
    /// lyric-less track. Late fetches by the client are still picked up.
    private static let fastDelays: [TimeInterval] = [0, 2, 5, 10, 20, 40, 75]
    private static let slowInterval: TimeInterval = 15
    private static let maxTrackAge: TimeInterval = 300

    public var onState: ((PlaybackViewState) -> Void)?

    public init(source: MusicSource, lyricProviders: [any LyricProvider],
                deliverOnMain: Bool = true) {
        self.source = source
        self.lyricProviders = lyricProviders
        self.deliverOnMain = deliverOnMain
    }

    public convenience init(source: MusicSource, cache: ClientCache = ClientCache(),
                            deliverOnMain: Bool = true) {
        self.init(source: source, lyricProviders: [cache], deliverOnMain: deliverOnMain)
    }

    public func start() {
        queue.async { [weak self] in
            guard let self, !self.running else { return }
            self.running = true
            self.poll()
        }
    }

    public func stop() {
        queue.async { [weak self] in self?.running = false }
    }

    private func poll() {
        guard running else { return }
        let sample: FastSample
        do {
            guard source.isRunning() else { throw MusicError.notRunning }
            sample = try source.fastSample()
            reason = nil
        } catch MusicError.notRunning {
            reason = nil
            track = nil
            lyrics = nil
            match = nil
            lyricSource = nil
            resolvedID = nil
            publish(PlaybackViewState(phase: .noPlayer, trackKey: "", sample: nil,
                                      track: nil, lyrics: nil, lyricMatch: nil,
                                      lyricSource: nil, unavailableReason: nil))
            schedule(1.0)
            return
        } catch {
            reason = (error as? MusicError)?.description ?? String(describing: error)
            publish(PlaybackViewState(phase: .sourceUnavailable(reason ?? "unknown"),
                                      trackKey: track?.persistentID ?? "", sample: nil,
                                      track: track, lyrics: lyrics, lyricMatch: match,
                                      lyricSource: nil, resolvedCatalogID: resolvedID,
                                      unavailableReason: reason))
            schedule(1.5)
            return
        }

        if track?.persistentID != sample.persistentID {
            loadTrack(sample.persistentID)
        }
        if lyrics == nil, track != nil {
            retryLyrics()
        }
        var state = PlaybackViewState(phase: .noLyrics, trackKey: sample.persistentID,
                                      sample: sample, track: track, lyrics: lyrics,
                                      lyricMatch: match, lyricSource: lyricSource,
                                      resolvedCatalogID: resolvedID, unavailableReason: nil)
        if lyrics != nil { state.phase = .ready }
        publish(state)
        schedule(sample.state == .playing ? 0.25 : 0.5)
    }

    private func schedule(_ delay: TimeInterval) {
        queue.asyncAfter(deadline: .now() + delay) { [weak self] in self?.poll() }
    }

    private func loadTrack(_ persistentID: String) {
        guard let info = try? source.trackInfo(persistentID: persistentID) else {
            // A transient scripting failure must not publish a half-known track.
            track = nil
            lyrics = nil
            match = nil
            resolvedID = nil
            return
        }
        track = info
        lyrics = nil
        match = nil
        lyricSource = nil
        resolvedID = nil
        lookupStarted = Date()
        lookupAttempts = 0
        lastLookup = .distantPast
        for provider in lyricProviders {
            provider.prepareForTrackChange()
        }
        retryLyrics()
    }

    private func retryLyrics() {
        guard let track else { return }
        let elapsed = Date().timeIntervalSince(lookupStarted)
        guard elapsed < Self.maxTrackAge else { return }
        let due: Bool
        if let delay = Self.fastDelays.dropFirst(lookupAttempts).first {
            due = elapsed >= delay
        } else {
            due = Date().timeIntervalSince(lastLookup) >= Self.slowInterval
        }
        guard due else { return }
        lookupAttempts += 1
        lastLookup = Date()
        for provider in lyricProviders {
            if let resolution = provider.resolve(for: track.descriptor, force: true) {
                lyrics = resolution.lyrics
                match = resolution.match
                lyricSource = resolution.source
                resolvedID = resolution.catalogID
                return
            }
        }
    }

    private func publish(_ state: PlaybackViewState) {
        if deliverOnMain {
            DispatchQueue.main.async { [weak self] in self?.onState?(state) }
        } else {
            onState?(state)
        }
    }
}
