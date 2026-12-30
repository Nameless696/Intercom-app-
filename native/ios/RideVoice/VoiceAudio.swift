import AVFoundation

final class VoiceAudio {
    var onPacket: ((Data) -> Void)?
    var onError: ((String) -> Void)?
    private var engine: AVAudioEngine?
    private var player: AVAudioPlayerNode?
    private var sequence: UInt16 = 0
    private var phase = 0.0
    private var accumulator = 0.0
    private var count = 0
    private var frame: [Float] = []
    private var scheduled = 0
    private var playbackGeneration = UUID()
    private let playbackFormat = AVAudioFormat(standardFormatWithSampleRate: 8000, channels: 1)!

    func start() throws {
        guard engine == nil else { return }
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .voiceChat,
            options: [.allowBluetooth, .defaultToSpeaker])
        try session.setActive(true)
        let audioEngine = AVAudioEngine()
        let node = AVAudioPlayerNode()
        audioEngine.attach(node)
        audioEngine.connect(node, to: audioEngine.mainMixerNode, format: playbackFormat)
        let input = audioEngine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            throw NSError(domain: "RideVoice", code: 1, userInfo: [NSLocalizedDescriptionKey: "No microphone input"])
        }
        phase = 0; accumulator = 0; count = 0; frame = []; sequence = 0
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self] buffer, _ in
            self?.capture(buffer)
        }
        do {
            audioEngine.prepare()
            try audioEngine.start()
            node.play()
            engine = audioEngine; player = node
        } catch {
            input.removeTap(onBus: 0)
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            throw error
        }
    }
    private func capture(_ buffer: AVAudioPCMBuffer) {
        guard let channel = buffer.floatChannelData?[0] else { return }
        let rate = buffer.format.sampleRate
        for i in 0..<Int(buffer.frameLength) {
            accumulator += Double(channel[i]); count += 1
            phase += 8000
            if phase >= rate {
                phase -= rate
                frame.append(Float(accumulator / Double(max(1, count))))
                accumulator = 0; count = 0
                if frame.count == VoiceCodec.samples {
                    let packet = VoiceCodec.encode(frame, sequence: sequence)
                    sequence &+= 1
                    frame.removeAll(keepingCapacity: true)
                    onPacket?(packet)
                }
            }
        }
    }
    func play(_ data: Data) {
        guard scheduled < 6, let samples = VoiceCodec.decode(data), let node = player,
              let buffer = AVAudioPCMBuffer(pcmFormat: playbackFormat, frameCapacity: 160),
              let channel = buffer.floatChannelData?[0] else { return }
        buffer.frameLength = 160
        for i in 0..<160 { channel[i] = samples[i] }
        scheduled += 1
        let generation = playbackGeneration
        node.scheduleBuffer(buffer) { [weak self] in
            DispatchQueue.main.async {
                guard let self = self, self.playbackGeneration == generation else { return }
                self.scheduled = max(0, self.scheduled - 1)
            }
        }
    }
    func stop() {
        guard let audioEngine = engine else { return }
        playbackGeneration = UUID(); scheduled = 0
        audioEngine.inputNode.removeTap(onBus: 0)
        player?.stop(); audioEngine.stop()
        player = nil; engine = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
