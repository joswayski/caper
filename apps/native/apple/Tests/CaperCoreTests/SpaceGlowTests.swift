import XCTest
@testable import CaperCore

/// The Rust reference's tests (apps/native/client/src/space_glow.rs), against the Swift port.
final class SpaceGlowTests: XCTestCase {
    private let sidebar = SpaceGlow.Rgb(13, 14, 17) / 255

    private func frame(_ tiles: [Float], _ y: Float, _ velocity: Float) -> SpaceGlow.Frame {
        SpaceGlow.Frame(railWidth: 60, tileHalf: 20, tileRadius: 13, tiles: tiles, y: y, velocity: velocity,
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
    }

    func testTheRimLineIsNoThinnerThanAPixel() {
        // At 1x, a pixel centre half a point off the line still catches most of it.
        let tiles: [Float] = [34, 84, 134, 184]
        let f = frame(tiles, 134, 0)
        let on = SpaceGlow.shadeParts(f, tiles, 59.5, 60, 1).2, off = SpaceGlow.shadeParts(f, tiles, 59.5, 60, 0).2
        XCTAssertGreaterThan(on, off * 1.2, "\(on) \(off)")
    }

    func testAMovingPlateCoatsTheTileItPasses() {
        let tiles: [Float] = [34, 84, 134]
        // Between tiles, left of centre: bare rail at rest, liquid in motion.
        let atRest = SpaceGlow.shade(frame(tiles, 70, 0), tiles, 12, 98, 0.5)
        let moving = SpaceGlow.shade(frame(tiles, 70, 900), tiles, 12, 98, 0.5)
        XCTAssertTrue(atRest[3] < 0.5 && moving[3] > 0.99, "\(atRest) \(moving)")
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

    func testTheGlideEasesOutAndSettlesOnItsTarget() {
        var spring = SpaceGlow.Spring.at(0)
        var path: [Float] = [spring.y]
        // Retargeting starts the glide without moving the plate.
        XCTAssertTrue(spring.step(200, 1.0 / 60.0))
        XCTAssertEqual(spring.y, 0)
        while spring.step(200, 1.0 / 60.0) {
            path.append(spring.y)
            if path.count >= 60 { return XCTFail("unsettled after a second") }
        }
        path.append(spring.y)
        XCTAssertEqual(spring, .at(200))
        // Under half a second, never past the target.
        XCTAssertTrue((22...28).contains(path.count), "\(path.count)")
        XCTAssertTrue(path.allSatisfy { (0...200).contains($0) }, "\(path)")
        // Fastest off the mark, slowing all the way into the tile.
        let steps = zip(path, path.dropFirst()).map { $1 - $0 }
        XCTAssertTrue(zip(steps, steps.dropFirst()).allSatisfy { $1 <= $0 + 1e-4 }, "\(steps)")
        XCTAssertLessThan(steps.last!, steps.first! / 8)
        // A new target mid-flight carries on from where the plate is.
        var flight = SpaceGlow.Spring.at(0)
        for _ in 0..<10 { flight.step(200, 1.0 / 60.0) }
        let y = flight.y
        flight.step(50, 1.0 / 60.0)
        XCTAssertEqual(flight.y, y)
        // A long hitch mid-glide moves the plate no further than a 1/30 s frame.
        var hitch = SpaceGlow.Spring.at(0), frame = SpaceGlow.Spring.at(0)
        for _ in 0..<5 { hitch.step(200, 1.0 / 60.0); frame.step(200, 1.0 / 60.0) }
        XCTAssertTrue(hitch.step(200, 1.0))
        frame.step(200, 1.0 / 30.0)
        XCTAssertLessThanOrEqual(hitch.y, frame.y)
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
}
