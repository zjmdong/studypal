import AVFoundation

/// Plays speech as it arrives: 16-bit mono samples at 24 kHz, in pieces of any length.
@MainActor final class SpeechPlayer {
    /// Called with true when the voice starts and false when it falls silent.
    var onActivity: (Bool) -> Void = { _ in }
    private(set) var active = false { didSet { if active != oldValue { onActivity(active) } } }

    private let engine = AVAudioEngine(), voice = AVAudioPlayerNode()
    /// Changes speed and pitch together, like a tape.
    private let speed = AVAudioUnitVarispeed()
    private let format = AVAudioFormat(standardFormatWithSampleRate: 24_000, channels: 1)!
    /// The short tone after a wake word has its own player, so it never cuts into speech.
    private let bell = AVAudioPlayerNode()
    private var ringing = 0
    private var ready = false
    private var carry: UInt8?
    private var waiting: [Float] = []
    private var scheduled: [AVAudioPCMBuffer] = []
    private var onDrain: (() -> Void)?
    /// Pieces of an earlier voice still report that they ended.
    private var run = 0
    private static let piece = 12_000

    private func open() throws {
        if !ready {
            engine.attach(voice)
            engine.attach(speed)
            engine.attach(bell)
            engine.connect(bell, to: engine.mainMixerNode, format: format)
            engine.connect(voice, to: speed, format: format)
            engine.connect(speed, to: engine.mainMixerNode, format: format)
            // Another output device stops the engine.
            NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.reopen() }
            }
            ready = true
        }
        if !engine.isRunning { try engine.start() }
        if !voice.isPlaying { voice.play() }
    }
    private func reopen() {
        guard active else { return }
        run += 1
        let again = scheduled
        voice.stop()
        guard (try? open()) != nil else { return stop(notify: true) }
        scheduled = []
        for buffer in again { schedule(buffer) }
        feed()
    }

    /// Returns the milliseconds until these samples are heard.
    @discardableResult
    func play(_ encoded: String, emotion: String, rate: Double, volume: Double) -> Double {
        var bytes = Data(base64Encoded: encoded) ?? Data()
        if let carry { bytes.insert(carry, at: bytes.startIndex) }
        carry = bytes.count % 2 == 1 ? bytes.removeLast() : nil
        guard !bytes.isEmpty else { return 0 }
        do { try open() } catch { return 0 }
        var ahead = waiting.count
        for buffer in scheduled { ahead += Int(buffer.frameLength) }
        let samples: [Float] = bytes.withUnsafeBytes { raw in
            (0..<raw.count / 2).map { Float(Int16(littleEndian: raw.loadUnaligned(fromByteOffset: $0 * 2, as: Int16.self))) / 32768 }
        }
        waiting += samples
        let pitch: Double = emotion == "轻快" ? 1.07 : emotion == "沉稳" ? 0.94 : 1
        let pace = rate * pitch
        speed.rate = Float(pace)
        voice.volume = Float(volume / 100)
        active = true
        feed()
        let wait: Double = Double(ahead) / 24 / pace
        return wait + engine.outputNode.presentationLatency * 1000
    }
    /// Only a few seconds are handed to the audio system at a time.
    private func feed() {
        while !waiting.isEmpty, scheduled.count < 7 {
            let count = min(waiting.count, Self.piece)
            guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)) else { return }
            buffer.frameLength = AVAudioFrameCount(count)
            waiting.withUnsafeBufferPointer { buffer.floatChannelData![0].update(from: $0.baseAddress!, count: count) }
            waiting.removeFirst(count)
            schedule(buffer)
        }
    }
    private func schedule(_ buffer: AVAudioPCMBuffer) {
        scheduled.append(buffer)
        let run = run
        voice.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self, self.run == run, !self.scheduled.isEmpty else { return }
                self.scheduled.removeFirst()
                self.feed()
                self.drain()
            }
        }
    }
    /// Runs `work` once everything received so far has been heard.
    func finished(_ work: @escaping () -> Void) {
        onDrain = work
        drain()
    }
    private func drain() {
        guard scheduled.isEmpty, waiting.isEmpty else { return }
        active = false
        // An idle engine keeps the audio device awake.
        rest()
        let done = onDrain
        onDrain = nil
        done?()
    }
    private func rest() { if engine.isRunning, ringing == 0 { engine.pause() } }
    func chime(_ volume: Double) {
        let count = 24_000 * 12 / 100
        guard volume > 0, (try? open()) != nil, let tone = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)) else { return }
        tone.frameLength = AVAudioFrameCount(count)
        var phase = 0.0
        for i in 0..<count {
            let t = Double(i) / 24_000
            phase += 2 * .pi * 680 * pow(925 / 680, min(1, t / 0.08)) / 24_000
            let loud = 0.09 * volume / 100
            let gain = t < 0.012 ? 0.0001 * pow(loud / 0.0001, t / 0.012) : loud * pow(0.0001 / loud, min(1, (t - 0.012) / 0.103))
            tone.floatChannelData![0][i] = Float(sin(phase) * gain)
        }
        ringing += 1
        bell.scheduleBuffer(tone, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self else { return }
                self.ringing -= 1
                if !self.active { self.rest() }
            }
        }
        bell.play()
    }
    func stop(notify: Bool = false) {
        let done = onDrain
        onDrain = nil
        run += 1
        if ready { voice.stop() }
        rest()
        scheduled = []
        waiting = []
        carry = nil
        active = false
        if notify { done?() }
    }
}
