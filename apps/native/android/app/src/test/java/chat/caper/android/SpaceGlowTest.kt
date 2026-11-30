package chat.caper.android

import chat.caper.android.SpaceGlow.Frame
import chat.caper.android.SpaceGlow.Rgb
import chat.caper.android.SpaceGlow.Spring
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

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
    }

    @Test fun aDropCarriesTheLiquidFromOneTabIntoTheNext() {
        val tiles = floatArrayOf(34f, 84f, 134f, 184f, 234f, 284f, 334f)
        fun glide(from: Float, y: Float, to: Float) = Frame(
            railWidth = 60f, tileHalf = 20f, tileRadius = 13f, tiles = tiles, y = y, velocity = 600f,
            sinceSelect = 5f, time = 1f, colors = Rgb(0.2f, 0.3f, 1f) to Rgb(1f, 0.2f, 0.3f), sidebar = sidebar,
            from = from, to = to,
        )
        // Halfway to the next tile the two tabs are one drop across both tiles, left of them as at rest.
        val next = glide(84f, 109f, 134f)
        for (y in listOf(92f, 109f, 126f)) assertTrue("$y", SpaceGlow.shade(next, tiles, 8f, y, 0.5f)[3] > 0.99f)
        // Halfway down a long jump only the drop wraps a tile: no body stretches back to the tab it left
        // or ahead to the next.
        val far = glide(34f, 184f, 334f)
        assertTrue(SpaceGlow.shade(far, tiles, 8f, 184f, 0.5f)[3] > 0.99f)
        for (y in listOf(34f, 109f, 259f, 334f)) assertTrue("$y", SpaceGlow.shade(far, tiles, 8f, y, 0.5f)[3] < 0.1f)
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
        while (spring.step(200f, 1f / 60f)) {
            path += spring.y
            assertTrue("unsettled after a second", path.size < 60)
        }
        path += spring.y
        assertEquals(200f, spring.y)
        assertEquals(0f, spring.velocity)
        // About 0.4 s, never past the target.
        assertTrue("${path.size}", path.size in 22..28)
        assertTrue(path.all { it in 0f..200f })
        // Off at speed, then ever slower into the tile.
        val steps = path.zipWithNext { a, b -> b - a }
        assertTrue("$steps", steps.zipWithNext().all { (a, b) -> b <= a + 1e-3f })
        assertTrue("$steps", steps.last() < steps.first() / 8f)
        // A long-stalled frame advances it no further than a 30 fps one.
        val (stalled, paced) = Spring.at(0f) to Spring.at(0f)
        for (glide in listOf(stalled, paced)) repeat(5) { glide.step(200f, 1f / 60f) }
        stalled.step(200f, 0.5f)
        paced.step(200f, 1f / 30f)
        assertEquals(paced.y, stalled.y)
    }
}
