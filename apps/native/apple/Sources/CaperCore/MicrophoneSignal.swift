import Foundation

/// Web's comparison signal check (media/recording.ts): audible when any sample
/// exceeds 0.001 of full scale.
enum MicrophoneSignal {
    static func audible(_ pcm: Data) -> Bool {
        pcm.withUnsafeBytes { raw in
            raw.bindMemory(to: Int16.self).contains { abs(Int32($0)) > 32 }
        }
    }

    /// Computes a 64-point perceptual waveform from mono signed 16-bit PCM.
    static func waveform(_ pcm: Data, slices: Int = VoiceWaveform.sliceCount) -> [UInt8] {
        guard slices > 0 else { return [] }
        return pcm.withUnsafeBytes { raw in
            let samples = raw.bindMemory(to: Int16.self)
            guard !samples.isEmpty else { return Array(repeating: 0, count: slices) }
            let count = samples.count
            let rms: [Float] = (0..<slices).map { slice in
                let start = slice * count / slices
                let end = max(start + 1, min(count, (slice + 1) * count / slices))
                var sum: Double = 0
                for idx in start..<end {
                    let s = Double(samples[idx]) / 32768.0
                    sum += s * s
                }
                return Float((sum / Double(max(1, end - start))).squareRoot())
            }
            return VoiceWaveform.build(rms: rms, slices: slices)
        }
    }
}
