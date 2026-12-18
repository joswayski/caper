import AVFoundation
import CoreGraphics
import Foundation

/// Visual palette for the Multi-strata Signal Drift waveform.
public enum VoiceStrataTheme: Equatable, Sendable {
    /// Randomized prismatic colors matching Caper's Update Modal shine.
    case prismatic
    /// Botanical Caper greens for `+ → Voice note` recordings.
    case botanical
}

/// RGB triple in `0...1`.
public struct VoiceStrataRGB: Equatable, Sendable {
    public let r: Double
    public let g: Double
    public let b: Double

    public init(hex: UInt32) {
        r = Double((hex >> 16) & 0xFF) / 255.0
        g = Double((hex >> 8) & 0xFF) / 255.0
        b = Double(hex & 0xFF) / 255.0
    }
}

/// Randomized per-session seed: color order and organic turbulence frequencies/phases.
public struct VoiceStrataSeed: Equatable, Sendable {
    public static let prismaticPalette: [VoiceStrataRGB] = [
        VoiceStrataRGB(hex: 0xA780F2),
        VoiceStrataRGB(hex: 0x68AFEC),
        VoiceStrataRGB(hex: 0x63D2C1),
        VoiceStrataRGB(hex: 0xD7CD82),
        VoiceStrataRGB(hex: 0xE58BB7),
    ]

    public static let botanicalPalette: [VoiceStrataRGB] = [
        VoiceStrataRGB(hex: 0x4CC970),
        VoiceStrataRGB(hex: 0x77A659),
        VoiceStrataRGB(hex: 0xB9D9A3),
        VoiceStrataRGB(hex: 0x638E46),
        VoiceStrataRGB(hex: 0xD8ECCB),
    ]

    public let colors: [VoiceStrataRGB]
    public let freqA: Double
    public let freqB: Double
    public let phaseA: Double
    public let phaseB: Double
    public let jitter: Double

    public static func random(theme: VoiceStrataTheme) -> VoiceStrataSeed {
        var palette = theme == .prismatic ? prismaticPalette : botanicalPalette
        palette.shuffle()
        return VoiceStrataSeed(
            colors: palette,
            freqA: Double.random(in: 2.3...4.4),
            freqB: Double.random(in: 5.5...9.0),
            phaseA: Double.random(in: 0...(Double.pi * 2)),
            phaseB: Double.random(in: 0...(Double.pi * 2)),
            jitter: Double.random(in: 0.72...1.32)
        )
    }

    /// Deterministic prismatic seed hashed from waveform bytes so each sent voice
    /// note keeps its own randomized prismatic palette across redraws.
    public static func fromWaveform(_ waveform: [UInt8]?) -> VoiceStrataSeed {
        var h: UInt64 = 0xcbf29ce484222325
        if let bytes = waveform {
            for b in bytes {
                h ^= UInt64(b)
                h = h &* 0x100000001b3
            }
        }
        var state = h == 0 ? 0x9e3779b97f4a7c15 : h
        func nextUnit() -> Double {
            state &+= 0x9e3779b97f4a7c15
            var z = state
            z = (z ^ (z >> 30)) &* 0xbf58476d1ce4e5b9
            z = (z ^ (z >> 27)) &* 0x94d049bb133111eb
            z = z ^ (z >> 31)
            return Double(z >> 11) / Double(1 << 53)
        }
        var palette = prismaticPalette
        for i in stride(from: palette.count - 1, through: 1, by: -1) {
            let j = Int(nextUnit() * Double(i + 1)) % (i + 1)
            palette.swapAt(i, j)
        }
        return VoiceStrataSeed(
            colors: palette,
            freqA: 2.3 + nextUnit() * 2.1,
            freqB: 5.5 + nextUnit() * 3.5,
            phaseA: nextUnit() * Double.pi * 2,
            phaseB: nextUnit() * Double.pi * 2,
            jitter: 0.72 + nextUnit() * 0.60
        )
    }
}

/// Staggered 4-layer Multi-strata ring buffer with organic turbulence and wide 38% left fade.
public struct VoiceStrataMeter: Sendable {
    public static let historyCount = 68
    public static let layerCount = 4
    private static let layerAttack: [Double] = [0.68, 0.44, 0.28, 0.16]
    private static let layerDecay: [Double] = [0.46, 0.26, 0.16, 0.10]
    private static let layerGain: [Double] = [1.0, 0.74, 0.50, 0.30]
    private static let layerStroke: [Double] = [1.85, 1.45, 1.15, 0.9]
    private static let layerAlpha: [Double] = [0.95, 0.62, 0.38, 0.20]
    private static let layerFill: [Double] = [0.22, 0.11, 0.05, 0.02]

    public var theme: VoiceStrataTheme
    public var seed: VoiceStrataSeed
    private var rings: [[Double]]
    private var head: Int = 0
    private var smoothed: [Double] = [0.06, 0.05, 0.04, 0.03]
    private var time: Double = 0

    public init(theme: VoiceStrataTheme = .prismatic) {
        self.theme = theme
        self.seed = VoiceStrataSeed.random(theme: theme)
        self.rings = Array(repeating: Array(repeating: 0.04, count: Self.historyCount), count: Self.layerCount)
    }

    public mutating func reset(theme: VoiceStrataTheme) {
        self.theme = theme
        self.seed = VoiceStrataSeed.random(theme: theme)
        self.rings = Array(repeating: Array(repeating: 0.04, count: Self.historyCount), count: Self.layerCount)
        self.head = 0
        self.smoothed = [0.06, 0.05, 0.04, 0.03]
        self.time = 0
    }

    public mutating func sample(_ level: Float) {
        // Stretch -43...-24 dBFS to full height so conversational speech
        // (about -30 dBFS) already reaches three-quarters height.
        let shaped = pow(min(1.0, max(0.0, (Double(level) - 0.14) / 0.38)), 0.7)
        time += 0.16
        head = (head + 1) % Self.historyCount
        for layer in 0..<Self.layerCount {
            let rate = shaped > smoothed[layer] ? Self.layerAttack[layer] : Self.layerDecay[layer]
            smoothed[layer] += (shaped - smoothed[layer]) * rate
            let turb = 1.0 + 0.16 * seed.jitter * sin(time * (seed.freqA * 0.45) + seed.phaseA + Double(layer) * 1.15)
                + 0.09 * seed.jitter * cos(time * (seed.freqB * 0.28) + seed.phaseB + Double(layer) * 2.05)
            let floor = 0.055 - Double(layer) * 0.008
            let value = min(1.0, max(floor, smoothed[layer] * Self.layerGain[layer] * turb + floor))
            rings[layer][head] = value
        }
    }

    /// Wide, smooth 38% left fade and gentle right-edge feather.
    public static func envelope(_ u: Double) -> Double {
        let clamped = min(1.0, max(0.0, u))
        let leftT = min(1.0, clamped / 0.38)
        let left = leftT * leftT * (3.0 - 2.0 * leftT)
        let rightT = min(1.0, (1.0 - clamped) / 0.08)
        let right = rightT * rightT * (3.0 - 2.0 * rightT)
        return left * right
    }

    /// Reads smoothly interpolated level for `layer` at normalized horizontal position `u` (0 = left, 1 = right).
    public func level(layer: Int, u: Double, scrollFraction: Double) -> Double {
        guard layer >= 0, layer < Self.layerCount else { return 0.04 }
        let ring = rings[layer]
        let count = Self.historyCount
        let span = Double(count - 2)
        let pos = min(span, max(0.0, u * span + min(1.0, max(0.0, scrollFraction))))
        let idx0 = Int(pos)
        let frac = pos - Double(idx0)
        let oldest = (head + 1) % count
        let a = ring[(oldest + idx0) % count]
        let b = ring[(oldest + min(count - 1, idx0 + 1)) % count]
        let base = a + (b - a) * frac
        let env = Self.envelope(u)
        let ripple = 1.0 + 0.08 * seed.jitter * sin(u * seed.freqA * 3.1 + seed.phaseA + Double(layer) * 0.9)
        return min(1.0, max(0.02, base * env * ripple))
    }

    /// Draws the 4-layer prismatic or botanical Multi-strata waveform into any CoreGraphics context.
    public func draw(in context: CGContext, rect: CGRect, scrollFraction: Double, phaseShift: Double = 0) {
        guard rect.width > 4, rect.height > 4 else { return }
        let midY = rect.midY
        let maxAmp = max(3.0, rect.height * 0.44)
        let points = max(24, min(72, Int(rect.width / 5.0)))
        let space = CGColorSpaceCreateDeviceRGB()

        let makeGradient: (Double) -> CGGradient? = { alpha in
            var comps: [CGFloat] = []
            var locs: [CGFloat] = []
            let count = max(2, seed.colors.count)
            for i in 0..<count {
                let c = seed.colors[i % seed.colors.count]
                let u = Double(i) / Double(count - 1)
                let edgeAlpha = alpha * Self.envelope(max(0.04, u))
                comps.append(contentsOf: [CGFloat(c.r), CGFloat(c.g), CGFloat(c.b), CGFloat(edgeAlpha)])
                locs.append(CGFloat(u))
            }
            return CGGradient(colorSpace: space, colorComponents: comps, locations: locs, count: count)
        }

        // Draw outer (quietest) layers first so the crispest inner stratum sits on top.
        for layer in stride(from: Self.layerCount - 1, through: 0, by: -1) {
            var upper: [CGPoint] = []
            var lower: [CGPoint] = []
            upper.reserveCapacity(points + 1)
            lower.reserveCapacity(points + 1)

            for i in 0...points {
                let u = Double(i) / Double(points)
                let x = rect.minX + CGFloat(u) * rect.width
                let amp = CGFloat(level(layer: layer, u: u, scrollFraction: scrollFraction)) * maxAmp
                let drift = CGFloat(sin(u * seed.freqB * 1.4 + phaseShift + Double(layer) * 1.3)) * min(1.5, amp * 0.14)
                upper.append(CGPoint(x: x, y: midY - amp + drift))
                lower.append(CGPoint(x: x, y: midY + amp + drift))
            }

            let fillPath = CGMutablePath()
            if let first = upper.first {
                fillPath.move(to: first)
                for p in upper.dropFirst() { fillPath.addLine(to: p) }
                for p in lower.reversed() { fillPath.addLine(to: p) }
                fillPath.closeSubpath()
            }

            if let fillGrad = makeGradient(Self.layerFill[layer]) {
                context.saveGState()
                context.addPath(fillPath)
                context.clip()
                context.drawLinearGradient(
                    fillGrad,
                    start: CGPoint(x: rect.minX, y: midY),
                    end: CGPoint(x: rect.maxX, y: midY),
                    options: []
                )
                context.restoreGState()
            }

            let strokePath = CGMutablePath()
            if let firstU = upper.first {
                strokePath.move(to: firstU)
                for p in upper.dropFirst() { strokePath.addLine(to: p) }
            }
            if let firstL = lower.first {
                strokePath.move(to: firstL)
                for p in lower.dropFirst() { strokePath.addLine(to: p) }
            }

            if let strokeGrad = makeGradient(Self.layerAlpha[layer]) {
                context.saveGState()
                context.addPath(strokePath)
                context.setLineWidth(CGFloat(Self.layerStroke[layer]))
                context.setLineCap(.round)
                context.setLineJoin(.round)
                context.replacePathWithStrokedPath()
                context.clip()
                context.drawLinearGradient(
                    strokeGrad,
                    start: CGPoint(x: rect.minX, y: midY),
                    end: CGPoint(x: rect.maxX, y: midY),
                    options: []
                )
                context.restoreGState()
            }
        }
    }

    /// Draws the static Multi-strata waveform at a single uniform `intensity` (used to
    /// cache played/unplayed/idle bitmaps once instead of re-rasterizing at 20–30 Hz).
    public static func drawPreviewStrata(
        in context: CGContext,
        rect: CGRect,
        waveform: [UInt8]?,
        intensity: Double,
        seed: VoiceStrataSeed? = nil
    ) {
        drawPreviewWave(
            in: context,
            rect: rect,
            waveform: waveform,
            progress: intensity >= 0.99 ? 1.0 : 0.0,
            seed: seed,
            showPlayhead: false,
            uniformIntensity: intensity
        )
    }

    /// Draws a static scrubbable Multi-strata prismatic waveform for voice-note
    /// preview pills and sent voice messages.
    public static func drawPreviewWave(
        in context: CGContext,
        rect: CGRect,
        waveform: [UInt8]?,
        progress: Double,
        seed: VoiceStrataSeed? = nil,
        showPlayhead: Bool = false,
        uniformIntensity: Double? = nil
    ) {
        guard rect.width > 4, rect.height > 4 else { return }
        let activeSeed = seed ?? VoiceStrataSeed.fromWaveform(waveform)
        let midY = rect.midY
        let points = max(28, min(88, Int((rect.width / 4.5).rounded())))
        let dx = rect.width / CGFloat(points - 1)
        let peaks = VoiceWaveform.resample(waveform, count: 56)
        let clamped = min(1.0, max(0.0, progress))
        let space = CGColorSpaceCreateDeviceRGB()

        let makeGradient: (Double) -> CGGradient? = { opacity in
            let stops: [(CGFloat, Double)] = [
                (0.0, opacity * 0.72),
                (0.25, opacity),
                (0.55, opacity),
                (0.82, opacity),
                (1.0, opacity * 0.80),
            ]
            var comps: [CGFloat] = []
            var locs: [CGFloat] = []
            for (idx, (loc, a)) in stops.enumerated() {
                let c = activeSeed.colors[idx % activeSeed.colors.count]
                comps.append(contentsOf: [CGFloat(c.r), CGFloat(c.g), CGFloat(c.b), CGFloat(min(1, max(0, a)))])
                locs.append(loc)
            }
            return CGGradient(colorSpace: space, colorComponents: comps, locations: locs, count: stops.count)
        }

        let radii: [Double] = [2.6, 1.5, 0.7, 0.25]
        let scales: [Double] = [1.08, 0.90, 0.68, 0.42]
        func samplePeak(_ u: Double, radius: Double) -> Double {
            guard !peaks.isEmpty else { return 0.18 }
            let center = u * Double(peaks.count - 1)
            let span = Int(ceil(radius * 2.0))
            let base = Int(center.rounded())
            let last = peaks.count - 1
            var sum = 0.0
            var weight = 0.0
            for d in -span...span {
                let idx = min(last, max(0, base + d))
                let w = exp(-(Double(d * d)) / (2.0 * radius * radius))
                sum += peaks[idx] * w
                weight += w
            }
            return weight > 0 ? sum / weight : 0.18
        }

        var profiles: [[CGFloat]] = []
        profiles.reserveCapacity(4)
        for layer in 0..<4 {
            let maxAmp = Double(rect.height) * 0.45 * scales[layer]
            let r = radii[layer]
            var prof: [CGFloat] = []
            prof.reserveCapacity(points)
            for i in 0..<points {
                let u = Double(i) / Double(points - 1)
                let edgeL = sin(min(1.0, u / 0.08) * (.pi / 2.0))
                let edgeR = sin(min(1.0, (1.0 - u) / 0.08) * (.pi / 2.0))
                let env = max(0.18, edgeL * edgeR)
                let v = min(1.0, max(0.06, pow(samplePeak(u, radius: r), 0.78)))
                let ripple = 1.0 + 0.09 * activeSeed.jitter * sin(u * activeSeed.freqA * 3.1 + activeSeed.phaseA + Double(layer) * 0.9)
                prof.append(CGFloat(max(0.8 * env, v * ripple * maxAmp * env)))
            }
            profiles.append(prof)
        }

        func paintStrata(intensity: Double) {
            for (idx, alpha) in [(0, 0.17 * intensity), (1, 0.22 * intensity)] {
                let prof = profiles[idx]
                let path = CGMutablePath()
                path.move(to: CGPoint(x: rect.minX, y: midY - prof[0]))
                for i in 1..<points {
                    path.addLine(to: CGPoint(x: rect.minX + CGFloat(i) * dx, y: midY - prof[i]))
                }
                for i in stride(from: points - 1, through: 0, by: -1) {
                    path.addLine(to: CGPoint(x: rect.minX + CGFloat(i) * dx, y: midY + prof[i]))
                }
                path.closeSubpath()
                if let grad = makeGradient(alpha) {
                    context.saveGState()
                    context.addPath(path)
                    context.clip()
                    context.drawLinearGradient(grad, start: CGPoint(x: rect.minX, y: midY), end: CGPoint(x: rect.maxX, y: midY), options: [])
                    context.restoreGState()
                }
            }

            let specs: [(Int, CGFloat, Double)] = [(0, 1.0, 0.50), (1, 1.55, 0.94), (2, 1.15, 0.72), (3, 1.0, 0.66)]
            for (idx, lw, alpha) in specs {
                let prof = profiles[idx]
                for (sign, mult, w) in [(CGFloat(-1), 1.0, lw), (CGFloat(1), 0.58, lw * 0.82)] {
                    let strokePath = CGMutablePath()
                    strokePath.move(to: CGPoint(x: rect.minX, y: midY + sign * prof[0]))
                    for i in 1..<points {
                        strokePath.addLine(to: CGPoint(x: rect.minX + CGFloat(i) * dx, y: midY + sign * prof[i]))
                    }
                    if let grad = makeGradient(alpha * intensity * mult) {
                        context.saveGState()
                        context.addPath(strokePath)
                        context.setLineWidth(w)
                        context.setLineCap(.round)
                        context.setLineJoin(.round)
                        context.replacePathWithStrokedPath()
                        context.clip()
                        context.drawLinearGradient(grad, start: CGPoint(x: rect.minX, y: midY), end: CGPoint(x: rect.maxX, y: midY), options: [])
                        context.restoreGState()
                    }
                }
            }
        }

        if let uniformIntensity {
            context.saveGState()
            context.clip(to: rect)
            paintStrata(intensity: uniformIntensity)
            context.restoreGState()
            return
        }

        if !showPlayhead && clamped <= 0.002 {
            context.saveGState()
            context.clip(to: rect)
            paintStrata(intensity: 0.92)
            context.restoreGState()
            return
        }

        let splitX = rect.minX + CGFloat(clamped) * rect.width
        context.saveGState()
        context.clip(to: CGRect(x: splitX, y: rect.minY, width: rect.maxX - splitX, height: rect.height))
        paintStrata(intensity: 0.42)
        context.restoreGState()

        if splitX > rect.minX {
            context.saveGState()
            context.clip(to: CGRect(x: rect.minX, y: rect.minY, width: splitX - rect.minX, height: rect.height))
            paintStrata(intensity: 1.0)
            context.restoreGState()
        }

        if showPlayhead || clamped < 0.998 {
            let lineX = min(rect.maxX - 1.5, max(rect.minX + 1.5, splitX))
            context.saveGState()
            context.setStrokeColor(CGColor(srgbRed: 0.957, green: 0.957, blue: 0.965, alpha: 0.92))
            context.setLineWidth(1.5)
            context.setLineCap(.round)
            context.move(to: CGPoint(x: lineX, y: rect.minY + 3))
            context.addLine(to: CGPoint(x: lineX, y: rect.maxY - 3))
            context.strokePath()
            context.restoreGState()
        }
    }

    public static func drawPreviewBars(in context: CGContext, rect: CGRect, waveform: [UInt8]?, progress: Double) {
        drawPreviewWave(in: context, rect: rect, waveform: waveform, progress: progress, seed: nil)
    }
}

/// Concatenates resumed voice-note takes into one seamless `.m4a` file.
enum VoiceAudioStitcher {
    static func merge(first: VoiceRecording, second: VoiceRecording) async -> VoiceRecording? {
        let composition = AVMutableComposition()
        guard let track = composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else {
            return nil
        }
        var cursor = CMTime.zero
        for url in [first.fileURL, second.fileURL] {
            let asset = AVURLAsset(url: url)
            guard let sourceTrack = try? await asset.loadTracks(withMediaType: .audio).first,
                  let duration = try? await asset.load(.duration),
                  duration.isValid, duration > .zero else { continue }
            do {
                try track.insertTimeRange(CMTimeRange(start: .zero, duration: duration), of: sourceTrack, at: cursor)
                cursor = CMTimeAdd(cursor, duration)
            } catch {
                return nil
            }
        }
        guard cursor > .zero,
              let outURL = try? AttachmentStaging.newDirectory().appendingPathComponent(VoiceMessage.uploadFilename),
              let exporter = AVAssetExportSession(asset: composition, presetName: AVAssetExportPresetAppleM4A) else {
            return nil
        }
        exporter.outputURL = outURL
        exporter.outputFileType = .m4a
        await exporter.export()
        guard exporter.status == .completed else {
            AttachmentStaging.remove(outURL)
            return nil
        }
        let measured = await AttachmentPreparer.durationMs(AVURLAsset(url: outURL))
        let durationMs = VoiceMessage.uploadDuration(measuredMs: measured, elapsedMs: first.durationMs + second.durationMs)
        let rms = await Task.detached(priority: .userInitiated) { VoiceMessageRecorder.sliceRMS(of: outURL) }.value ?? []
        let waveform = rms.isEmpty
            ? VoiceWaveform.resample(first.waveform + second.waveform, count: 64).map { UInt8(min(255, max(0, ($0 * 255).rounded()))) }
            : VoiceWaveform.build(rms: rms)
        return VoiceRecording(fileURL: outURL, durationMs: durationMs, waveform: waveform)
    }
}
