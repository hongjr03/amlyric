import AppKit
import CoreAudio
import Foundation

/// Process-scoped audio capture for 「音乐」, the macOS counterpart of the
/// Windows WASAPI process-tree loopback.
///
/// macOS has no loopback device. Since 14.4 the HAL can tap **one process's**
/// audio without touching the rest of the system, which is the closest analogue
/// and the only one that keeps the "never the whole device" rule. The tap needs
/// the System Audio Recording permission; the first attempt shows the prompt.
/// Nothing is stored: samples go straight into the shared FFT and are dropped.
public final class MusicAudioTap {
    public struct Snapshot: Equatable {
        public var peak: Float?
        /// The nine packed floats the visual consumes (`CoreFFI.Audio`). `nil`
        /// until the tap has produced audio.
        public var frame: [Float]?
        public var status: String
        /// Frames the HAL delivered, so "no audio" can be told from "never called".
        public var frames: Int
        public var callbacks: Int

        /// The three band levels alone, for the diagnostic printouts.
        public var bands: [Float]? { frame.map { Array($0.prefix(3)) } }
    }

    /// Why the flow has no spectrum. Shown in the menu bar, not swallowed.
    public enum State: Equatable {
        case idle
        case running
        case unavailable(String)
    }

    private let lock = NSLock()
    private var spectrum: CoreFFI.Spectrum?
    private var pending: [Float] = []
    private var pendingPeak: Float = 0
    private var displayedPeak: Float = 0
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var device = AudioObjectID(kAudioObjectUnknown)
    private var ioProc: AudioDeviceIOProcID?
    private var retryAt = Date.distantPast
    private var tappedPid: pid_t?
    private var nextTargetCheck = Date.distantPast
    private var state: State = .idle
    private var frames = 0
    private var callbacks = 0

    /// `pid` is for diagnostics only (`amlyric audio --pid`); production taps
    /// the first running app matching `bundleIdentifiers`.
    private let targetPid: pid_t?
    private let bundleIdentifiers: [String]

    public init(pid: pid_t? = nil, bundleIdentifiers: [String] = ["com.apple.Music"]) {
        targetPid = pid
        self.bundleIdentifiers = bundleIdentifiers
    }

    deinit { stop() }

    public var currentState: State {
        lock.lock()
        defer { lock.unlock() }
        return state
    }

    /// Creates the tap on first use and retries after a failure. Called from the
    /// overlay's tick; cheap when the tap is already running.
    public func startIfNeeded() {
        let now = Date()
        lock.lock()
        let running = state == .running
        let due = now >= retryAt
        let spectrumExists = spectrum != nil
        let tapped = tappedPid
        let check = now >= nextTargetCheck
        lock.unlock()

        // 「音乐」may restart; a tap on the old process would just stay silent.
        if running, spectrumExists, targetPid == nil, check {
            lock.lock()
            nextTargetCheck = now.addingTimeInterval(2)
            lock.unlock()
            if matchedPid() != tapped {
                stop()
                create()
                return
            }
            return
        }
        if running && spectrumExists { return }
        if !running && !due { return }
        create()
    }

    private func matchedPid() -> pid_t? {
        let targets = Set(bundleIdentifiers)
        return NSWorkspace.shared.runningApplications
            .first { $0.bundleIdentifier.map(targets.contains) ?? false }?
            .processIdentifier
    }

    /// Drains captured samples into the analyser and reports the current levels.
    /// Returns `bands == nil` until the tap has produced audio.
    public func poll() -> Snapshot {
        lock.lock()
        let samples = pending
        pending.removeAll(keepingCapacity: true)
        let blockPeak = pendingPeak
        pendingPeak = 0
        let current = state
        lock.unlock()

        lock.lock()
        let delivered = frames
        let calls = callbacks
        lock.unlock()
        var frame: [Float]?
        if current == .running, let spectrum {
            var index = 0
            while index + 1 < samples.count {
                spectrum.push(left: samples[index], right: samples[index + 1])
                index += 2
            }
            let packed = spectrum.frame
            if packed.count == CoreFFI.audioFloats { frame = packed }
        }

        displayedPeak = max(blockPeak, displayedPeak * 0.7)
        let peak: Float? = current == .running ? displayedPeak : nil
        return Snapshot(peak: peak, frame: frame, status: describe(current),
                        frames: delivered, callbacks: calls)
    }

    /// Rebuilds the tap. A tap that was created while the player was idle may
    /// never start delivering, so a resume gets a fresh one.
    public func restart() {
        stop()
        lock.lock()
        retryAt = Date()
        lock.unlock()
        create()
    }

    public func stop() {
        lock.lock()
        let proc = ioProc
        let device = self.device
        let tap = self.tap
        ioProc = nil
        self.device = AudioObjectID(kAudioObjectUnknown)
        self.tap = AudioObjectID(kAudioObjectUnknown)
        spectrum?.clear()
        if state == .running { state = .idle }
        pending.removeAll()
        lock.unlock()

        if let proc, device != kAudioObjectUnknown {
            AudioDeviceStop(device, proc)
            AudioDeviceDestroyIOProcID(device, proc)
        }
        if device != kAudioObjectUnknown {
            AudioHardwareDestroyAggregateDevice(device)
        }
        if tap != kAudioObjectUnknown, #available(macOS 14.2, *) {
            AudioHardwareDestroyProcessTap(tap)
        }
    }

    private func describe(_ state: State) -> String {
        switch state {
        case .idle: return "idle"
        case .running: return "running"
        case .unavailable(let reason): return reason
        }
    }

    // MARK: - Tap lifecycle

    private func fail(_ reason: String) {
        stop()
        lock.lock()
        state = .unavailable(reason)
        retryAt = Date().addingTimeInterval(5)
        lock.unlock()
    }

    private func create() {
        guard #available(macOS 14.2, *) else {
            fail("needs_macos_14_2")
            return
        }
        let pid: pid_t
        if let targetPid {
            pid = targetPid
        } else if let matched = matchedPid() {
            pid = matched
        } else {
            fail("waiting_for_music")
            return
        }
        guard let object = Self.audioProcessObject(for: pid) else {
            fail("no_audio_process")
            return
        }
        let description = CATapDescription(stereoMixdownOfProcesses: [object])
        description.name = "amlyric"
        description.isPrivate = true
        // Never silence what the user is listening to, and never mix our own
        // output back in.
        description.muteBehavior = .unmuted

        var tap = AudioObjectID(kAudioObjectUnknown)
        let tapStatus = AudioHardwareCreateProcessTap(description, &tap)
        guard tapStatus == noErr, tap != kAudioObjectUnknown else {
            fail(tapStatus == kAudioHardwareIllegalOperationError
                 ? "audio_permission_denied" : "tap_error_\(tapStatus)")
            return
        }

        var uid: CFString = "" as CFString
        var size = UInt32(MemoryLayout<CFString>.size)
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioTapPropertyUID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        guard AudioObjectGetPropertyData(tap, &address, 0, nil, &size, &uid) == noErr else {
            AudioHardwareDestroyProcessTap(tap)
            fail("tap_uid_unavailable")
            return
        }

        var format = AudioStreamBasicDescription()
        size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        address.mSelector = kAudioTapPropertyFormat
        guard AudioObjectGetPropertyData(tap, &address, 0, nil, &size, &format) == noErr,
              format.mFormatID == kAudioFormatLinearPCM,
              format.mFormatFlags & kAudioFormatFlagIsFloat != 0,
              format.mBitsPerChannel == 32 else {
            AudioHardwareDestroyProcessTap(tap)
            fail("unsupported_tap_format")
            return
        }

        // A tap-only aggregate has no clock, so it never runs an IO cycle. The
        // default output device supplies the clock; only the tap is read.
        guard let output = Self.defaultOutputUID() else {
            AudioHardwareDestroyProcessTap(tap)
            fail("no_output_device")
            return
        }
        let aggregate: [String: Any] = [
            kAudioAggregateDeviceNameKey: "amlyric tap",
            kAudioAggregateDeviceUIDKey: "amlyric-tap-\(UUID().uuidString)",
            kAudioAggregateDeviceMainSubDeviceKey: output,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceSubDeviceListKey: [[kAudioSubDeviceUIDKey: output]],
            kAudioAggregateDeviceTapListKey: [[
                kAudioSubTapUIDKey: uid,
                kAudioSubTapDriftCompensationKey: true,
            ]],
        ]
        var device = AudioObjectID(kAudioObjectUnknown)
        let deviceStatus = AudioHardwareCreateAggregateDevice(
            aggregate as CFDictionary, &device)
        guard deviceStatus == noErr, device != kAudioObjectUnknown else {
            AudioHardwareDestroyProcessTap(tap)
            fail("aggregate_error_\(deviceStatus)")
            return
        }

        let channels = Int(format.mChannelsPerFrame)
        let interleaved = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved == 0
        var proc: AudioDeviceIOProcID?
        let status = AudioDeviceCreateIOProcIDWithBlock(&proc, device, nil) {
            [weak self] _, input, _, _, _ in
            guard let self else { return }
            self.lock.lock()
            self.callbacks += 1
            self.lock.unlock()
            self.consume(input, channels: channels, interleaved: interleaved)
        }
        guard status == noErr, let proc else {
            AudioHardwareDestroyAggregateDevice(device)
            AudioHardwareDestroyProcessTap(tap)
            fail("ioproc_error_\(status)")
            return
        }
        let started = AudioDeviceStart(device, proc)
        guard started == noErr else {
            AudioDeviceDestroyIOProcID(device, proc)
            AudioHardwareDestroyAggregateDevice(device)
            AudioHardwareDestroyProcessTap(tap)
            fail("start_error_\(started)")
            return
        }

        lock.lock()
        spectrum = CoreFFI.Spectrum(sampleRate: Int(format.mSampleRate.rounded()))
        tappedPid = pid
        nextTargetCheck = Date().addingTimeInterval(2)
        self.tap = tap
        self.device = device
        ioProc = proc
        state = .running
        lock.unlock()
    }

    /// HAL thread: copy samples out and keep the callback short.
    private func consume(_ input: UnsafePointer<AudioBufferList>,
                         channels: Int, interleaved: Bool) {
        let (samples, peak) = Self.frames(from: input, channels: channels,
                                          interleaved: interleaved)
        guard !samples.isEmpty else { return }
        lock.lock()
        frames += samples.count / 2
        // The analyser consumes 1024-sample hops; this cap keeps a stalled tick
        // from growing the buffer without bound.
        if pending.count < 48_000 * 2 {
            pending.append(contentsOf: samples)
            pendingPeak = max(pendingPeak, peak)
        }
        lock.unlock()
    }

    /// Interleaved and planar float32 buffers both have to end up as one
    /// interleaved stereo stream. Pure, so it can be exercised off the HAL.
    public static func frames(from input: UnsafePointer<AudioBufferList>, channels: Int,
                              interleaved: Bool) -> (samples: [Float], peak: Float) {
        let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
        var samples: [Float] = []
        var peak: Float = 0
        if interleaved || buffers.count < 2 {
            guard let first = buffers.first, let data = first.mData else { return ([], 0) }
            let stride = max(channels, 1)
            let count = Int(first.mDataByteSize) / MemoryLayout<Float>.size
            guard count >= stride else { return ([], 0) }
            let values = data.bindMemory(to: Float.self, capacity: count)
            samples.reserveCapacity(count / stride * 2)
            var index = 0
            while index + stride <= count {
                let left = values[index].isFinite ? values[index] : 0
                let right = stride > 1 ? values[index + 1] : left
                samples.append(left)
                samples.append(right.isFinite ? right : 0)
                peak = max(peak, max(abs(left), abs(right)))
                index += stride
            }
        } else {
            guard let left = buffers[0].mData, let right = buffers[1].mData else {
                return ([], 0)
            }
            let count = min(Int(buffers[0].mDataByteSize), Int(buffers[1].mDataByteSize))
                / MemoryLayout<Float>.size
            guard count > 0 else { return ([], 0) }
            let lhs = left.bindMemory(to: Float.self, capacity: count)
            let rhs = right.bindMemory(to: Float.self, capacity: count)
            samples.reserveCapacity(count * 2)
            for index in 0..<count {
                let l = lhs[index].isFinite ? lhs[index] : 0
                let r = rhs[index].isFinite ? rhs[index] : 0
                samples.append(l)
                samples.append(r)
                peak = max(peak, max(abs(l), abs(r)))
            }
        }
        return (samples, peak)
    }

    // MARK: - HAL helpers

    private static func audioProcessObject(for pid: pid_t) -> AudioObjectID? {
        for object in objectList(kAudioHardwarePropertyProcessObjectList) {
            var value: pid_t = 0
            var size = UInt32(MemoryLayout<pid_t>.size)
            var address = AudioObjectPropertyAddress(
                mSelector: kAudioProcessPropertyPID,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain)
            guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr
            else { continue }
            if value == pid { return object }
        }
        return nil
    }

    private static func defaultOutputUID() -> CFString? {
        var device = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0,
                                         nil, &size, &device) == noErr,
              device != kAudioObjectUnknown else { return nil }
        var uid: CFString = "" as CFString
        size = UInt32(MemoryLayout<CFString>.size)
        address.mSelector = kAudioDevicePropertyDeviceUID
        guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &uid) == noErr
        else { return nil }
        return uid
    }

    private static func objectList(_ selector: AudioObjectPropertySelector) -> [AudioObjectID] {
        var address = AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var size = UInt32(0)
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr,
              size > 0 else { return [] }
        var values = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &address, 0, nil, &size, &values) == noErr
        else { return [] }
        return values
    }
}
