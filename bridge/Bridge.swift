// The Claude bridge: a windowless helper inside Muhabbet.app that Muhabbet starts when you bring
// Claude into a call and stops (SIGTERM, or by closing our stdin) when you take Claude out.
//
// Muhabbet's "Claude" seat carries the Claude desktop app's voice to the call, and while it is in,
// Muhabbet plays each person's voice (no music-bots) into BlackHole 2ch. This helper adds your own
// microphone to BlackHole and makes BlackHole the default input, so the Claude app's voice mode
// hears you and the call; it puts your microphone back when it stops.
// It reports on stdout, one line each: "ready", or "err <reason>" before it exits.

import AppKit
import CoreAudio

let feedUID = "BlackHole2ch_UID"
let system = AudioObjectID(kAudioObjectSystemObject)

func address(_ sel: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: sel, mScope: scope, mElement: kAudioObjectPropertyElementMain)
}

func objectID(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> AudioObjectID {
    var a = address(sel), v = AudioObjectID(0), size = UInt32(MemoryLayout<AudioObjectID>.size)
    AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &v)
    return v
}

@discardableResult
func setDefaultInput(_ dev: AudioObjectID) -> OSStatus {
    var a = address(kAudioHardwarePropertyDefaultInputDevice), v = dev
    return AudioObjectSetPropertyData(system, &a, 0, nil, UInt32(MemoryLayout<AudioObjectID>.size), &v)
}

func string(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> String {
    var a = address(sel), size = UInt32(MemoryLayout<CFString?>.size)
    var v: Unmanaged<CFString>?
    guard AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &v) == 0, let s = v else { return "" }
    return s.takeRetainedValue() as String
}

func channels(_ dev: AudioObjectID, _ scope: AudioObjectPropertyScope) -> Int {
    var a = address(kAudioDevicePropertyStreamConfiguration, scope), size = UInt32(0)
    guard AudioObjectGetPropertyDataSize(dev, &a, 0, nil, &size) == 0, size > 0 else { return 0 }
    let raw = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: 16)
    defer { raw.deallocate() }
    guard AudioObjectGetPropertyData(dev, &a, 0, nil, &size, raw) == 0 else { return 0 }
    return UnsafeMutableAudioBufferListPointer(raw.assumingMemoryBound(to: AudioBufferList.self)).reduce(0) { $0 + Int($1.mNumberChannels) }
}

func device(uid: String) -> AudioObjectID {
    var a = address(kAudioHardwarePropertyTranslateUIDToDevice), v = AudioObjectID(0)
    var size = UInt32(MemoryLayout<AudioObjectID>.size)
    var u = Unmanaged.passUnretained(uid as CFString)
    _ = withUnsafeMutablePointer(to: &u) { AudioObjectGetPropertyData(system, &a, UInt32(MemoryLayout<CFString>.size), $0, &size, &v) }
    return v
}

func running(bundle: String) -> Bool {
    !NSWorkspace.shared.runningApplications.filter { $0.bundleIdentifier == bundle }.isEmpty
}

/// One line to Muhabbet's bridge socket, one line back.
func muhabbet(_ line: String) -> String? {
    let path = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Muhabbet/bridge.sock").path
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return nil }
    defer { close(fd) }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    let bytes = Array(path.utf8.prefix(MemoryLayout.size(ofValue: addr.sun_path) - 1))
    withUnsafeMutableBytes(of: &addr.sun_path) { $0.copyBytes(from: bytes) }
    let ok = withUnsafePointer(to: &addr) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) } }
    guard ok == 0 else { return nil }
    var tv = timeval(tv_sec: 3, tv_usec: 0)
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
    let out = Array((line + "\n").utf8)
    guard write(fd, out, out.count) == out.count else { return nil }
    var reply = [UInt8](), byte: UInt8 = 0
    while read(fd, &byte, 1) == 1, byte != 10 { reply.append(byte) }
    return String(decoding: reply, as: UTF8.self)
}

/// Changes the default input with Muhabbet's mic capture paused: webrtc aborts if it sees the
/// change mid-capture.
@discardableResult
func switchInput(_ dev: AudioObjectID) -> OSStatus {
    _ = muhabbet("hold")
    let st = setDefaultInput(dev)
    Thread.sleep(forTimeInterval: 0.3)
    _ = muhabbet("release")
    return st
}

enum BridgeError: LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let m) = self { m } else { nil } }
}

func check(_ st: OSStatus, _ what: String) throws {
    if st != 0 { throw BridgeError.message("\(what) failed (\(st))") }
}

final class Bridge {
    private var on = false

    private var feed = AudioObjectID(0)
    private var mixDevice = AudioObjectID(0)
    private var proc: AudioDeviceIOProcID?
    private var previousInput = AudioObjectID(0)
    private var watcher: Timer?
    private var since = Date()

    private func say(_ line: String) {
        print(line)
        fflush(stdout)
    }

    func start() {
        do {
            guard let st = muhabbet("status") else { throw BridgeError.message("Muhabbet isn't answering.") }
            guard st == "ok call" || st.hasPrefix("ok claude") else { throw BridgeError.message("Join a voice channel first.") }
            if !running(bundle: "com.anthropic.claudefordesktop") { throw BridgeError.message("Open the Claude app and start voice mode first.") }
            feed = device(uid: feedUID)
            guard feed != 0 else { throw BridgeError.message("Install BlackHole 2ch first: brew install --cask blackhole-2ch") }
            var mic = objectID(system, kAudioHardwarePropertyDefaultInputDevice)
            if mic == feed { mic = previousInput }
            guard mic != 0, mic != feed else { throw BridgeError.message("No microphone found.") }
            let micChannels = channels(mic, kAudioObjectPropertyScopeInput)
            previousInput = mic

            // Your mic, played into BlackHole on BlackHole's clock.
            let mix: [String: Any] = [
                kAudioAggregateDeviceUIDKey: "app.muhabbet.bridge.mix.\(UUID().uuidString)",
                kAudioAggregateDeviceNameKey: "Muhabbet bridge mix",
                kAudioAggregateDeviceIsPrivateKey: true,
                kAudioAggregateDeviceMainSubDeviceKey: feedUID,
                kAudioAggregateDeviceSubDeviceListKey: [
                    [kAudioSubDeviceUIDKey: string(mic, kAudioDevicePropertyDeviceUID), kAudioSubDeviceDriftCompensationKey: true],
                    [kAudioSubDeviceUIDKey: feedUID],
                ],
            ]
            try check(AudioHardwareCreateAggregateDevice(mix as CFDictionary, &mixDevice), "mix device")
            try check(AudioDeviceCreateIOProcIDWithBlock(&proc, mixDevice, nil) { _, input, _, output, _ in
                Bridge.render(UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input)), UnsafeMutableAudioBufferListPointer(output), micChannels: micChannels)
            }, "mix callback")
            try check(AudioDeviceStart(mixDevice, proc), "mix start")

            try check(switchInput(feed), "default microphone")
            // Muhabbet pins your real mic again and joins the Claude seat.
            let answer = muhabbet("on \(string(mic, kAudioObjectPropertyName))") ?? "err Muhabbet isn't answering"
            guard answer == "ok" else { throw BridgeError.message(String(answer.dropFirst(4))) }
            since = Date()
            on = true
            say("ready")
            DispatchQueue.main.async { self.watch() }
        } catch {
            teardown()
            say("err \(error.localizedDescription)")
            exit(1)
        }
    }

    /// Your mic, mono, written to every output channel; the first `micChannels` inputs are the mic.
    static func render(_ input: UnsafeMutableAudioBufferListPointer, _ output: UnsafeMutableAudioBufferListPointer, micChannels: Int) {
        var channel = 0
        var src: (UnsafeMutablePointer<Float>, Int, Int)?
        for b in input where channel < micChannels {
            let n = Int(b.mNumberChannels)
            if n > 0, let data = b.mData?.assumingMemoryBound(to: Float.self) { src = (data, n, Int(b.mDataByteSize) / 4 / n); break }
            channel += n
        }
        for b in output {
            let n = Int(b.mNumberChannels)
            guard n > 0, let data = b.mData?.assumingMemoryBound(to: Float.self) else { continue }
            let count = Int(b.mDataByteSize) / 4 / n
            for f in 0..<count {
                var v: Float = 0
                if let (m, mn, mc) = src, f < mc { for c in 0..<mn { v += m[f * mn + c] }; v /= Float(mn) }
                for c in 0..<n { data[f * n + c] = v }
            }
        }
    }

    private func watch() {
        watcher?.invalidate()
        watcher = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            guard let self, self.on else { return }
            DispatchQueue.global().async {
                let st = muhabbet("status")
                if st == nil || st == "ok idle" || (st == "ok call" && Date().timeIntervalSince(self.since) > 8) {
                    self.stop()
                }
            }
        }
    }

    /// Takes Claude out of the call, puts your microphone back and exits.
    func stop() -> Never {
        if on { _ = muhabbet("off") }
        teardown()
        exit(0)
    }

    func teardown() {
        DispatchQueue.main.async { self.watcher?.invalidate() }
        if feed != 0, objectID(system, kAudioHardwarePropertyDefaultInputDevice) == feed, previousInput != 0 {
            switchInput(previousInput)
        }
        if let p = proc { AudioDeviceStop(mixDevice, p); AudioDeviceDestroyIOProcID(mixDevice, p); proc = nil }
        if mixDevice != 0 { AudioHardwareDestroyAggregateDevice(mixDevice); mixDevice = 0 }
    }
}

@main
enum Main {
    static func main() {
        let bridge = Bridge()
        for sig in [SIGTERM, SIGINT, SIGHUP] {
            signal(sig, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: sig, queue: .main)
            source.setEventHandler { bridge.stop() }
            source.resume()
            Main.keep.append(source)
        }
        // Muhabbet holds our stdin: when it goes away for any reason, so do we.
        DispatchQueue.global().async {
            var byte: UInt8 = 0
            while read(0, &byte, 1) > 0 {}
            DispatchQueue.main.async { bridge.stop() }
        }
        DispatchQueue.global(qos: .userInitiated).async { bridge.start() }
        RunLoop.main.run()
    }
    nonisolated(unsafe) static var keep: [DispatchSourceSignal] = []
}
