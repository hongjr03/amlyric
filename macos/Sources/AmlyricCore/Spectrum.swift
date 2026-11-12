import CAmlyric
import CoreGraphics
import Foundation

extension CoreFFI {
    /// Three-band spectrum of whatever the platform captured. The FFT itself is
    /// the shared core's (`crates/core/src/spectrum.rs`), so both platforms feed
    /// the flow from the same analyser.
    public final class Spectrum {
        private let raw: OpaquePointer

        public init?(sampleRate: Int) {
            guard let raw = amlyric_spectrum_new_rate(UInt32(max(sampleRate, 8_000))) else {
                return nil
            }
            self.raw = raw
        }

        deinit { amlyric_spectrum_free(raw) }

        public func clear() { amlyric_spectrum_clear(raw) }

        public func push(left: Float, right: Float) {
            amlyric_spectrum_push(raw, left, right)
        }

        /// Linear RMS per band: 35–250 Hz, 250 Hz–2 kHz, 2–16 kHz.
        public var rms: [Float] {
            var values = [Float](repeating: 0, count: 3)
            let written = values.withUnsafeMutableBufferPointer {
                amlyric_spectrum_rms(raw, $0.baseAddress)
            }
            return written == 3 ? values : []
        }

        /// The same bands on the fixed dBFS scale the flow consumes (0…1).
        public var visual: [Float] {
            var values = [Float](repeating: 0, count: 3)
            let written = values.withUnsafeMutableBufferPointer {
                amlyric_spectrum_visual(raw, $0.baseAddress)
            }
            return written == 3 ? values : []
        }

        /// The packed audio contract the visual consumes, one array for both
        /// platforms: three band levels, three width shares, flux, centroid,
        /// novelty, beat period, beat phase, beat confidence and the frame count.
        public var frame: [Float] {
            var values = [Float](repeating: 0, count: CoreFFI.audioFloats)
            let written = values.withUnsafeMutableBufferPointer {
                amlyric_spectrum_frame(raw, $0.baseAddress)
            }
            return written == CoreFFI.audioFloats ? values : []
        }

        /// Share of each band that sits outside the centre, 0…1.
        public var width: [Float] { frame.count == CoreFFI.audioFloats ? Array(frame[3..<6]) : [] }

        /// Where the beat clock is, 0…1, and how sure the tempo estimate is.
        public var beatPhase: Float { frame.count == CoreFFI.audioFloats ? frame[10] : 0 }
        public var beatPeriod: Float { frame.count == CoreFFI.audioFloats ? frame[9] : 0 }
        public var confidence: Float { frame.count == CoreFFI.audioFloats ? frame[11] : 0 }
    }
}
