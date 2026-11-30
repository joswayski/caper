package chat.caper.android.data

import chat.caper.android.model.Member
import chat.caper.android.model.MemberPage
import chat.caper.android.model.Space
import chat.caper.android.model.SpaceDetail
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MemberPagesTest {
    private val json = Json { ignoreUnknownKeys = true }
    private fun member(n: Int, name: String = "Person $n") = Member("member${n.toString().padStart(5, '0')}", "user$n", name, owner = n == 0)
    private fun detail(first: Int, count: Int?, demo: Boolean = false) =
        SpaceDetail(Space("space0000001", "Big", demo = demo), emptyList(), (0 until first).map { member(it) }, memberCount = count)
    private fun page(range: IntRange, next: String?) = MemberPage(range.map { member(it) }, next, 1_000)

    @Test fun `small spaces and old servers are not paged`() {
        assertFalse(membersPaged(detail(3, null)))
        assertFalse(membersPaged(detail(3, 3)))
        assertFalse("the demo space never pages", membersPaged(detail(3, 10, demo = true)))
        assertNull(initialMemberPages(detail(3, 3)))
        assertNull(currentMemberPages(detail(3, null), MemberPages("space0000001", next = "x")))
        // Exactly as before: everything loaded, filtered locally by name or username.
        assertEquals(listOf("user1"), shownMembers(detail(3, 3), null, " PERSON 1 ")!!.map { it.username })
        assertEquals(listOf("user2"), shownMembers(detail(3, 3), null, "user2")!!.map { it.username })
    }

    @Test fun `a paged space starts after the first page's last username`() {
        val big = detail(200, 1_000)
        assertTrue(membersPaged(big))
        val pages = initialMemberPages(big)!!
        assertEquals("user199", pages.next)
        assertTrue(pages.extra.isEmpty())
        assertEquals(200, shownMembers(big, pages, "")!!.size)
    }

    @Test fun `another space's pages start over`() {
        val big = detail(200, 1_000)
        val stale = MemberPages("other0000001", extra = listOf(member(500)), next = "user500")
        assertEquals("user199", currentMemberPages(big, stale)!!.next)
        assertTrue(currentMemberPages(big, stale)!!.extra.isEmpty())
        val same = MemberPages("space0000001", extra = listOf(member(500)), next = "user500")
        assertEquals(same, currentMemberPages(big, same))
    }

    @Test fun `appending pages keeps order, drops repeats and takes the next cursor`() {
        val big = detail(200, 1_000)
        val firstPage = big.members.mapTo(HashSet()) { it.id }
        val pages = initialMemberPages(big)!!.copy(loading = true)
            .appended(page(199..300, "user300"), firstPage)
        assertEquals((200..300).map { "user$it" }, pages.extra.map { it.username })
        assertEquals("user300", pages.next)
        assertFalse(pages.loading)
        val last = pages.appended(page(300..310, null), firstPage)
        assertEquals((200..310).map { "user$it" }, last.extra.map { it.username })
        assertNull(last.next)
        assertEquals(311, shownMembers(big, last, "")!!.size)
    }

    @Test fun `search waits for the server's answer to the same query`() {
        val big = detail(200, 1_000)
        val pages = initialMemberPages(big)!!
        assertNull("Searching… until the server answers", shownMembers(big, pages, "zed"))
        val asked = pages.copy(query = searchKey(" Zed "), found = null)
        assertNull(shownMembers(big, asked, "zed"))
        val answered = asked.copy(found = listOf(member(900, "Zed")))
        assertEquals(listOf("Zed"), shownMembers(big, answered, " ZED")!!.map { it.displayName })
        assertNull("a newer query waits again", shownMembers(big, answered, "zedd"))
        assertEquals("a blank query lists everything loaded", 200, shownMembers(big, answered, "  ")!!.size)
    }

    @Test fun `presence by id covers at most 400 later members, in chunks of 100`() {
        val big = detail(200, 2_000)
        val firstPage = big.members.mapTo(HashSet()) { it.id }
        val pages = initialMemberPages(big)!!.appended(page(150..799, null), firstPage)
        val watched = pages.watched(firstPage)
        assertEquals(EXTRA_WATCHED, watched.size)
        assertEquals((200 until 600).map { member(it).id }, watched)
        val chunks = presenceChunks(watched)
        assertEquals(listOf(100, 100, 100, 100), chunks.map { it.size })
        assertEquals(MAX_EXTRA_PRESENCE, chunks.size)
        assertTrue(presenceChunks(emptyList()).isEmpty())
        assertEquals(listOf(1), presenceChunks(listOf("a")).map { it.size })
        assertEquals("never past the limit", 4, presenceChunks((0 until 1_000).map { "id$it" }).size)
    }

    @Test fun `while searching, presence follows the results outside the first page`() {
        val big = detail(200, 1_000)
        val firstPage = big.members.mapTo(HashSet()) { it.id }
        val pages = initialMemberPages(big)!!.appended(page(200..210, "user210"), firstPage)
            .copy(query = "zed", found = listOf(member(5), member(900)))
        assertEquals(listOf(member(900).id), pages.watched(firstPage))
        assertTrue("no answer yet watches nobody", pages.copy(found = null).watched(firstPage).isEmpty())
        assertEquals(11, pages.copy(query = "", found = null).watched(firstPage).size)
    }

    @Test fun `memberCount and member pages decode with legacy defaults`() {
        val big = json.decodeFromString<SpaceDetail>("""{"space":{"id":"space0000001","name":"Big"},"channels":[],
            "members":[{"id":"member00000","username":"ana","displayName":"Ana","owner":true}],"memberCount":1234}""")
        assertEquals(1234, big.memberCount)
        assertTrue(membersPaged(big))
        val old = json.decodeFromString<SpaceDetail>("""{"space":{"id":"space0000001","name":"Big"},"channels":[],"members":[]}""")
        assertNull(old.memberCount)
        assertFalse(membersPaged(old))
        val pageJson = json.decodeFromString<MemberPage>("""{"members":[{"id":"member00001","username":"ben","displayName":"Ben","owner":false}],
            "next":"ben","memberCount":1234}""")
        assertEquals("ben", pageJson.next)
        assertEquals(1234, pageJson.memberCount)
        val end = json.decodeFromString<MemberPage>("""{"members":[],"next":null,"memberCount":3}""")
        assertNull(end.next)
    }
}
