package chat.caper.android

import chat.caper.android.SpaceGlow.Frame
import chat.caper.android.SpaceGlow.Rgb
import chat.caper.android.SpaceGlow.Spring
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

/** The cases of `space_glow.rs`'s tests, which this port must keep passing. */
class SpaceGlowTest {
    private val sidebar = Rgb(13f / 255f, 14f / 255f, 17f / 255f)

    private fun frame(tiles: FloatArray, y: Float, velocity: Float) = Frame(
        railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = y, velocity = velocity,
        sinceSelect = 5f, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
    )

    @Test fun thePlateFillsAroundTheSelectedTileAndNowhereElse() {
        val tiles = floatArrayOf(34f, 84f, 134f, 184f)
        val f = frame(tiles, 134f, 0f)
        // Beside the tile, between it and the sidebar: opaque sidebar colour.
        assertEquals(1f, SpaceGlow.shade(f, tiles, 55f, 134f)[3], 0f)
        // Two tiles up, in the rail's middle: nothing drawn.
        assertTrue(SpaceGlow.shade(f, tiles, 30f, 34f)[3] < 0.01f)
        // The rim just left of the tile glows in the icon's colours.
        val rim = SpaceGlow.shade(f, tiles, 6f, 134f)
        assertTrue(rim.contentToString(), rim[3] > 0.3f && rim[2] > rim[1])
    }

    @Test fun onlyTheRailEdgeLineSpillsIntoTheSidebar() {
        val tiles = floatArrayOf(34f, 84f, 134f, 184f)
        val f = frame(tiles, 134f, 0f)
        val edge = SpaceGlow.shade(f, tiles, 59.9f, 104f, 0.5f)
        // Above the tab the edge's line glows a few points into the sidebar, dimmer than the line, in
        // its colour, and is gone by SPILL.
        val near = SpaceGlow.shade(f, tiles, 63f, 104f, 0.5f)
        assertTrue("${near.contentToString()} ${edge.contentToString()}", near[3] > 0.1f && near[3] < edge[3] && near[2] > near[1])
        assertTrue(SpaceGlow.shade(f, tiles, 60f + SpaceGlow.SPILL, 104f, 0.5f)[3] < 0.5f / 255f)
        // Beside the tab, where the plate melts into the sidebar, nothing spills.
        assertTrue(SpaceGlow.shade(f, tiles, 63f, 134f, 0.5f)[3] < 0.02f)
        // Round the tab's corners the glow wraps on, either side of the edge alike, rather than stopping
        // where the line curves off it.
        val inside = SpaceGlow.shade(f, tiles, 59.5f, 113f, 0.5f)
        val past = SpaceGlow.shade(f, tiles, 60.5f, 113f, 0.5f)
        assertTrue(past.contentToString(), past[3] > 0.1f)
        assertTrue("${inside.contentToString()} ${past.contentToString()}", abs(inside[0] - past[0]) < 0.05f)
    }

    @Test fun aSwitchSquishesTheTabLikeACell() {
        val tiles = floatArrayOf(34f, 84f, 134f, 184f)
        fun cell(y: Float, upper: Float, lower: Float) = Frame(
            railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = y, velocity = 0f,
            sinceSelect = 5f, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
            upper = upper, lower = lower,
        )
        // Stretched across two tiles it covers both, left of them as at rest, and pinches a waist in
        // between, as a cell does dividing.
        val stretched = cell(109f, 92f, 126f)
        assertTrue(SpaceGlow.shade(stretched, tiles, 8f, 84f, 0.5f)[3] > 0.99f)
        assertTrue(SpaceGlow.shade(stretched, tiles, 8f, 134f, 0.5f)[3] > 0.99f)
        assertTrue(SpaceGlow.shade(stretched, tiles, 8f, 109f, 0.5f)[3] < 0.5f)
        assertTrue(SpaceGlow.shade(stretched, tiles, 20f, 109f, 0.5f)[3] > 0.99f)
        // Stretched on a long jump it is one round drop instead: no waist, and swelling out past where
        // it rests.
        val long = Frame(
            railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = 109f, velocity = 0f,
            sinceSelect = 5f, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
            upper = 92f, lower = 126f, round = 1f,
        )
        assertTrue(SpaceGlow.shade(long, tiles, 8f, 109f, 0.5f)[3] > 0.99f)
        assertTrue(SpaceGlow.shade(long, tiles, 3f, 109f, 0.5f)[3] > 0.99f)
        // Moving, its weight leans ahead: the leading end fills out and the trailing one tapers in,
        // whichever way it goes.
        val leaning = { lean: Float ->
            Frame(
                railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = 109f, velocity = 0f,
                sinceSelect = 5f, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
                upper = 92f, lower = 126f, round = 1f, lean = lean,
            )
        }
        val down = leaning(0.8f)
        val up = leaning(-0.8f)
        assertTrue(SpaceGlow.shade(down, tiles, 4f, 80f, 0.5f)[3] < 0.5f)
        assertTrue(SpaceGlow.shade(up, tiles, 4f, 80f, 0.5f)[3] > 0.99f)
        assertTrue(SpaceGlow.shade(down, tiles, 4f, 138f, 0.5f)[3] > 0.99f)
        assertTrue(SpaceGlow.shade(up, tiles, 4f, 138f, 0.5f)[3] < 0.5f)
        // Squashed, it bulges out past where it rests.
        assertTrue(SpaceGlow.shade(cell(134f, 134f, 134f), tiles, 3f, 134f, 0.5f)[3] < 0.99f)
        assertTrue(SpaceGlow.shade(cell(134f, 139f, 129f), tiles, 3f, 134f, 0.5f)[3] > 0.99f)
    }

    @Test fun colorsBlendBetweenTheTilesThePlatePasses() {
        val red = Rgb(1f, 0f, 0f).let { it to it }
        val blue = Rgb(0f, 0f, 1f).let { it to it }
        val tiles = floatArrayOf(0f, 50f)
        assertEquals(red, SpaceGlow.colorsAt(tiles, listOf(red, blue), -10f))
        assertEquals(blue, SpaceGlow.colorsAt(tiles, listOf(red, blue), 50f))
        val middle = SpaceGlow.colorsAt(tiles, listOf(red, blue), 25f).first
        assertEquals(0.5f, middle.r, 1e-6f)
        assertEquals(0.5f, middle.b, 1e-6f)
        assertEquals(SpaceGlow.DEFAULT_COLORS, SpaceGlow.colorsAt(floatArrayOf(), emptyList(), 0f))
    }

    @Test fun iconColorsFindTheTwoStrongestHues() {
        // A blue icon with a red stripe on a white ground.
        val argb = IntArray(100) {
            when (it) {
                in 0..49 -> 0xff1a1fa8.toInt()
                in 50..69 -> 0xffc21a2b.toInt()
                else -> 0xfff5f7fb.toInt()
            }
        }
        val colors = SpaceGlow.iconColors(argb)
        assertNotNull(colors)
        val (first, second) = colors!!
        assertTrue("$first", first.b > first.r && first.b > first.g)
        assertTrue("$second", second.r > second.b)
        // Grey icons fall back to the default.
        assertNull(SpaceGlow.iconColors(IntArray(50) { 0xff808080.toInt() }))
    }

    @Test fun theGlideEasesOutAndSettlesOnItsTarget() {
        val spring = Spring.at(0f)
        val path = mutableListOf(0f)
        val lengths = mutableListOf<Float>()
        while (spring.step(200f, 1f / 60f)) {
            path += spring.y
            lengths += spring.lower - spring.upper
            assertTrue("unsettled after two seconds", path.size < 120)
        }
        path += spring.y
        assertEquals(200f, spring.y)
        assertEquals(0f, spring.velocity)
        assertEquals(200f, spring.upper)
        assertEquals(200f, spring.lower)
        // The centre arrives in about 0.4 s, never past the target.
        val arrived = path.indexOf(200f)
        assertTrue("$arrived", arrived in 22..28)
        assertTrue(path.all { it in 0f..200f })
        // Off at speed, then ever slower into the tile.
        val steps = path.zipWithNext { a, b -> b - a }
        assertTrue("$steps", steps.zipWithNext().all { (a, b) -> b <= a + 1e-3f })
        assertTrue("$steps", steps[arrived - 1] < steps.first() / 8f)
        // Its ends part as the leading one reaches ahead, then squash together as the trailing one
        // snaps in, within their limits.
        assertTrue("$lengths", lengths.max() > 20f && lengths.max() <= SpaceGlow.STRETCH)
        assertTrue("$lengths", lengths.min() < -2f && lengths.min() >= -SpaceGlow.SQUASH)
        // A long-stalled frame advances it no further than a 30 fps one.
        val (stalled, paced) = Spring.at(0f) to Spring.at(0f)
        for (glide in listOf(stalled, paced)) repeat(5) { glide.step(200f, 1f / 60f) }
        stalled.step(200f, 0.5f)
        paced.step(200f, 1f / 30f)
        assertEquals(paced.y, stalled.y)
    }

    @Test
    fun eachArrivalGlintsSomewhereElseAndOnlyFaintly() {
        val tiles = floatArrayOf(34f, 84f, 134f, 184f)
        val sidebar = Rgb(13f / 255f, 14f / 255f, 17f / 255f)
        val at = { since: Float, seed: Float ->
            Frame(
                railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = 134f, velocity = 0f,
                sinceSelect = since, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
                seed = seed,
            )
        }
        val rest = at(5f, 0f)
        // Round the rim: where the glint brightens it most, and by how much.
        val brightest = { seed: Float ->
            var best = Triple(0f, 0f, 0f)
            for (i in 0 until 400) {
                val a = i / 400f * 2f * Math.PI.toFloat()
                val px = 30f + 25.5f * kotlin.math.cos(a)
                val py = 134f + 25.5f * kotlin.math.sin(a)
                val lit = SpaceGlow.shade(at(0.3f, seed), tiles, px, py, 0.5f)
                val calm = SpaceGlow.shade(rest, tiles, px, py, 0.5f)
                val gain = (0..2).maxOf { lit[it] - calm[it] }
                if (gain > best.first) best = Triple(gain, px, py)
            }
            best
        }
        val a = brightest(0.12f)
        val b = brightest(0.3f)
        assertTrue("$a $b", a.first > 0.02f && b.first > 0.02f)
        // A subtle flicker, not a white shine.
        assertTrue("$a $b", a.first < 0.45f && b.first < 0.45f)
        assertTrue("$a $b", kotlin.math.hypot(a.second - b.second, a.third - b.third) > 10f)
    }

    @Test
    fun unifiedNavGlowConnectsSpaceAndRowAcrossSeam() {
        val f = SpaceGlow.NavFrame(
            railWidth = 60f, stageHeight = 600f, headerHeight = 56f, tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(37f, 95f, 153f), spaceX = 30f, spaceY = 95f, spaceUpper = 95f, spaceLower = 95f,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 1f, rowX = 180f, rowY = 185f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 185f, rowLower = 185f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        assertTrue(SpaceGlow.shadeNav(f, 30f, 95f, 0.5f)[3] > 0.9f)
        assertTrue(SpaceGlow.shadeNav(f, 59.5f, 140f, 0.5f)[3] > 0.8f)
        assertTrue(SpaceGlow.shadeNav(f, 180f, 185f, 0.5f)[3] > 0.9f)
        assertTrue(SpaceGlow.shadeNav(f, 130f, 20f, 0.5f)[3] < 0.01f)
        assertNotNull(SpaceGlow.navBand(f, 0f, 60f))
        assertNotNull(SpaceGlow.navBand(f, 60f, 300f))
    }

    @Test
    fun navFooterBlocksSpaceBleedAndKeepsSidebarRowsBelow() {
        // Peeking space tile at railBottom fades via alpha without bleeding into the pinned footer.
        val peeking = SpaceGlow.NavFrame(
            railWidth = 60f, totalWidth = 290f, stageHeight = 600f, headerHeight = 56f, railTop = 0f, railBottom = 470f,
            tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(410f, 474f), spaceX = 30f, spaceY = 474f, spaceUpper = 474f, spaceLower = 474f,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 1f, rowX = 180f, rowY = 140f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 140f, rowLower = 140f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        assertEquals(0f, SpaceGlow.shadeNav(peeking, 30f, 472f, 0.5f)[3], 1e-4f)
        assertEquals(0f, SpaceGlow.shadeNav(peeking, 59.5f, 472f, 0.5f)[3], 1e-4f)

        val underFooter = SpaceGlow.NavFrame(
            railWidth = 60f, totalWidth = 290f, stageHeight = 600f, headerHeight = 56f, railTop = 0f, railBottom = 470f,
            tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(440f, 540f), spaceX = 30f, spaceY = 540f, spaceUpper = 540f, spaceLower = 540f,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 1f, rowX = 180f, rowY = 140f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 140f, rowLower = 140f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        assertEquals(0f, SpaceGlow.shadeNav(underFooter, 30f, 500f, 0.5f)[3], 1e-4f)
        assertEquals(0f, SpaceGlow.shadeNav(underFooter, 78f, 500f, 0.5f)[3], 1e-4f)
        assertEquals(0f, SpaceGlow.shadeNav(underFooter, 59.5f, 472f, 0.5f)[3], 1e-4f)
        assertTrue(SpaceGlow.shadeNav(underFooter, 180f, 140f, 0.5f)[3] > 0.85f)
        // Off-screen space draws a tapered comet tail reaching smoothly into railBottom and hitting zero at the edge.
        val nearRow = SpaceGlow.shadeNav(underFooter, 59.5f, 175f, 0.5f)[3]
        val midTail = SpaceGlow.shadeNav(underFooter, 59.5f, 360f, 0.5f)[3]
        val lowerTail = SpaceGlow.shadeNav(underFooter, 59.5f, 425f, 0.5f)[3]
        val atFooter = SpaceGlow.shadeNav(underFooter, 59.5f, 469f, 0.5f)[3]
        assertTrue("expected comet base near row > 0.85, got $nearRow", nearRow > 0.85f)
        assertTrue("expected monotonic taper toward edge ($nearRow >= $midTail > $lowerTail > $atFooter)", nearRow >= midTail && midTail > lowerTail && lowerTail > atFooter)
        assertTrue("expected luminous tail approaching railBottom (> 0.15), got $lowerTail", lowerTail > 0.15f)
        assertTrue("expected clean zero at railBottom (< 0.01), got $atFooter", atFooter < 0.01f)
        // Scrolling the connected space farther past railBottom softens the tail dynamically.
        fun footerAt(spY: Float) = SpaceGlow.NavFrame(
            railWidth = 60f, totalWidth = 290f, stageHeight = 600f, headerHeight = 56f, railTop = 0f, railBottom = 470f,
            tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(440f, spY), spaceX = 30f, spaceY = spY, spaceUpper = spY, spaceLower = spY,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 1f, rowX = 180f, rowY = 140f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 140f, rowLower = 140f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        val distNear = SpaceGlow.shadeNav(underFooter, 59.5f, 380f, 0.5f)[3]
        val distMid = SpaceGlow.shadeNav(footerAt(720f), 59.5f, 380f, 0.5f)[3]
        val distFar = SpaceGlow.shadeNav(footerAt(1100f), 59.5f, 380f, 0.5f)[3]
        assertTrue("expected dynamic distance softening: $distNear > $distMid > $distFar > 0.02", distNear > distMid && distMid > distFar && distFar > 0.02f)
        // Above headerHeight, an off-screen-above seam filament keeps its right halo symmetric with its left.
        val offAbove = SpaceGlow.NavFrame(
            railWidth = 60f, totalWidth = 290f, stageHeight = 600f, headerHeight = 56f, railTop = 0f, railBottom = 470f,
            tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(440f, 540f), spaceX = 30f, spaceY = -50f, spaceUpper = -50f, spaceLower = -50f,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 1f, rowX = 180f, rowY = 260f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 260f, rowLower = 260f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        val leftSeam = SpaceGlow.shadeNav(offAbove, 53f, 35f, 0.5f)[3]
        val rightSeam = SpaceGlow.shadeNav(offAbove, 66f, 35f, 0.5f)[3]
        assertTrue("expected symmetric seam halo past header: left=$leftSeam right=$rightSeam", leftSeam > 0.01f && rightSeam > leftSeam * 0.8f)
        assertTrue(SpaceGlow.shadeNav(offAbove, 140f, 35f, 0.5f)[3] < 0.01f)
        // Outer haze drops to zero before NAV_MARGIN and at the outer edge (no hard box cutoff).
        assertTrue(SpaceGlow.shadeNav(underFooter, 180f, 140f + 22f + 24f, 0.5f)[3] < 1e-4f)
        assertTrue(SpaceGlow.shadeNav(underFooter, underFooter.totalWidth - 0.1f, 140f, 0.5f)[3] < 1e-3f)
        for ((x0, x1) in listOf(0f to 60f, 60f to 290f)) {
            val band = SpaceGlow.navBand(underFooter, x0, x1)
            assertNotNull("expected band for $x0..$x1", band)
            val bot = band!!.second
            assertTrue("expected band to reach railBottom without spanning footer ($bot)", bot >= 450f && bot <= 500f)
        }

        val dmBesideFooter = SpaceGlow.NavFrame(
            railWidth = 60f, stageHeight = 600f, headerHeight = 56f, railTop = 0f, railBottom = 470f,
            tileHalf = 24f, tileRadius = 14.4f,
            tiles = floatArrayOf(100f), spaceX = 30f, spaceY = 100f, spaceUpper = 100f, spaceLower = 100f,
            spaceRound = 0f, spaceLean = 0f, spacePresence = 0f, rowX = 180f, rowY = 530f,
            rowHalfW = 100f, rowHalfH = 22f, rowRadius = 10f, rowUpper = 530f, rowLower = 530f,
            rowRound = 0f, rowLean = 0f, rowPresence = 1f, sinceSelect = 5f, seed = 0.4f, time = 1f,
            colors = SpaceGlow.DEFAULT_COLORS, sidebar = sidebar, pillFill = Rgb(21f / 255f, 23f / 255f, 30f / 255f),
        )
        assertTrue(SpaceGlow.shadeNav(dmBesideFooter, 180f, 530f, 0.5f)[3] > 0.85f)
        assertEquals(0f, SpaceGlow.shadeNav(dmBesideFooter, 30f, 530f, 0.5f)[3], 1e-4f)
    }

    @Test
    fun seededSpringVariesAndShiftsOneToOne() {
        val a = Spring.at(0f)
        val b = Spring.at(0f)
        repeat(12) {
            a.step(200f, 1f / 60f, seed = 0.13f)
            b.step(200f, 1f / 60f, seed = 0.77f)
        }
        assertTrue(a.y != b.y)
        val before = a.y
        a.shift(-32f)
        assertEquals(before - 32f, a.y, 1e-4f)
    }
}
