package chat.caper.android

import chat.caper.android.model.UnreadChannel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class UnreadBannerTest {
    private val entry = UnreadChannel("channel00001", lastSeq = "43", readSeq = "40", unreadCount = 3)

    @Test fun `shows only once the divider is above the viewport, counting from it`() {
        assertNull(unreadBanner("m7", 7, 10, above = false, entry, hasMore = true, loadingOlder = false, dismissed = null))
        val shown = unreadBanner("m7", 7, 10, above = true, entry, hasMore = true, loadingOlder = false, dismissed = null)!!
        assertEquals(7, shown.target)
        assertEquals("3 unread messages", shown.text)
        assertEquals("Jump to unread", shown.button)
        assertEquals("1 unread message", unreadBanner("m9", 9, 10, true, entry, true, false, null)!!.text)
    }

    @Test fun `loads older history while the divider is not loaded`() {
        val older = unreadBanner(null, -1, 10, false, entry.copy(unreadCount = 120), hasMore = true, loadingOlder = false, dismissed = null)!!
        assertEquals("older:40", older.key)
        assertEquals("120 unread messages", older.text)
        assertEquals("Load unread", older.button)
        val loading = unreadBanner(null, -1, 10, false, entry, hasMore = true, loadingOlder = true, dismissed = null)!!
        assertEquals("Loading…", loading.button)
        assertFalse(loading.enabled)
        // Everything loaded, or nothing unread: no banner.
        assertNull(unreadBanner(null, -1, 10, false, entry, hasMore = false, loadingOlder = false, dismissed = null))
        assertNull(unreadBanner(null, -1, 10, false, null, hasMore = true, loadingOlder = false, dismissed = null))
        assertEquals("Unread messages", unreadBanner(null, -1, 10, false, entry.copy(unreadCount = 0), true, false, null)!!.text)
    }

    @Test fun `dismissing hides it until a different divider`() {
        assertNull(unreadBanner("m7", 7, 10, true, entry, true, false, dismissed = "m7"))
        assertNotNull(unreadBanner("m8", 8, 10, true, entry, true, false, dismissed = "m7"))
        assertNotNull(unreadBanner("m7", 7, 10, true, entry, true, false, dismissed = "older:40"))
    }
}
