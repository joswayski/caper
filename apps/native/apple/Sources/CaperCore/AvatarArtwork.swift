import CoreGraphics
import Foundation
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

/// The 800 bundled mascots: 100 designs in eight hues (`AvatarAssets/characters.json`, a copy of
/// shared/avatars exported by scripts/generate-avatar-vectors.mjs), drawn at runtime from the same
/// SVG paths and colors every other client draws. An avatar ID is `hue * 100 + design`.
///
/// Self-contained: the notification service extension compiles this file with its own bundle.
final class AvatarArtwork: @unchecked Sendable {
    static let count = 800
    private static let circle = path("M128 0A128 128 0 1 1 128 256A128 128 0 1 1 128 0Z")

    private struct Source: Decodable { let d: String; let x: CGFloat; let y: CGFloat; let fills: [String] }
    private struct Layer { let path: CGPath; let x: CGFloat; let y: CGFloat; let fills: [CGColor] }

    private let bundle: Bundle
    private let lock = NSLock()
    /// The file's lines: line 1 + design is that design's layers, parsed on first use.
    private var lines: [Data]?
    private var designs = [Int: [Layer]]()
    #if canImport(UIKit)
    private let images = NSCache<NSNumber, UIImage>()
    #else
    private let images = NSCache<NSNumber, NSImage>()
    #endif

    init(bundle: Bundle) {
        self.bundle = bundle
        // Sized mascots are ~10–40 KB each and redraw from paths in <1 ms on eviction.
        #if canImport(UIKit)
        images.totalCostLimit = 8 << 20
        #else
        images.totalCostLimit = 12 << 20
        #endif
        images.countLimit = 128
    }

    /// Drops cached rasterized mascots, split JSON lines, and parsed vector paths
    /// on memory pressure or backgrounding.
    func clearCache() {
        images.removeAllObjects()
        lock.lock(); defer { lock.unlock() }
        lines = nil
        designs.removeAll(keepingCapacity: false)
    }

    private func design(_ index: Int) -> [Layer]? {
        guard (0..<Self.count).contains(index) else { return nil }
        lock.lock(); defer { lock.unlock() }
        if let design = designs[index % 100] { return design }
        if lines == nil {
            guard let url = bundle.url(forResource: "characters", withExtension: "json", subdirectory: "AvatarAssets")
                    ?? bundle.url(forResource: "characters", withExtension: "json"),
                  let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
            lines = data.split(separator: UInt8(ascii: "\n"), omittingEmptySubsequences: false).map { Data($0) }
        }
        guard let lines, lines.indices.contains(1 + index % 100) else { return nil }
        var line = lines[1 + index % 100]
        if line.last == UInt8(ascii: ",") { line.removeLast() }
        guard let sources = try? JSONDecoder().decode([Source].self, from: line) else { return nil }
        let design = sources.map { Layer(path: Self.path($0.d), x: $0.x, y: $0.y, fills: $0.fills.map(Self.color)) }
        designs[index % 100] = design
        return design
    }

    /// Draws avatar `index` (its tile and character in a circle, or with `branding` the character
    /// alone) filling `side` points of `context`, whose user space runs y-down like SVG's.
    @discardableResult
    func draw(_ index: Int, branding: Bool = false, in context: CGContext, side: CGFloat) -> Bool {
        guard let layers = design(index) else { return false }
        context.saveGState(); defer { context.restoreGState() }
        context.scaleBy(x: side / 256, y: side / 256)
        if !branding {
            context.addPath(Self.circle)
            context.clip()
        }
        for layer in layers[(branding ? 1 : 0)...] {
            context.saveGState()
            context.translateBy(x: layer.x, y: layer.y)
            context.addPath(layer.path)
            context.setFillColor(layer.fills[index / 100])
            context.fillPath()
            context.restoreGState()
        }
        return true
    }

    #if canImport(UIKit)
    /// Avatar `index` drawn at `side` points and the screen's scale. Pass the size the view
    /// shows it at: like the asset catalog's vector images, it is then drawn from its paths at
    /// that size, never a larger bitmap shrunk (which steps the edges).
    func image(_ index: Int, branding: Bool = false, side: CGFloat = 256) -> UIImage? {
        let format = UIGraphicsImageRendererFormat.preferred()
        format.preferredRange = .standard
        let pixels = Int((side * format.scale).rounded())
        let key = NSNumber(value: (pixels * 2 + (branding ? 1 : 0)) * Self.count + index)
        if let image = images.object(forKey: key) { return image }
        guard design(index) != nil, side > 0 else { return nil }
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { context in
            draw(index, branding: branding, in: context.cgContext, side: side)
        }
        images.setObject(image, forKey: key, cost: Int(side * image.scale * side * image.scale * 4))
        return image
    }
    #else
    /// Avatar `index` drawn from its vector paths at `side` points (single 2x
    /// bitmap, capped at 512 px) so small 24–36 pt avatars don't rasterize
    /// redundant 1x reps or oversized 512 px bitmaps.
    func image(_ index: Int, branding: Bool = false, side: CGFloat = 256) -> NSImage? {
        guard side > 0 else { return nil }
        let pt = max(1, min(256, Int(side.rounded())))
        let key = NSNumber(value: (pt * 2 + (branding ? 1 : 0)) * Self.count + index)
        if let image = images.object(forKey: key) { return image }
        guard design(index) != nil, let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        let pixels = min(512, pt * 2)
        guard let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        // SVG's y runs down.
        context.translateBy(x: 0, y: CGFloat(pixels))
        context.scaleBy(x: 1, y: -1)
        draw(index, branding: branding, in: context, side: CGFloat(pixels))
        guard let bitmap = context.makeImage() else { return nil }
        let image = NSImage(size: NSSize(width: CGFloat(pt), height: CGFloat(pt)))
        let rep = NSBitmapImageRep(cgImage: bitmap)
        rep.size = image.size
        image.addRepresentation(rep)
        images.setObject(image, forKey: key, cost: pixels * pixels * 4)
        return image
    }
    #endif

    private static func color(_ hex: String) -> CGColor {
        let value = UInt32(hex.dropFirst(), radix: 16) ?? 0
        return CGColor(srgbRed: CGFloat((value >> 16) & 0xFF) / 255, green: CGFloat((value >> 8) & 0xFF) / 255,
                       blue: CGFloat(value & 0xFF) / 255, alpha: 1)
    }

    /// SVG path data, every command absolute and relative, as a CGPath; arcs become cubic Béziers.
    static func path(_ data: String) -> CGPath {
        var tokens = PathTokens(bytes: Array(data.utf8))
        let path = CGMutablePath()
        var command: UInt8 = 0
        var current = CGPoint.zero, start = CGPoint.zero
        var cubic: CGPoint?, quadratic: CGPoint?
        while true {
            if let letter = tokens.letter() { command = letter } else if tokens.atEnd || command == 0 || command | 0x20 == 0x7A { break }
            let relative = command >= 0x61
            func point() -> CGPoint? {
                guard let x = tokens.number(), let y = tokens.number() else { return nil }
                return relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
            }
            var nextCubic: CGPoint?, nextQuadratic: CGPoint?
            switch command | 0x20 {
            case 0x6D: // m
                guard let p = point() else { return path }
                path.move(to: p); current = p; start = p
                command = relative ? 0x6C : 0x4C // Later pairs are line-tos.
            case 0x6C: // l
                guard let p = point() else { return path }
                path.addLine(to: p); current = p
            case 0x68, 0x76: // h, v
                guard let n = tokens.number() else { return path }
                let horizontal = command | 0x20 == 0x68
                let p = horizontal ? CGPoint(x: relative ? current.x + n : n, y: current.y)
                                   : CGPoint(x: current.x, y: relative ? current.y + n : n)
                path.addLine(to: p); current = p
            case 0x63: // c
                guard let c1 = point(), let c2 = point(), let p = point() else { return path }
                path.addCurve(to: p, control1: c1, control2: c2); current = p; nextCubic = c2
            case 0x73: // s
                let c1 = cubic.map { CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y) } ?? current
                guard let c2 = point(), let p = point() else { return path }
                path.addCurve(to: p, control1: c1, control2: c2); current = p; nextCubic = c2
            case 0x71: // q
                guard let c = point(), let p = point() else { return path }
                path.addQuadCurve(to: p, control: c); current = p; nextQuadratic = c
            case 0x74: // t
                let c = quadratic.map { CGPoint(x: 2 * current.x - $0.x, y: 2 * current.y - $0.y) } ?? current
                guard let p = point() else { return path }
                path.addQuadCurve(to: p, control: c); current = p; nextQuadratic = c
            case 0x61: // a
                guard let rx = tokens.number(), let ry = tokens.number(), let rotation = tokens.number(),
                      let large = tokens.flag(), let sweep = tokens.flag(), let p = point() else { return path }
                arc(path, from: current, to: p, rx: rx, ry: ry, degrees: rotation, large: large, sweep: sweep)
                current = p
            case 0x7A: // z
                path.closeSubpath(); current = start
            default:
                return path
            }
            cubic = nextCubic; quadratic = nextQuadratic
        }
        return path
    }

    /// An SVG elliptical arc (SVG 1.1 implementation notes F.6.5) as cubic Béziers of at most 90° each.
    private static func arc(_ path: CGMutablePath, from p0: CGPoint, to p: CGPoint, rx: CGFloat, ry: CGFloat,
                            degrees: CGFloat, large: Bool, sweep: Bool) {
        guard p0 != p else { return }
        var rx = abs(rx), ry = abs(ry)
        guard rx > 0, ry > 0 else { path.addLine(to: p); return }
        let phi = degrees * .pi / 180, cosPhi = cos(phi), sinPhi = sin(phi)
        let dx = (p0.x - p.x) / 2, dy = (p0.y - p.y) / 2
        let x1 = cosPhi * dx + sinPhi * dy, y1 = -sinPhi * dx + cosPhi * dy
        let lambda = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry)
        if lambda > 1 { rx *= lambda.squareRoot(); ry *= lambda.squareRoot() }
        let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1
        var coefficient = denominator > 0 ? max(0, numerator / denominator).squareRoot() : 0
        if large == sweep { coefficient = -coefficient }
        let cx1 = coefficient * rx * y1 / ry, cy1 = -coefficient * ry * x1 / rx
        let cx = cosPhi * cx1 - sinPhi * cy1 + (p0.x + p.x) / 2
        let cy = sinPhi * cx1 + cosPhi * cy1 + (p0.y + p.y) / 2
        let theta = atan2((y1 - cy1) / ry, (x1 - cx1) / rx)
        var delta = atan2((-y1 - cy1) / ry, (-x1 - cx1) / rx) - theta
        if sweep, delta < 0 { delta += 2 * .pi } else if !sweep, delta > 0 { delta -= 2 * .pi }
        let segments = max(1, Int((abs(delta) / (.pi / 2) - 0.001).rounded(.up)))
        let step = delta / CGFloat(segments), k = 4 / 3 * tan(step / 4)
        func map(_ u: CGFloat, _ v: CGFloat) -> CGPoint {
            CGPoint(x: cx + rx * u * cosPhi - ry * v * sinPhi, y: cy + rx * u * sinPhi + ry * v * cosPhi)
        }
        for segment in 0..<segments {
            let a = theta + step * CGFloat(segment), b = a + step
            let end = segment == segments - 1 ? p : map(cos(b), sin(b))
            path.addCurve(to: end, control1: map(cos(a) - k * sin(a), sin(a) + k * cos(a)),
                          control2: map(cos(b) + k * sin(b), sin(b) - k * cos(b)))
        }
    }

    private struct PathTokens {
        let bytes: [UInt8]
        var at = 0

        private mutating func skip() {
            while at < bytes.count, bytes[at] == 0x2C || bytes[at] == 0x20 || (0x09...0x0D).contains(bytes[at]) { at += 1 }
        }

        var atEnd: Bool { mutating get { skip(); return at >= bytes.count } }

        /// The next command letter, or nil when the previous command repeats.
        mutating func letter() -> UInt8? {
            skip()
            guard at < bytes.count else { return nil }
            let lower = bytes[at] | 0x20
            guard (0x61...0x7A).contains(lower), lower != 0x65 else { return nil }
            defer { at += 1 }
            return bytes[at]
        }

        mutating func number() -> CGFloat? {
            skip()
            let begin = at
            if at < bytes.count, bytes[at] == 0x2B || bytes[at] == 0x2D { at += 1 }
            var digits = false, dot = false
            while at < bytes.count {
                if (0x30...0x39).contains(bytes[at]) { digits = true } else if bytes[at] == 0x2E, !dot { dot = true } else { break }
                at += 1
            }
            if digits, at < bytes.count, bytes[at] | 0x20 == 0x65 {
                var exponent = at + 1
                if exponent < bytes.count, bytes[exponent] == 0x2B || bytes[exponent] == 0x2D { exponent += 1 }
                if exponent < bytes.count, (0x30...0x39).contains(bytes[exponent]) {
                    at = exponent
                    while at < bytes.count, (0x30...0x39).contains(bytes[at]) { at += 1 }
                }
            }
            guard digits, let value = Double(String(decoding: bytes[begin..<at], as: UTF8.self)) else { at = begin; return nil }
            return CGFloat(value)
        }

        /// An arc flag, which may run into the next number ("a8 8 0 1016 0").
        mutating func flag() -> Bool? {
            skip()
            guard at < bytes.count, bytes[at] == 0x30 || bytes[at] == 0x31 else { return nil }
            defer { at += 1 }
            return bytes[at] == 0x31
        }
    }
}
