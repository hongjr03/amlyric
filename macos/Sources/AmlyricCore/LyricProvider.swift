import Foundation

/// A resolved lyric document together with its provenance.
public struct LyricResolution {
    public let lyrics: Lyrics
    public let match: LyricMatch
    public let source: String
    public let catalogID: String?

    public init(lyrics: Lyrics, match: LyricMatch, source: String, catalogID: String? = nil) {
        self.lyrics = lyrics
        self.match = match
        self.source = source
        self.catalogID = catalogID
    }
}

/// Source of external lyric documents for tracks without embedded lyrics.
public protocol LyricProvider: AnyObject {
    /// Stable provider identifier (e.g. `"client_cache"`).
    var id: String { get }
    /// Called when the active track changes so providers can refresh indexes.
    func prepareForTrackChange()
    /// Attempts to resolve lyrics for `descriptor`.
    func resolve(for descriptor: TrackDescriptor, force: Bool) -> LyricResolution?
}
