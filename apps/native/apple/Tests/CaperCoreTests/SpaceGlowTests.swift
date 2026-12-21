import XCTest
#if os(macOS)
import AppKit
import QuartzCore
#endif
@testable import CaperCore

/// The Rust reference's tests (apps/native/client/src/space_glow.rs), against the Swift port.
final class SpaceGlowTests: XCTestCase {
    private let sidebar = SpaceGlow.Rgb(13, 14, 17) / 255

    private func frame(_ tiles: [Float], _ y: Float, _ velocity: Float) -> SpaceGlow.Frame {
        SpaceGlow.Frame(railWidth: 60, tileHalf: 20, tileRadius: 13, tiles: tiles, y: y, velocity: velocity,
                        upper: y, lower: y,
                        sinceSelect: 5, time: 1, colors: [SpaceGlow.Rgb(0.2, 0.3, 1), SpaceGlow.Rgb(1, 0.2, 0.3)], sidebar: sidebar)
    }

    func testThePlateFillsAroundTheSelectedTileAndNowhereElse() {
        let tiles: [Float] = [34, 84, 134, 184]
        let f = frame(tiles, 134, 0)
        // Beside the tile, between it and the sidebar: opaque sidebar colour.
        XCTAssertEqual(SpaceGlow.shade(f, tiles, 55, 134, 0.5)[3], 1)
        // Two tiles up, in the rail's middle: nothing drawn.
        XCTAssertLessThan(SpaceGlow.shade(f, tiles, 30, 34, 0.5)[3], 0.01)
        // The rim just left of the tile glows in the icon's colours.
        let rim = SpaceGlow.shade(f, tiles, 6, 134, 0.5)
        XCTAssertTrue(rim[3] > 0.3 && rim[2] > rim[1], "\(rim)")
    }

    func testEachArrivalGlintsSomewhereElseAndOnlyFaintly() {
        let tiles: [Float] = [34, 84, 134, 184]
        let rest = frame(tiles, 134, 0)
        // Round the rim: where the glint brightens it most, and by how much.
        func brightest(_ seed: Float) -> (gain: Float, x: Float, y: Float) {
            var f = rest
            f.sinceSelect = 0.3
            f.seed = seed
            var best: (gain: Float, x: Float, y: Float) = (0, 0, 0)
            for i in 0..<400 {
                let a = Float(i) / 400 * 2 * Float.pi
                let (px, py) = (30 + 25.5 * cos(a), 134 + 25.5 * sin(a))
                let (lit, calm) = (SpaceGlow.shade(f, tiles, px, py, 0.5), SpaceGlow.shade(rest, tiles, px, py, 0.5))
                let gain = max(lit[0] - calm[0], lit[1] - calm[1], lit[2] - calm[2])
                if gain > best.gain { best = (gain, px, py) }
            }
            return best
        }
        let (a, b) = (brightest(0.12), brightest(0.3))
        XCTAssertTrue(a.gain > 0.02 && b.gain > 0.02, "\(a) \(b)")
        // A subtle flicker, not a white shine.
        XCTAssertTrue(a.gain < 0.45 && b.gain < 0.45, "\(a) \(b)")
        XCTAssertGreaterThan(hypot(a.x - b.x, a.y - b.y), 10)
    }

    func testOnlyTheRailEdgeLineSpillsIntoTheSidebar() {
        let tiles: [Float] = [34, 84, 134, 184]
        let f = frame(tiles, 134, 0)
        let edge = SpaceGlow.shade(f, tiles, 59.9, 104, 0.5)
        // Above the tab the edge's line glows a few points into the sidebar,
        // dimmer than the line, in its colour, and is gone by `spill`.
        let near = SpaceGlow.shade(f, tiles, 63, 104, 0.5)
        XCTAssertTrue(near[3] > 0.1 && near[3] < edge[3], "\(near) \(edge)")
        XCTAssertGreaterThan(near[2], near[1], "\(near)")
        XCTAssertLessThan(SpaceGlow.shade(f, tiles, 60 + SpaceGlow.spill, 104, 0.5)[3], 0.5 / 255)
        // Beside the tab, where the plate melts into the sidebar, nothing spills.
        XCTAssertLessThan(SpaceGlow.shade(f, tiles, 63, 134, 0.5)[3], 0.02)
        // Round the tab's corners the glow wraps on, either side of the edge
        // alike, rather than stopping where the line curves off it.
        let inside = SpaceGlow.shade(f, tiles, 59.5, 113, 0.5), past = SpaceGlow.shade(f, tiles, 60.5, 113, 0.5)
        XCTAssertGreaterThan(past[3], 0.1, "\(past)")
        XCTAssertLessThan(abs(inside[0] - past[0]), 0.05, "\(inside) \(past)")
    }

    func testTheRimLineIsNoThinnerThanAPixel() {
        // At 1x, a pixel centre half a point off the line still catches most of it.
        let tiles: [Float] = [34, 84, 134, 184]
        let f = frame(tiles, 134, 0)
        let on = SpaceGlow.shade(f, tiles, 59.5, 60, 1)[3], off = SpaceGlow.shade(f, tiles, 59.5, 60, 0)[3]
        XCTAssertGreaterThan(on, off * 1.2, "\(on) \(off)")
    }

    func testASwitchSquishesTheTabLikeACell() {
        let tiles: [Float] = [34, 84, 134, 184]
        func cell(_ y: Float, _ upper: Float, _ lower: Float) -> SpaceGlow.Frame {
            var f = frame(tiles, y, 0)
            (f.upper, f.lower) = (upper, lower)
            return f
        }
        // Stretched across two tiles it covers both, left of them as at rest,
        // and pinches a waist in between, as a cell does dividing.
        let stretched = cell(109, 92, 126)
        XCTAssertGreaterThan(SpaceGlow.shade(stretched, tiles, 8, 84, 0.5)[3], 0.99)
        XCTAssertGreaterThan(SpaceGlow.shade(stretched, tiles, 8, 134, 0.5)[3], 0.99)
        XCTAssertLessThan(SpaceGlow.shade(stretched, tiles, 8, 109, 0.5)[3], 0.5)
        XCTAssertGreaterThan(SpaceGlow.shade(stretched, tiles, 20, 109, 0.5)[3], 0.99)
        // Stretched on a long jump it is one round drop instead: no waist, and
        // swelling out past where it rests.
        var long = stretched
        long.round = 1
        XCTAssertGreaterThan(SpaceGlow.shade(long, tiles, 8, 109, 0.5)[3], 0.99)
        XCTAssertGreaterThan(SpaceGlow.shade(long, tiles, 3, 109, 0.5)[3], 0.99)
        // Moving, its weight leans ahead: the leading end fills out and the
        // trailing one tapers in, whichever way it goes.
        var down = long, up = long
        down.lean = 0.8
        up.lean = -0.8
        XCTAssertLessThan(SpaceGlow.shade(down, tiles, 4, 80, 0.5)[3], 0.5)
        XCTAssertGreaterThan(SpaceGlow.shade(up, tiles, 4, 80, 0.5)[3], 0.99)
        XCTAssertGreaterThan(SpaceGlow.shade(down, tiles, 4, 138, 0.5)[3], 0.99)
        XCTAssertLessThan(SpaceGlow.shade(up, tiles, 4, 138, 0.5)[3], 0.5)
        // Squashed, it bulges out past where it rests.
        let resting = cell(134, 134, 134), squashed = cell(134, 139, 129)
        XCTAssertLessThan(SpaceGlow.shade(resting, tiles, 3, 134, 0.5)[3], 0.99)
        XCTAssertGreaterThan(SpaceGlow.shade(squashed, tiles, 3, 134, 0.5)[3], 0.99)
    }

    func testNothingLitIsCutOffAtTheBandsEdges() {
        let tiles: [Float] = [34, 84, 134, 184, 234, 284, 334]
        for (from, to) in [(Float(334), Float(34)), (34, 334), (84, 34)] {
            var spring = SpaceGlow.Spring.at(from)
            for i in 0..<80 {
                _ = spring.step(to, i == 0 ? 0 : 1 / 120)
                var f = frame(tiles, spring.y, spring.velocity)
                (f.upper, f.lower, f.sinceSelect) = (spring.upper, spring.lower, Float(i) / 120)
                let (top, bottom) = SpaceGlow.band(f)
                // Along the band's edges the rail and the spill look as they do
                // far from the glow, so the band ends without a seam.
                for py in [top + 0.25, bottom - 0.25] {
                    for x in 0..<152 {
                        let px = Float(x) * 0.5 + 0.25
                        let edge = SpaceGlow.shade(f, tiles, px, py, 0.5), far = SpaceGlow.shade(f, tiles, px, 2000, 0.5)
                        XCTAssertLessThan((0..<4).map { abs(edge[$0] - far[$0]) }.max()!, 1 / 255, "\(from)->\(to) step \(i) at (\(px), \(py)): \(edge) vs \(far)")
                    }
                }
            }
        }
    }

    func testColorsBlendBetweenTheTilesThePlatePasses() {
        let red = [SpaceGlow.Rgb](repeating: SpaceGlow.Rgb(1, 0, 0), count: 2)
        let blue = [SpaceGlow.Rgb](repeating: SpaceGlow.Rgb(0, 0, 1), count: 2)
        let tiles: [Float] = [0, 50]
        XCTAssertEqual(SpaceGlow.colorsAt(tiles, [red, blue], -10), red)
        XCTAssertEqual(SpaceGlow.colorsAt(tiles, [red, blue], 50), blue)
        let middle = SpaceGlow.colorsAt(tiles, [red, blue], 25)[0]
        XCTAssertEqual(middle[0], 0.5, accuracy: 1e-6)
        XCTAssertEqual(middle[2], 0.5, accuracy: 1e-6)
        XCTAssertEqual(SpaceGlow.colorsAt([], [], 0), SpaceGlow.defaultColors)
    }

    func testIconColorsFindTheTwoStrongestHues() throws {
        // A blue icon with a red stripe on a white ground.
        var rgba: [UInt8] = []
        for i in 0..<100 {
            switch i {
            case 0...49: rgba += [26, 31, 168, 255]
            case 50...69: rgba += [194, 26, 43, 255]
            default: rgba += [245, 247, 251, 255]
            }
        }
        let colors = try XCTUnwrap(SpaceGlow.iconColors(rgba), "colourful")
        let (first, second) = (colors[0], colors[1])
        XCTAssertTrue(first[2] > first[0] && first[2] > first[1], "\(first)")
        XCTAssertGreaterThan(second[0], second[2], "\(second)")
        // Grey icons fall back to the default.
        XCTAssertNil(SpaceGlow.iconColors(Array([[UInt8]](repeating: [128, 128, 128, 255], count: 50).joined())))
    }

    func testTheGlideEasesOutAndSettlesOnItsTarget() throws {
        var spring = SpaceGlow.Spring.at(0)
        // Retargeting starts the glide without moving the plate.
        XCTAssertTrue(spring.step(200, 1.0 / 60.0))
        XCTAssertEqual(spring.y, 0)
        var path: [Float] = [0], lengths: [Float] = []
        while spring.step(200, 1.0 / 60.0) {
            path.append(spring.y)
            lengths.append(spring.lower - spring.upper)
            if path.count >= 120 { return XCTFail("unsettled after two seconds") }
        }
        path.append(spring.y)
        XCTAssertEqual(spring, .at(200))
        // The centre arrives in about 0.4 s, never past the target.
        let arrived = try XCTUnwrap(path.firstIndex(of: 200))
        XCTAssertTrue((22...28).contains(arrived), "\(arrived)")
        XCTAssertTrue(path.allSatisfy { (0...200).contains($0) }, "\(path)")
        // Off at speed, then ever slower into the tile.
        let steps = zip(path, path.dropFirst()).map { $1 - $0 }
        XCTAssertTrue(zip(steps, steps.dropFirst()).allSatisfy { $1 <= $0 + 1e-3 }, "\(steps)")
        let gliding = steps[..<arrived]
        XCTAssertLessThan(gliding.last!, gliding.first! / 8, "\(steps)")
        // Its ends part as the leading one reaches ahead, then squash together
        // as the trailing one snaps in, within their limits.
        let (most, least) = (lengths.max()!, min(lengths.min()!, 0))
        XCTAssertTrue(most > 20 && most <= SpaceGlow.stretch, "\(lengths)")
        XCTAssertTrue((-SpaceGlow.squash ..< -2).contains(least), "\(lengths)")
        // A new target mid-flight carries on from there without a jump.
        var flight = SpaceGlow.Spring.at(0)
        for _ in 0..<5 { flight.step(200, 1.0 / 60.0) }
        let y = flight.y
        flight.step(300, 1.0 / 60.0)
        XCTAssertEqual(flight.y, y)
        XCTAssertEqual(flight.from, y)
        // A long-stalled frame advances it no further than a 30 fps one.
        var stalled = flight, paced = flight
        stalled.step(300, 0.5)
        paced.step(300, 1.0 / 30.0)
        XCTAssertEqual(stalled, paced)
    }

    func testRenderCoversTheRequestedRows() {
        let pixels = SpaceGlow.render(frame([34], 34, 0), 2, 10, 20)
        XCTAssertEqual(pixels.count, 120 * 20 * 4)
    }

    /// Bitmap contexts draw premultiplied; the sampler hands icon_colors straight alpha.
    func testIconSamplingUndoesPremultipliedAlpha() throws {
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: nil, width: 64, height: 64, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 0.2, green: 0.4, blue: 1, alpha: 0.6))
        context.fill(CGRect(x: 0, y: 0, width: 64, height: 64))
        let pixels = SpaceGlowPalette.rgba(try XCTUnwrap(context.makeImage()))
        XCTAssertEqual(pixels.count, 32 * 32 * 4)
        XCTAssertLessThanOrEqual(abs(Int(pixels[2]) - 255), 3, "blue, unpremultiplied")
        XCTAssertLessThanOrEqual(abs(Int(pixels[3]) - 153), 3, "alpha")
    }

    func testUnifiedNavGlowConnectsSpaceAndRowAcrossSeam() {
        let f = SpaceGlow.NavFrame(
            railWidth: 60, stageHeight: 600, headerHeight: 50, tileHalf: 20, tileRadius: 13,
            tiles: [25, 75, 125], spaceX: 30, spaceY: 75, spaceUpper: 75, spaceLower: 75,
            spaceRound: 0, spaceLean: 0, spacePresence: 1, rowX: 168, rowY: 165,
            rowHalfW: 96, rowHalfH: 16, rowRadius: 10, rowUpper: 165, rowLower: 165,
            rowRound: 0, rowLean: 0, rowPresence: 1, sinceSelect: 5, seed: 0.4, time: 1,
            colors: SpaceGlow.defaultColors, sidebar: sidebar, pillFill: SpaceGlow.Rgb(21, 23, 30) / 255
        )
        // Both space tile, seam conduit midpoint, and active channel pill are lit.
        XCTAssertGreaterThan(SpaceGlow.shadeNav(f, 30, 75, 0.5)[3], 0.9)
        XCTAssertGreaterThan(SpaceGlow.shadeNav(f, 59.5, 120, 0.5)[3], 0.8)
        XCTAssertGreaterThan(SpaceGlow.shadeNav(f, 168, 165, 0.5)[3], 0.9)
        // Above header in the sidebar is masked out cleanly.
        XCTAssertLessThan(SpaceGlow.shadeNav(f, 120, 20, 0.5)[3], 0.01)
        // Tight vertical bands cover both rail and sidebar slices.
        XCTAssertNotNil(SpaceGlow.navBand(f, xStart: 0, xEnd: 60))
        XCTAssertNotNil(SpaceGlow.navBand(f, xStart: 60, xEnd: 280))
    }

    func testNavFooterBlocksSpaceBleedAndKeepsSidebarRowsBelow() {
        let peeking = SpaceGlow.NavFrame(
            railWidth: 60, stageHeight: 600, headerHeight: 50, railTop: -8, railBottom: 470,
            tileHalf: 22, tileRadius: 13, tiles: [430, 480], spaceX: 30, spaceY: 480,
            spaceUpper: 480, spaceLower: 480, spaceRound: 0, spaceLean: 0, spacePresence: 1,
            rowX: 168, rowY: 140, rowHalfW: 96, rowHalfH: 16, rowRadius: 10, rowUpper: 140,
            rowLower: 140, rowRound: 0, rowLean: 0, rowPresence: 1, sinceSelect: 5, seed: 0.4, time: 1,
            colors: SpaceGlow.defaultColors, sidebar: sidebar, pillFill: SpaceGlow.Rgb(21, 23, 30) / 255
        )
        XCTAssertEqual(SpaceGlow.shadeNav(peeking, 30, 472, 0.5)[3], 0)
        XCTAssertEqual(SpaceGlow.shadeNav(peeking, 59.5, 472, 0.5)[3], 0)
        XCTAssertEqual(SpaceGlow.shadeNav(peeking, 78, 472, 0.5)[3], 0)

        let underFooter = SpaceGlow.NavFrame(
            railWidth: 60, stageHeight: 600, headerHeight: 50, railTop: -8, railBottom: 470,
            tileHalf: 22, tileRadius: 13, tiles: [440, 515], spaceX: 30, spaceY: 515,
            spaceUpper: 515, spaceLower: 515, spaceRound: 0, spaceLean: 0, spacePresence: 1,
            rowX: 168, rowY: 140, rowHalfW: 96, rowHalfH: 16, rowRadius: 10, rowUpper: 140,
            rowLower: 140, rowRound: 0, rowLean: 0, rowPresence: 1, sinceSelect: 5, seed: 0.4, time: 1,
            colors: SpaceGlow.defaultColors, sidebar: sidebar, pillFill: SpaceGlow.Rgb(21, 23, 30) / 255
        )
        XCTAssertEqual(SpaceGlow.shadeNav(underFooter, 30, 472, 0.5)[3], 0)
        XCTAssertEqual(SpaceGlow.shadeNav(underFooter, 59.5, 472, 0.5)[3], 0)
        XCTAssertEqual(SpaceGlow.shadeNav(underFooter, 59.5, 520, 0.5)[3], 0)
        XCTAssertEqual(SpaceGlow.shadeNav(underFooter, 78, 500, 0.5)[3], 0)
        XCTAssertGreaterThan(SpaceGlow.shadeNav(underFooter, 168, 140, 0.5)[3], 0.85)
        // Off-screen space draws a tapered comet tail reaching smoothly into railBottom and hitting zero at the edge.
        let nearRow = SpaceGlow.shadeNav(underFooter, 59.5, 175, 0.5)[3]
        let midTail = SpaceGlow.shadeNav(underFooter, 59.5, 360, 0.5)[3]
        let lowerTail = SpaceGlow.shadeNav(underFooter, 59.5, 425, 0.5)[3]
        let atFooter = SpaceGlow.shadeNav(underFooter, 59.5, 469, 0.5)[3]
        XCTAssertGreaterThan(nearRow, 0.85)
        XCTAssertGreaterThanOrEqual(nearRow, midTail)
        XCTAssertGreaterThan(midTail, lowerTail)
        XCTAssertGreaterThan(lowerTail, 0.15)
        XCTAssertGreaterThan(lowerTail, atFooter)
        XCTAssertLessThan(atFooter, 0.01)
        // Scrolling the connected space farther past railBottom softens the tail dynamically.
        var midFooter = underFooter; midFooter.spaceY = 720; midFooter.spaceUpper = 720; midFooter.spaceLower = 720
        var farFooter = underFooter; farFooter.spaceY = 1100; farFooter.spaceUpper = 1100; farFooter.spaceLower = 1100
        let distNear = SpaceGlow.shadeNav(underFooter, 59.5, 380, 0.5)[3]
        let distMid = SpaceGlow.shadeNav(midFooter, 59.5, 380, 0.5)[3]
        let distFar = SpaceGlow.shadeNav(farFooter, 59.5, 380, 0.5)[3]
        XCTAssertGreaterThan(distNear, distMid)
        XCTAssertGreaterThan(distMid, distFar)
        XCTAssertGreaterThan(distFar, 0.02)
        // Above headerHeight, an off-screen-above seam filament keeps its right halo symmetric with its left.
        var offAbove = underFooter
        offAbove.spaceY = -50; offAbove.spaceUpper = -50; offAbove.spaceLower = -50
        offAbove.rowY = 260; offAbove.rowUpper = 260; offAbove.rowLower = 260
        let leftSeam = SpaceGlow.shadeNav(offAbove, 53, 35, 0.5)[3]
        let rightSeam = SpaceGlow.shadeNav(offAbove, 66, 35, 0.5)[3]
        XCTAssertGreaterThan(leftSeam, 0.01)
        XCTAssertGreaterThan(rightSeam, leftSeam * 0.8)
        XCTAssertLessThan(SpaceGlow.shadeNav(offAbove, 140, 35, 0.5)[3], 0.01)
        // Outer haze drops to zero before NAV_MARGIN and at the outer edge (no hard box cutoff).
        XCTAssertLessThan(SpaceGlow.shadeNav(underFooter, 168, 140 + 16 + 24, 0.5)[3], 1e-4)
        XCTAssertLessThan(SpaceGlow.shadeNav(underFooter, underFooter.totalWidth - 0.1, 140, 0.5)[3], 1e-3)
        for (x0, x1) in [(Float(0), Float(60)), (Float(60), Float(280))] {
            let band = SpaceGlow.navBand(underFooter, xStart: x0, xEnd: x1)
            XCTAssertNotNil(band)
            if let (_, bot) = band {
                XCTAssertGreaterThanOrEqual(bot, 450)
                XCTAssertLessThanOrEqual(bot, 500)
            }
        }

        let dmBesideFooter = SpaceGlow.NavFrame(
            railWidth: 60, stageHeight: 600, headerHeight: 50, railTop: 0, railBottom: 470,
            tileHalf: 22, tileRadius: 13, tiles: [100], spaceX: 30, spaceY: 100,
            spaceUpper: 100, spaceLower: 100, spaceRound: 0, spaceLean: 0, spacePresence: 0,
            rowX: 168, rowY: 530, rowHalfW: 96, rowHalfH: 16, rowRadius: 10, rowUpper: 530,
            rowLower: 530, rowRound: 0, rowLean: 0, rowPresence: 1, sinceSelect: 5, seed: 0.4, time: 1,
            colors: SpaceGlow.defaultColors, sidebar: sidebar, pillFill: SpaceGlow.Rgb(21, 23, 30) / 255
        )
        XCTAssertGreaterThan(SpaceGlow.shadeNav(dmBesideFooter, 168, 530, 0.5)[3], 0.85)
        XCTAssertEqual(SpaceGlow.shadeNav(dmBesideFooter, 30, 530, 0.5)[3], 0)
    }

    func testSeededSpringVariesAndShiftsOneToOne() {
        var a = SpaceGlow.Spring.at(0)
        var b = SpaceGlow.Spring.at(0)
        for _ in 0..<12 {
            a.step(200, 1.0 / 60.0, seed: 0.13)
            b.step(200, 1.0 / 60.0, seed: 0.77)
        }
        XCTAssertNotEqual(a.y, b.y)
        let before = a.y
        a.shift(-32)
        XCTAssertEqual(a.y, before - 32, accuracy: 1e-4)
    }

    func testNavGlowHoldsRowPillSteadyWhileAwaitingMeasurement() {
        var state = SpaceGlowState()
        state.navMode = true
        state.navActive = true
        state.navSpaceTargetY = 75
        state.navRowRect = SIMD4<Float>(72, 143, 192, 44)
        state.navExpectingRow = true
        state.snapNavToTarget()
        XCTAssertEqual(state.navRowPres.value, 1, accuracy: 1e-4)
        XCTAssertEqual(state.navRowX.value, 168, accuracy: 1e-4)
        XCTAssertEqual(state.navRowHW.value, 96, accuracy: 1e-4)
        XCTAssertEqual(state.navRowHH.value, 22, accuracy: 1e-4)

        // Switching spaces while the new channel row awaits layout must not shrink the pill.
        state.navSpaceTargetY = 225
        state.navRowRect = nil
        state.navExpectingRow = true
        for _ in 0..<10 {
            state.stepNav(dt: 1.0 / 60.0)
            XCTAssertEqual(state.navRowPres.value, 1, accuracy: 1e-4)
            XCTAssertEqual(state.navRowX.value, 168, accuracy: 1e-4)
            XCTAssertEqual(state.navRowHW.value, 96, accuracy: 1e-4)
            XCTAssertEqual(state.navRowHH.value, 22, accuracy: 1e-4)
        }
        state.snapNavToTarget()
        XCTAssertEqual(state.navRowPres.value, 1, accuracy: 1e-4)
        XCTAssertEqual(state.navRowX.value, 168, accuracy: 1e-4)
        XCTAssertEqual(state.navRowHW.value, 96, accuracy: 1e-4)
        XCTAssertEqual(state.navRowHH.value, 22, accuracy: 1e-4)

        // When no row is expected (empty space or collapsed channels), the pill retracts cleanly.
        state.navExpectingRow = false
        for _ in 0..<10 {
            state.stepNav(dt: 1.0 / 60.0)
        }
        XCTAssertLessThan(state.navRowPres.value, 0.5)
        XCTAssertLessThan(state.navRowHW.value, 50)
    }

    #if os(macOS)
    @MainActor
    func testMetalLayersKeepPresentingAfterHiddenAndMemoryTrim() throws {
        guard SpaceGlowView.available else { throw XCTSkip("Metal unavailable") }
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 480),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        let host = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 480))
        host.wantsLayer = true
        let glow = SpaceGlowView()
        glow.frame = NSRect(x: 0, y: 0, width: 60, height: 480)
        glow.sidebarView.frame = NSRect(x: 60, y: 0, width: 260, height: 480)
        host.addSubview(glow)
        host.addSubview(glow.sidebarView)
        window.contentView = host
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }

        // Mounting while no space is selected exercises the `!visible` startup path.
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        NotificationCenter.default.post(name: BackgroundMemoryTrim.notification, object: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))

        let railMetal = try XCTUnwrap(glow.layer?.sublayers?.compactMap { $0 as? CAMetalLayer }.first)
        let sideMetal = try XCTUnwrap(glow.sidebarView.layer?.sublayers?.compactMap { $0 as? CAMetalLayer }.first)

        // Selecting a space after startup/trim must still attach and present on both Metal layers.
        glow.updateNav(
            railWidth: 60,
            sidebarWidth: 260,
            stageHeight: 480,
            headerHeight: 50,
            tileSide: 40,
            tileRadius: 13,
            tiles: [SpaceGlowTile(id: "s1", center: 75, picture: nil)],
            selectedSpace: "s1",
            activeRow: SpaceGlowRow(key: "ch:c1", rect: CGRect(x: 12, y: 120, width: 220, height: 32), radius: 10),
            inDirect: false,
            activeDirectPicture: nil
        )
        let deadline = Date(timeIntervalSinceNow: 2.0)
        while (railMetal.contents == nil || sideMetal.contents == nil) && Date() < deadline {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        }
        XCTAssertNotNil(railMetal.contents, "rail CAMetalLayer lost its CAImageQueue")
        XCTAssertNotNil(sideMetal.contents, "sidebar CAMetalLayer lost its CAImageQueue")

        // Hiding, trimming memory, and unhiding must keep both Metal layers able to present.
        glow.isHidden = true
        NotificationCenter.default.post(name: BackgroundMemoryTrim.notification, object: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        glow.isHidden = false
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
        XCTAssertNotNil(railMetal.contents, "rail CAMetalLayer lost its CAImageQueue after hide/trim")
        XCTAssertNotNil(sideMetal.contents, "sidebar CAMetalLayer lost its CAImageQueue after hide/trim")
    }
    #endif
}
