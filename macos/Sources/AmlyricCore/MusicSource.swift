import Foundation
import AppKit

public enum PlayerState: String, Sendable {
    case playing
    case paused
    case stopped
    case unknown
}

public struct FastSample: Equatable, Sendable {
    public let positionSeconds: Double
    public let state: PlayerState
    public let persistentID: String
    /// Monotonic time the value was read, estimated as the middle of the
    /// Apple Event round trip (the player produced it between send and reply).
    public let sampledAt: TimeInterval

    public init(positionSeconds: Double, state: PlayerState, persistentID: String,
                sampledAt: TimeInterval) {
        self.positionSeconds = positionSeconds
        self.state = state
        self.persistentID = persistentID
        self.sampledAt = sampledAt
    }
}

public struct TrackInfo: Equatable, Sendable {
    public let persistentID: String
    public let name: String
    public let artist: String
    public let album: String
    public let durationSeconds: Double
    public let fileURL: URL?
    public let artworkData: Data?
    public let descriptor: TrackDescriptor

    public init(persistentID: String, name: String, artist: String, album: String,
                durationSeconds: Double, fileURL: URL?, artworkData: Data?,
                descriptor: TrackDescriptor) {
        self.persistentID = persistentID
        self.name = name
        self.artist = artist
        self.album = album
        self.durationSeconds = durationSeconds
        self.fileURL = fileURL
        self.artworkData = artworkData
        self.descriptor = descriptor
    }
}

/// The entire platform boundary to Music.app: its documented AppleScript
/// dictionary. No process memory, no private frameworks, no version hash, no
/// UI scripting, no automation of the client's lyrics button.
public protocol MusicSource {
    func isRunning() -> Bool
    func fastSample() throws -> FastSample
    func trackInfo(persistentID: String) throws -> TrackInfo
    func artworkData() -> Data?
}

public enum MusicError: Error, CustomStringConvertible {
    case notRunning
    case automation(String)

    public var description: String {
        switch self {
        case .notRunning: return "music_not_running"
        case .automation(let message): return message
        }
    }
}

public final class AppleScriptMusicSource: MusicSource {
    private let fastScript: NSAppleScript
    private let trackScript: NSAppleScript
    private let artworkScript: NSAppleScript

    public init() {
        fastScript = NSAppleScript(source: AppleScriptMusicSource.fastSource)!
        trackScript = NSAppleScript(source: AppleScriptMusicSource.trackSource)!
        artworkScript = NSAppleScript(source: AppleScriptMusicSource.artworkSource)!
    }

    private static let fastSource = """
    tell application "Music"
        return {player position as real, player state as text, (persistent ID of current track as text)}
    end tell
    """

    private static let trackSource = """
    tell application "Music"
        set t to current track
        set out to {}
        set end of out to (name of t as text)
        set end of out to (artist of t as text)
        set end of out to (album of t as text)
        set end of out to (duration of t as real)
        try
            set end of out to (POSIX path of (location of t as alias))
        on error
            set end of out to ""
        end try
        try
            set end of out to (track number of t as integer)
        on error
            set end of out to 0
        end try
        return out
    end tell
    """

    private static let artworkSource = """
    tell application "Music"
        try
            return data of artwork 1 of current track
        on error
            return ""
        end try
    end tell
    """

    public func isRunning() -> Bool {
        !NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Music").isEmpty
    }

    public func fastSample() throws -> FastSample {
        guard isRunning() else { throw MusicError.notRunning }
        let started = nowSeconds()
        let descriptor = try execute(fastScript, minimumItems: 3)
        let sampledAt = (started + nowSeconds()) / 2
        guard let position = descriptor.atIndex(1)?.doubleValue,
              let stateRaw = descriptor.atIndex(2)?.stringValue,
              let persistentID = descriptor.atIndex(3)?.stringValue
        else { throw MusicError.automation("unexpected_reply") }
        return FastSample(positionSeconds: position,
                          state: PlayerState(rawValue: stateRaw) ?? .unknown,
                          persistentID: persistentID,
                          sampledAt: sampledAt)
    }

    public func trackInfo(persistentID: String) throws -> TrackInfo {
        guard isRunning() else { throw MusicError.notRunning }
        let descriptor = try execute(trackScript, minimumItems: 6)
        let name = descriptor.atIndex(1)?.stringValue ?? ""
        let artist = descriptor.atIndex(2)?.stringValue ?? ""
        let album = descriptor.atIndex(3)?.stringValue ?? ""
        let duration = descriptor.atIndex(4)?.doubleValue ?? 0
        let path = descriptor.atIndex(5)?.stringValue ?? ""
        let trackNumber = descriptor.atIndex(6)?.int32Value ?? 0
        let fileURL = path.isEmpty ? nil : URL(fileURLWithPath: path)
        let artwork = artworkData()
        let catalogID = fileURL.flatMap { TrackIdentifier.catalogID(fileAt: $0) }
        let descriptorValue = TrackDescriptor(
            persistentID: persistentID, name: name, artist: artist, album: album,
            durationMs: Int((duration * 1000).rounded()), catalogID: catalogID,
            trackNumber: trackNumber > 0 ? Int(trackNumber) : nil)
        return TrackInfo(persistentID: persistentID, name: name, artist: artist,
                         album: album, durationSeconds: duration, fileURL: fileURL,
                         artworkData: artwork, descriptor: descriptorValue)
    }

    public func artworkData() -> Data? {
        var error: NSDictionary?
        let result = artworkScript.executeAndReturnError(&error)
        guard error == nil else { return nil }
        let data = result.data
        return data.isEmpty ? nil : data
    }

    private func execute(_ script: NSAppleScript, minimumItems: Int) throws -> NSAppleEventDescriptor {
        var error: NSDictionary?
        let result = script.executeAndReturnError(&error)
        if let error {
            let code = error[NSAppleScript.errorNumber] as? Int ?? 0
            throw MusicError.automation(code == -1743 ? "automation_not_authorized" : "apple_event_\(code)")
        }
        guard result.numberOfItems >= minimumItems else {
            throw MusicError.automation("unexpected_reply")
        }
        return result
    }
}
