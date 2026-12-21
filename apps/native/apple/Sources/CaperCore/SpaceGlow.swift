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

    /// Balanced seam conduit half-thickness (pt) and shader/band margin (pt).
    public static let veinThick: Float = 2.2
    public static let navMargin: Float = 26

    /// One frame's inputs for the unified liquid navigation glow across the rail,
    /// channels, and direct messages (matches `space_glow.rs::NavFrame`).
    public struct NavFrame {
        public var railWidth: Float
        public var totalWidth: Float
        public var stageHeight: Float
        /// Top of the active row's scroll viewport: the bottom of the space header, or
        /// the top of the direct-message list when it scrolls apart from the channels.
        public var headerHeight: Float
        /// Bottom of the active row's scroll viewport, so a row scrolled out of its list
        /// never glows over another.
        public var rowBottom: Float
        public var railTop: Float
        public var railBottom: Float
        public var tileHalf: Float
        public var tileRadius: Float
        public var tiles: [Float]
        public var spaceX: Float
        public var spaceY: Float
        public var spaceUpper: Float
        public var spaceLower: Float
        public var spaceRound: Float
        public var spaceLean: Float
        public var spacePresence: Float
        public var rowX: Float
        public var rowY: Float
        public var rowHalfW: Float
        public var rowHalfH: Float
        public var rowRadius: Float
        public var rowUpper: Float
        public var rowLower: Float
        public var rowRound: Float
        public var rowLean: Float
        public var rowPresence: Float
        public var sinceSelect: Float
        public var seed: Float
        public var time: Float
        public var colors: [Rgb]
        public var sidebar: Rgb
        public var pillFill: Rgb

        public init(railWidth: Float, totalWidth: Float? = nil, stageHeight: Float, headerHeight: Float,
                    rowBottom: Float? = nil, railTop: Float = 0, railBottom: Float? = nil,
                    tileHalf: Float, tileRadius: Float,
                    tiles: [Float], spaceX: Float, spaceY: Float, spaceUpper: Float, spaceLower: Float,
                    spaceRound: Float, spaceLean: Float, spacePresence: Float, rowX: Float, rowY: Float,
                    rowHalfW: Float, rowHalfH: Float, rowRadius: Float, rowUpper: Float, rowLower: Float,
                    rowRound: Float, rowLean: Float, rowPresence: Float, sinceSelect: Float, seed: Float,
                    time: Float, colors: [Rgb], sidebar: Rgb, pillFill: Rgb) {
            self.railWidth = railWidth; self.totalWidth = totalWidth ?? (railWidth + 220)
            self.stageHeight = stageHeight; self.headerHeight = headerHeight; self.rowBottom = rowBottom ?? stageHeight
            self.railTop = railTop; self.railBottom = railBottom ?? stageHeight
            self.tileHalf = tileHalf; self.tileRadius = tileRadius; self.tiles = tiles
            self.spaceX = spaceX; self.spaceY = spaceY; self.spaceUpper = spaceUpper; self.spaceLower = spaceLower
            self.spaceRound = spaceRound; self.spaceLean = spaceLean; self.spacePresence = spacePresence
            self.rowX = rowX; self.rowY = rowY; self.rowHalfW = rowHalfW; self.rowHalfH = rowHalfH
            self.rowRadius = rowRadius; self.rowUpper = rowUpper; self.rowLower = rowLower
            self.rowRound = rowRound; self.rowLean = rowLean; self.rowPresence = rowPresence
            self.sinceSelect = sinceSelect; self.seed = seed; self.time = time
            self.colors = colors; self.sidebar = sidebar; self.pillFill = pillFill
        }
    }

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
        /// Subtle per-hop organic variation scales (1.0 / 0.0 when unseeded).
        private var leadWScale: Float = 1
        private var trailWScale: Float = 1
        private var dampScale: Float = 1
        private var leanBias: Float = 0

        public static func at(_ y: Float) -> Spring {
            Spring(y: y, velocity: 0, upper: y, lower: y, from: y, to: y)
        }

        /// Translates the entire spring by `delta` points (1:1 scroll lock with no lag).
        public mutating func shift(_ delta: Float) {
            y += delta
            upper += delta
            lower += delta
            from += delta
            to += delta
        }

        /// Advances `dt` seconds toward `target`. Returns false once settled.
        @discardableResult
        public mutating func step(_ target: Float, _ dt: Float) -> Bool {
            step(target, dt, seed: nil)
        }

        /// Advances `dt` seconds toward `target` with subtle bounded organic
        /// variation when `seed` is provided (never wobblier than base damping).
        @discardableResult
        public mutating func step(_ target: Float, _ dt: Float, seed: Float?) -> Bool {
            // A late frame slows the glide a touch rather than jumping it.
            var dt = min(max(dt, 0), 1.0 / 30.0)
            if target != to {
                // The glide starts where the plate is now.
                dt = 0
                let span = target - y
                let baseDuration = min(0.24 + abs(span) * 0.0008, 0.42)
                if let seed {
                    let s1 = SpaceGlow.hash(seed * 73.1, 1.3)
                    let s2 = SpaceGlow.hash(seed * 41.7, 5.9)
                    let s3 = SpaceGlow.hash(seed * 19.3, 11.7)
                    let s4 = SpaceGlow.hash(seed * 61.9, 17.1)
                    let s5 = SpaceGlow.hash(seed * 29.3, 23.7)
                    duration = baseDuration * (0.95 + 0.10 * s1)
                    leadWScale = 0.93 + 0.14 * s2
                    trailWScale = 0.92 + 0.16 * s3
                    dampScale = 0.94 + 0.14 * s4
                    leanBias = (s5 - 0.5) * 0.14
                } else {
                    duration = baseDuration
                    leadWScale = 1; trailWScale = 1; dampScale = 1; leanBias = 0
                }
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
            let lead: (Float, Float) = (SpaceGlow.lead.0 * leadWScale, SpaceGlow.lead.1 * dampScale)
            let trail: (Float, Float) = (SpaceGlow.trail.0 * trailWScale, SpaceGlow.trail.1 * dampScale)
            let chasing: (((Float, Float), Float), ((Float, Float), Float)) = down
                ? ((trail, 0), (lead, SpaceGlow.ahead))
                : ((lead, SpaceGlow.ahead), (trail, 0))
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
                let speedFactor = speed / (abs(speed) + SpaceGlow.leanSpeed)
                let toward = speedFactor + leanBias * abs(speedFactor)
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

    /// Critically-damped 1D follower for smooth horizontal/size/presence/colour transitions.
    public struct Follow: Equatable, Sendable {
        public var value: Float
        private var velocity: Float = 0
        public private(set) var to: Float

        public static func at(_ value: Float) -> Follow {
            Follow(value: value, velocity: 0, to: value)
        }

        public mutating func snap(_ value: Float) {
            self.value = value
            self.to = value
            self.velocity = 0
        }

        @discardableResult
        public mutating func step(_ target: Float, _ dt: Float, omega: Float, zeta: Float) -> Bool {
            to = target
            let dt = min(max(dt, 0), 1.0 / 30.0)
            let steps = max((dt * 240).rounded(.up), 1)
            let h = dt / steps
            for _ in 0..<Int(steps) {
                velocity += (omega * omega * (target - value) - 2 * zeta * omega * velocity) * h
                value += velocity * h
            }
            if abs(target - value) < 0.002 && abs(velocity) < 0.02 {
                snap(target)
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

    static func sdSeg(_ px: Float, _ py: Float, _ ax: Float, _ ay: Float, _ bx: Float, _ by: Float) -> Float {
        let pax = px - ax, pay = py - ay
        let bax = bx - ax, bay = by - ay
        let denom = max(bax * bax + bay * bay, 1e-6)
        let h = clamp((pax * bax + pay * bay) / denom, 0, 1)
        let dx = pax - bax * h, dy = pay - bay * h
        return (dx * dx + dy * dy).squareRoot()
    }

    static func sdQuadCurve(_ px: Float, _ py: Float, _ ax: Float, _ ay: Float, _ bx: Float, _ by: Float, _ cx: Float, _ cy: Float) -> Float {
        let ax2 = bx - ax, ay2 = by - ay
        let bx2 = ax - 2 * bx + cx, by2 = ay - 2 * by + cy
        let cx2 = ax2 * 2, cy2 = ay2 * 2
        let dx = ax - px, dy = ay - py
        let bb = bx2 * bx2 + by2 * by2
        if bb < 1e-5 { return sdSeg(px, py, ax, ay, cx, cy) }
        let kk = 1 / bb
        let kx = kk * (ax2 * bx2 + ay2 * by2)
        let ky = kk * (2 * (ax2 * ax2 + ay2 * ay2) + dx * bx2 + dy * by2) / 3
        let kz = kk * (dx * ax2 + dy * ay2)
        let p = ky - kx * kx
        let p3 = p * p * p
        let q = kx * (2 * kx * kx - 3 * ky) + kz
        var h = q * q + 4 * p3
        let res: Float
        if h >= 0 {
            h = h.squareRoot()
            let x0 = (h - q) * 0.5, x1 = (-h - q) * 0.5
            let uv0: Float = (x0 < 0 ? -1 : 1) * pow(abs(x0), 1 / 3)
            let uv1: Float = (x1 < 0 ? -1 : 1) * pow(abs(x1), 1 / 3)
            let t = clamp(uv0 + uv1 - kx, 0, 1)
            let rx = dx + (cx2 + bx2 * t) * t
            let ry = dy + (cy2 + by2 * t) * t
            res = rx * rx + ry * ry
        } else {
            let z = (-p).squareRoot()
            let v = acos(clamp(q / (p * z * 2), -1, 1)) / 3
            let m = cos(v), n = sin(v) * 1.732050808
            let t0 = clamp((m + m) * z - kx, 0, 1)
            let t1 = clamp((-n - m) * z - kx, 0, 1)
            let rx0 = dx + (cx2 + bx2 * t0) * t0, ry0 = dy + (cy2 + by2 * t0) * t0
            let rx1 = dx + (cx2 + bx2 * t1) * t1, ry1 = dy + (cy2 + by2 * t1) * t1
            res = min(rx0 * rx0 + ry0 * ry0, rx1 * rx1 + ry1 * ry1)
        }
        return res.squareRoot()
    }

    private static func deformedBodySDF(px: Float, py: Float, cx: Float, baseHW: Float, baseHH: Float,
                                        upper: Float, lower: Float, round: Float, lean: Float,
                                        radius: Float, pinchMax: Float) -> Float {
        let length = lower - upper
        let halfH = max(baseHH + length * 0.5, baseHH * 0.85)
        let by = (upper + lower) * 0.5
        let extraH = max(halfH - baseHH, 0)
        let stretched = smoothstep(6, stretch, length)
        let pinch = pinchMax * stretched * (1 - round)
        let tilt = clamp(lean, -1, 1)
        let bulgeVal = 0.7 * max(-length, 0) + min(5 * stretched * round + 3 * abs(tilt), 5)
        let dy = py - by
        let across = dy / max(halfH, 1)
        let peak = leanShift * tilt
        let u = (across - peak) / (across > peak ? 1 - peak : 1 + peak)
        let sp = (dy + 0.3 * tilt * extraH) / waistSpread
        let behind = tilt < 0 ? across : -across
        let tap = 5.5 * abs(tilt) * smoothstep(0, 1, behind)
        return sdBox(px - cx, dy, baseHW, halfH, radius) + pinch * exp(-(sp * sp)) - bulgeVal * max(1 - u * u, 0) + tap
    }

    /// The tight vertical band `(top, bottom)` in stage points that the unified
    /// nav glow touches in horizontal slice `xStart..<xEnd`, or nil if empty.
    public static func navBand(_ f: NavFrame, xStart: Float, xEnd: Float) -> (Float, Float)? {
        let railTop = f.railTop
        let railBottom = f.railBottom > 0 ? min(f.railBottom, f.stageHeight) : f.stageHeight
        let hasFooter = railBottom < f.stageHeight - 1
        let rowBottom = f.rowBottom > 0 ? min(f.rowBottom, f.stageHeight) : f.stageHeight
        let spPres = clamp(f.spacePresence, 0, 1)
        let rowPres = clamp(f.rowPresence, 0, 1)
        let ys = f.spaceY, yc = f.rowY
        let offTop = max(railTop + f.tileHalf * 0.25 - ys, 0)
        let offBot = max(ys - (railBottom - f.tileHalf * 0.25), 0)
        let spOff = max(offTop, offBot)
        let spOffBot = offBot > offTop
        let spOffFrac = smoothstep(0, f.tileHalf * 2, spOff)
        let spBodyVis = 1 - smoothstep(f.tileHalf * 1.35, f.tileHalf * 2.45, spOff)

        let rOffTop = max(f.headerHeight + 8 - yc, 0)
        let rOffBot = max(yc - (rowBottom - 8), 0)
        let rowOff = max(rOffTop, rOffBot)
        let rowOffBot = rOffBot > rOffTop
        let rowOffFrac = smoothstep(0, 44, rowOff)
        let rowBodyVis = 1 - smoothstep(22, 52, rowOff)
        let activeOffFrac = max(spOffFrac, rowOffFrac)

        var top: Float = .infinity
        var bottom: Float = -.infinity
        func include(_ y0: Float, _ y1: Float, _ x0: Float, _ x1: Float) {
            if x1 > xStart && x0 < xEnd { top = min(top, y0); bottom = max(bottom, y1) }
        }
        if spPres > 0.005 && spBodyVis > 0.005 {
            let spHW = mix(6, f.tileHalf + 2.5, spPres)
            let spHH = mix(6, f.tileHalf + 2.5, spPres)
            let len = f.spaceLower - f.spaceUpper
            let halfH = max(spHH + len * 0.5, spHH * 0.85)
            let by = (f.spaceUpper + f.spaceLower) * 0.5
            let ry = halfH + 8 + navMargin, rx = spHW + 8 + navMargin
            let y0 = by - ry
            let y1 = hasFooter ? min(by + ry, railBottom) : (by + ry)
            if y0 < y1 {
                include(y0, y1, f.spaceX - rx, f.spaceX + rx)
            }
        }
        if rowPres > 0.005 && rowBodyVis > 0.005 {
            let rHW = mix(8, f.rowHalfW, rowPres)
            let rHH = mix(8, f.rowHalfH, rowPres)
            let len = f.rowLower - f.rowUpper
            let halfH = max(rHH + len * 0.5, rHH * 0.85)
            let by = (f.rowUpper + f.rowLower) * 0.5
            let ry = halfH + 8 + navMargin, rx = rHW + 8 + navMargin
            include(max(by - ry, f.headerHeight - 4), min(by + ry, rowBottom + 4), f.rowX - rx, f.rowX + rx)
        }
        let pairVis = spPres * rowPres
        let bridgeVis = smoothstep(0.15, 0.62, pairVis)
        if bridgeVis > 0.005 && (spBodyVis > 0.005 || rowBodyVis > 0.005) {
            let vDist = abs(ys - yc)
            let dir: Float = yc >= ys ? 1 : -1
            let gooU = clamp((vDist - 4) / 200, 0, 1)
            let goo = 1 - gooU
            let gooSoft = goo * goo
            let farTight = smoothstep(60, 230, vDist)
            let baseTurn = min(vDist * 0.45, mix(14, 5.5, farTight))
            let turn = mix(baseTurn, min(max(vDist * 0.45, 10), 15), activeOffFrac)
            let yMidS = ys + dir * turn, yMidC = yc - dir * turn

            let spEdgeY: Float = spOffBot ? railBottom - 2 : railTop + 2
            let spTailDir: Float = spOffBot ? 1 : -1
            let spAvail = max((spEdgeY - yMidC) * spTailDir, 0)
            let yClampedMidS = spOffBot ? min(yMidS, spEdgeY) : max(yMidS, spEdgeY)
            let yVeinA = spOffFrac > 0.001 ? mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac) : yMidS
            let spRoom: Float = spOffFrac > 0.001 ? mix(1, smoothstep(4, 28, spAvail), spOffFrac) : 1

            let rowEdgeY: Float = rowOffBot ? rowBottom - 2 : f.headerHeight + 2
            let rowTailDir: Float = rowOffBot ? 1 : -1
            let rowAvail = max((rowEdgeY - yMidS) * rowTailDir, 0)
            let yClampedMidC = rowOffBot ? min(yMidC, rowEdgeY) : max(yMidC, rowEdgeY)
            let yVeinB = rowOffFrac > 0.001 ? mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac) : yMidC
            let rowRoom: Float = rowOffFrac > 0.001 ? mix(1, smoothstep(4, 28, rowAvail), rowOffFrac) : 1

            let spHW = mix(6, f.tileHalf + 2.5, spPres)
            let rHW = mix(8, f.rowHalfW, rowPres)
            let xLeftRaw = f.spaceX + spHW - 4, xRightRaw = f.rowX - rHW + 5
            let seamX = clamp(f.railWidth - 0.5, min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw))
            let elbowTuck = smoothstep(0.05, 0.65, spOffFrac)
            let xLeft = mix(xLeftRaw, seamX, elbowTuck)
            let yElbowS = spOffBot ? min(ys, railBottom - 3) : max(ys, railTop + 3)
            let yElbowMidS = spOffBot ? min(yMidS, railBottom - 3) : max(yMidS, railTop + 3)
            let rowElbowTuck = smoothstep(0.05, 0.65, rowOffFrac)
            let xRight = mix(xRightRaw, seamX, rowElbowTuck)
            let yElbowC = rowOffBot ? min(yc, rowBottom - 3) : max(yc, f.headerHeight + 3)
            let yElbowMidC = rowOffBot ? min(yMidC, rowBottom - 3) : max(yMidC, f.headerHeight + 3)

            let drawSpaceBend = spBodyVis > 0.01 && elbowTuck < 0.99 && rowRoom > 0.01
            let drawRowBend = rowBodyVis > 0.01 && rowElbowTuck < 0.99 && spRoom > 0.01
            let drawVein = (vDist > turn * 1.98 || activeOffFrac > 0.01) && spRoom > 0.01 && rowRoom > 0.01 && abs(yVeinA - yVeinB) > 0.5
            var by0: Float = .infinity, by1: Float = -.infinity
            if drawVein { by0 = min(by0, min(yVeinA, yVeinB)); by1 = max(by1, max(yVeinA, yVeinB)) }
            if drawSpaceBend { by0 = min(by0, min(yElbowS, yElbowMidS)); by1 = max(by1, max(yElbowS, yElbowMidS)) }
            if drawRowBend { by0 = min(by0, min(yElbowC, yElbowMidC)); by1 = max(by1, max(yElbowC, yElbowMidC)) }
            if by0 <= by1 {
                let pad = mix(veinThick, 9.2, gooSoft) * bridgeVis * spRoom * rowRoom + navMargin
                include(by0 - pad, by1 + pad, min(xLeft, seamX) - pad, max(xRight, seamX) + pad)
            }
        }
        let minY: Float = xStart < f.railWidth ? min(railTop, 0) : 0
        let maxY: Float = f.stageHeight
        let lo = max(top, minY), hi = min(bottom, maxY)
        return hi > lo ? (lo, hi) : nil
    }

    /// Reference CPU shade for the unified navigation glow (matches `space_glow.rs::shade_nav`).
    public static func shadeNav(_ f: NavFrame, _ px: Float, _ py: Float, _ pixel: Float) -> SIMD4<Float> {
        let railTop = f.railTop
        let railBottom = f.railBottom > 0 ? min(f.railBottom, f.stageHeight) : f.stageHeight
        let hasFooter = railBottom < f.stageHeight - 1
        let rowBottom = f.rowBottom > 0 ? min(f.rowBottom, f.stageHeight) : f.stageHeight
        let spPres = clamp(f.spacePresence, 0, 1)
        let rowPres = clamp(f.rowPresence, 0, 1)
        let ys = f.spaceY, yc = f.rowY

        // Off-screen progression relative to each element's actual scroll viewport.
        let offTop = max(railTop + f.tileHalf * 0.25 - ys, 0)
        let offBot = max(ys - (railBottom - f.tileHalf * 0.25), 0)
        let spOff = max(offTop, offBot)
        let spOffBot = offBot > offTop
        let spOffFrac = smoothstep(0, f.tileHalf * 2, spOff)
        let spExtra = max(spOff - f.tileHalf * 1.5, 0)
        let spFar = spExtra / (spExtra + 180)
        let spBodyVis = 1 - smoothstep(f.tileHalf * 1.35, f.tileHalf * 2.45, spOff)
        let spGone = 1 - spBodyVis
        let spVanish = (navMargin + 8) * spGone * spGone * spGone

        let railBotMask: Float = hasFooter
            ? (1 - smoothstep(railBottom - mix(8, 16, spOffFrac), railBottom, py))
            : mix(1, 1 - smoothstep(f.stageHeight - 14, f.stageHeight, py), smoothstep(0, 12, offBot))
        let railTopMask = mix(1, smoothstep(railTop, railTop + 14, py), smoothstep(0, 12, offTop))
        let railViewMask = railTopMask * railBotMask

        let rOffTop = max(f.headerHeight + 8 - yc, 0)
        let rOffBot = max(yc - (rowBottom - 8), 0)
        let rowOff = max(rOffTop, rOffBot)
        let rowOffBot = rOffBot > rOffTop
        let rowOffFrac = smoothstep(0, 44, rowOff)
        let rowExtra = max(rowOff - 36, 0)
        let rowFar = rowExtra / (rowExtra + 180)
        let rowBodyVis = 1 - smoothstep(22, 52, rowOff)
        let activeOffFrac = max(spOffFrac, rowOffFrac)
        let farMax = max(spFar * spOffFrac, rowFar * rowOffFrac)
        let rowBelowFoot: Float = hasFooter ? smoothstep(railBottom - 14, railBottom + 4, yc) * (1 - spOffFrac) : 0

        let spHW = mix(6, f.tileHalf + 2.5, spPres)
        let spHH = mix(6, f.tileHalf + 2.5, spPres)
        let spRad = mix(5, f.tileRadius + 2, spPres)
        let rHW = mix(8, f.rowHalfW, rowPres)
        let rHH = mix(8, f.rowHalfH, rowPres)
        let rRad = mix(5, f.rowRadius, rowPres)

        let rowGone = 1 - rowPres * rowBodyVis
        let dRow: Float = rowPres > 0.005
            ? deformedBodySDF(px: px, py: py, cx: f.rowX, baseHW: rHW, baseHH: rHH, upper: f.rowUpper, lower: f.rowLower,
                              round: f.rowRound, lean: f.rowLean, radius: rRad, pinchMax: 6.5 * rowPres)
                // A retracting pill keeps sinking inward until its haze is gone, rather than popping off.
                + (navMargin + 8) * rowGone * rowGone * rowGone
            : 1e5
        var dSpace: Float = 1e5
        var d = dRow
        var dPath: Float = 1e5
        var hasBridgeHere = false
        var spAlong: Float = 0, rowAlong: Float = 0, alongMax: Float = 0
        var tailFade: Float = 1, gooSoftVal: Float = 0
        var seamXForFoot = f.railWidth - 0.5

        if spPres > 0.005 {
            dSpace = deformedBodySDF(px: px, py: py, cx: f.spaceX, baseHW: spHW, baseHH: spHH, upper: f.spaceUpper,
                                     lower: f.spaceLower, round: f.spaceRound, lean: f.spaceLean, radius: spRad, pinchMax: 9 * spPres)
                + spVanish
            d = dSpace
            let pairVis = spPres * rowPres
            if pairVis > 0.005 {
                let bridgeVis = smoothstep(0.15, 0.62, pairVis)
                if bridgeVis > 0.005 && (spBodyVis > 0.005 || rowBodyVis > 0.005) {
                    hasBridgeHere = true
                    let xLeftRaw = f.spaceX + spHW - 4, xRightRaw = f.rowX - rHW + 5
                    let seamX = clamp(f.railWidth - 0.5, min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw))
                    seamXForFoot = seamX
                    let vDist = abs(ys - yc)
                    let dir: Float = yc >= ys ? 1 : -1
                    let gooU = clamp((vDist - 4) / 200, 0, 1)
                    let goo = 1 - gooU
                    let gooSoft = goo * goo
                    gooSoftVal = gooSoft
                    let farTight = smoothstep(60, 230, vDist)
                    let baseTurn = min(vDist * 0.45, mix(14, 5.5, farTight))
                    let turn = mix(baseTurn, min(max(vDist * 0.45, 10), 15), activeOffFrac)
                    let yMidS = ys + dir * turn, yMidC = yc - dir * turn

                    let spEdgeY: Float = spOffBot ? railBottom - 2 : railTop + 2
                    let spTailDir: Float = spOffBot ? 1 : -1
                    let spAvail = max((spEdgeY - yMidC) * spTailDir, 0)
                    let yClampedMidS = spOffBot ? min(yMidS, spEdgeY) : max(yMidS, spEdgeY)
                    let yVeinA = spOffFrac > 0.001 ? mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac) : yMidS
                    let spRoom: Float = spOffFrac > 0.001 ? mix(1, smoothstep(4, 28, spAvail), spOffFrac) : 1

                    let rowEdgeY: Float = rowOffBot ? rowBottom - 2 : f.headerHeight + 2
                    let rowTailDir: Float = rowOffBot ? 1 : -1
                    let rowAvail = max((rowEdgeY - yMidS) * rowTailDir, 0)
                    let yClampedMidC = rowOffBot ? min(yMidC, rowEdgeY) : max(yMidC, rowEdgeY)
                    let yVeinB = rowOffFrac > 0.001 ? mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac) : yMidC
                    let rowRoom: Float = rowOffFrac > 0.001 ? mix(1, smoothstep(4, 28, rowAvail), rowOffFrac) : 1

                    if spOffFrac > 0.001 && rowBodyVis > 0.01 {
                        let span = max(abs(yVeinA - yc), 1)
                        spAlong = clamp((py - yc) * spTailDir / span, 0, 1)
                    }
                    if rowOffFrac > 0.001 && spBodyVis > 0.01 {
                        let span = max(abs(yVeinB - ys), 1)
                        rowAlong = clamp((py - ys) * rowTailDir / span, 0, 1)
                    }
                    alongMax = max(spAlong * spOffFrac, rowAlong * rowOffFrac)

                    let spWStart = mix(0.50, 0.12, spFar)
                    let spW = mix(1, mix(0.92, 0.58, spFar) * pow(max(0, 1 - smoothstep(spWStart, 1, spAlong)), mix(0.85, 1.45, spFar)), spOffFrac)
                    let rowWStart = mix(0.50, 0.12, rowFar)
                    let rowW = mix(1, mix(0.92, 0.58, rowFar) * pow(max(0, 1 - smoothstep(rowWStart, 1, rowAlong)), mix(0.85, 1.45, rowFar)), rowOffFrac)
                    let conduitThick = mix(veinThick, 9.2, gooSoft) * bridgeVis * spW * rowW * spRoom * rowRoom

                    let elbowTuck = smoothstep(0.05, 0.65, spOffFrac)
                    let xLeft = mix(xLeftRaw, seamX, elbowTuck)
                    let yElbowS = spOffBot ? min(ys, railBottom - 3) : max(ys, railTop + 3)
                    let yElbowMidS = spOffBot ? min(yMidS, railBottom - 3) : max(yMidS, railTop + 3)

                    let rowElbowTuck = smoothstep(0.05, 0.65, rowOffFrac)
                    let xRight = mix(xRightRaw, seamX, rowElbowTuck)
                    let yElbowC = rowOffBot ? min(yc, rowBottom - 3) : max(yc, f.headerHeight + 3)
                    let yElbowMidC = rowOffBot ? min(yMidC, rowBottom - 3) : max(yMidC, f.headerHeight + 3)

                    if spBodyVis > 0.01 && elbowTuck < 0.99 && rowRoom > 0.01 {
                        dPath = min(dPath, sdQuadCurve(px, py, xLeft, yElbowS, seamX, yElbowS, seamX, yElbowMidS))
                    }
                    if rowBodyVis > 0.01 && rowElbowTuck < 0.99 && spRoom > 0.01 {
                        dPath = min(dPath, sdQuadCurve(px, py, seamX, yElbowMidC, seamX, yElbowC, xRight, yElbowC))
                    }
                    if (vDist > turn * 1.98 || activeOffFrac > 0.01) && spRoom > 0.01 && rowRoom > 0.01 && abs(yVeinA - yVeinB) > 0.5 {
                        dPath = min(dPath, sdSeg(px, py, seamX, yVeinA, seamX, yVeinB))
                    }
                    let dBridge = dPath - conduitThick
                    let kJoin = mix(mix(7.5, 4.2, farTight), 12.5, gooSoft) * pairVis * spRoom * rowRoom + 0.01
                    let dWithSpace = spBodyVis > 0.005 ? smin(dSpace, dBridge, kJoin) : dBridge
                    d = smin(dRow, dWithSpace, kJoin)

                    let spFade: Float
                    if spOffFrac > 0.001 {
                        let fadeStart = mix(0.62, 0.10, spFar)
                        let tCurve = 1 - smoothstep(fadeStart, 1, spAlong)
                        let featherSpan = mix(18, 52, spFar)
                        let edgeFeather = spOffBot
                            ? (1 - smoothstep(railBottom - featherSpan, railBottom - 1, py))
                            : smoothstep(railTop + 1, railTop + featherSpan, py)
                        let distGain = mix(1, mix(1, 0.58, spFar), smoothstep(0, 0.35, spAlong))
                        spFade = mix(1, pow(max(0, tCurve), mix(0.82, 1.65, spFar)) * distGain, spOffFrac) * edgeFeather * spRoom
                    } else {
                        spFade = 1
                    }
                    let rowFade: Float
                    if rowOffFrac > 0.001 {
                        let fadeStart = mix(0.62, 0.10, rowFar)
                        let tCurve = 1 - smoothstep(fadeStart, 1, rowAlong)
                        let featherSpan = mix(18, 52, rowFar)
                        let edgeFeather = rowOffBot
                            ? (1 - smoothstep(rowBottom - featherSpan, rowBottom - 1, py))
                            : smoothstep(f.headerHeight + 1, f.headerHeight + featherSpan, py)
                        let distGain = mix(1, mix(1, 0.58, rowFar), smoothstep(0, 0.35, rowAlong))
                        rowFade = mix(1, pow(max(0, tCurve), mix(0.82, 1.65, rowFar)) * distGain, rowOffFrac) * edgeFeather * rowRoom
                    } else {
                        rowFade = 1
                    }
                    tailFade = spFade * rowFade
                } else {
                    d = smin(dRow, dSpace, 6 * pairVis + 0.01)
                }
            } else if rowPres > 0.005 {
                d = min(dRow, dSpace)
            }
        }
        if d > navMargin { return .zero }

        let lum = 0.299 * f.sidebar[0] + 0.587 * f.sidebar[1] + 0.114 * f.sidebar[2]
        let isLight: Float = lum > 0.55 ? 1 : 0
        let fill = 1 - smoothstep(-0.5, 0.5, d)
        let t = f.time
        let n = fbm(px * 0.042 + t * 0.14, py * 0.042 - t * 0.1)

        let nearRow = 1 - smoothstep(0.5, 10, dRow)
        let nearSpace = 1 - smoothstep(0.5, 10, dSpace)
        let outsideBodies = 1 - max(nearRow * rowBodyVis, nearSpace * spBodyVis)
        let onPath = 1 - smoothstep(2.5, 11, dPath)
        let veinCore: Float = hasBridgeHere ? onPath * outsideBodies * (1 - gooSoftVal) : 0

        var bridgeMask: Float = 1
        if hasBridgeHere && activeOffFrac > 0.001 && tailFade < 0.999 {
            let onBridge = 1 - smoothstep(4, 24, dPath)
            let nearRowBody = 1 - smoothstep(3, 16, dRow)
            let nearSpaceBody = 1 - smoothstep(3, 16, dSpace)
            let protectBodies = max(
                nearRowBody * rowBodyVis * (1 - rowOffFrac),
                nearSpaceBody * spBodyVis * railViewMask * (1 - spOffFrac)
            )
            bridgeMask = mix(1, tailFade, onBridge * (1 - protectBodies))
        }
        let pairVis = spPres * rowPres
        let cx = mix(f.rowX, (f.spaceX + f.rowX) * 0.5, pairVis * 0.5)
        let cy = mix(f.rowY, (f.spaceY + f.rowY) * 0.5, pairVis * 0.5)
        let angle = atan2((py - cy) * 0.9, (px - cx) * 0.55)
        let m = clamp(0.5 + 0.5 * sin(angle + t * 0.52) + (n - 0.5) * 0.58, 0, 1)
        let a = f.colors[0], b = f.colors[1]
        let c = Rgb(mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m))
        let rimColor: Rgb
        if isLight > 0.5 {
            let cl = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
            rimColor = Rgb(clamp((c[0] - cl) * 1.25 + cl * 0.58, 0, 1),
                           clamp((c[1] - cl) * 1.25 + cl * 0.58, 0, 1),
                           clamp((c[2] - cl) * 1.25 + cl * 0.58, 0, 1))
        } else {
            rimColor = c
        }

        var shadow: Float = 1
        if px < f.railWidth + 12 && spPres > 0.05 {
            let spBy = (f.spaceUpper + f.spaceLower) * 0.5
            let spExtra = max(max(spHH + (f.spaceLower - f.spaceUpper) * 0.5, spHH * 0.85) - spHH, 0)
            let rcx = f.railWidth * 0.5
            for ty in f.tiles where abs(ty - f.spaceY) < 120 {
                let away = max(abs(ty - spBy) - spExtra, 0) / 22
                let other = (1 - exp(-away * away)) * spPres
                let s = sdBox(px - rcx - 1, py - ty - 3, f.tileHalf, f.tileHalf, f.tileRadius)
                shadow = min(shadow, 1 - 0.55 * other * exp(-max(s, 0) / 5))
            }
        }

        let inRail = 1 - smoothstep(f.railWidth - 6, f.railWidth + 8, px)
        let baseT = smoothstep(f.railWidth - 4, f.railWidth + 10, px)
        let baseFill = Rgb(mix(f.sidebar[0], f.pillFill[0], baseT),
                           mix(f.sidebar[1], f.pillFill[1], baseT),
                           mix(f.sidebar[2], f.pillFill[2], baseT))
        let breathe = 0.86 + 0.14 * sin(t * 1.3)
        let leftGlow = exp(-max(px - (f.rowX - f.rowHalfW), 0) / 100)
        let wash = fill * mix(0.122 + 0.045 * n + 0.10 * leftGlow, 0.215 + 0.11 * n, inRail)
            * breathe * mix(1, 0.85, isLight) * shadow
        let dRim = mix(d, max(d, 0), veinCore * 0.92)
        let rim = d < -8.5 ? 0 : exp(-soft(dRim, pixel) / mix(1.2, 1.35, isLight)) * mix(0.94, 1.0, isLight) * breathe * mix(1, shadow, 0.5)
        let haze: Float
        if d >= 0 {
            let nSoft = smoothstep(0.18, 0.82, n)
            let hazeTaper = mix(1, 1 - mix(0.58, 0.80, farMax) * smoothstep(mix(0.10, 0, farMax), 0.9, alongMax), onPath * outsideBodies)
            let hazeReach = mix(15.5, 22.0, nSoft) * hazeTaper
            let hazeWindow = 1 - smoothstep(hazeReach * 0.22, hazeReach, d)
            let hazeEdge = smoothstep(0, 8, px) * (1 - smoothstep(f.totalWidth - 8, f.totalWidth, px))
            haze = exp(-d / (mix(6.5, 8.5, nSoft) * hazeTaper)) * hazeWindow * hazeWindow * mix(0.65, 1.0, nSoft)
                * mix(0.36, 0.30, isLight) * breathe * shadow * hazeEdge
        } else {
            haze = 0
        }

        let turnSign: Float = f.seed < 0.5 ? -1 : 1
        let spin: Float = 2.4 + 2 * fract(f.seed * 7.31)
        let glintAt = f.seed * 2 * Float.pi + turnSign * spin * f.sinceSelect
        let off = atan2(sin(angle - glintAt), cos(angle - glintAt))
        let g = py * 0.08 + px * 0.04 + f.seed * 37 + f.sinceSelect * 0.8
        let gi = g.rounded(.down), gt = g - gi
        let gn = mix(hash(gi, 7), hash(gi + 1, 7), gt * gt * (3 - 2 * gt))
        let gFade = smoothstep(0, 0.13, f.sinceSelect) * (1 - smoothstep(0.3, 0.95, f.sinceSelect))
        let glint = exp(-off * off * 1.6) * (0.35 + 0.65 * smoothstep(0.2, 0.75, gn)) * gFade

        let light = wash + rim + haze + glint * (rim * 0.55 + haze * 0.4)
        let white = glint * rim * mix(0.36, 0.16, isLight)
        let alpha = clamp(fill * mix(0.95, 1, inRail) + light + white, 0, 1)
        let cover = 1 - min(light, 1)
        var railMask: Float = 1
        if railViewMask < 0.999 {
            let onSidebar = smoothstep(f.railWidth - 2, f.railWidth + 2, px)
            let keepRow: Float = rowPres > 0.005 ? (1 - smoothstep(4, navMargin, dRow)) * onSidebar : 0
            let onSeam = 1 - smoothstep(4, 15, abs(px - seamXForFoot))
            let aboveRow = 1 - smoothstep(yc - 2, yc + 12, py)
            let keepDownConduit: Float = hasBridgeHere
                ? onSeam * rowBelowFoot * aboveRow * onSidebar * pairVis
                : 0
            railMask = mix(railViewMask, 1, max(keepRow, keepDownConduit))
        }
        let sidebarMask: Float
        // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
        // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
        if py < f.headerHeight + 4 || py > rowBottom - 4 {
            let dSeam = min(dSpace, dPath)
            let rowDominates = 1 - smoothstep(dSeam - 6, dSeam + 6, dRow)
            let inSidebar = smoothstep(f.railWidth + 2.5, f.railWidth + 7.0, px)
            let inList = smoothstep(f.headerHeight - 1, f.headerHeight + 4, py) * (1 - smoothstep(rowBottom - 4, rowBottom + 1, py))
            sidebarMask = mix(1, inList, mix(1, inSidebar, spPres) * rowDominates)
        } else {
            sidebarMask = 1
        }
        let mask = sidebarMask * bridgeMask * railMask
        if mask < 0.002 { return .zero }
        return SIMD4<Float>(
            min(baseFill[0] * fill * cover + rimColor[0] * light + white, alpha) * mask,
            min(baseFill[1] * fill * cover + rimColor[1] * light + white, alpha) * mask,
            min(baseFill[2] * fill * cover + rimColor[2] * light + white, alpha) * mask,
            alpha * mask
        )
    }

    /// Unified liquid navigation glow Metal shader (matches `space_glow.rs::NavScene`).
    static let navShader = """
    #include <metal_stdlib>
    using namespace metal;

    constant float NAV_STRETCH = 40.0f;
    constant float NAV_WAIST_SPREAD = 16.0f;
    constant float NAV_LEAN_SHIFT = 0.45f;
    constant float NAV_VEIN_THICK = 2.2f;
    constant float NAV_MARGIN = 26.0f;

    struct NavGlow {
        float4 stage;     // rail_width, stage_height, header_height, scale
        float4 tile;      // tile_half, tile_radius, tile_count, left_offset
        float4 space;     // space_x, space_y, space_upper, space_lower
        float4 spaceDef;  // space_round, space_lean, space_presence, rail_top
        float4 row;       // row_x, row_y, row_half_w, row_half_h
        float4 rowDef;    // row_radius, row_upper, row_lower, row_round
        float4 rowMotion; // row_lean, row_presence, since_select, seed
        float4 color0;    // colors[0], time
        float4 color1;    // colors[1], rail_bottom
        float4 sidebar;   // sidebar.rgb, top_offset
        float4 pillFill;  // pill_fill.rgb, total_w
        float4 rowClip;   // row_bottom
    };

    struct NavVertex {
        float4 position [[position]];
    };

    static float nav_smooth_step(float e0, float e1, float x) {
        float t = clamp((x - e0) / (e1 - e0), 0.0f, 1.0f);
        return t * t * (3.0f - 2.0f * t);
    }

    static float nav_soft(float x, float p) { return sqrt(x * x + p * p) - p; }

    static float nav_sd_box(float x, float y, float hw, float hh, float r) {
        float qx = fabs(x) - hw + r;
        float qy = fabs(y) - hh + r;
        float outside = sqrt(max(qx, 0.0f) * max(qx, 0.0f) + max(qy, 0.0f) * max(qy, 0.0f));
        return outside + min(max(qx, qy), 0.0f) - r;
    }

    static float nav_smin(float a, float b, float k) {
        float h = clamp(0.5f + 0.5f * (b - a) / k, 0.0f, 1.0f);
        return mix(b, a, h) - k * h * (1.0f - h);
    }

    static float nav_sd_seg(float2 p, float2 a, float2 b) {
        float2 pa = p - a, ba = b - a;
        float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6f), 0.0f, 1.0f);
        return length(pa - ba * h);
    }

    static float nav_sd_quad(float2 pos, float2 A, float2 B, float2 C) {
        float2 a = B - A;
        float2 b = A - 2.0f * B + C;
        float2 c = a * 2.0f;
        float2 d = A - pos;
        float bb = dot(b, b);
        if (bb < 1e-5f) return nav_sd_seg(pos, A, C);
        float kk = 1.0f / bb;
        float kx = kk * dot(a, b);
        float ky = kk * (2.0f * dot(a, a) + dot(d, b)) / 3.0f;
        float kz = kk * dot(d, a);
        float p = ky - kx * kx;
        float p3 = p * p * p;
        float q = kx * (2.0f * kx * kx - 3.0f * ky) + kz;
        float h = q * q + 4.0f * p3;
        float res;
        if (h >= 0.0f) {
            h = sqrt(h);
            float2 x = (float2(h, -h) - q) * 0.5f;
            float2 uv = sign(x) * pow(fabs(x), float2(1.0f / 3.0f));
            float t = clamp(uv.x + uv.y - kx, 0.0f, 1.0f);
            float2 r = d + (c + b * t) * t;
            res = dot(r, r);
        } else {
            float z = sqrt(-p);
            float v = acos(clamp(q / (p * z * 2.0f), -1.0f, 1.0f)) / 3.0f;
            float m = cos(v);
            float n = sin(v) * 1.732050808f;
            float t0 = clamp((m + m) * z - kx, 0.0f, 1.0f);
            float t1 = clamp((-n - m) * z - kx, 0.0f, 1.0f);
            float2 r0 = d + (c + b * t0) * t0;
            float2 r1 = d + (c + b * t1) * t1;
            res = min(dot(r0, r0), dot(r1, r1));
        }
        return sqrt(res);
    }

    static float nav_hash(float x, float y) {
        float v = sin(x * 127.1f + y * 311.7f) * 43758.547f;
        return v - floor(v);
    }

    static float nav_noise(float x, float y) {
        float ix = floor(x), iy = floor(y);
        float fx = x - ix, fy = y - iy;
        float ux = fx * fx * (3.0f - 2.0f * fx), uy = fy * fy * (3.0f - 2.0f * fy);
        float top = mix(nav_hash(ix, iy), nav_hash(ix + 1.0f, iy), ux);
        float bot = mix(nav_hash(ix, iy + 1.0f), nav_hash(ix + 1.0f, iy + 1.0f), ux);
        return mix(top, bot, uy);
    }

    static float nav_fbm(float x, float y) {
        float v = 0.0f, a = 0.5f;
        for (int i = 0; i < 3; i++) {
            v += a * nav_noise(x, y);
            x = x * 2.03f + 1.7f;
            y = y * 2.03f + 9.2f;
            a *= 0.5f;
        }
        return v;
    }

    static float nav_deformed_body(float px, float py, float cx, float base_hw, float base_hh,
                                   float upper, float lower, float round, float lean, float radius, float pinch_max) {
        float length = lower - upper;
        float half_h = max(base_hh + length * 0.5f, base_hh * 0.85f);
        float by = (upper + lower) * 0.5f;
        float extra_h = max(half_h - base_hh, 0.0f);
        float stretched = nav_smooth_step(6.0f, NAV_STRETCH, length);
        float pinch = pinch_max * stretched * (1.0f - round);
        float tilt = clamp(lean, -1.0f, 1.0f);
        float bulge = 0.7f * max(-length, 0.0f) + min(5.0f * stretched * round + 3.0f * fabs(tilt), 5.0f);
        float dy = py - by;
        float across = dy / max(half_h, 1.0f);
        float peak = NAV_LEAN_SHIFT * tilt;
        float u = (across - peak) / (across > peak ? 1.0f - peak : 1.0f + peak);
        float sp = (dy + 0.3f * tilt * extra_h) / NAV_WAIST_SPREAD;
        float behind = tilt < 0.0f ? across : -across;
        float tap = 5.5f * fabs(tilt) * nav_smooth_step(0.0f, 1.0f, behind);
        return nav_sd_box(px - cx, dy, base_hw, half_h, radius) + pinch * exp(-(sp * sp)) - bulge * max(1.0f - u * u, 0.0f) + tap;
    }

    vertex NavVertex nav_glow_vertex(uint id [[vertex_id]]) {
        float2 p = float2(float((id << 1) & 2u), float(id & 2u));
        NavVertex out;
        out.position = float4(p * 2.0f - 1.0f, 0.0f, 1.0f);
        return out;
    }

    fragment float4 nav_glow_fragment(NavVertex in [[stage_in]], constant NavGlow &f [[buffer(0)]],
                                      constant float *tiles [[buffer(1)]]) {
        float rail_w = f.stage.x, stage_h = f.stage.y, header_h = f.stage.z, scale = f.stage.w;
        float pixel = 1.0f / scale;
        float px = f.tile.w + in.position.x / scale;
        float py = f.sidebar.w + in.position.y / scale;

        float sp_pres = clamp(f.spaceDef.z, 0.0f, 1.0f);
        float row_pres = clamp(f.rowMotion.y, 0.0f, 1.0f);
        float tile_half = f.tile.x, tile_rad = f.tile.y;
        uint tile_count = uint(f.tile.z);

        float sp_x = f.space.x, sp_y = f.space.y, sp_up = f.space.z, sp_lo = f.space.w;
        float row_x = f.row.x, row_y = f.row.y, row_hw_in = f.row.z, row_hh_in = f.row.w;
        float row_rad_in = f.rowDef.x, row_up = f.rowDef.y, row_lo = f.rowDef.z, row_round = f.rowDef.w;

        float rail_top = f.spaceDef.w;
        float rail_bot = f.color1.w > 0.0f ? min(f.color1.w, stage_h) : stage_h;
        float has_footer = rail_bot < stage_h - 1.0f ? 1.0f : 0.0f;
        float row_bot = f.rowClip.x > 0.0f ? min(f.rowClip.x, stage_h) : stage_h;

        // Off-screen progression relative to each element's actual scroll viewport.
        float off_top = max(rail_top + tile_half * 0.25f - sp_y, 0.0f);
        float off_bot = max(sp_y - (rail_bot - tile_half * 0.25f), 0.0f);
        float sp_off = max(off_top, off_bot);
        bool sp_off_bot = off_bot > off_top;
        float sp_off_frac = nav_smooth_step(0.0f, tile_half * 2.0f, sp_off);
        float sp_extra = max(sp_off - tile_half * 1.5f, 0.0f);
        float sp_far = sp_extra / (sp_extra + 180.0f);
        float sp_body_vis = 1.0f - nav_smooth_step(tile_half * 1.35f, tile_half * 2.45f, sp_off);
        float sp_gone = 1.0f - sp_body_vis;
        float sp_vanish = (NAV_MARGIN + 8.0f) * sp_gone * sp_gone * sp_gone;

        float rail_bot_mask = has_footer > 0.5f
            ? (1.0f - nav_smooth_step(rail_bot - mix(8.0f, 16.0f, sp_off_frac), rail_bot, py))
            : mix(1.0f, 1.0f - nav_smooth_step(stage_h - 14.0f, stage_h, py), nav_smooth_step(0.0f, 12.0f, off_bot));
        float rail_top_mask = mix(1.0f, nav_smooth_step(rail_top, rail_top + 14.0f, py), nav_smooth_step(0.0f, 12.0f, off_top));
        float rail_view_mask = rail_top_mask * rail_bot_mask;

        float r_off_top = max(header_h + 8.0f - row_y, 0.0f);
        float r_off_bot = max(row_y - (row_bot - 8.0f), 0.0f);
        float row_off = max(r_off_top, r_off_bot);
        bool row_off_bot = r_off_bot > r_off_top;
        float row_off_frac = nav_smooth_step(0.0f, 44.0f, row_off);
        float row_extra = max(row_off - 36.0f, 0.0f);
        float row_far = row_extra / (row_extra + 180.0f);
        float row_body_vis = 1.0f - nav_smooth_step(22.0f, 52.0f, row_off);
        float active_off_frac = max(sp_off_frac, row_off_frac);
        float far_max = max(sp_far * sp_off_frac, row_far * row_off_frac);
        float row_below_foot = has_footer > 0.5f
            ? nav_smooth_step(rail_bot - 14.0f, rail_bot + 4.0f, row_y) * (1.0f - sp_off_frac)
            : 0.0f;

        float sp_hw = mix(6.0f, tile_half + 2.5f, sp_pres);
        float sp_hh = mix(6.0f, tile_half + 2.5f, sp_pres);
        float sp_rad = mix(5.0f, tile_rad + 2.0f, sp_pres);
        float r_hw = mix(8.0f, row_hw_in, row_pres);
        float r_hh = mix(8.0f, row_hh_in, row_pres);
        float r_rad = mix(5.0f, row_rad_in, row_pres);

        float row_gone = 1.0f - row_pres * row_body_vis;
        float d_row = row_pres > 0.005f
            ? nav_deformed_body(px, py, row_x, r_hw, r_hh, row_up, row_lo, row_round, f.rowMotion.x, r_rad, 6.5f * row_pres)
                + (NAV_MARGIN + 8.0f) * row_gone * row_gone * row_gone
            : 1e5f;
        float d_space = 1e5f;
        float d = d_row;
        float d_path = 1e5f;
        bool has_bridge_here = false;
        float sp_along = 0.0f, row_along = 0.0f, along_max = 0.0f;
        float tail_fade = 1.0f, goo_soft_val = 0.0f;
        float seam_x_foot = rail_w - 0.5f;

        if (sp_pres > 0.005f) {
            d_space = nav_deformed_body(px, py, sp_x, sp_hw, sp_hh, sp_up, sp_lo, f.spaceDef.x, f.spaceDef.y, sp_rad, 9.0f * sp_pres)
                + sp_vanish;
            d = d_space;
            float pair_vis = sp_pres * row_pres;
            if (pair_vis > 0.005f) {
                float bridge_vis = nav_smooth_step(0.15f, 0.62f, pair_vis);
                if (bridge_vis > 0.005f && (sp_body_vis > 0.005f || row_body_vis > 0.005f)) {
                    has_bridge_here = true;
                    float x_left_raw = sp_x + sp_hw - 4.0f;
                    float x_right_raw = row_x - r_hw + 5.0f;
                    float seam_x = clamp(rail_w - 0.5f, min(x_left_raw, x_right_raw), max(x_left_raw, x_right_raw));
                    seam_x_foot = seam_x;
                    float v_dist = fabs(sp_y - row_y);
                    float dir = row_y >= sp_y ? 1.0f : -1.0f;
                    float goo_u = clamp((v_dist - 4.0f) / 200.0f, 0.0f, 1.0f);
                    float goo = 1.0f - goo_u;
                    float goo_soft = goo * goo;
                    goo_soft_val = goo_soft;
                    float far_tight = nav_smooth_step(60.0f, 230.0f, v_dist);
                    float base_turn = min(v_dist * 0.45f, mix(14.0f, 5.5f, far_tight));
                    float turn = mix(base_turn, min(max(v_dist * 0.45f, 10.0f), 15.0f), active_off_frac);
                    float y_mid_s = sp_y + dir * turn;
                    float y_mid_c = row_y - dir * turn;

                    float sp_edge_y = sp_off_bot ? (rail_bot - 2.0f) : (rail_top + 2.0f);
                    float sp_tail_dir = sp_off_bot ? 1.0f : -1.0f;
                    float sp_avail = max((sp_edge_y - y_mid_c) * sp_tail_dir, 0.0f);
                    float y_clamped_mid_s = sp_off_bot ? min(y_mid_s, sp_edge_y) : max(y_mid_s, sp_edge_y);
                    float y_vein_a = sp_off_frac > 0.001f ? mix(y_clamped_mid_s, y_mid_c + sp_tail_dir * sp_avail, sp_off_frac) : y_mid_s;
                    float sp_room = sp_off_frac > 0.001f ? mix(1.0f, nav_smooth_step(4.0f, 28.0f, sp_avail), sp_off_frac) : 1.0f;

                    float row_edge_y = row_off_bot ? (row_bot - 2.0f) : (header_h + 2.0f);
                    float row_tail_dir = row_off_bot ? 1.0f : -1.0f;
                    float row_avail = max((row_edge_y - y_mid_s) * row_tail_dir, 0.0f);
                    float y_clamped_mid_c = row_off_bot ? min(y_mid_c, row_edge_y) : max(y_mid_c, row_edge_y);
                    float y_vein_b = row_off_frac > 0.001f ? mix(y_clamped_mid_c, y_mid_s + row_tail_dir * row_avail, row_off_frac) : y_mid_c;
                    float row_room = row_off_frac > 0.001f ? mix(1.0f, nav_smooth_step(4.0f, 28.0f, row_avail), row_off_frac) : 1.0f;

                    if (sp_off_frac > 0.001f && row_body_vis > 0.01f) {
                        float span = max(fabs(y_vein_a - row_y), 1.0f);
                        sp_along = clamp((py - row_y) * sp_tail_dir / span, 0.0f, 1.0f);
                    }
                    if (row_off_frac > 0.001f && sp_body_vis > 0.01f) {
                        float span = max(fabs(y_vein_b - sp_y), 1.0f);
                        row_along = clamp((py - sp_y) * row_tail_dir / span, 0.0f, 1.0f);
                    }
                    along_max = max(sp_along * sp_off_frac, row_along * row_off_frac);

                    float sp_w_start = mix(0.50f, 0.12f, sp_far);
                    float sp_w = mix(1.0f, mix(0.92f, 0.58f, sp_far) * pow(max(0.0f, 1.0f - nav_smooth_step(sp_w_start, 1.0f, sp_along)), mix(0.85f, 1.45f, sp_far)), sp_off_frac);
                    float row_w_start = mix(0.50f, 0.12f, row_far);
                    float row_w = mix(1.0f, mix(0.92f, 0.58f, row_far) * pow(max(0.0f, 1.0f - nav_smooth_step(row_w_start, 1.0f, row_along)), mix(0.85f, 1.45f, row_far)), row_off_frac);
                    float conduit_thick = mix(NAV_VEIN_THICK, 9.2f, goo_soft) * bridge_vis * sp_w * row_w * sp_room * row_room;

                    float elbow_tuck = nav_smooth_step(0.05f, 0.65f, sp_off_frac);
                    float x_left = mix(x_left_raw, seam_x, elbow_tuck);
                    float y_elbow_s = sp_off_bot ? min(sp_y, rail_bot - 3.0f) : max(sp_y, rail_top + 3.0f);
                    float y_elbow_mid_s = sp_off_bot ? min(y_mid_s, rail_bot - 3.0f) : max(y_mid_s, rail_top + 3.0f);

                    float row_elbow_tuck = nav_smooth_step(0.05f, 0.65f, row_off_frac);
                    float x_right = mix(x_right_raw, seam_x, row_elbow_tuck);
                    float y_elbow_c = row_off_bot ? min(row_y, row_bot - 3.0f) : max(row_y, header_h + 3.0f);
                    float y_elbow_mid_c = row_off_bot ? min(y_mid_c, row_bot - 3.0f) : max(y_mid_c, header_h + 3.0f);

                    float2 p = float2(px, py);
                    if (sp_body_vis > 0.01f && elbow_tuck < 0.99f && row_room > 0.01f) {
                        d_path = min(d_path, nav_sd_quad(p, float2(x_left, y_elbow_s), float2(seam_x, y_elbow_s), float2(seam_x, y_elbow_mid_s)));
                    }
                    if (row_body_vis > 0.01f && row_elbow_tuck < 0.99f && sp_room > 0.01f) {
                        d_path = min(d_path, nav_sd_quad(p, float2(seam_x, y_elbow_mid_c), float2(seam_x, y_elbow_c), float2(x_right, y_elbow_c)));
                    }
                    if ((v_dist > turn * 1.98f || active_off_frac > 0.01f) && sp_room > 0.01f && row_room > 0.01f && fabs(y_vein_a - y_vein_b) > 0.5f) {
                        d_path = min(d_path, nav_sd_seg(p, float2(seam_x, y_vein_a), float2(seam_x, y_vein_b)));
                    }
                    float d_bridge = d_path - conduit_thick;
                    float k_join = mix(mix(7.5f, 4.2f, far_tight), 12.5f, goo_soft) * pair_vis * sp_room * row_room + 0.01f;
                    float d_with_space = sp_body_vis > 0.005f ? nav_smin(d_space, d_bridge, k_join) : d_bridge;
                    d = nav_smin(d_row, d_with_space, k_join);

                    float sp_fade = 1.0f;
                    if (sp_off_frac > 0.001f) {
                        float fade_start = mix(0.62f, 0.10f, sp_far);
                        float t_curve = 1.0f - nav_smooth_step(fade_start, 1.0f, sp_along);
                        float feather_span = mix(18.0f, 52.0f, sp_far);
                        float edge_feather = sp_off_bot
                            ? (1.0f - nav_smooth_step(rail_bot - feather_span, rail_bot - 1.0f, py))
                            : nav_smooth_step(rail_top + 1.0f, rail_top + feather_span, py);
                        float dist_gain = mix(1.0f, mix(1.0f, 0.58f, sp_far), nav_smooth_step(0.0f, 0.35f, sp_along));
                        sp_fade = mix(1.0f, pow(max(0.0f, t_curve), mix(0.82f, 1.65f, sp_far)) * dist_gain, sp_off_frac) * edge_feather * sp_room;
                    }
                    float row_fade = 1.0f;
                    if (row_off_frac > 0.001f) {
                        float fade_start = mix(0.62f, 0.10f, row_far);
                        float t_curve = 1.0f - nav_smooth_step(fade_start, 1.0f, row_along);
                        float feather_span = mix(18.0f, 52.0f, row_far);
                        float edge_feather = row_off_bot
                            ? (1.0f - nav_smooth_step(row_bot - feather_span, row_bot - 1.0f, py))
                            : nav_smooth_step(header_h + 1.0f, header_h + feather_span, py);
                        float dist_gain = mix(1.0f, mix(1.0f, 0.58f, row_far), nav_smooth_step(0.0f, 0.35f, row_along));
                        row_fade = mix(1.0f, pow(max(0.0f, t_curve), mix(0.82f, 1.65f, row_far)) * dist_gain, row_off_frac) * edge_feather * row_room;
                    }
                    tail_fade = sp_fade * row_fade;
                } else {
                    d = nav_smin(d_row, d_space, 6.0f * pair_vis + 0.01f);
                }
            } else if (row_pres > 0.005f) {
                d = min(d_row, d_space);
            }
        }
        if (d > NAV_MARGIN) return float4(0.0f);

        float3 sb = f.sidebar.xyz;
        float lum = 0.299f * sb.x + 0.587f * sb.y + 0.114f * sb.z;
        float is_light = lum > 0.55f ? 1.0f : 0.0f;
        float fill = 1.0f - nav_smooth_step(-0.5f, 0.5f, d);
        float t = f.color0.w;
        float n = nav_fbm(px * 0.042f + t * 0.14f, py * 0.042f - t * 0.1f);

        float near_row = 1.0f - nav_smooth_step(0.5f, 10.0f, d_row);
        float near_space = 1.0f - nav_smooth_step(0.5f, 10.0f, d_space);
        float outside_bodies = 1.0f - max(near_row * row_body_vis, near_space * sp_body_vis);
        float on_path = 1.0f - nav_smooth_step(2.5f, 11.0f, d_path);
        float vein_core = has_bridge_here ? on_path * outside_bodies * (1.0f - goo_soft_val) : 0.0f;

        float bridge_mask = 1.0f;
        if (has_bridge_here && active_off_frac > 0.001f && tail_fade < 0.999f) {
            float on_bridge = 1.0f - nav_smooth_step(4.0f, 24.0f, d_path);
            float near_row_body = 1.0f - nav_smooth_step(3.0f, 16.0f, d_row);
            float near_space_body = 1.0f - nav_smooth_step(3.0f, 16.0f, d_space);
            float protect_bodies = max(
                near_row_body * row_body_vis * (1.0f - row_off_frac),
                near_space_body * sp_body_vis * rail_view_mask * (1.0f - sp_off_frac)
            );
            bridge_mask = mix(1.0f, tail_fade, on_bridge * (1.0f - protect_bodies));
        }
        float pair_vis = sp_pres * row_pres;
        float cx = mix(row_x, (sp_x + row_x) * 0.5f, pair_vis * 0.5f);
        float cy = mix(row_y, (sp_y + row_y) * 0.5f, pair_vis * 0.5f);
        float angle = atan2((py - cy) * 0.9f, (px - cx) * 0.55f);
        float m = clamp(0.5f + 0.5f * sin(angle + t * 0.52f) + (n - 0.5f) * 0.58f, 0.0f, 1.0f);
        float3 c = mix(f.color0.xyz, f.color1.xyz, float3(m));
        float3 rim_color = c;
        if (is_light > 0.5f) {
            float cl = 0.299f * c.x + 0.587f * c.y + 0.114f * c.z;
            rim_color = clamp((c - float3(cl)) * 1.25f + float3(cl * 0.58f), float3(0.0f), float3(1.0f));
        }

        float shadow = 1.0f;
        if (px < rail_w + 12.0f && sp_pres > 0.05f) {
            float sp_by = (sp_up + sp_lo) * 0.5f;
            float sp_extra = max(max(sp_hh + (sp_lo - sp_up) * 0.5f, sp_hh * 0.85f) - sp_hh, 0.0f);
            float rcx = rail_w * 0.5f;
            for (uint i = 0; i < tile_count; i++) {
                float ty = tiles[i];
                float away = max(fabs(ty - sp_by) - sp_extra, 0.0f) / 22.0f;
                float other = (1.0f - exp(-away * away)) * sp_pres;
                float s = nav_sd_box(px - rcx - 1.0f, py - ty - 3.0f, tile_half, tile_half, tile_rad);
                shadow = min(shadow, 1.0f - 0.55f * other * exp(-max(s, 0.0f) / 5.0f));
            }
        }

        float in_rail = 1.0f - nav_smooth_step(rail_w - 6.0f, rail_w + 8.0f, px);
        float base_t = nav_smooth_step(rail_w - 4.0f, rail_w + 10.0f, px);
        float3 base_fill = mix(sb, f.pillFill.xyz, float3(base_t));
        float breathe = 0.86f + 0.14f * sin(t * 1.3f);
        float left_glow = exp(-max(px - (row_x - row_hw_in), 0.0f) / 100.0f);
        float wash = fill * mix(0.122f + 0.045f * n + 0.10f * left_glow, 0.215f + 0.11f * n, in_rail)
            * breathe * mix(1.0f, 0.85f, is_light) * shadow;
        float d_rim = mix(d, max(d, 0.0f), vein_core * 0.92f);
        float rim = d < -8.5f ? 0.0f : exp(-nav_soft(d_rim, pixel) / mix(1.2f, 1.35f, is_light)) * mix(0.94f, 1.0f, is_light) * breathe * mix(1.0f, shadow, 0.5f);
        float haze = 0.0f;
        if (d >= 0.0f) {
            float n_soft = nav_smooth_step(0.18f, 0.82f, n);
            float haze_taper = mix(1.0f, 1.0f - mix(0.58f, 0.80f, far_max) * nav_smooth_step(mix(0.10f, 0.0f, far_max), 0.9f, along_max), on_path * outside_bodies);
            float haze_reach = mix(15.5f, 22.0f, n_soft) * haze_taper;
            float haze_window = 1.0f - nav_smooth_step(haze_reach * 0.22f, haze_reach, d);
            float total_w = f.pillFill.w > 0.0f ? f.pillFill.w : (rail_w + 220.0f);
            float haze_edge = nav_smooth_step(0.0f, 8.0f, px) * (1.0f - nav_smooth_step(total_w - 8.0f, total_w, px));
            haze = exp(-d / (mix(6.5f, 8.5f, n_soft) * haze_taper)) * haze_window * haze_window * mix(0.65f, 1.0f, n_soft)
                * mix(0.36f, 0.30f, is_light) * breathe * shadow * haze_edge;
        }

        float since_select = f.rowMotion.z, seed = f.rowMotion.w;
        float glint_at = seed * 2.0f * M_PI_F + (seed < 0.5f ? -1.0f : 1.0f) * (2.4f + 2.0f * fract(seed * 7.31f)) * since_select;
        float off = atan2(sin(angle - glint_at), cos(angle - glint_at));
        float g = py * 0.08f + px * 0.04f + seed * 37.0f + since_select * 0.8f;
        float gi = floor(g), gt = g - gi;
        float gn = mix(nav_hash(gi, 7.0f), nav_hash(gi + 1.0f, 7.0f), gt * gt * (3.0f - 2.0f * gt));
        float g_fade = nav_smooth_step(0.0f, 0.13f, since_select) * (1.0f - nav_smooth_step(0.3f, 0.95f, since_select));
        float glint = exp(-off * off * 1.6f) * (0.35f + 0.65f * nav_smooth_step(0.2f, 0.75f, gn)) * g_fade;

        float light = wash + rim + haze + glint * (rim * 0.55f + haze * 0.4f);
        float white = glint * rim * mix(0.36f, 0.16f, is_light);
        float alpha = clamp(fill * mix(0.95f, 1.0f, in_rail) + light + white, 0.0f, 1.0f);
        float cover = 1.0f - min(light, 1.0f);
        float rail_mask = 1.0f;
        if (rail_view_mask < 0.999f) {
            float on_sidebar = nav_smooth_step(rail_w - 2.0f, rail_w + 2.0f, px);
            float keep_row = row_pres > 0.005f ? (1.0f - nav_smooth_step(4.0f, NAV_MARGIN, d_row)) * on_sidebar : 0.0f;
            float on_seam = 1.0f - nav_smooth_step(4.0f, 15.0f, fabs(px - seam_x_foot));
            float above_row = 1.0f - nav_smooth_step(row_y - 2.0f, row_y + 12.0f, py);
            float keep_down_conduit = has_bridge_here
                ? on_seam * row_below_foot * above_row * on_sidebar * pair_vis
                : 0.0f;
            rail_mask = mix(rail_view_mask, 1.0f, max(keep_row, keep_down_conduit));
        }
        float sidebar_mask = 1.0f;
        // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
        // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
        if (py < header_h + 4.0f || py > row_bot - 4.0f) {
            float d_seam = min(d_space, d_path);
            float row_dominates = 1.0f - nav_smooth_step(d_seam - 6.0f, d_seam + 6.0f, d_row);
            float in_sidebar = nav_smooth_step(rail_w + 2.5f, rail_w + 7.0f, px);
            float in_list = nav_smooth_step(header_h - 1.0f, header_h + 4.0f, py)
                * (1.0f - nav_smooth_step(row_bot - 4.0f, row_bot + 1.0f, py));
            sidebar_mask = mix(1.0f, in_list, mix(1.0f, in_sidebar, sp_pres) * row_dominates);
        }
        float mask = sidebar_mask * bridge_mask * rail_mask;
        if (mask < 0.002f) return float4(0.0f);
        float3 rgb = min(base_fill * (fill * cover) + rim_color * light + float3(white), float3(alpha));
        return float4(rgb * mask, alpha * mask);
    }
    """
}

/// The Metal device and pipeline for `SpaceGlow.shader` and `SpaceGlow.navShader`,
/// built once, and the thread every glow draws on, so a busy main thread never
/// holds a frame back. Nil where Metal is unavailable or the shader fails to compile.
final class SpaceGlowRenderer: @unchecked Sendable {
    static let shared: SpaceGlowRenderer? = SpaceGlowRenderer()

    let device: MTLDevice
    private let queue: MTLCommandQueue
    private let pipeline: MTLRenderPipelineState
    private let navPipeline: MTLRenderPipelineState
    /// The glow thread's run loop; its display links run here.
    private var runLoop: CFRunLoop!

    private init?() {
        guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { return nil }
        let options = MTLCompileOptions()
        // The noise hashes large sines, which fast math would band.
        options.fastMathEnabled = false
        guard let library = try? device.makeLibrary(source: SpaceGlow.shader, options: options),
              let vertex = library.makeFunction(name: "glow_vertex"),
              let fragment = library.makeFunction(name: "glow_fragment"),
              let navLibrary = try? device.makeLibrary(source: SpaceGlow.navShader, options: options),
              let navVertex = navLibrary.makeFunction(name: "nav_glow_vertex"),
              let navFragment = navLibrary.makeFunction(name: "nav_glow_fragment") else { return nil }
        let descriptor = MTLRenderPipelineDescriptor()
        descriptor.vertexFunction = vertex
        descriptor.fragmentFunction = fragment
        descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
        let navDescriptor = MTLRenderPipelineDescriptor()
        navDescriptor.vertexFunction = navVertex
        navDescriptor.fragmentFunction = navFragment
        navDescriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: descriptor),
              let navPipeline = try? device.makeRenderPipelineState(descriptor: navDescriptor) else { return nil }
        self.device = device; self.queue = queue; self.pipeline = pipeline; self.navPipeline = navPipeline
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
        buffer.commit()
        buffer.waitUntilScheduled()
        if Thread.isMainThread {
            drawable.present()
        } else {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            drawable.present()
            CATransaction.commit()
        }
    }

    /// Encodes one horizontal slice (`left` + `topOffset` in unified stage points)
    /// of the unified navigation glow into `texture` on `buffer`, scissored to `band`.
    private func encodeNav(_ frame: SpaceGlow.NavFrame, band: Range<Int>, scale: Float, left: Float, topOffset: Float,
                           into texture: MTLTexture, buffer: MTLCommandBuffer) {
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = buffer.makeRenderCommandEncoder(descriptor: pass) else { return }
        let rows = band.clamped(to: 0..<texture.height)
        if !rows.isEmpty {
            let (a, b, s, p) = (frame.colors[0], frame.colors[1], frame.sidebar, frame.pillFill)
            let uniforms: [SIMD4<Float>] = [
                SIMD4<Float>(frame.railWidth, frame.stageHeight, frame.headerHeight, scale),
                SIMD4<Float>(frame.tileHalf, frame.tileRadius, Float(min(frame.tiles.count, 256)), left),
                SIMD4<Float>(frame.spaceX, frame.spaceY, frame.spaceUpper, frame.spaceLower),
                SIMD4<Float>(frame.spaceRound, frame.spaceLean, frame.spacePresence, frame.railTop),
                SIMD4<Float>(frame.rowX, frame.rowY, frame.rowHalfW, frame.rowHalfH),
                SIMD4<Float>(frame.rowRadius, frame.rowUpper, frame.rowLower, frame.rowRound),
                SIMD4<Float>(frame.rowLean, frame.rowPresence, frame.sinceSelect, frame.seed),
                SIMD4<Float>(a[0], a[1], a[2], frame.time),
                SIMD4<Float>(b[0], b[1], b[2], frame.railBottom),
                SIMD4<Float>(s[0], s[1], s[2], topOffset),
                SIMD4<Float>(p[0], p[1], p[2], frame.totalWidth),
                SIMD4<Float>(frame.rowBottom, 0, 0, 0),
            ]
            let tiles = frame.tiles.isEmpty ? [Float(0)] : Array(frame.tiles.prefix(256))
            encoder.setScissorRect(MTLScissorRect(x: 0, y: rows.lowerBound, width: texture.width, height: rows.count))
            encoder.setRenderPipelineState(navPipeline)
            uniforms.withUnsafeBytes { encoder.setFragmentBytes($0.baseAddress!, length: $0.count, index: 0) }
            tiles.withUnsafeBytes { encoder.setFragmentBytes($0.baseAddress!, length: $0.count, index: 1) }
            encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        }
        encoder.endEncoding()
    }

    /// Draws the rail slice and optional sidebar slice in one `MTLCommandBuffer`
    /// and presents both in the same Core Animation transaction so the seam and
    /// scrolling UIKit/AppKit views always land on the exact same vsync.
    func drawNavPair(
        _ frame: SpaceGlow.NavFrame,
        scale: Float,
        railBand: Range<Int>,
        railTopOffset: Float,
        railLayer: CAMetalLayer,
        sidebar: (band: Range<Int>, left: Float, topOffset: Float, layer: CAMetalLayer)?
    ) {
        guard frame.colors.count == 2, let buffer = queue.makeCommandBuffer() else { return }
        let railDrawable = railLayer.nextDrawable()
        let sideDrawable = sidebar?.layer.nextDrawable()
        if let railDrawable {
            encodeNav(frame, band: railBand, scale: scale, left: 0, topOffset: railTopOffset, into: railDrawable.texture, buffer: buffer)
        }
        if let sidebar, let sideDrawable {
            encodeNav(frame, band: sidebar.band, scale: scale, left: sidebar.left, topOffset: sidebar.topOffset, into: sideDrawable.texture, buffer: buffer)
        }
        guard railDrawable != nil || sideDrawable != nil else { return }
        buffer.commit()
        buffer.waitUntilScheduled()
        if Thread.isMainThread {
            railDrawable?.present()
            sideDrawable?.present()
        } else {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            railDrawable?.present()
            sideDrawable?.present()
            CATransaction.commit()
        }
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

/// Active channel or DM row geometry in `sidebarView`'s coordinate system (y down).
public struct SpaceGlowRow: Equatable {
    public let key: String
    public let rect: CGRect
    public let radius: CGFloat

    public init(key: String, rect: CGRect, radius: CGFloat = 10) {
        self.key = key; self.rect = rect; self.radius = radius
    }
}

/// One visible DM row's centre and avatar picture, for passing-avatar colour blends.
public struct SpaceGlowDirectItem: Equatable {
    public let center: CGFloat
    public let picture: CaperPicture?

    public init(center: CGFloat, picture: CaperPicture?) {
        self.center = center; self.picture = picture
    }
}

#if os(macOS)
public typealias SpaceGlowBaseView = NSView
public typealias SpaceGlowColor = NSColor
#else
public typealias SpaceGlowBaseView = UIView
public typealias SpaceGlowColor = UIColor
#endif

/// The unified liquid navigation glow behind the rail's tiles and the sidebar's
/// channel/DM rows. Put `self` beneath the tiles in the rail's scrolled content
/// and `sidebarView` (alias `spillView`) beneath the channel/DM lists inside the
/// sidebar, then call `updateNav(...)` whenever spaces, channels, DMs, layout, or
/// scroll change. Legacy `update(...)` remains supported.
@MainActor public final class SpaceGlowView: SpaceGlowBaseView {
    /// Whether the glow can draw; the rail rings the selected tile otherwise.
    public static var available: Bool { SpaceGlowRenderer.shared != nil }

    /// The plate's fill: the channel sidebar's colour, read again when the theme or appearance changes.
    public var sidebarColor: @MainActor () -> SpaceGlowColor = { .black } { didSet { themeChanged() } }
    /// Something covers the rail (iPhone's conversation over Browse): hold still.
    public var covered = false { didSet { if covered != oldValue { refresh() } } }
    /// The sidebar glow backdrop view: place behind channel and DM rows inside
    /// the sidebar when using `updateNav`, or over the sidebar edge for legacy `update`.
    public let spillView = SpaceGlowSpillView()
    public var sidebarView: SpaceGlowSpillView { spillView }
    /// Optional hook invoked when the rail scroll view scrolls in nav mode.
    public var onRailScroll: (@MainActor () -> Void)?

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
    private var directItems: [SpaceGlowDirectItem] = []
    private var activeDirectPicture: CaperPicture?
    private var navMode = false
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
            layer.presentsWithTransaction = true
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
        center.addObserver(self, selector: #selector(motionChanged), name: Notification.Name.NSProcessInfoPowerStateDidChange, object: nil)
        #if os(macOS) || os(iOS)
        center.addObserver(self, selector: #selector(memoryTrimmed), name: BackgroundMemoryTrim.notification, object: nil)
        #endif
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// Legacy rail-only update API (kept for tests and compatibility).
    public func update(railWidth: CGFloat, tileSide: CGFloat, tileRadius: CGFloat, tiles: [SpaceGlowTile], selected: String?) {
        navMode = false
        layoutMetal()
        layoutSpill()
        let geometry = SIMD3<Float>(Float(railWidth), Float(tileSide / 2), Float(tileRadius))
        guard tiles != self.tiles || selected != selectedID || geometry != self.geometry else { return }
        let reselected = selected != selectedID
        let next = selected.flatMap { id in tiles.firstIndex { $0.id == id } }.map { Float(tiles[$0].center) }
        let (now, reduceMotion) = (CACurrentMediaTime(), CaperAccessibility.reduceMotion || ProcessInfo.processInfo.isLowPowerModeEnabled)
        let palettes = tiles.map { SpaceGlowPalette.colors(for: $0.picture) }
        driver.mutate { s in
            s.navMode = false
            if let next {
                if s.targetY == nil || reduceMotion {
                    s.spring = .at(next)
                } else if !reselected, let targetY = s.targetY, s.spring == .at(targetY) {
                    s.spring = .at(next)
                }
                if reselected {
                    s.selectedAt = now
                    s.seed = Float.random(in: 0..<1)
                    if s.targetY != nil && !reduceMotion {
                        s.spring.step(next, 0, seed: s.seed)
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

    /// Unified rail + sidebar navigation glow update. `headerHeight` and `rowBottom`
    /// bound the active row's list, which its glow stays inside. All `tiles` centres,
    /// `activeRow.rect`, `directItems`, `headerHeight`, `rowBottom`, and `stageHeight` are in
    /// unified stage coordinates (y = 0 at `sidebarView`'s top, x = 0 at rail left,
    /// `activeRow.rect.origin.x` relative to `sidebarView`'s left edge).
    public func updateNav(
        railWidth: CGFloat,
        sidebarWidth: CGFloat,
        stageHeight: CGFloat,
        headerHeight: CGFloat,
        rowBottom: CGFloat? = nil,
        tileSide: CGFloat,
        tileRadius: CGFloat,
        tiles: [SpaceGlowTile],
        selectedSpace: String?,
        activeRow: SpaceGlowRow?,
        expectingRow: Bool = false,
        inDirect: Bool,
        activeDirectPicture: CaperPicture?,
        directItems: [SpaceGlowDirectItem] = [],
        railTopOffset: CGFloat = 0,
        sidebarTopOffset: CGFloat = 0,
        railTop: CGFloat = 0,
        railBottom: CGFloat? = nil
    ) {
        navMode = true
        layoutMetal()
        layoutSpill()
        let geometry = SIMD3<Float>(Float(railWidth), Float(tileSide / 2), Float(tileRadius))
        let spacePalettes = tiles.map { SpaceGlowPalette.colors(for: $0.picture) }
        let dmPalettes = directItems.map { SpaceGlowPalette.colors(for: $0.picture) }
        let spaceTargetY: Float? = inDirect ? nil : selectedSpace.flatMap { id in
            tiles.first { $0.id == id }.map { Float($0.center) }
        }
        let targetColors: [SpaceGlow.Rgb] = {
            if inDirect {
                return SpaceGlowPalette.colors(for: activeDirectPicture)
            }
            if let id = selectedSpace, let idx = tiles.firstIndex(where: { $0.id == id }) {
                return spacePalettes[idx]
            }
            return SpaceGlow.defaultColors
        }()
        let rowRect: SIMD4<Float>? = activeRow.map { r in
            SIMD4<Float>(Float(railWidth + r.rect.origin.x), Float(r.rect.origin.y),
                         Float(r.rect.width), Float(r.rect.height))
        }
        let (now, reduceMotion) = (CACurrentMediaTime(), CaperAccessibility.reduceMotion)
        let railW = Float(railWidth)
        let stageH = max(Float(stageHeight), 1)
        let railBot = railBottom.map { Float($0) } ?? stageH

        let nextCenters = tiles.map { Float($0.center) }
        let nextDmCenters = directItems.map { Float($0.center) }
        let nextSidebarWidth = Float(sidebarWidth)
        let nextHeaderHeight = max(Float(headerHeight), 0)
        let nextRowBottom = rowBottom.map { min(Float($0), stageH) } ?? stageH
        let nextRailTop = Float(railTop)
        let nextRailTopOffset = Float(railTopOffset)
        let nextSidebarTopOffset = Float(sidebarTopOffset)
        let nextRowRadius = activeRow.map { Float($0.radius) }

        let (changed, didScroll) = driver.mutate { s -> (Bool, Bool) in
            let hasAny = spaceTargetY != nil || rowRect != nil
            if !hasAny {
                let wasActive = s.navActive || s.navSpaceTargetY != nil || s.navRowRect != nil
                s.navMode = true
                s.geometry = geometry
                s.sidebarWidth = nextSidebarWidth
                s.stageHeight = stageH
                s.headerHeight = nextHeaderHeight
                s.rowBottom = nextRowBottom
                s.railTop = nextRailTop
                s.railBottom = railBot
                s.railTopOffset = nextRailTopOffset
                s.sidebarTopOffset = nextSidebarTopOffset
                s.centers = nextCenters
                s.palettes = spacePalettes
                s.dmCenters = nextDmCenters
                s.dmPalettes = dmPalettes
                s.navTargetColors = targetColors
                s.navActive = false
                s.navSpaceTargetY = nil
                s.navRowRect = nil
                s.navExpectingRow = false
                s.navSelectedSpace = nil
                s.navSelectedRowKey = nil
                s.navInDirect = false
                s.navSpacePres.snap(0)
                s.navRowPres.snap(0)
                if wasActive { s.stale = true }
                return (wasActive, false)
            }

            let first = !s.navActive
            let awaitingRowMeasure = !first && expectingRow && rowRect == nil
            let nextSpace = inDirect ? nil : selectedSpace
            let nextRowKey = awaitingRowMeasure ? s.navSelectedRowKey : activeRow?.key
            let sameInputs = !first
                && s.navMode
                && s.geometry == geometry
                && s.sidebarWidth == nextSidebarWidth
                && s.stageHeight == stageH
                && s.headerHeight == nextHeaderHeight
                && s.rowBottom == nextRowBottom
                && s.railTop == nextRailTop
                && s.railBottom == railBot
                && s.railTopOffset == nextRailTopOffset
                && s.sidebarTopOffset == nextSidebarTopOffset
                && s.centers == nextCenters
                && s.palettes == spacePalettes
                && s.dmCenters == nextDmCenters
                && s.dmPalettes == dmPalettes
                && s.navTargetColors == targetColors
                && s.navSelectedSpace == nextSpace
                && s.navSelectedRowKey == nextRowKey
                && s.navInDirect == inDirect
                && s.navSpaceTargetY == spaceTargetY
                && s.navRowRect == rowRect
                && s.navExpectingRow == expectingRow
                && (nextRowRadius == nil || s.navRowRadius == nextRowRadius)
            if sameInputs {
                return (false, false)
            }

            s.navMode = true
            s.geometry = geometry
            s.sidebarWidth = nextSidebarWidth
            s.stageHeight = stageH
            s.headerHeight = nextHeaderHeight
            s.rowBottom = nextRowBottom
            s.railTop = nextRailTop
            s.railBottom = railBot
            s.railTopOffset = nextRailTopOffset
            s.sidebarTopOffset = nextSidebarTopOffset
            s.centers = nextCenters
            s.palettes = spacePalettes
            s.dmCenters = nextDmCenters
            s.dmPalettes = dmPalettes
            s.navTargetColors = targetColors

            let prevSpace = s.navSelectedSpace
            let prevRowKey = s.navSelectedRowKey
            let prevDirect = s.navInDirect
            let selectionChanged = nextSpace != prevSpace || nextRowKey != prevRowKey || inDirect != prevDirect
            let prevRowRect = s.navRowRect
            let prevSpaceTargetY = s.navSpaceTargetY

            // 1:1 scroll lock when the same item moves without a selection change.
            var scrolled = false
            if !first && !selectionChanged {
                if let prevY = prevSpaceTargetY, let newY = spaceTargetY, newY != prevY {
                    if !s.navMoving && abs(s.navSpaceSpring.y - prevY) < 0.5 {
                        s.navSpaceSpring = .at(newY)
                    } else {
                        s.navSpaceSpring.shift(newY - prevY)
                    }
                    scrolled = true
                }
                if let prevR = prevRowRect, let newR = rowRect {
                    let prevCY = prevR.y + prevR.w * 0.5
                    let newCY = newR.y + newR.w * 0.5
                    if newCY != prevCY {
                        if !s.navMoving && abs(s.navRowSpring.y - prevCY) < 0.5 {
                            s.navRowSpring = .at(newCY)
                        } else {
                            s.navRowSpring.shift(newCY - prevCY)
                        }
                        scrolled = true
                    }
                }
            }

            if selectionChanged {
                if !first && !reduceMotion {
                    s.selectedAt = now
                    s.seed = Float.random(in: 0..<1)
                    s.lastTick = now
                }
                if prevDirect && !inDirect && s.navSpacePres.value < 0.08 && !reduceMotion {
                    s.navSpaceSpring = .at(s.navRowSpring.y)
                    s.navSpaceX.snap(s.navRowX.value - s.navRowHW.value + 12)
                }
                s.navSelectedSpace = nextSpace
                s.navSelectedRowKey = nextRowKey
                s.navInDirect = inDirect
            }

            s.navActive = true
            s.navSpaceTargetY = spaceTargetY
            s.navRowRect = rowRect
            s.navExpectingRow = expectingRow
            if let nextRowRadius { s.navRowRadius = nextRowRadius }

            let samePresence = (prevSpaceTargetY != nil) == (spaceTargetY != nil) && (prevRowRect != nil) == (rowRect != nil)
            let sameRowShape: Bool = {
                switch (prevRowRect, rowRect) {
                case let (a?, b?):
                    return abs(a.x - b.x) < 0.1 && abs(a.z - b.z) < 0.1 && abs(a.w - b.w) < 0.1
                case (nil, nil):
                    return true
                default:
                    return false
                }
            }()
            let scrollOnly = !first && !selectionChanged && !s.navMoving && samePresence && sameRowShape

            if first {
                if rowRect == nil { s.navRowSpring = .at(spaceTargetY ?? 26) }
                s.navExpectingRow = false
                s.snapNavToTarget()
                s.navExpectingRow = expectingRow
            } else if reduceMotion {
                s.snapNavToTarget()
            } else if !scrollOnly {
                s.navMoving = true
            }
            s.stale = true
            return (true, scrolled)
        }
        self.tiles = tiles
        self.directItems = directItems
        self.activeDirectPicture = activeDirectPicture
        self.geometry = geometry
        self.selectedID = inDirect ? nil : selectedSpace
        if changed {
            refresh(syncScroll: didScroll)
        }
    }

    /// The Metal layer covers the rail from its top, in whole 128-point steps
    /// so live resizing seldom reallocates its drawables without over-allocating
    /// hundreds of unused vertical points; the rail's scroll view clips what
    /// lies past it. It only moves when the rail does.
    private func layoutMetal() {
        let scale = displayScale
        let height = max(128, (bounds.height / 128).rounded(.up) * 128)
        let frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
        guard metal.frame != frame || metal.contentsScale != scale else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        metal.frame = frame
        metal.contentsScale = scale
        CATransaction.commit()
        let size = CGSize(width: (frame.width * scale).rounded(.up), height: (height * scale).rounded(.up))
        driver.mutate { $0.size = size; $0.scale = Float(scale); $0.stale = true }
        // At rest no frame follows on its own.
        refresh()
    }

    /// Lines the sidebar/spill Metal layer up with its host view.
    func layoutSpill() {
        let spills = spillView.superview != nil && window != nil
        var frame = CGRect.zero
        if spills {
            if navMode {
                let h = max(128, (spillView.bounds.height / 128).rounded(.up) * 128)
                frame = CGRect(x: 0, y: 0, width: spillView.bounds.width, height: h)
            } else {
                let origin = convert(CGPoint.zero, to: spillView)
                frame = CGRect(x: 0, y: origin.y, width: CGFloat(SpaceGlow.spill), height: metal.frame.height)
            }
        }
        let scale = displayScale
        if spill.frame != frame || spill.contentsScale != scale {
            CATransaction.begin(); CATransaction.setDisableActions(true)
            spill.frame = frame
            spill.contentsScale = scale
            CATransaction.commit()
        }
        let size = CGSize(width: (frame.width * scale).rounded(.up), height: (frame.height * scale).rounded(.up))
        let becameStale = driver.mutate { s -> Bool in
            guard s.spills != spills || s.spillSize != size else { return false }
            s.spills = spills; s.spillSize = size; s.stale = true
            return true
        }
        if becameStale { refresh() }
    }

    /// The rail scrolled: update the sidebar slice or legacy spill offset.
    private func observeScroll() {
        #if os(macOS)
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        scrollObserver = nil
        guard let clip = enclosingScrollView?.contentView else { return }
        clip.postsBoundsChangedNotifications = true
        scrollObserver = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: .main) {
            [weak self] _ in MainActor.assumeIsolated {
                guard let self else { return }
                if self.navMode { self.onRailScroll?() } else { self.layoutSpill() }
            }
        }
        #else
        scrollObserver = (superview as? UIScrollView)?.observe(\.contentOffset) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if self.navMode { self.onRailScroll?() } else { self.layoutSpill() }
            }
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
    /// still frame when holding still after a change. When `syncScroll` is true,
    /// renders synchronously inside the main thread's active Core Animation
    /// transaction so scrolling lists never outrun the Metal glow.
    private func refresh(syncScroll: Bool = false) {
        let showing = driver.mutate { $0.navMode ? $0.navActive : $0.targetY != nil } && Self.available
        metal.isHidden = !showing
        spill.isHidden = !showing
        let visible = showing && onScreen
        let reduceMotion = CaperAccessibility.reduceMotion || ProcessInfo.processInfo.isLowPowerModeEnabled
        let animates = visible && active && !covered && !reduceMotion
        let now = CACurrentMediaTime()
        let still = driver.mutate { s -> Bool in
            s.visible = visible
            s.reduceMotion = reduceMotion
            if !animates {
                if s.navMode {
                    if s.navMoving {
                        s.snapNavToTarget()
                        s.stale = true
                    }
                } else if let targetY = s.targetY, s.spring != .at(targetY) {
                    s.spring = .at(targetY); s.stale = true
                }
                if now - s.selectedAt < 1.1 { s.selectedAt = 0; s.stale = true }
                return visible && s.stale
            }
            return visible && s.stale
        }
        var drewSync = false
        if syncScroll && visible {
            drewSync = driver.drawNow()
            if drewSync { driver.scheduleReleaseAfterSyncDraw() }
        }
        if animates {
            if link == nil { startLink(resetClock: true) }
            else { driver.resume() }
            // A change at rest (scroll, layout, theme) shows without the link.
            if still && !drewSync { driver.drawStill() }
        } else {
            if link != nil { link = nil; driver.stop() }
            if still && !drewSync { driver.drawStill() }
        }
        if !visible {
            // Never set `CAMetalLayer.contents = nil`: Core Animation owns the
            // layer's backing CAImageQueue, and clearing `contents` detaches it
            // so subsequent `drawable.present()` frames never appear on screen.
            // Shrinking `drawableSize` via `releaseNow()` frees the spare
            // drawables safely.
            driver.releaseNow()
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
    #if os(macOS) || os(iOS)
    @objc private func memoryTrimmed() {
        driver.releaseNow()
    }
    #endif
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
        layoutSpill()
        refresh()
    }
    @objc private func paletteLoaded() {
        let tileIDs = tiles.map(\.id)
        let palettes = tiles.map { SpaceGlowPalette.colors(for: $0.picture) }
        let dmPalettes = directItems.map { SpaceGlowPalette.colors(for: $0.picture) }
        let activeDM = SpaceGlowPalette.colors(for: activeDirectPicture)
        driver.mutate { s in
            s.palettes = palettes
            s.dmPalettes = dmPalettes
            if s.navMode {
                if s.navInDirect {
                    s.navTargetColors = activeDM
                } else if let id = s.navSelectedSpace, let idx = tileIDs.firstIndex(of: id) {
                    s.navTargetColors = palettes[idx]
                }
                if s.reduceMotion { s.snapNavToTarget() } else { s.navMoving = true }
            }
            s.stale = true
        }
        refresh()
    }
    @objc private func motionChanged() {
        let reduceMotion = CaperAccessibility.reduceMotion || ProcessInfo.processInfo.isLowPowerModeEnabled
        driver.mutate { s in
            if reduceMotion {
                if s.navMode { s.snapNavToTarget() }
                else if let targetY = s.targetY { s.spring = .at(targetY) }
            }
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
    public override func layout() { super.layout(); layoutMetal() }
    public override func viewDidHide() { super.viewDidHide(); refresh() }
    public override func viewDidUnhide() { super.viewDidUnhide(); driver.mutate { $0.stale = true }; refresh() }
    public override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); themeChanged() }
    public override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); themeChanged() }
    #else
    public override func layoutSubviews() {
        super.layoutSubviews()
        layoutMetal()
    }
    public override func didMoveToWindow() {
        super.didMoveToWindow()
        movedToWindow()
    }
    #endif
}

/// What `SpaceGlowView` publishes for its glow thread to draw. The view writes
/// it under the driver's lock; the glow thread steps the plate and the clock.
struct SpaceGlowState {
    var navMode = false
    var geometry = SIMD3<Float>(60, 20, 13)
    var sidebarWidth: Float = 220
    var stageHeight: Float = 600
    var headerHeight: Float = 50
    var rowBottom: Float = 600
    var railTop: Float = 0
    var railBottom: Float = 600
    var railTopOffset: Float = 0
    var sidebarTopOffset: Float = 0
    /// Every tile's centre and colours, top to bottom.
    var centers: [Float] = []
    var palettes: [[SpaceGlow.Rgb]] = []
    /// Visible DM rows' centres and avatar palettes.
    var dmCenters: [Float] = []
    var dmPalettes: [[SpaceGlow.Rgb]] = []
    /// Legacy selected tile's centre; nil draws nothing.
    var targetY: Float?
    var spring = SpaceGlow.Spring.at(0)
    /// Unified nav glow state.
    var navActive = false
    var navSelectedSpace: String?
    var navSelectedRowKey: String?
    var navInDirect = false
    var navSpaceTargetY: Float?
    var navRowRect: SIMD4<Float>?
    var navExpectingRow = false
    var navRowRadius: Float = 10
    var navSpaceSpring = SpaceGlow.Spring.at(26)
    var navSpaceX = SpaceGlow.Follow.at(30)
    var navSpacePres = SpaceGlow.Follow.at(0)
    var navRowSpring = SpaceGlow.Spring.at(90)
    var navRowX = SpaceGlow.Follow.at(170)
    var navRowHW = SpaceGlow.Follow.at(98)
    var navRowHH = SpaceGlow.Follow.at(16)
    var navRowPres = SpaceGlow.Follow.at(0)
    var navTargetColors: [SpaceGlow.Rgb] = SpaceGlow.defaultColors
    var navColA = (
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[0].x),
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[0].y),
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[0].z)
    )
    var navColB = (
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[1].x),
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[1].y),
        SpaceGlow.Follow.at(SpaceGlow.defaultColors[1].z)
    )
    var navMoving = false

    var selectedAt: CFTimeInterval = 0
    /// The arrival glint's seed, drawn at each selection change.
    var seed: Float = 0.4
    var time: Float = 0
    /// When the last frame showed; nil restarts the clock.
    var lastTick: CFTimeInterval?
    var sidebar = SpaceGlow.Rgb(13, 14, 17) / 255
    /// The Metal layer's drawable size, `scale` pixels per point.
    var size = CGSize.zero
    /// Whether the sidebar/spill layer is placed, and its drawable size.
    var spills = false
    var spillSize = CGSize.zero
    var scale: Float = 2
    /// On screen with a selection: frames may draw.
    var visible = false
    var reduceMotion = false
    /// Something changed since the last frame drawn.
    var stale = true

    func isFast(now: CFTimeInterval) -> Bool {
        if navMode {
            return navMoving || now - selectedAt < 1.15
        }
        return (targetY.map { spring != .at($0) } ?? false) || now - selectedAt < 1.1
    }

    mutating func snapNavToTarget() {
        let railW = geometry.x
        let awaitingRowMeasure = navActive && navExpectingRow && navRowRect == nil
        let spPres: Float = (!navInDirect && navSpaceTargetY != nil) ? 1 : 0
        let rowPres: Float = navRowRect != nil ? 1 : (awaitingRowMeasure && navRowPres.to > 0.5 ? 1 : 0)
        let rCX = navRowRect.map { $0.x + $0.z * 0.5 } ?? (awaitingRowMeasure ? navRowX.to : railW + 8)
        let rCY = navRowRect.map { $0.y + $0.w * 0.5 } ?? navRowSpring.y
        let rHW = navRowRect.map { $0.z * 0.5 } ?? (awaitingRowMeasure ? navRowHW.to : 10)
        let rHH = navRowRect.map { $0.w * 0.5 } ?? (awaitingRowMeasure ? navRowHH.to : 14)
        let spY = navSpaceTargetY ?? rCY
        navSpaceSpring = .at(spY)
        navSpaceX.snap(spPres > 0.5 ? railW * 0.5 : (rCX - rHW + 14))
        navSpacePres.snap(spPres)
        navRowSpring = .at(rCY)
        navRowX.snap(rowPres > 0.5 ? rCX : railW + 8)
        navRowHW.snap(rowPres > 0.5 ? rHW : 10)
        navRowHH.snap(rowPres > 0.5 ? rHH : 14)
        navRowPres.snap(rowPres)
        navColA.0.snap(navTargetColors[0].x); navColA.1.snap(navTargetColors[0].y); navColA.2.snap(navTargetColors[0].z)
        navColB.0.snap(navTargetColors[1].x); navColB.1.snap(navTargetColors[1].y); navColB.2.snap(navTargetColors[1].z)
        navMoving = false
    }

    mutating func stepNav(dt: Float) {
        let railW = geometry.x

        let rowRect = navRowRect.map { ($0.x + $0.z * 0.5, $0.y + $0.w * 0.5, $0.z * 0.5, $0.w * 0.5) }
        let awaitingRowMeasure = navActive && navExpectingRow && rowRect == nil
        let targetSpPres: Float = (!navInDirect && navSpaceTargetY != nil) ? 1 : 0
        let targetSpX: Float = targetSpPres > 0.5 ? railW * 0.5 : (rowRect.map { $0.0 - $0.2 + 14 } ?? railW * 0.5)
        let targetSpY: Float = navSpaceTargetY ?? rowRect?.1 ?? 26
        let targetRowPres: Float = rowRect != nil ? 1 : (awaitingRowMeasure && navRowPres.to > 0.5 ? 1 : 0)
        let (targetRowX, targetRowY, targetRowHW, targetRowHH): (Float, Float, Float, Float)
        if let (cx, cy, hw, hh) = rowRect {
            (targetRowX, targetRowY, targetRowHW, targetRowHH) = (cx, cy, hw, hh)
        } else if awaitingRowMeasure {
            // Hold the existing row target while a newly selected row awaits its first
            // layout measurement so switching spaces never shrinks and re-blooms the pill.
            (targetRowX, targetRowY, targetRowHW, targetRowHH) = (navRowX.to, navRowSpring.y, navRowHW.to, navRowHH.to)
        } else {
            // Hold the current row y if no row is active so the pill never
            // flies across the sidebar toward the space tile.
            (targetRowX, targetRowY, targetRowHW, targetRowHH) = (railW + 8, navRowSpring.y, 10, 14)
        }

        // Seed once: below the 0.05 seed only, or a 120 Hz frame never grows past the bar.
        if targetRowPres > 0.5 && navRowPres.value < 0.05 && !navInDirect, let (_, cy, _, hh) = rowRect {
            navRowSpring = .at(cy)
            navRowX.snap(railW + 12)
            navRowHW.snap(14)
            navRowHH.snap(hh * 0.85)
            navRowPres.snap(0.05)
        }

        var moving = false
        moving = navSpaceSpring.step(targetSpY, dt, seed: seed) || moving
        moving = navSpaceX.step(targetSpX, dt, omega: 16, zeta: 0.74) || moving
        moving = navSpacePres.step(targetSpPres, dt, omega: 13, zeta: 0.78) || moving
        moving = navRowSpring.step(targetRowY, dt, seed: seed + 0.37) || moving
        moving = navRowX.step(targetRowX, dt, omega: 18, zeta: 0.78) || moving
        moving = navRowHW.step(targetRowHW, dt, omega: 18, zeta: 0.78) || moving
        moving = navRowHH.step(targetRowHH, dt, omega: 18, zeta: 0.78) || moving
        moving = navRowPres.step(targetRowPres, dt, omega: 15, zeta: 0.80) || moving

        let cols: [SpaceGlow.Rgb]
        if navInDirect && navSpacePres.value < 0.08 && abs(navRowSpring.velocity) > 10 && !dmCenters.isEmpty {
            cols = SpaceGlow.colorsAt(dmCenters, dmPalettes, navRowSpring.y)
        } else if !navInDirect && abs(navSpaceSpring.velocity) > 10 && !centers.isEmpty {
            cols = SpaceGlow.colorsAt(centers, palettes, navSpaceSpring.y)
        } else {
            cols = navTargetColors
        }
        moving = navColA.0.step(cols[0].x, dt, omega: 11, zeta: 0.90) || moving
        moving = navColA.1.step(cols[0].y, dt, omega: 11, zeta: 0.90) || moving
        moving = navColA.2.step(cols[0].z, dt, omega: 11, zeta: 0.90) || moving
        moving = navColB.0.step(cols[1].x, dt, omega: 11, zeta: 0.90) || moving
        moving = navColB.1.step(cols[1].y, dt, omega: 11, zeta: 0.90) || moving
        moving = navColB.2.step(cols[1].z, dt, omega: 11, zeta: 0.90) || moving
        navMoving = moving
    }
}

/// Draws one `SpaceGlowView` on `SpaceGlowRenderer`'s thread. `state` is shared
/// under `lock`; `link` belongs to the glow thread.
private final class SpaceGlowDriver: @unchecked Sendable {
    private let lock = NSLock()
    /// Serializes Metal drawable acquisition and presentation between synchronous
    /// main-thread scroll commits and background glow-thread ticks.
    private let drawLock = NSLock()
    private var state = SpaceGlowState()
    private let layer: CAMetalLayer
    private let spill: CAMetalLayer
    private var link: CADisplayLink?
    /// Frees the layers' drawables once the glow has rested for a moment.
    private var releaseTimer: Timer?
    /// Coalesces rapid scroll-driven still draws so the glow thread renders the freshest state once.
    private var stillQueued = false

    init(layer: CAMetalLayer, spill: CAMetalLayer) { self.layer = layer; self.spill = spill }

    @discardableResult
    func mutate<T>(_ body: (inout SpaceGlowState) -> T) -> T {
        lock.lock(); defer { lock.unlock() }
        return body(&state)
    }

    /// Runs `link` on the glow thread, in place of any link before it; paused
    /// when the glow is at rest.
    func start(_ link: CADisplayLink, resetClock: Bool = true) {
        SpaceGlowRenderer.shared?.perform { [self] in
            self.link?.invalidate()
            self.link = link
            link.isPaused = !mutate({ $0.isFast(now: CACurrentMediaTime()) })
            if resetClock { mutate { $0.lastTick = nil } }
            link.add(to: .current, forMode: .default)
        }
    }

    func stop() {
        SpaceGlowRenderer.shared?.perform { [self] in
            link?.invalidate(); link = nil
            mutate { $0.lastTick = nil }
            scheduleRelease()
        }
    }

    /// Unpauses the display link at once when the glow starts moving; at rest
    /// it stays paused.
    func resume() {
        SpaceGlowRenderer.shared?.perform { [self] in
            guard let link, link.isPaused, mutate({ $0.isFast(now: CACurrentMediaTime()) }) else { return }
            mutate { $0.lastTick = nil }
            link.isPaused = false
        }
    }

    /// Draws immediately on the calling thread inside the current Core Animation
    /// transaction (non-blocking if the glow thread is mid-frame).
    @discardableResult
    func drawNow() -> Bool {
        draw(CACurrentMediaTime(), advance: false, tryLock: true)
    }

    func scheduleReleaseAfterSyncDraw() {
        SpaceGlowRenderer.shared?.perform { [self] in
            scheduleRelease()
        }
    }

    func releaseNow() {
        SpaceGlowRenderer.shared?.perform { [self] in
            releaseTimer?.invalidate()
            releaseDrawables()
        }
    }

    func drawStill() {
        let shouldQueue: Bool = {
            lock.lock(); defer { lock.unlock() }
            if stillQueued { return false }
            stillQueued = true
            return true
        }()
        guard shouldQueue else { return }
        SpaceGlowRenderer.shared?.perform { [self] in
            lock.lock()
            stillQueued = false
            lock.unlock()
            _ = draw(CACurrentMediaTime(), advance: false)
            scheduleRelease()
        }
    }

    /// One display frame on the glow thread. `now` is when it will show (the
    /// link's target timestamp): stepping by it keeps the motion even.
    func tick(_ now: CFTimeInterval) {
        // A rate change can fire the link twice for one display frame; draw it once.
        guard mutate({ $0.lastTick != now }) else { return }
        _ = draw(now, advance: true)
        pace(now)
    }

    /// The link runs at the display's rate while the liquid glides or the rim
    /// glints. At rest it pauses on the last frame, as the glow does on every
    /// client, until a change starts it again (`resume`) or `refresh` draws a
    /// still.
    private func pace(_ now: CFTimeInterval) {
        guard let link, !link.isPaused, !mutate({ $0.isFast(now: now) }) else { return }
        link.isPaused = true
        scheduleRelease()
    }

    /// A resting glow shows its last frame and draws nothing, so the layers'
    /// spare drawables (two of each layer's three, each the layer's full
    /// size) are only held memory. A second after the last frame, long enough
    /// for it to be on screen, the layers shrink to one pixel, which frees
    /// them; the frame on screen stays, and `draw` restores the size before
    /// the next one.
    private func scheduleRelease() {
        releaseTimer?.invalidate()
        let timer = Timer(timeInterval: 1, repeats: false) { [weak self] _ in self?.releaseDrawables() }
        RunLoop.current.add(timer, forMode: .default)
        releaseTimer = timer
    }

    private func releaseDrawables() {
        releaseTimer = nil
        // Frames are running again: the pause that follows them schedules the next release.
        guard link?.isPaused ?? true else { return }
        guard drawLock.try() else { return }
        defer { drawLock.unlock() }
        let resting = CGSize(width: 1, height: 1)
        for metal in [layer, spill] where metal.drawableSize != resting { metal.drawableSize = resting }
    }

    @discardableResult
    private func draw(_ now: CFTimeInterval, advance: Bool, tryLock: Bool = false) -> Bool {
        if tryLock {
            guard drawLock.try() else { return false }
        } else {
            drawLock.lock()
        }
        defer { drawLock.unlock() }
        let state = mutate { s -> SpaceGlowState? in
            if advance {
                var dt = Float(min(0.1, max(0, now - (s.lastTick ?? now))))
                if dt == 0 && (s.navMode ? s.navMoving : (s.targetY.map { s.spring != .at($0) } ?? false)) {
                    dt = 1.0 / 120.0
                }
                s.lastTick = now
                s.time = (s.time + dt).truncatingRemainder(dividingBy: 3600)
                if s.navMode {
                    if s.navMoving { s.stepNav(dt: dt) }
                } else if let targetY = s.targetY, s.spring != .at(targetY) {
                    s.spring.step(targetY, dt, seed: s.seed)
                }
            }
            guard s.visible, (s.navMode ? s.navActive : s.targetY != nil), s.size.width > 0 else { return nil }
            s.stale = false
            return s
        }
        guard let s = state, let renderer = SpaceGlowRenderer.shared else { return true }
        if layer.drawableSize != s.size { layer.drawableSize = s.size }

        if s.navMode {
            let sb = s.sidebar
            let lum = 0.299 * sb.x + 0.587 * sb.y + 0.114 * sb.z
            let pillFill = lum > 0.55
                ? SpaceGlow.Rgb(1, 1, 1)
                : SpaceGlow.Rgb(min(sb.x + 0.032, 1), min(sb.y + 0.035, 1), min(sb.z + 0.050, 1))
            let spY = s.navSpaceSpring.y
            let frame = SpaceGlow.NavFrame(
                railWidth: s.geometry.x,
                totalWidth: s.geometry.x + max(s.sidebarWidth, 1),
                stageHeight: s.stageHeight,
                headerHeight: s.headerHeight,
                rowBottom: s.rowBottom,
                railTop: s.railTop,
                railBottom: s.railBottom,
                tileHalf: s.geometry.y,
                tileRadius: s.geometry.z,
                tiles: s.centers.filter { abs($0 - spY) < 120 },
                spaceX: s.navSpaceX.value,
                spaceY: spY,
                spaceUpper: s.navSpaceSpring.upper,
                spaceLower: s.navSpaceSpring.lower,
                spaceRound: s.navSpaceSpring.round,
                spaceLean: s.navSpaceSpring.lean,
                spacePresence: s.navSpacePres.value,
                rowX: s.navRowX.value,
                rowY: s.navRowSpring.y,
                rowHalfW: s.navRowHW.value,
                rowHalfH: s.navRowHH.value,
                rowRadius: s.navRowRadius,
                rowUpper: s.navRowSpring.upper,
                rowLower: s.navRowSpring.lower,
                rowRound: s.navRowSpring.round,
                rowLean: s.navRowSpring.lean,
                rowPresence: s.navRowPres.value,
                sinceSelect: s.reduceMotion ? 5 : min(Float(now - s.selectedAt), 5),
                seed: s.seed,
                time: s.reduceMotion ? 2 : s.time,
                colors: [
                    SpaceGlow.Rgb(s.navColA.0.value, s.navColA.1.value, s.navColA.2.value),
                    SpaceGlow.Rgb(s.navColB.0.value, s.navColB.1.value, s.navColB.2.value),
                ],
                sidebar: sb,
                pillFill: pillFill
            )
            // Rail slice (`0..<railWidth`) in `layer`'s local pixel coordinates.
            let railBand: Range<Int>
            if let (bTop, bBot) = SpaceGlow.navBand(frame, xStart: 0, xEnd: s.geometry.x) {
                let top = Int(((bTop - s.railTopOffset) * s.scale).rounded(.down))
                let bot = Int(((bBot - s.railTopOffset) * s.scale).rounded(.up))
                railBand = top..<max(top, bot)
            } else {
                railBand = 0..<0
            }

            // Sidebar slice (`railWidth..<railWidth + sidebarWidth`) in `spill`'s local pixel coordinates.
            var sidebarSlice: (band: Range<Int>, left: Float, topOffset: Float, layer: CAMetalLayer)?
            if s.spills && s.spillSize.width > 0 {
                if spill.drawableSize != s.spillSize { spill.drawableSize = s.spillSize }
                let sideBand: Range<Int>
                if let (bTop, bBot) = SpaceGlow.navBand(frame, xStart: s.geometry.x, xEnd: s.geometry.x + s.sidebarWidth) {
                    let top = Int(((bTop - s.sidebarTopOffset) * s.scale).rounded(.down))
                    let bot = Int(((bBot - s.sidebarTopOffset) * s.scale).rounded(.up))
                    sideBand = top..<max(top, bot)
                } else {
                    sideBand = 0..<0
                }
                sidebarSlice = (band: sideBand, left: s.geometry.x, topOffset: s.sidebarTopOffset, layer: spill)
            }
            renderer.drawNavPair(
                frame,
                scale: s.scale,
                railBand: railBand,
                railTopOffset: s.railTopOffset,
                railLayer: layer,
                sidebar: sidebarSlice
            )
            return true
        }

        let y = s.spring.y
        let frame = SpaceGlow.Frame(
            railWidth: s.geometry.x, tileHalf: s.geometry.y, tileRadius: s.geometry.z,
            tiles: s.centers.filter { abs($0 - y) < SpaceGlow.reach + 60 },
            y: y, velocity: s.spring.velocity, upper: s.spring.upper, lower: s.spring.lower,
            sinceSelect: s.reduceMotion ? 5 : min(Float(now - s.selectedAt), 5),
            time: s.time, colors: SpaceGlow.colorsAt(s.centers, s.palettes, y), sidebar: s.sidebar,
            round: s.spring.round, lean: s.spring.lean, seed: s.seed)
        let (bandTop, bandBottom) = SpaceGlow.band(frame)
        let top = Int((bandTop * s.scale).rounded(.down))
        let rows = Int(((bandBottom - bandTop) * s.scale).rounded(.up))
        renderer.draw(frame, band: top..<top + rows, scale: s.scale, into: layer)
        if s.spills && s.spillSize.width > 0 {
            if spill.drawableSize != s.spillSize { spill.drawableSize = s.spillSize }
            renderer.draw(frame, band: top..<top + rows, scale: s.scale, left: s.geometry.x, into: spill)
        }
        return true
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
