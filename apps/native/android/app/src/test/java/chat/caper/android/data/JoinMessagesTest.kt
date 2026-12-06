package chat.caper.android.data

import chat.caper.android.lastEditableMessage
import chat.caper.android.model.ChatAuthor
import chat.caper.android.model.ChatContent
import chat.caper.android.model.ChatMessage
import chat.caper.android.model.InvitePreview
import chat.caper.android.model.OfficialSpace
import chat.caper.android.model.SpaceDetail
import chat.caper.android.model.SpaceList
import chat.caper.android.model.UnreadChannel
import java.time.ZoneId
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class JoinMessagesTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val zone = ZoneId.of("America/Los_Angeles")

    private fun join(id: String, createdAt: String, name: String = "Ana") =
        ChatMessage(id, "channel00001", id.filter { it.isDigit() }.ifEmpty { "1" }, ChatAuthor("$name-account", name, false),
            ChatContent(1, "text", "joined the space.", event = "joined"), createdAt, "client-$id")
    private fun text(id: String, createdAt: String, name: String = "Ana") =
        ChatMessage(id, "channel00001", id.filter { it.isDigit() }.ifEmpty { "1" }, ChatAuthor("$name-account", name, false),
            ChatContent(1, "text", "hello"), createdAt, "client-$id")

    @Test fun `a join never groups with the messages around it`() {
        val joined = join("j1", "2026-12-02T18:00:00Z")
        val next = text("m2", "2026-12-02T18:01:00Z")
        assertFalse(groupsWithPrevious(joined, next, inThread = false, zoneId = zone))
        assertFalse(groupsWithPrevious(text("m0", "2026-12-02T17:59:00Z"), joined, inThread = false, zoneId = zone))
        assertFalse(groupsWithPrevious(joined, join("j2", "2026-12-02T18:01:00Z"), inThread = false, zoneId = zone))
        assertFalse("a pending send under a join keeps its header", groupsWithPrevious(joined, joined.author.id, "2026-12-02T18:00:30Z", zoneId = zone))
        assertTrue(groupsWithPrevious(next, text("m3", "2026-12-02T18:02:00Z"), inThread = false, zoneId = zone))
    }

    @Test fun `a join is never editable by Up in an empty composer`() {
        val joined = join("j1", "2026-12-02T18:00:00Z")
        assertNull(lastEditableMessage(listOf(joined), joined.author.id))
        val first = text("m1", "2026-12-02T17:59:00Z")
        assertEquals("m1", lastEditableMessage(listOf(first, joined), joined.author.id)?.id)
    }

    @Test fun `a join is never the New messages divider`() {
        val messages = listOf(join("j1", "2026-12-02T18:00:00Z", "Ben"), text("m2", "2026-12-02T18:01:00Z", "Cara"))
        assertEquals("m2", channelNewMessagesId(messages, UnreadChannel("channel00001", "2", "0"), false, emptySet(), "self"))
        assertNull(channelNewMessagesId(messages.take(1), UnreadChannel("channel00001", "1", "0"), false, emptySet(), "self"))
    }

    @Test fun `official, joinChannelId and content event decode with legacy defaults`() {
        val list = json.decodeFromString<SpaceList>("""{"spaces":[
            {"id":"space0000001","name":"Caper","ownerId":"owner0000001","official":true},
            {"id":"space0000002","name":"Friends","ownerId":"owner0000001"}],
            "limits":{"ownedSpaces":20,"totalSpaces":100,"channelsPerSpace":100}}""")
        assertEquals(listOf(true, false), list.spaces.map { it.official })

        val detail = json.decodeFromString<SpaceDetail>("""{"space":{"id":"space0000001","name":"Caper","official":true},
            "channels":[],"members":[],"joinChannelId":"channel00001"}""")
        assertTrue(detail.space.official)
        assertEquals("channel00001", detail.joinChannelId)
        assertNull(json.decodeFromString<SpaceDetail>("""{"space":{"id":"space0000001","name":"Caper"},"channels":[],"members":[],"joinChannelId":null}""").joinChannelId)
        assertNull(json.decodeFromString<SpaceDetail>("""{"space":{"id":"space0000001","name":"Caper"},"channels":[],"members":[]}""").joinChannelId)

        val message = json.decodeFromString<ChatMessage>("""{"id":"message00001","channelId":"channel00001","seq":"7",
            "author":{"id":"ana000000001","name":"Ana","isGuest":false},
            "content":{"version":1,"type":"text","text":"joined the space.","event":"joined"},
            "createdAt":"2026-12-02T18:00:00Z","clientMessageId":"client-1"}""")
        assertEquals("joined", message.content.event)
        assertTrue(isJoin(message))
        assertFalse(isJoin(message.copy(content = message.content.copy(event = null))))

        val preview = json.decodeFromString<InvitePreview>("""{"code":"caper","space":{"name":"Caper","official":true},
            "inviter":{"username":"caper","displayName":"Caper"},"memberCount":3}""")
        assertTrue(preview.space.official)

        val offer = json.decodeFromString<OfficialSpace>("""{"space":{"id":"space0000001","name":"Caper","ownerId":"owner0000001","official":true},
            "memberCount":12,"member":false,"offer":true}""")
        assertTrue(offer.offer && offer.space!!.official)
        assertEquals(12, offer.memberCount)
        val none = json.decodeFromString<OfficialSpace>("""{"space":null}""")
        assertNull(none.space)
        assertFalse(none.offer)
    }
}
