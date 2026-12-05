import CoreGraphics
import Foundation
import Metal
import QuartzCore
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The selected space's liquid glow in the space rail, as the Rust reference
/// `apps/native/client/src/space_glow.rs`: a plate in the sidebar's colour
/// that melts out of the sidebar around the selected tile, rimmed in the space
/// icon's own colours. Switching spaces moves it like a soft cell: its leading
/// end reaches ahead, its trailing end lags and then snaps after it, pinching
/// a waist as it stretches and bulging as it squashes, and it wobbles still,
/// picking up the colours of the tiles it passes; on arrival a faint glint,
/// different every time, flickers along the rim. Tiles cast soft shadows on
/// the light.
///
/// The functions below port the Rust ones line for line (snake_case names in
/// camelCase); `shader` is the same `shade` in Metal, which `SpaceGlowView`
/// draws. Keep all of them in step with the Rust file.
public enum SpaceGlow {
    /// An RGB colour with channels in 0...1.
    public typealias Rgb = SIMD3<Float>

    /// Monogram tiles and icons without a clear colour glow in Caper green.
    public static let defaultColors: [Rgb] = [
        Rgb(0x77, 0xa6, 0x59) / 255,
        Rgb(0x4c, 0xc9, 0x70) / 255,
    ]

    /// How far above and below the plate the glow reaches, in points: the band
    /// `render` needs to cover.
    public static let reach: Float = 150

    /// How far past the rail's edge, into the sidebar, the rim's light spills,
    /// in points. Only the rail edge's line spills, as a soft halo; the plate
    /// and its texture stay in the rail.
    public static let spill: Float = 16

    /// How far the cell's ends may part beyond its resting length, and how far
    /// they may squash together, in points.
    static let stretch: Float = 40
    static let squash: Float = 9

    /// How deep the waist a stretched cell pinches in at its middle is, and how
    /// tall, in points; and how far a squashed cell bulges, per point it squashes.
    static let waist: Float = 12
    static let waistSpread: Float = 16
    static let bulge: Float = 1

    /// How far a stretched cell swells out at its middle on a long jump, in
    /// points, and the glide spans over which it turns from dividing (a waist,
    /// between neighbours) to round (a swelling, further), in points. A waist
    /// held all the way down a long jump reads as two lobes, an "M", travelling.
    static let swell: Float = 7
    static let roundSpan: (Float, Float) = (60, 110)

    /// Momentum: the cell's weight leans toward where it is going. Its lean
    /// chases the glide's speed, eased into -1..1 by `leanSpeed` points per
    /// second, on a damped spring (angular frequency, damping ratio), so it
    /// builds up as the cell sets off, still leans forward as it brakes into
    /// the tile, and wobbles back once before resting. Leaning, the swelling
    /// moves `leanShift` of the way to the leading end, which swells `head`
    /// points more, the waist slides back, and the trailing end tapers in by
    /// `taper`.
    static let lean: (Float, Float) = (16, 0.5)
    static let leanSpeed: Float = 300
    static let leanShift: Float = 0.45
    static let head: Float = 4
    static let taper: Float = 8

    /// How the cell's ends chase its centre: (angular frequency in radians per
    /// second, damping ratio). The leading end is quick and overshoots a little;
    /// the trailing end lags, then snaps in after it. The leading end chases
    /// where the centre will be `ahead` seconds on, so it reaches out first,
    /// but never more than `reachAhead` points ahead: on a long jump it would
    /// otherwise race ahead early, then stall while the cell folds in behind it.
    static let lead: (Float, Float) = (34, 0.35)
    static let trail: (Float, Float) = (14, 0.42)
    static let ahead: Float = 0.06
    static let reachAhead: Float = 20

    /// One frame's inputs.
    public struct Frame {
        /// The rail's width, its right edge meeting the sidebar.
        public var railWidth: Float
        /// Half a tile's side and its corner radius.
        public var tileHalf: Float
        public var tileRadius: Float
        /// Every space tile's centre y, top to bottom; tiles sit centred in the rail.
        public var tiles: [Float]
        /// The cell's centre and its velocity (points per second), and where its
        /// two ends are, from `Spring`: its top edge sits a tab's half-height
        /// above `upper` and its bottom edge as far below `lower`. All three meet
        /// at rest.
        public var y: Float
        public var velocity: Float
        public var upper: Float
        public var lower: Float
        /// How round the stretched cell is, from `Spring`: 0 pinches a waist,
        /// as between neighbours; 1 swells out, as on a long jump.
        public var round: Float
        /// Which way and how far the cell's weight leans, from `Spring`: -1
        /// fully up the rail, 1 fully down, 0 even.
        public var lean: Float
        /// Seconds since the selection changed, for the glint that runs along
        /// the rim on arrival.
        public var sinceSelect: Float
        /// A random number in 0..1 drawn at each selection change, so each
        /// arrival's glint starts somewhere else, runs its own way and speed,
        /// and breaks up differently.
        public var seed: Float
        /// A free-running clock in seconds, for the glow's slow drift and breathing.
        public var time: Float
        /// The two glow colours where the plate is now, from `colorsAt`.
        public var colors: [Rgb]
        /// The sidebar's colour, which the plate is filled with.
        public var sidebar: Rgb

        public init(railWidth: Float, tileHalf: Float, tileRadius: Float, tiles: [Float], y: Float, velocity: Float,
                    upper: Float, lower: Float, sinceSelect: Float, time: Float, colors: [Rgb], sidebar: Rgb,
                    round: Float = 0, lean: Float = 0, seed: Float = 0) {
            self.railWidth = railWidth; self.tileHalf = tileHalf; self.tileRadius = tileRadius; self.tiles = tiles
            self.y = y; self.velocity = velocity; self.upper = upper; self.lower = lower; self.round = round
            self.lean = lean; self.seed = seed
            self.sinceSelect = sinceSelect; self.time = time
            self.colors = colors; self.sidebar = sidebar
        }
    }

    /// The liquid's motion toward the selected tile. Its centre glides eased
    /// out: it leaves at speed and settles without overshoot, longer for longer
    /// trips (about 0.28 s to the next tile, at most 0.42 s). A new target
    /// mid-flight starts a new glide from where it is, keeping its speed when
    /// it already heads that way. Its two ends chase the centre on damped
    /// springs (`lead` and `trail`), held within `stretch` and `squash` of each
    /// other, and it settles once they rest on it.
    public struct Spring: Equatable, Sendable {
        public var y: Float
        public var velocity: Float
        /// The cell's ends: see `Frame.upper`.
        public var upper: Float
        public var lower: Float
        /// How round the stretched cell is: see `Frame.round`.
        public var round: Float = 0
        /// Its momentum's lean: see `Frame.lean`.
        public var lean: Float = 0
        private var upperVelocity: Float = 0
        private var lowerVelocity: Float = 0
        private var leanVelocity: Float = 0
        /// Where the glide started and where it ends.
        private(set) var from: Float
        private(set) var to: Float
        private var startVelocity: Float = 0
        private var elapsed: Float = 0
        private var duration: Float = 0

        public static func at(_ y: Float) -> Spring {
            Spring(y: y, velocity: 0, upper: y, lower: y, from: y, to: y)
        }

        /// Advances `dt` seconds toward `target`. Returns false once settled.
        @discardableResult
        public mutating func step(_ target: Float, _ dt: Float) -> Bool {
            // A late frame slows the glide a touch rather than jumping it.
            var dt = min(max(dt, 0), 1.0 / 30.0)
            if target != to {
                // The glide starts where the plate is now.
                dt = 0
                let span = target - y
                duration = min(0.24 + abs(span) * 0.0008, 0.42)
                // It leaves at two to three times its average speed, faster if
                // already heading there: an ease-out that never overshoots.
                let average = abs(span) / duration
                let sign: Float = span < 0 ? -1 : 1
                startVelocity = span == 0 ? 0 : sign * SpaceGlow.clamp(velocity * sign, 2 * average, 3 * average)
                (from, to, elapsed) = (y, target, 0)
                // Never less round within a chain of glides, so a waist does not
                // pop in on a cell that is still stretched.
                round = max(SpaceGlow.smoothstep(SpaceGlow.roundSpan.0, SpaceGlow.roundSpan.1, abs(span)), round)
            }
            if elapsed < duration {
                elapsed = min(elapsed + dt, duration)
                let t = elapsed / duration
                // A cubic from (from, startVelocity) to (to, at rest).
                let (t2, t3) = (t * t, t * t * t)
                let span = to - from
                y = from + span * (3 * t2 - 2 * t3) + startVelocity * duration * (t3 - 2 * t2 + t)
                velocity = span * (6 * t - 6 * t2) / duration + startVelocity * (3 * t2 - 4 * t + 1)
            }
            // The ends, in steps of at most 1/240 s so every frame rate moves them alike.
            let down = to >= from
            let chasing: (((Float, Float), Float), ((Float, Float), Float)) = down
                ? ((SpaceGlow.trail, 0), (SpaceGlow.lead, SpaceGlow.ahead))
                : ((SpaceGlow.lead, SpaceGlow.ahead), (SpaceGlow.trail, 0))
            let steps = max((dt * 240).rounded(.up), 1)
            let h = dt / steps
            let (centre, speed) = (y, velocity)
            func chase(_ p: inout Float, _ v: inout Float, _ spring: ((Float, Float), Float)) {
                let ((w, z), ahead) = spring
                let goal = centre + SpaceGlow.clamp(speed * ahead, -SpaceGlow.reachAhead, SpaceGlow.reachAhead)
                v += (w * w * (goal - p) - 2 * z * w * v) * h
                p += v * h
            }
            for _ in 0..<Int(steps) {
                chase(&upper, &upperVelocity, chasing.0)
                chase(&lower, &lowerVelocity, chasing.1)
                let (lw, lz) = SpaceGlow.lean
                let toward = speed / (abs(speed) + SpaceGlow.leanSpeed)
                leanVelocity += (lw * lw * (toward - lean) - 2 * lz * lw * leanVelocity) * h
                lean += leanVelocity * h
                // The leading end drags the trailing one along past the stretch it
                // holds, and pushes it back past the squash.
                let length = SpaceGlow.clamp(lower - upper, -SpaceGlow.squash, SpaceGlow.stretch)
                if length != lower - upper {
                    if down {
                        upper = lower - length
                        upperVelocity = lowerVelocity
                    } else {
                        lower = upper + length
                        lowerVelocity = upperVelocity
                    }
                }
            }
            func still(_ p: Float, _ v: Float) -> Bool { abs(p - centre) < 0.15 && abs(v) < 4 }
            if elapsed >= duration && still(upper, upperVelocity) && still(lower, lowerVelocity)
                && abs(lean) < 0.04 && abs(leanVelocity) < 0.6 {
                self = .at(target)
                return false
            }
            return true
        }
    }

    /// The glow colours at plate position `y`, blending between the two nearest
    /// tiles so a moving plate takes on each icon it passes.
    public static func colorsAt(_ tiles: [Float], _ colors: [[Rgb]], _ y: Float) -> [Rgb] {
        let count = min(tiles.count, colors.count)
        if count == 0 {
            return defaultColors
        }
        if y <= tiles[0] {
            return colors[0]
        }
        for i in 1..<count {
            if y <= tiles[i] {
                let span = max(tiles[i] - tiles[i - 1], 1)
                let m = smoothstep(0, 1, (y - tiles[i - 1]) / span)
                let mix3 = { (a: Rgb, b: Rgb) -> Rgb in Rgb(mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)) }
                return [mix3(colors[i - 1][0], colors[i][0]), mix3(colors[i - 1][1], colors[i][1])]
            }
        }
        return colors[count - 1]
    }

    /// The two strongest hues in an icon's RGBA pixels (straight alpha, any size;
    /// 32x32 or smaller is plenty), brightened to glow. Nil for grey icons.
    public static func iconColors(_ rgba: [UInt8]) -> [Rgb]? {
        let bins = 12
        var weight = [Float](repeating: 0, count: bins)
        var sum = [Rgb](repeating: .zero, count: bins)
        for i in stride(from: 0, to: rgba.count - 3, by: 4) {
            if rgba[i + 3] < 128 {
                continue
            }
            let rgb = Rgb(Float(rgba[i]) / 255, Float(rgba[i + 1]) / 255, Float(rgba[i + 2]) / 255)
            let (h, s, v) = hsv(rgb)
            if s < 0.25 || v < 0.2 {
                continue
            }
            let bin = min(Int(h * Float(bins)), bins - 1)
            let w = s * v
            weight[bin] += w
            for c in 0..<3 {
                sum[bin][c] += rgb[c] * w
            }
        }
        guard let top = maxBy(Array(0..<bins), weight) else { return nil }
        // At least one percent of the icon's pixels must be colourful.
        if weight[top] < 0.01 * Float(rgba.count / 4) {
            return nil
        }
        let second = maxBy((0..<bins).filter { b in
            let apart = abs(b - top)
            return min(apart, bins - apart) >= 2 && weight[b] >= 0.15 * weight[top]
        }, weight)
        func glow(_ bin: Int, _ lift: Float) -> Rgb {
            let w = weight[bin]
            let (h, s, v) = hsv(Rgb(sum[bin][0] / w, sum[bin][1] / w, sum[bin][2] / w))
            return rgbFromHsv(h, clamp(s, 0.5, 0.9), min(max(v, 0.85) + lift, 1))
        }
        let first = glow(top, 0)
        return [first, second.map { glow($0, 0) } ?? glow(top, 0.15)]
    }

    /// The rows of the rail a frame draws, in points from its top: `reach`
    /// around the cell.
    public static func band(_ f: Frame) -> (Float, Float) {
        (min(f.y, f.upper) - reach, max(f.y, f.lower) + reach)
    }

    /// Rasterises rows `top..<top + rows` (in device pixels, `scale` per point) of
    /// the rail, `ceil(railWidth * scale)` pixels wide, as premultiplied RGBA8.
    public static func render(_ frame: Frame, _ scale: Float, _ top: Int, _ rows: Int) -> [UInt8] {
        let width = Int((frame.railWidth * scale).rounded(.up))
        var out = [UInt8](repeating: 0, count: width * rows * 4)
        // Only tiles near the plate shape it or shade its light.
        let near = frame.tiles.filter { abs($0 - frame.y) < reach + 60 }
        for row in 0..<rows {
            let py = Float(top + row) / scale + 0.5 / scale
            for col in 0..<width {
                let px = Float(col) / scale + 0.5 / scale
                let c = shade(frame, near, px, py, 1 / scale)
                let i = (row * width + col) * 4
                out[i] = byte(c[0])
                out[i + 1] = byte(c[1])
                out[i + 2] = byte(c[2])
                out[i + 3] = byte(c[3])
            }
        }
        return out
    }

    /// One point's premultiplied colour: the shader. Points past the rail's edge
    /// (`px > railWidth`) are the spill. `pixel` is a device pixel's size in
    /// points, which the rim's line never gets thinner than (0: no limit).
    public static func shade(_ f: Frame, _ tiles: [Float], _ px: Float, _ py: Float, _ pixel: Float) -> SIMD4<Float> {
        if px > f.railWidth {
            let (_, c, strength, d) = shadeParts(f, tiles, f.railWidth, py, pixel)
            return spillShade(c, strength, d, px - f.railWidth, pixel)
        }
        return shadeParts(f, tiles, px, py, pixel).0
    }

    /// The spill `x` points past the rail's edge, from the edge's light colour
    /// `c`, the rim line's strength, and `d`, how far the edge is from the line
    /// on this row: the line's own falloff, then a long soft halo that is gone
    /// by `spill`. Measuring from the line itself lets the halo wrap round the
    /// tab's corners, where the line curves away from the edge.
    static func spillShade(_ c: Rgb, _ strength: Float, _ d: Float, _ x: Float, _ pixel: Float) -> SIMD4<Float> {
        let x = soft((x * x + d * d).squareRoot(), pixel)
        let s = strength * (0.45 * exp(-x / 1.3) + 0.55 * exp(-x / 6)) * (1 - smoothstep(spill - 6, spill, x))
        return SIMD4<Float>(c[0] * s, c[1] * s, c[2] * s, s)
    }

    /// `|x|`, rounded off within a device pixel `pixel` of zero, so a line no
    /// thinner than a pixel stays smooth instead of beading where pixel centres
    /// happen to land on it.
    static func soft(_ x: Float, _ pixel: Float) -> Float {
        (x * x + pixel * pixel).squareRoot() - pixel
    }

    /// The point's premultiplied colour, with the light's colour, the rim
    /// line's strength and the distance to it there, which the spill carries on.
    static func shadeParts(_ f: Frame, _ tiles: [Float], _ px: Float, _ py: Float, _ pixel: Float)
        -> (SIMD4<Float>, Rgb, Float, Float) {
        let w = f.railWidth
        let h = f.tileHalf
        let cx = w * 0.5
        let (qx, qy) = (px - cx, py - f.y)
        // The cell: the resting tab, from just inside the rail's left edge out
        // under the sidebar, spanning its two ends. Stretched between
        // neighbours, it pinches a waist in at its middle, as a cell does
        // dividing; stretched on a long jump, it swells into a round drop;
        // squashed, it bulges. Its right side reaches far under the sidebar, so near the rail only
        // its top, bottom and left edges count.
        let (halfW, r) = ((w + 44) * 0.5, f.tileRadius + 2)
        let length = f.lower - f.upper
        let halfH = max(h + 5 + length * 0.5, h)
        let by = (f.upper + f.lower) * 0.5
        let stretched = smoothstep(6, stretch, length)
        let pinch = waist * stretched * (1 - f.round)
        // Moving, its weight leans ahead: the swelling peaks toward the leading
        // end, the waist slides back toward the trailing one, and the trailing
        // end tapers in. Leaning never swells the rim further out than a long
        // jump's round drop does.
        let tilt = clamp(f.lean, -1, 1)
        let rounding: Float = SpaceGlow.swell * stretched * f.round + head * abs(tilt)
        let swell: Float = bulge * max(-length, 0) + min(rounding, SpaceGlow.swell)
        let (dy, across) = (py - by, (py - by) / halfH)
        let peak: Float = leanShift * tilt
        let u: Float = (across - peak) / (across > peak ? 1 - peak : 1 + peak)
        let spread: Float = (dy + 0.3 * tilt * max(halfH - h - 5, 0)) / waistSpread
        let behind: Float = tilt < 0 ? across : -across
        let tapered: Float = taper * abs(tilt) * smoothstep(0, 1, behind)
        let plate = sdBox(px - (6 + halfW), dy, halfW, halfH, r)
            + pinch * exp(-(spread * spread))
            - swell * max(1 - u * u, 0)
            + tapered
        // Away from the plate and the rail's edge nothing is drawn (exact: every
        // term below is zero there), which keeps CPU rendering cheap.
        if plate > 16 && px < w - 12 {
            return (.zero, .zero, 0, 0)
        }
        var shadow: Float = 1
        for t in tiles {
            // Every other tile casts a soft shadow on the light, from slightly
            // above; those the cell covers do not.
            let away = max(abs(t - by) - max(halfH - h - 5, 0), 0) / 22
            let other = 1 - exp(-away * away)
            let s = sdBox(px - cx - 1, py - t - 3, h, h, f.tileRadius)
            shadow = min(shadow, 1 - 0.7 * other * exp(-max(s, 0) / 5))
        }
        let d = smin(plate, w - px, 9)
        let fill = 1 - smoothstep(-0.5, 0.5, d)
        let t = f.time
        let n = fbm(px * 0.05 + t * 0.14, py * 0.05 - t * 0.1)
        let angle = atan2(qy, qx)
        let m = clamp(0.5 + 0.5 * sin(angle + t * 0.5) + (n - 0.5) * 1.2, 0, 1)
        let a = f.colors[0], b = f.colors[1]
        let c = Rgb(mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m))
        let nearPlate = smoothstep(16, -2, plate)
        // The rim keeps glowing along the rail's edge, fading away from the plate.
        let along = abs(py - f.y)
        let trailOff = exp(-along / 70) * (1 - smoothstep(reach * 0.6, reach, along))
        let edge = max(nearPlate, trailOff * smoothstep(w - 12, w - 1, px))
        let breathe = 0.85 + 0.15 * sin(t * 1.3)
        let falloff = exp(-(qx * qx + qy * qy).squareRoot() / 52)
        // The plate's inner light fades out before the rail's edge, so the plate meets the
        // sidebar in its exact colour; the rim's thin line stays.
        let blend = 1 - smoothstep(w - 20, w - 1, px)
        let inner: Float = d < 0 ? max(blend, smoothstep(-2, 0, d)) : 1
        let wash = fill * nearPlate * (0.12 + 0.3 * n) * breathe * shadow * falloff * blend
        let strength = edge * 0.95 * breathe * mix(1, shadow, 0.6)
        let rim = exp(-soft(d, pixel) / 1.3) * strength * inner
        let haze: Float = d >= 0 ? exp(-d / 10) * nearPlate * 0.45 * breathe * shadow : 0
        // The arrival glint: from the selection's seed it starts anywhere round
        // the plate and runs either way at its own speed, a soft, wide patch
        // broken up by noise along the rim, so it flickers rather than sliding
        // round as one clean highlight.
        let turn: Float = f.seed < 0.5 ? -1 : 1
        let spin: Float = 2.4 + 2 * fract(f.seed * 7.31)
        let glintAt: Float = f.seed * 2 * Float.pi + turn * spin * f.sinceSelect
        let off = atan2(sin(angle - glintAt), cos(angle - glintAt))
        let g: Float = py * 0.09 + px * 0.05 + f.seed * 37 + f.sinceSelect * 0.8
        let gi = g.rounded(.down)
        let gt = g - gi
        let grain = mix(hash(gi, 7), hash(gi + 1, 7), gt * gt * (3 - 2 * gt))
        let fade: Float = smoothstep(0, 0.15, f.sinceSelect) * (1 - smoothstep(0.3, 0.95, f.sinceSelect))
        let glint: Float = exp(-off * off * 1.5) * (0.35 + 0.65 * smoothstep(0.2, 0.75, grain)) * fade * nearPlate
        // Inside the plate by the rail's edge, the halo the spill carries on
        // past the edge, so the light wraps round the tab's corners without a
        // seam at the edge.
        var bend: Float = 0
        if d < 0 {
            let x = soft(d, pixel)
            bend = strength * 0.55 * exp(-x / 6) * (1 - smoothstep(spill - 6, spill, x)) * (1 - blend)
        }
        // The glint mostly brightens the rim in its own colours, with only a
        // touch of white.
        let light = wash + rim + haze + bend + glint * (rim * 0.5 + haze * 0.4)
        let white = glint * rim * 0.3
        let alpha = clamp(fill + light + white, 0, 1)
        // The light covers the plate rather than adding to it, so it still shows on
        // light themes' near-white sidebars.
        let cover = 1 - min(light, 1)
        func channel(_ i: Int) -> Float { min(f.sidebar[i] * fill * cover + c[i] * light + white, alpha) }
        return (SIMD4<Float>(channel(0), channel(1), channel(2), alpha), c, strength, d)
    }

    static func sdBox(_ x: Float, _ y: Float, _ halfW: Float, _ halfH: Float, _ r: Float) -> Float {
        let qx = abs(x) - halfW + r
        let qy = abs(y) - halfH + r
        let outside = (max(qx, 0) * max(qx, 0) + max(qy, 0) * max(qy, 0)).squareRoot()
        return outside + min(max(qx, qy), 0) - r
    }

    static func smin(_ a: Float, _ b: Float, _ k: Float) -> Float {
        let h = clamp(0.5 + 0.5 * (b - a) / k, 0, 1)
        return mix(b, a, h) - k * h * (1 - h)
    }

    static func mix(_ a: Float, _ b: Float, _ t: Float) -> Float {
        a + (b - a) * t
    }

    static func smoothstep(_ e0: Float, _ e1: Float, _ x: Float) -> Float {
        let t = clamp((x - e0) / (e1 - e0), 0, 1)
        return t * t * (3 - 2 * t)
    }

    static func fract(_ x: Float) -> Float { x - x.rounded(.down) }

    static func hash(_ x: Float, _ y: Float) -> Float {
        let v = sin(x * 127.1 + y * 311.7) * 43758.547
        return v - v.rounded(.down)
    }

    static func noise(_ x: Float, _ y: Float) -> Float {
        let (ix, iy) = (x.rounded(.down), y.rounded(.down))
        let (fx, fy) = (x - ix, y - iy)
        let (ux, uy) = (fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy))
        let top = mix(hash(ix, iy), hash(ix + 1, iy), ux)
        let bottom = mix(hash(ix, iy + 1), hash(ix + 1, iy + 1), ux)
        return mix(top, bottom, uy)
    }

    /// Three octaves of value noise: the glow's slow colour drift.
    static func fbm(_ x: Float, _ y: Float) -> Float {
        var (x, y) = (x, y)
        var (v, a): (Float, Float) = (0, 0.5)
        for _ in 0..<3 {
            v += a * noise(x, y)
            x = x * 2.03 + 1.7
            y = y * 2.03 + 9.2
            a *= 0.5
        }
        return v
    }

    static func hsv(_ rgb: Rgb) -> (Float, Float, Float) {
        let (r, g, b) = (rgb[0], rgb[1], rgb[2])
        let high = max(r, g, b)
        let low = min(r, g, b)
        let delta = high - low
        let h: Float
        if delta == 0 {
            h = 0
        } else if high == r {
            h = remEuclid((g - b) / delta, 6) / 6
        } else if high == g {
            h = ((b - r) / delta + 2) / 6
        } else {
            h = ((r - g) / delta + 4) / 6
        }
        return (h, high == 0 ? 0 : delta / high, high)
    }

    static func rgbFromHsv(_ h: Float, _ s: Float, _ v: Float) -> Rgb {
        func k(_ n: Float) -> Float {
            let k = remEuclid(n + h * 6, 6)
            return v - v * s * clamp(min(k, 4 - k), 0, 1)
        }
        return Rgb(k(5), k(3), k(1))
    }

    // Rust's f32 helpers.

    static func clamp(_ x: Float, _ low: Float, _ high: Float) -> Float {
        min(max(x, low), high)
    }

    static func remEuclid(_ x: Float, _ y: Float) -> Float {
        let r = x.truncatingRemainder(dividingBy: y)
        return r < 0 ? r + abs(y) : r
    }

    /// `Iterator::max_by` with `total_cmp`: the last of equal maxima.
    static func maxBy(_ bins: [Int], _ weight: [Float]) -> Int? {
        var best: Int?
        for bin in bins where best.map({ weight[bin] >= weight[$0] }) ?? true {
            best = bin
        }
        return best
    }

    /// Rust's saturating `as u8`.
    static func byte(_ x: Float) -> UInt8 {
        x.isNaN ? 0 : UInt8(clamp(x * 255 + 0.5, 0, 255))
    }

    /// `shade` in the Metal Shading Language, compiled at runtime. It draws the
    /// band `glow.color0.w` points down the rail, `glow.motion.w` pixels per point.
    static let shader = """
    #include <metal_stdlib>
    using namespace metal;

    constant float REACH = 150.0f;
    constant float SPILL = 16.0f;
    constant float STRETCH = 40.0f;
    constant float WAIST = 12.0f;
    constant float WAIST_SPREAD = 16.0f;
    constant float BULGE = 1.0f;
    constant float SWELL = 7.0f;
    constant float LEAN_SHIFT = 0.45f;
    constant float HEAD = 4.0f;
    constant float TAPER = 8.0f;

    struct Glow {
        float4 rail;    // rail_width, tile_half, tile_radius, y
        float4 motion;  // velocity, since_select, time, scale
        float4 color0;  // colors[0], the band's top in points
        float4 color1;  // colors[1], the tile count
        float4 sidebar; // sidebar, the drawable's left edge in points
        float4 cell;    // the cell's upper and lower ends, how round it is, its lean
        float4 glint;   // the arrival glint's seed, unused
    };

    struct GlowVertex {
        float4 position [[position]];
    };

    static float sd_box(float x, float y, float half_w, float half_h, float r) {
        float qx = fabs(x) - half_w + r;
        float qy = fabs(y) - half_h + r;
        float outside = sqrt(max(qx, 0.0f) * max(qx, 0.0f) + max(qy, 0.0f) * max(qy, 0.0f));
        return outside + min(max(qx, qy), 0.0f) - r;
    }

    static float smin(float a, float b, float k) {
        float h = clamp(0.5f + 0.5f * (b - a) / k, 0.0f, 1.0f);
        return mix(b, a, h) - k * h * (1.0f - h);
    }

    // Rust's smoothstep, which (unlike Metal's) allows e0 > e1.
    static float smooth_step(float e0, float e1, float x) {
        float t = clamp((x - e0) / (e1 - e0), 0.0f, 1.0f);
        return t * t * (3.0f - 2.0f * t);
    }

    // |x| rounded off within a device pixel p of zero, so the rim's line never
    // gets thinner than a pixel and stays smooth instead of beading.
    static float soft(float x, float p) {
        return sqrt(x * x + p * p) - p;
    }

    static float glow_hash(float x, float y) {
        float v = sin(x * 127.1f + y * 311.7f) * 43758.547f;
        return v - floor(v);
    }

    static float glow_noise(float x, float y) {
        float ix = floor(x), iy = floor(y);
        float fx = x - ix, fy = y - iy;
        float ux = fx * fx * (3.0f - 2.0f * fx), uy = fy * fy * (3.0f - 2.0f * fy);
        float top = mix(glow_hash(ix, iy), glow_hash(ix + 1.0f, iy), ux);
        float bottom = mix(glow_hash(ix, iy + 1.0f), glow_hash(ix + 1.0f, iy + 1.0f), ux);
        return mix(top, bottom, uy);
    }

    static float glow_fbm(float x, float y) {
        float v = 0.0f, a = 0.5f;
        for (int i = 0; i < 3; i++) {
            v += a * glow_noise(x, y);
            x = x * 2.03f + 1.7f;
            y = y * 2.03f + 9.2f;
            a *= 0.5f;
        }
        return v;
    }

    // The point's premultiplied colour; `light_color`, `strength_out` and
    // `d_out` get the light's colour, the rim line's strength and the distance
    // to it there, which the spill carries on.
    static float4 shade(constant Glow &f, constant float *tiles, uint count, float px, float py, float pixel,
                        thread float3 &light_color, thread float &strength_out, thread float &d_out) {
        light_color = float3(0.0f);
        strength_out = 0.0f;
        d_out = 0.0f;
        float w = f.rail.x, h = f.rail.y, radius = f.rail.z, y = f.rail.w;
        float since_select = f.motion.y;
        float upper = f.cell.x, lower = f.cell.y;
        float cx = w * 0.5f;
        float qx = px - cx, qy = py - y;
        // The cell: the resting tab spanning its two ends, pinching a waist as
        // it stretches and bulging as it squashes. Its right side reaches far
        // under the sidebar.
        float half_w = (w + 44.0f) * 0.5f;
        float length = lower - upper;
        float half_h = max(h + 5.0f + length * 0.5f, h);
        float by = (upper + lower) * 0.5f;
        float tilt = clamp(f.cell.w, -1.0f, 1.0f), peak = LEAN_SHIFT * tilt;
        float dy = py - by, across = dy / half_h;
        float spread = (dy + 0.3f * tilt * max(half_h - h - 5.0f, 0.0f)) / WAIST_SPREAD;
        float u = (across - peak) / (across > peak ? 1.0f - peak : 1.0f + peak);
        float swell = BULGE * max(-length, 0.0f)
            + min(SWELL * smooth_step(6.0f, STRETCH, length) * f.cell.z + HEAD * abs(tilt), SWELL);
        float plate = sd_box(px - (6.0f + half_w), dy, half_w, half_h, radius + 2.0f)
            + WAIST * smooth_step(6.0f, STRETCH, length) * (1.0f - f.cell.z) * exp(-(spread * spread))
            - swell * max(1.0f - u * u, 0.0f)
            + TAPER * abs(tilt) * smooth_step(0.0f, 1.0f, -across * (tilt < 0.0f ? -1.0f : 1.0f));
        if (plate > 16.0f && px < w - 12.0f) {
            return float4(0.0f);
        }
        float shadow = 1.0f;
        for (uint i = 0; i < count; i++) {
            float t = tiles[i];
            // The tiles the cell covers cast no shadow.
            float away = max(fabs(t - by) - max(half_h - h - 5.0f, 0.0f), 0.0f) / 22.0f;
            float other = 1.0f - exp(-away * away);
            float s = sd_box(px - cx - 1.0f, py - t - 3.0f, h, h, radius);
            shadow = min(shadow, 1.0f - 0.7f * other * exp(-max(s, 0.0f) / 5.0f));
        }
        float d = smin(plate, w - px, 9.0f);
        float fill = 1.0f - smooth_step(-0.5f, 0.5f, d);
        float t = f.motion.z;
        float n = glow_fbm(px * 0.05f + t * 0.14f, py * 0.05f - t * 0.1f);
        float angle = atan2(qy, qx);
        float m = clamp(0.5f + 0.5f * sin(angle + t * 0.5f) + (n - 0.5f) * 1.2f, 0.0f, 1.0f);
        float3 c = mix(f.color0.xyz, f.color1.xyz, float3(m));
        float near_plate = smooth_step(16.0f, -2.0f, plate);
        float along = fabs(py - y);
        float trail_off = exp(-along / 70.0f) * (1.0f - smooth_step(REACH * 0.6f, REACH, along));
        float edge = max(near_plate, trail_off * smooth_step(w - 12.0f, w - 1.0f, px));
        float breathe = 0.85f + 0.15f * sin(t * 1.3f);
        float blend = 1.0f - smooth_step(w - 20.0f, w - 1.0f, px);
        float inner = d < 0.0f ? max(blend, smooth_step(-2.0f, 0.0f, d)) : 1.0f;
        float wash = fill * near_plate * (0.12f + 0.3f * n) * breathe * shadow * exp(-sqrt(qx * qx + qy * qy) / 52.0f)
            * blend;
        float strength = edge * 0.95f * breathe * mix(1.0f, shadow, 0.6f);
        float rim = exp(-soft(d, pixel) / 1.3f) * strength * inner;
        float haze = d >= 0.0f ? exp(-d / 10.0f) * near_plate * 0.45f * breathe * shadow : 0.0f;
        // The arrival glint, different each selection: see `shadeParts`.
        float seed = f.glint.x;
        float glint_at = seed * 2.0f * M_PI_F + (seed < 0.5f ? -1.0f : 1.0f) * (2.4f + 2.0f * fract(seed * 7.31f)) * since_select;
        float off = atan2(sin(angle - glint_at), cos(angle - glint_at));
        float g = py * 0.09f + px * 0.05f + seed * 37.0f + since_select * 0.8f;
        float gi = floor(g), gt = g - gi;
        float grain = mix(glow_hash(gi, 7.0f), glow_hash(gi + 1.0f, 7.0f), gt * gt * (3.0f - 2.0f * gt));
        float glint = exp(-off * off * 1.5f) * (0.35f + 0.65f * smooth_step(0.2f, 0.75f, grain))
            * smooth_step(0.0f, 0.15f, since_select) * (1.0f - smooth_step(0.3f, 0.95f, since_select)) * near_plate;
        // The halo the spill carries on past the edge, inside the plate, so the
        // light wraps round the tab's corners without a seam.
        float bend = 0.0f;
        if (d < 0.0f) {
            float x = soft(d, pixel);
            bend = strength * 0.55f * exp(-x / 6.0f) * (1.0f - smooth_step(SPILL - 6.0f, SPILL, x)) * (1.0f - blend);
        }
        float light = wash + rim + haze + bend + glint * (rim * 0.5f + haze * 0.4f);
        float white = glint * rim * 0.3f;
        float alpha = clamp(fill + light + white, 0.0f, 1.0f);
        float cover = 1.0f - min(light, 1.0f);
        float3 rgb = min(f.sidebar.xyz * (fill * cover) + c * light + float3(white), float3(alpha));
        light_color = c;
        strength_out = strength;
        d_out = d;
        return float4(rgb, alpha);
    }

    vertex GlowVertex glow_vertex(uint id [[vertex_id]]) {
        float2 p = float2(float((id << 1) & 2u), float(id & 2u));
        GlowVertex out;
        out.position = float4(p * 2.0f - 1.0f, 0.0f, 1.0f);
        return out;
    }

    fragment float4 glow_fragment(GlowVertex in [[stage_in]], constant Glow &f [[buffer(0)]],
                                  constant float *tiles [[buffer(1)]]) {
        float scale = f.motion.w, pixel = 1.0f / scale, w = f.rail.x;
        float px = f.sidebar.w + in.position.x / scale;
        float py = f.color0.w + in.position.y / scale;
        float3 c;
        float strength, d;
        if (px <= w) {
            return shade(f, tiles, uint(f.color1.w), px, py, pixel, c, strength, d);
        }
        // Past the rail's edge is the spill: the line's own falloff, then a long
        // soft halo that is gone by SPILL, measured from the line itself so it
        // wraps round the tab's corners.
        shade(f, tiles, uint(f.color1.w), w, py, pixel, c, strength, d);
        float x = soft(sqrt((px - w) * (px - w) + d * d), pixel);
        float s = strength * (0.45f * exp(-x / 1.3f) + 0.55f * exp(-x / 6.0f)) * (1.0f - smooth_step(SPILL - 6.0f, SPILL, x));
        return float4(c * s, s);
    }
    """
}

/// The Metal device and pipeline for `SpaceGlow.shader`, built once, and the
/// thread every glow draws on, so a busy main thread (a space opening) never
/// holds a frame back. Nil where Metal is unavailable or the shader fails to
/// compile; the rail then rings the selected tile instead.
final class SpaceGlowRenderer: @unchecked Sendable {
    static let shared: SpaceGlowRenderer? = SpaceGlowRenderer()

    let device: MTLDevice
    private let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    /// The glow thread's run loop; its display links run here.
    private var runLoop: CFRunLoop!

    private init?() {
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { return nil }
        let options = MTLCompileOptions()
        // The noise hashes large sines, which fast math would band.
        options.fastMathEnabled = false
        guard let library = try? device.makeLibrary(source: SpaceGlow.shader, options: options),
              let vertex = library.makeFunction(name: "glow_vertex"),
              let fragment = library.makeFunction(name: "glow_fragment") else { return nil }
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = vertex
        descriptor.fragmentFunction = fragment
        descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: descriptor) else { return nil }
        self.device = device; self.queue = queue; self.pipeline = pipeline
        let started = DispatchSemaphore(value: 0)
        let thread = Thread { [self] in
            runLoop = CFRunLoopGetCurrent()
            // A port keeps the run loop waiting while no display link runs.
            RunLoop.current.add(NSMachPort(), forMode: .default)
            started.signal()
            while true { RunLoop.current.run(mode: .default, before: .distantFuture) }
        }
        thread.name = "Caper space glow"
        thread.qualityOfService = .userInteractive
        thread.start()
        started.wait()
    }

    /// Runs `work` on the glow thread, after any work posted before it.
    func perform(_ work: @escaping () -> Void) {
        CFRunLoopPerformBlock(runLoop, CFRunLoopMode.defaultMode.rawValue, work)
        CFRunLoopWakeUp(runLoop)
    }

    /// Draws `frame` into the layer's next drawable, which covers the rail
    /// from its top and from `left` points across: the rows `band` covers,
    /// cleared everywhere else. Glow thread only.
    func draw(_ frame: SpaceGlow.Frame, band: Range<Int>, scale: Float, left: Float = 0, into layer: CAMetalLayer) {
        guard frame.colors.count == 2, let drawable = layer.nextDrawable(), let buffer = queue.makeCommandBuffer() else { return }
        let texture = drawable.texture
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = buffer.makeRenderCommandEncoder(descriptor: pass) else { return }
        let rows = band.clamped(to: 0..<texture.height)
        if !rows.isEmpty {
            let (a, b, s) = (frame.colors[0], frame.colors[1], frame.sidebar)
            let glow: [SIMD4<Float>] = [
                SIMD4<Float>(frame.railWidth, frame.tileHalf, frame.tileRadius, frame.y),
                SIMD4<Float>(frame.velocity, frame.sinceSelect, frame.time, scale),
                SIMD4<Float>(a[0], a[1], a[2], 0),
                SIMD4<Float>(b[0], b[1], b[2], Float(min(frame.tiles.count, 256))),
                SIMD4<Float>(s[0], s[1], s[2], left),
                SIMD4<Float>(frame.upper, frame.lower, frame.round, frame.lean),
                SIMD4<Float>(frame.seed, 0, 0, 0),
            ]
            // Metal needs bytes to bind even when no tile is near.
            let tiles = frame.tiles.isEmpty ? [Float(0)] : Array(frame.tiles.prefix(256))
            // Only the band around the plate can glow: the shader runs there alone.
            encoder.setScissorRect(MTLScissorRect(x: 0, y: rows.lowerBound, width: texture.width, height: rows.count))
            encoder.setRenderPipelineState(pipeline)
            glow.withUnsafeBytes { encoder.setFragmentBytes($0.baseAddress!, length: $0.count, index: 0) }
            tiles.withUnsafeBytes { encoder.setFragmentBytes($0.baseAddress!, length: $0.count, index: 1) }
            encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        }
        encoder.endEncoding()
        buffer.present(drawable)
        buffer.commit()
    }
}

/// Each space icon's two glow colours, sampled once per icon and kept for the
/// session. Posts `didLoadNotification` when a new icon's colours arrive.
@MainActor public enum SpaceGlowPalette {
    public static let didLoadNotification = Notification.Name("CaperSpaceGlowPaletteDidLoad")
    private static var cache: [String: [SpaceGlow.Rgb]] = [:]
    private static var loading: Set<String> = []

    /// The icon's colours, or Caper green for monograms, grey icons and icons
    /// still loading.
    public static func colors(for picture: CaperPicture?) -> [SpaceGlow.Rgb] {
        guard let picture else { return SpaceGlow.defaultColors }
        if let hit = cache[picture.asset] { return hit }
        if loading.insert(picture.asset).inserted {
            Task { @MainActor in
                // The tile's own load already holds the file; this decodes a 32-pixel copy.
                let frames = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: 32)
                SpaceGlowPalette.loading.remove(picture.asset)
                guard let image = frames?.images.first else { return }
                let pixels = SpaceGlowPalette.rgba(image)
                if SpaceGlowPalette.cache.count >= 256 { SpaceGlowPalette.cache.removeAll(keepingCapacity: true) }
                SpaceGlowPalette.cache[picture.asset] = pixels.isEmpty ? SpaceGlow.defaultColors
                    : SpaceGlow.iconColors(pixels) ?? SpaceGlow.defaultColors
                NotificationCenter.default.post(name: SpaceGlowPalette.didLoadNotification, object: nil)
            }
        }
        return SpaceGlow.defaultColors
    }

    /// The image at 32 pixels or fewer on its longer side, as straight-alpha RGBA.
    nonisolated static func rgba(_ image: CGImage) -> [UInt8] {
        let fit = min(1, 32 / Double(max(image.width, image.height, 1)))
        let width = max(1, Int((Double(image.width) * fit).rounded()))
        let height = max(1, Int((Double(image.height) * fit).rounded()))
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let drawn = pixels.withUnsafeMutableBytes { raw -> Bool in
            guard let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let context = CGContext(data: raw.baseAddress, width: width, height: height, bitsPerComponent: 8,
                                          bytesPerRow: width * 4, space: space,
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            context.interpolationQuality = .medium
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard drawn else { return [] }
        // Bitmap contexts draw premultiplied only: undo it for icon_colors.
        for i in stride(from: 0, to: pixels.count, by: 4) {
            let alpha = Int(pixels[i + 3])
            guard alpha > 0, alpha < 255 else { continue }
            for c in i..<i + 3 { pixels[c] = UInt8(min(255, (Int(pixels[c]) * 255 + alpha / 2) / alpha)) }
        }
        return pixels
    }
}

/// One space tile for `SpaceGlowView`.
public struct SpaceGlowTile: Equatable {
    public let id: String
    /// The tile's centre y in the rail's scrolled content, in points, y down.
    public let center: CGFloat
    public let picture: CaperPicture?

    public init(id: String, center: CGFloat, picture: CaperPicture?) {
        self.id = id; self.center = center; self.picture = picture
    }
}

#if os(macOS)
public typealias SpaceGlowBaseView = NSView
public typealias SpaceGlowColor = NSColor
#else
public typealias SpaceGlowBaseView = UIView
public typealias SpaceGlowColor = UIColor
#endif

/// The selected space's glow, behind the rail's tiles. Put it beneath the tiles
/// in the rail's scrolled content, covering it from the top, and call `update`
/// whenever the tiles, the selection or the view's size change. The main thread
/// only publishes what to draw; `SpaceGlowRenderer`'s thread draws it into a
/// Metal layer that covers the rail, in the band `SpaceGlow.band` gives: at
/// the display's rate while the liquid glides or the
/// rim glints, at 20 fps for the slow drift, and not at all while the
/// window is hidden, the app inactive or `covered` is set. Reduce Motion jumps
/// the plate, stops the clock and draws once per change.
@MainActor public final class SpaceGlowView: SpaceGlowBaseView {
    /// Whether the glow can draw; the rail rings the selected tile otherwise.
    public static var available: Bool { SpaceGlowRenderer.shared != nil }

    /// The plate's fill: the channel sidebar's colour, read again when the theme or appearance changes.
    public var sidebarColor: @MainActor () -> SpaceGlowColor = { .black } { didSet { themeChanged() } }
    /// Something covers the rail (iPhone's conversation over Browse): hold still.
    public var covered = false { didSet { if covered != oldValue { refresh() } } }
    /// Where the rail edge's line spills into the sidebar. Put it above the
    /// sidebar, over its first `SpaceGlow.spill` points, as tall as the rail's
    /// visible part: it clips the spill to the rail's top and bottom, and the
    /// glow keeps the spill level with the rail's scroll.
    public let spillView = SpaceGlowSpillView()

    private let metal = CAMetalLayer()
    private let spill = CAMetalLayer()
    private let driver: SpaceGlowDriver
    #if os(macOS)
    private var scrollObserver: NSObjectProtocol?
    #else
    private var scrollObserver: NSKeyValueObservation?
    #endif
    private var tiles: [SpaceGlowTile] = []
    private var selectedID: String?
    /// Rail width, half a tile's side and its corner radius.
    private var geometry = SIMD3<Float>(60, 20, 13)
    /// The running display link, which the glow thread owns; nil when stopped.
    private var link: CADisplayLink?

    public init() {
        driver = SpaceGlowDriver(layer: metal, spill: spill)
        super.init(frame: .zero)
        for layer in [metal, spill] {
            layer.pixelFormat = .bgra8Unorm
            layer.framebufferOnly = true
            layer.isOpaque = false
            layer.device = SpaceGlowRenderer.shared?.device
            layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
            layer.actions = ["position": NSNull(), "bounds": NSNull(), "hidden": NSNull(), "contents": NSNull()]
            layer.isHidden = true
        }
        spillView.glow = self
        spillView.hostLayer.addSublayer(spill)
        let center = NotificationCenter.default
        #if os(macOS)
        wantsLayer = true
        layer?.addSublayer(metal)
        setAccessibilityElement(false)
        center.addObserver(self, selector: #selector(visibilityChanged), name: NSApplication.didBecomeActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(visibilityChanged), name: NSApplication.didResignActiveNotification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(motionChanged),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        #else
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
        layer.addSublayer(metal)
        for name in [UIScene.didActivateNotification, UIScene.willDeactivateNotification,
                     UIScene.didEnterBackgroundNotification, UIScene.willEnterForegroundNotification] {
            center.addObserver(self, selector: #selector(visibilityChanged), name: name, object: nil)
        }
        center.addObserver(self, selector: #selector(motionChanged), name: UIAccessibility.reduceMotionStatusDidChangeNotification, object: nil)
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitDisplayScale.self]) { (view: SpaceGlowView, _: UITraitCollection) in
            view.themeChanged()
        }
        #endif
        center.addObserver(self, selector: #selector(themeChanged), name: CaperThemeStore.didChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(paletteLoaded), name: SpaceGlowPalette.didLoadNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// `tiles` are the space tiles top to bottom, each centred in a rail
    /// `railWidth` wide; `selected` is the selected space's id, nil for none.
    public func update(railWidth: CGFloat, tileSide: CGFloat, tileRadius: CGFloat, tiles: [SpaceGlowTile], selected: String?) {
        layoutMetal()
        layoutSpill()
        let geometry = SIMD3<Float>(Float(railWidth), Float(tileSide / 2), Float(tileRadius))
        guard tiles != self.tiles || selected != selectedID || geometry != self.geometry else { return }
        let reselected = selected != selectedID
        let next = selected.flatMap { id in tiles.firstIndex { $0.id == id } }.map { Float(tiles[$0].center) }
        let (now, reduceMotion) = (CACurrentMediaTime(), CaperAccessibility.reduceMotion)
        let palettes = tiles.map { SpaceGlowPalette.colors(for: $0.picture) }
        driver.mutate { s in
            if let next {
                if s.targetY == nil || reduceMotion {
                    s.spring = .at(next)
                } else if !reselected, let targetY = s.targetY, s.spring == .at(targetY) {
                    // Layout moved the resting plate's tile: it moves with it, without a flight.
                    s.spring = .at(next)
                }
                if reselected {
                    s.selectedAt = now
                    s.seed = Float.random(in: 0..<1)
                    if s.targetY != nil && !reduceMotion {
                        // Prime the glide at click time so the first display-link tick already advances it.
                        s.spring.step(next, 0)
                        s.lastTick = now
                    } else {
                        s.lastTick = s.lastTick.map { max($0, now) }
                    }
                }
            }
            s.geometry = geometry
            s.centers = tiles.map { Float($0.center) }
            s.palettes = palettes
            s.targetY = next
            s.stale = true
        }
        self.tiles = tiles
        self.geometry = geometry
        selectedID = selected
        refresh()
    }

    /// The Metal layer covers the rail from its top, in whole 512-point steps
    /// so live resizing seldom reallocates its drawables; the rail's scroll
    /// view clips what lies past it. It only moves when the rail does.
    private func layoutMetal() {
        let scale = displayScale
        let height = max(512, (bounds.height / 512).rounded(.up) * 512)
        let frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
        guard metal.frame != frame || metal.contentsScale != scale else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        metal.frame = frame
        metal.contentsScale = scale
        CATransaction.commit()
        let size = CGSize(width: (frame.width * scale).rounded(.up), height: (height * scale).rounded(.up))
        driver.mutate { $0.size = size; $0.scale = Float(scale); $0.stale = true }
    }

    /// Lines the spill up beside the Metal layer, as the rail has scrolled:
    /// it spans the same rows, `SpaceGlow.spill` points wide from the sidebar's edge.
    func layoutSpill() {
        let spills = spillView.superview != nil && window != nil
        var frame = CGRect.zero
        if spills {
            let origin = convert(CGPoint.zero, to: spillView)
            frame = CGRect(x: 0, y: origin.y, width: CGFloat(SpaceGlow.spill), height: metal.frame.height)
        }
        let scale = displayScale
        if spill.frame != frame || spill.contentsScale != scale {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            spill.frame = frame
            spill.contentsScale = scale
            CATransaction.commit()
        }
        let size = CGSize(width: (frame.width * scale).rounded(.up), height: (frame.height * scale).rounded(.up))
        driver.mutate { s in
            if s.spills != spills || s.spillSize != size { s.spills = spills; s.spillSize = size; s.stale = true }
        }
    }

    /// The rail scrolled: the spill, outside its scroll view, follows by hand.
    private func observeScroll() {
        #if os(macOS)
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        scrollObserver = nil
        guard let clip = enclosingScrollView?.contentView else { return }
        clip.postsBoundsChangedNotifications = true
        scrollObserver = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: .main) {
            [weak self] _ in MainActor.assumeIsolated { self?.layoutSpill() }
        }
        #else
        scrollObserver = (superview as? UIScrollView)?.observe(\.contentOffset) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.layoutSpill() }
        }
        #endif
    }

    isolated deinit {
        if link != nil { link = nil; driver.stop() }
        NotificationCenter.default.removeObserver(self)
        #if os(macOS)
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        #endif
    }

    // MARK: Pacing

    private var displayScale: CGFloat {
        #if os(macOS)
        return window?.backingScaleFactor ?? 2
        #else
        return max(1, traitCollection.displayScale)
        #endif
    }

    private var onScreen: Bool {
        #if os(macOS)
        guard let window, !isHiddenOrHasHiddenAncestor else { return false }
        return window.occlusionState.contains(.visible)
        #else
        guard let window, !isHidden else { return false }
        let state = window.windowScene?.activationState
        return state == .foregroundActive || state == .foregroundInactive
        #endif
    }

    private var active: Bool {
        #if os(macOS)
        return NSApplication.shared.isActive
        #else
        return window?.windowScene?.activationState == .foregroundActive
        #endif
    }

    /// Starts or stops the display link for the current state, and draws a
    /// still frame when holding still after a change.
    private func refresh() {
        let showing = driver.mutate { $0.targetY != nil } && Self.available
        metal.isHidden = !showing
        spill.isHidden = !showing
        let visible = showing && onScreen
        let reduceMotion = CaperAccessibility.reduceMotion
        let animates = visible && active && !covered && !reduceMotion
        let now = CACurrentMediaTime()
        let still = driver.mutate { s -> Bool in
            s.visible = visible
            s.reduceMotion = reduceMotion
            guard !animates else { return false }
            // Holding still: the plate lands and the glint ends, so the still frame is at rest.
            if let targetY = s.targetY, s.spring != .at(targetY) { s.spring = .at(targetY); s.stale = true }
            if now - s.selectedAt < 1.1 { s.selectedAt = 0; s.stale = true }
            return visible && s.stale
        }
        let restartFast = animates && link != nil && driver.mutate { s in
            s.slowMode && ((s.targetY.map { s.spring != .at($0) } ?? false) || now - s.selectedAt < 1.1)
        }
        if animates {
            if link == nil { startLink(resetClock: true) }
            else if restartFast { startLink(resetClock: false) }
            driver.pace()
        } else {
            if link != nil { link = nil; driver.stop() }
            if still { driver.drawStill() }
        }
    }

    private func startLink(resetClock: Bool = true) {
        let target = SpaceGlowLinkTarget(driver)
        #if os(macOS)
        let link = displayLink(target: target, selector: #selector(SpaceGlowLinkTarget.tick(_:)))
        #else
        let link = CADisplayLink(target: target, selector: #selector(SpaceGlowLinkTarget.tick(_:)))
        #endif
        self.link = link
        driver.start(link, resetClock: resetClock)
    }

    @objc private func visibilityChanged() { refresh() }
    @objc private func themeChanged() {
        #if os(macOS)
        var color: CGColor = NSColor.black.cgColor
        effectiveAppearance.performAsCurrentDrawingAppearance { color = sidebarColor().cgColor }
        #else
        let color = sidebarColor().resolvedColor(with: traitCollection).cgColor
        #endif
        var rgb = SpaceGlow.Rgb(13, 14, 17) / 255
        if let srgb = CGColorSpace(name: CGColorSpace.sRGB),
           let c = color.converted(to: srgb, intent: .defaultIntent, options: nil)?.components, c.count >= 3 {
            rgb = SpaceGlow.Rgb(Float(c[0]), Float(c[1]), Float(c[2]))
        }
        driver.mutate { $0.sidebar = rgb; $0.stale = true }
        layoutMetal()
        refresh()
    }
    @objc private func paletteLoaded() {
        let palettes = tiles.map { SpaceGlowPalette.colors(for: $0.picture) }
        driver.mutate { $0.palettes = palettes; $0.stale = true }
        refresh()
    }
    @objc private func motionChanged() {
        let reduceMotion = CaperAccessibility.reduceMotion
        driver.mutate { s in
            if reduceMotion, let targetY = s.targetY { s.spring = .at(targetY) }
            s.stale = true
        }
        refresh()
    }

    /// A display link follows its view's window; a new window needs a new link.
    private func movedToWindow() {
        if link != nil { link = nil; driver.stop() }
        driver.mutate { $0.stale = true }
        observeScroll()
        themeChanged()
    }

    #if os(macOS)
    public override var isFlipped: Bool { true }
    public override func hitTest(_ point: NSPoint) -> NSView? { nil }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        NotificationCenter.default.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification, object: nil)
        if let window {
            NotificationCenter.default.addObserver(self, selector: #selector(visibilityChanged),
                name: NSWindow.didChangeOcclusionStateNotification, object: window)
        }
        movedToWindow()
    }
    public override func viewDidHide() { super.viewDidHide(); refresh() }
    public override func viewDidUnhide() { super.viewDidUnhide(); driver.mutate { $0.stale = true }; refresh() }
    public override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); themeChanged() }
    public override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); themeChanged() }
    #else
    public override func didMoveToWindow() {
        super.didMoveToWindow()
        movedToWindow()
    }
    #endif
}

/// What `SpaceGlowView` publishes for its glow thread to draw. The view writes
/// it under the driver's lock; the glow thread steps the plate and the clock.
private struct SpaceGlowState {
    var geometry = SIMD3<Float>(60, 20, 13)
    /// Every tile's centre and colours, top to bottom.
    var centers: [Float] = []
    var palettes: [[SpaceGlow.Rgb]] = []
    /// The selected tile's centre; nil draws nothing.
    var targetY: Float?
    var spring = SpaceGlow.Spring.at(0)
    var selectedAt: CFTimeInterval = 0
    /// The arrival glint's seed, drawn at each selection change.
    var seed: Float = 0
    var time: Float = 0
    /// When the last frame showed; nil restarts the clock.
    var lastTick: CFTimeInterval?
    var sidebar = SpaceGlow.Rgb(13, 14, 17) / 255
    /// The Metal layer's drawable size, `scale` pixels per point.
    var size = CGSize.zero
    /// Whether the spill is placed, and its drawable size.
    var spills = false
    var spillSize = CGSize.zero
    var scale: Float = 2
    /// On screen with a selection: frames may draw.
    var visible = false
    var reduceMotion = false
    /// Something changed since the last frame drawn.
    var stale = true
    /// True while the display link is throttled to the 20 fps slow drift.
    var slowMode = false
}

/// Draws one `SpaceGlowView` on `SpaceGlowRenderer`'s thread. `state` is shared
/// under `lock`; `link` and `fast` belong to the glow thread.
private final class SpaceGlowDriver: @unchecked Sendable {
    private let lock = NSLock()
    private var state = SpaceGlowState()
    private let layer: CAMetalLayer
    private let spill: CAMetalLayer
    private var link: CADisplayLink?
    private var fast = false

    init(layer: CAMetalLayer, spill: CAMetalLayer) { self.layer = layer; self.spill = spill }

    @discardableResult
    func mutate<T>(_ body: (inout SpaceGlowState) -> T) -> T {
        lock.lock(); defer { lock.unlock() }
        return body(&state)
    }

    /// Runs `link` on the glow thread, in place of any link before it.
    func start(_ link: CADisplayLink, resetClock: Bool = true) {
        SpaceGlowRenderer.shared?.perform { [self] in
            self.link?.invalidate()
            self.link = link
            fast = true
            link.preferredFrameRateRange = .default
            mutate {
                $0.slowMode = false
                if resetClock { $0.lastTick = nil }
            }
            link.add(to: .current, forMode: .default)
        }
    }

    func stop() {
        SpaceGlowRenderer.shared?.perform { [self] in
            link?.invalidate(); link = nil
            mutate {
                $0.lastTick = nil
                $0.slowMode = false
            }
        }
    }

    /// Sets the link's rate for the current state at once, so a new selection
    /// doesn't wait for the next slow-drift frame.
    func pace() {
        SpaceGlowRenderer.shared?.perform { [self] in pace(CACurrentMediaTime()) }
    }

    func drawStill() {
        SpaceGlowRenderer.shared?.perform { [self] in draw(CACurrentMediaTime(), advance: false) }
    }

    /// One display frame on the glow thread. `now` is when it will show (the
    /// link's target timestamp): stepping by it keeps the motion even.
    func tick(_ now: CFTimeInterval) {
        // A rate change can fire the link twice for one display frame; draw it once.
        guard mutate({ $0.lastTick != now }) else { return }
        draw(now, advance: true)
        pace(now)
    }

    /// The display's rate while the plate glides or the rim glints; 20 fps for the drift.
    private func pace(_ now: CFTimeInterval) {
        guard let link else { return }
        let fast = mutate { s in (s.targetY.map { s.spring != .at($0) } ?? false) || now - s.selectedAt < 1.1 }
        guard fast != self.fast else { return }
        self.fast = fast
        mutate { $0.slowMode = !fast }
        link.preferredFrameRateRange = fast ? .default : CAFrameRateRange(minimum: 8, maximum: 20, preferred: 20)
    }

    private func draw(_ now: CFTimeInterval, advance: Bool) {
        let state = mutate { s -> SpaceGlowState? in
            if advance {
                var dt = Float(max(0, now - (s.lastTick ?? now)))
                if dt == 0, let targetY = s.targetY, s.spring != .at(targetY) { dt = 1.0 / 120.0 }
                s.lastTick = now
                s.time += dt
                if let targetY = s.targetY { s.spring.step(targetY, dt) }
            }
            guard s.visible, s.targetY != nil, s.size.width > 0 else { return nil }
            s.stale = false
            return s
        }
        guard let s = state, let renderer = SpaceGlowRenderer.shared else { return }
        if layer.drawableSize != s.size { layer.drawableSize = s.size }
        let y = s.spring.y
        let frame = SpaceGlow.Frame(
            railWidth: s.geometry.x, tileHalf: s.geometry.y, tileRadius: s.geometry.z,
            tiles: s.centers.filter { abs($0 - y) < SpaceGlow.reach + 60 },
            y: y, velocity: s.spring.velocity, upper: s.spring.upper, lower: s.spring.lower,
            sinceSelect: s.reduceMotion ? 5 : min(Float(now - s.selectedAt), 5),
            time: s.time, colors: SpaceGlow.colorsAt(s.centers, s.palettes, y), sidebar: s.sidebar,
            round: s.spring.round, lean: s.spring.lean, seed: s.seed)
        // The band's rows, as `render` would draw them.
        let (bandTop, bandBottom) = SpaceGlow.band(frame)
        let top = Int((bandTop * s.scale).rounded(.down))
        let rows = Int(((bandBottom - bandTop) * s.scale).rounded(.up))
        renderer.draw(frame, band: top..<top + rows, scale: s.scale, into: layer)
        if s.spills && s.spillSize.width > 0 {
            if spill.drawableSize != s.spillSize { spill.drawableSize = s.spillSize }
            renderer.draw(frame, band: top..<top + rows, scale: s.scale, left: s.geometry.x, into: spill)
        }
    }
}

/// The display link's target: the link retains it, not the driver.
private final class SpaceGlowLinkTarget: NSObject {
    private weak var driver: SpaceGlowDriver?

    init(_ driver: SpaceGlowDriver) { self.driver = driver }

    @objc func tick(_ link: CADisplayLink) {
        guard let driver else { link.invalidate(); return }
        driver.tick(link.targetTimestamp)
    }
}

/// Where `SpaceGlowView`'s spill draws, over the sidebar beside the rail: it
/// clips the spill to its bounds and never takes touches or clicks.
@MainActor public final class SpaceGlowSpillView: SpaceGlowBaseView {
    fileprivate weak var glow: SpaceGlowView?
    fileprivate var hostLayer: CALayer {
        #if os(macOS)
        return layer!
        #else
        return layer
        #endif
    }

    init() {
        super.init(frame: .zero)
        #if os(macOS)
        wantsLayer = true
        setAccessibilityElement(false)
        #else
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
        #endif
        hostLayer.masksToBounds = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    #if os(macOS)
    public override var isFlipped: Bool { true }
    public override func hitTest(_ point: NSPoint) -> NSView? { nil }
    public override func layout() { super.layout(); glow?.layoutSpill() }
    public override func setFrameOrigin(_ newOrigin: NSPoint) { super.setFrameOrigin(newOrigin); glow?.layoutSpill() }
    public override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); glow?.layoutSpill() }
    #else
    public override func layoutSubviews() { super.layoutSubviews(); glow?.layoutSpill() }
    public override func didMoveToWindow() { super.didMoveToWindow(); glow?.layoutSpill() }
    #endif
}
