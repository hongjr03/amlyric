import Foundation

/// Exact catalogue identity from the track's own media file.
///
/// Apple Music stores its Adam ID in the standard MP4 `cnID` metadata atom of
/// downloaded/cached `.m4p` files. AppleScript gives us the track's `location`,
/// so we get the same authoritative ID as the Windows reader without reading
/// another process's memory, pinning a binary hash, or guessing from titles.
/// Streaming-only tracks have no local file; `ClientCache` can still verify a
/// cached response against exact AppleScript metadata in that case.
public enum TrackIdentifier {
    private static let containers: Set<String> = [
        "moov", "udta", "meta", "ilst", "trak", "mdia", "minf", "stbl", "edts",
    ]
    private static let maxBytes = 4 * 1024 * 1024

    public static func catalogID(fileAt url: URL) -> String? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: maxBytes), !data.isEmpty else { return nil }
        return catalogID(in: data)
    }

    /// Walks a bounded prefix of the MP4 atom tree. `cnID` sits in
    /// `moov/udta/meta/ilst`; `meta` carries four extra version/flags bytes.
    public static func catalogID(in data: Data) -> String? {
        let bytes = [UInt8](data)
        var found: UInt64?
        var budget = 4096

        func uint32(_ offset: Int) -> UInt32? {
            guard offset >= 0, offset + 4 <= bytes.count else { return nil }
            return (UInt32(bytes[offset]) << 24) | (UInt32(bytes[offset + 1]) << 16)
                | (UInt32(bytes[offset + 2]) << 8) | UInt32(bytes[offset + 3])
        }
        func name(_ offset: Int) -> String? {
            guard offset >= 0, offset + 4 <= bytes.count else { return nil }
            return String(bytes: bytes[offset..<(offset + 4)], encoding: .macOSRoman)
        }

        func walk(start: Int, end: Int, depth: Int) {
            guard depth <= 8, budget > 0 else { return }
            var offset = start
            while offset + 8 <= end, budget > 0 {
                budget -= 1
                guard var size = uint32(offset), let kind = name(offset + 4) else { return }
                var header = 8
                if size == 1 {
                    guard offset + 16 <= end else { return }
                    var extended: UInt64 = 0
                    for index in 0..<8 { extended = (extended << 8) | UInt64(bytes[offset + 8 + index]) }
                    guard extended <= UInt64(end - offset) else { return }
                    size = UInt32(extended)
                    header = 16
                } else if size == 0 {
                    size = UInt32(end - offset)
                }
                guard size >= header, offset + Int(size) <= end else { return }
                let bodyStart = offset + header
                let bodyEnd = offset + Int(size)
                if kind == "cnID" {
                    // cnID -> data atom -> (type, locale, big-endian integer).
                    // Apple writes 4 bytes for a song id, 8 for album ids.
                    if let dataSize = uint32(bodyStart), dataSize >= 20, dataSize <= 24,
                       name(bodyStart + 4) == "data", bodyStart + Int(dataSize) <= bodyEnd {
                        let count = Int(dataSize) - 16
                        var value: UInt64 = 0
                        for index in 0..<count {
                            value = (value << 8) | UInt64(bytes[bodyStart + 16 + index])
                        }
                        if value != 0 { found = value }
                    }
                    return
                }
                if containers.contains(kind) {
                    let childStart = bodyStart + (kind == "meta" ? 4 : 0)
                    walk(start: childStart, end: bodyEnd, depth: depth + 1)
                }
                offset = bodyEnd
            }
        }
        walk(start: 0, end: bytes.count, depth: 0)
        return found.map(String.init)
    }
}
