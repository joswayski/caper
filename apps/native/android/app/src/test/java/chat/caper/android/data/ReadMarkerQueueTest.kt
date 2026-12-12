package chat.caper.android.data

import org.junit.Assert.*
import org.junit.Test

class ReadMarkerQueueTest {
    @Test fun `a burst sends one request, then only the highest sequence that arrived meanwhile`() {
        val queue = ReadMarkerQueue<String>()
        assertTrue(queue.start("channel", "10", "space"))
        assertFalse(queue.start("channel", "12", "space"))
        assertFalse(queue.start("channel", "11", "space"))
        assertTrue("another conversation doesn't wait", queue.start("other", "3", "space"))
        assertEquals("12" to "space", queue.finish("channel"))
        // The next request goes once the caller starts it; nothing else waited.
        assertTrue(queue.start("channel", "12", "space"))
        assertNull(queue.finish("channel"))
        assertTrue("nothing in flight sends at once", queue.start("channel", "13", "space"))
    }

    @Test fun `sequences compare as numbers and a cleared queue sends at once`() {
        val queue = ReadMarkerQueue<Unit>()
        assertTrue(queue.start("direct", "9", Unit))
        assertFalse(queue.start("direct", "100", Unit))
        assertFalse(queue.start("direct", "99", Unit))
        assertEquals("100", queue.finish("direct")?.first)
        assertTrue(queue.start("direct", "101", Unit))
        queue.clear()
        assertTrue("signed out: the next account's first read goes", queue.start("direct", "1", Unit))
    }
}
