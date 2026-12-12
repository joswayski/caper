package chat.caper.android.data

import chat.caper.android.model.*
import java.time.ZoneOffset
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.*
import org.junit.Test

class CallRecordsTest {
    private val start = "2026-11-30T21:22:00Z"
    private val open = MessageCall(endedAt = null, answered = false)
    private val record = ChatMessage(
        "message00000001", "channel00001", "3", ChatAuthor("caller", "Maya", false),
        ChatContent(1, "text", "started a call."), start, "client", call = open,
    )
    private fun update(call: MessageCall, seq: String = "9", messageId: String = record.id) =
        MessageCallUpdate("message.call", 1, "channel00001", seq, messageId, call)

    @Test fun `durations round down to whole minutes and hours`() {
        assertEquals("a few seconds", callDurationLabel(-5))
        assertEquals("a few seconds", callDurationLabel(0))
        assertEquals("a few seconds", callDurationLabel(59))
        assertEquals("1 minute", callDurationLabel(60))
        assertEquals("1 minute", callDurationLabel(119))
        assertEquals("20 minutes", callDurationLabel(20 * 60 + 30))
        assertEquals("59 minutes", callDurationLabel(3599))
        assertEquals("1 hour", callDurationLabel(3600))
        assertEquals("1 hour 1 minute", callDurationLabel(3660))
        assertEquals("1 hour 5 minutes", callDurationLabel(3900))
        assertEquals("2 hours", callDurationLabel(7200 + 59))
        assertEquals("3 hours 12 minutes", callDurationLabel(3 * 3600 + 12 * 60))
    }

    @Test fun `each state reads its sentence and tone`() {
        fun line(call: MessageCall, viewer: String?) = callRecordLine(call, "Maya", "caller", viewer, start)
        assertEquals(CallRecordLine("", "Maya", " started a call.", CallRecordTone.LIVE), line(open, "caller"))
        assertEquals(CallRecordLine("", "Maya", " started a call.", CallRecordTone.LIVE), line(open, "peer"))
        val answered = MessageCall("2026-11-30T21:42:00.900+00:00", answered = true)
        assertEquals("Maya started a call that lasted 20 minutes.", line(answered, "peer").sentence)
        assertEquals(CallRecordTone.ENDED, line(answered, "caller").tone)
        assertEquals("Maya started a call that lasted a few seconds.", line(MessageCall("2026-11-30T21:22:12Z", true), "peer").sentence)
        assertEquals("a clock skew never goes negative", "Maya started a call that lasted a few seconds.",
            line(MessageCall("2026-11-30T21:21:00Z", true), "peer").sentence)
        val missed = MessageCall("2026-11-30T21:23:00Z", answered = false)
        assertEquals(CallRecordLine("", "Maya", " started a call. No answer.", CallRecordTone.ENDED), line(missed, "caller"))
        assertEquals(CallRecordLine("You missed a call from ", "Maya", ".", CallRecordTone.MISSED), line(missed, "peer"))
        assertEquals("You missed a call from Maya.", line(missed, null).sentence)
    }

    @Test fun `an update replaces only the call and an ended call never reopens`() {
        val decorated = record.copy(reactions = listOf(MessageReaction("👍", listOf("peer"))), reactionSeq = "5")
        val ended = MessageCall("2026-11-30T21:42:00Z", answered = true)
        val merged = mergeCall(decorated, update(ended))
        assertEquals(decorated.copy(call = ended), merged)
        assertSame("other messages are untouched", decorated, mergeCall(decorated, update(ended, messageId = "message00000002")))
        assertSame("a duplicate keeps the instance", merged, mergeCall(merged, update(ended)))
        assertSame(merged, mergeCall(merged, update(open)))
    }

    @Test fun `merging copies keeps the ended call whichever arrives first`() {
        val ended = record.copy(call = MessageCall("2026-11-30T21:42:00Z", answered = false))
        assertEquals(ended.call, newerCall(record, ended).call)
        assertSame(ended, newerCall(ended, record))
        assertEquals(ended.call, mergeMessages(listOf(ended), listOf(record), mutableMapOf()).single().call)
        assertEquals(ended.call, mergeMessages(listOf(record), listOf(ended), mutableMapOf()).single().call)
        val refreshed = ChatHistory(listOf(record), cursor = "9", hasMore = false)
        assertEquals(ended.call, recoverHistory(listOf(ended), false, "9", refreshed).messages.single().call)
    }

    @Test fun `a call record never groups and the next message starts a new group`() {
        val zone = ZoneOffset.UTC
        val before = record.copy(id = "message00000000", seq = "2", call = null, createdAt = "2026-11-30T21:21:00Z")
        val after = record.copy(id = "message00000002", seq = "4", call = null, createdAt = "2026-11-30T21:23:00Z")
        assertTrue(groupsWithPrevious(before, after, inThread = false, zoneId = zone))
        assertFalse(groupsWithPrevious(before, record, inThread = false, zoneId = zone))
        assertFalse(groupsWithPrevious(record, after, inThread = false, zoneId = zone))
        assertFalse("a pending send under a call record keeps its header",
            groupsWithPrevious(record, "caller", "2026-11-30T21:23:00Z", zoneId = zone))
    }

    @Test fun `event validation`() {
        fun event(seq: String = "2", channel: String = "channel", type: String = "message.call", schema: Int = 1, endedAt: String = "\"2026-11-30T21:42:00+00:00\"") =
            Json.parseToJsonElement(
                """{"type":"$type","schemaVersion":$schema,"channelId":"$channel","seq":"$seq","messageId":"message","call":{"endedAt":$endedAt,"answered":true,"later":1},"futureTopLevel":true}""",
            ).jsonObject
        assertEquals("2", callSequence(event(), "channel"))
        assertEquals("2", callSequence(event(endedAt = "null"), "channel"))
        assertThrows(IllegalArgumentException::class.java) { callSequence(event(channel = "other"), "channel") }
        assertThrows(IllegalArgumentException::class.java) { callSequence(event("02"), "channel") }
        assertThrows(IllegalArgumentException::class.java) { callSequence(event(schema = 2), "channel") }
        assertThrows(IllegalArgumentException::class.java) { callSequence(event(type = "message.pin"), "channel") }
        assertThrows(IllegalArgumentException::class.java) { callSequence(event(endedAt = "\"soon\""), "channel") }
    }

    @Test fun `gateway sequences message call like attachments`() {
        val server = MockWebServer()
        val incoming = ArrayBlockingQueue<String>(4)
        val opened = ArrayBlockingQueue<WebSocket>(1)
        server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { opened.add(webSocket); webSocket.send("""{"type":"hello","serverTime":1}""") }
            override fun onMessage(webSocket: WebSocket, text: String) { incoming.add(text) }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(code, reason) }
        }))
        val deliveries = ArrayBlockingQueue<String>(8)
        val gateway = GatewayClient(server.url("/").toString().trimEnd('/'), null, "channel", "0",
            onMessage = { deliveries.add("message:${it.seq}:${it.call}") },
            onCall = { deliveries.add("call:${it.seq}:${it.messageId}:${it.call}") },
            onAccessDenied = {}, onResync = {})
        var socket: WebSocket? = null
        try {
            gateway.start()
            socket = opened.poll(2, TimeUnit.SECONDS) ?: throw AssertionError("socket did not open")
            assertEquals("heartbeat", Json.parseToJsonElement(incoming.poll(2, TimeUnit.SECONDS)!!).jsonObject["type"]?.jsonPrimitive?.content)
            val sub = Json.parseToJsonElement(incoming.poll(2, TimeUnit.SECONDS)!!).jsonObject.getValue("id").jsonPrimitive.content
            socket.send("""{"type":"subscribed","id":"$sub"}""")
            socket.send("""{"type":"event","id":"$sub","event":{"type":"message.created","seq":"1","message":{"id":"message00000001","channelId":"channel","seq":"1","author":{"id":"author","name":"A","isGuest":false},"content":{"version":1,"type":"text","text":"started a call."},"createdAt":"2026-01-01T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000001","call":{"endedAt":null,"answered":false}}}}""")
            socket.send("""{"type":"event","id":"$sub","event":{"type":"message.call","schemaVersion":1,"channelId":"channel","seq":"2","messageId":"message00000001","call":{"endedAt":"2026-01-01T00:20:00+00:00","answered":true}}}""")
            socket.send("""{"type":"event","id":"$sub","event":{"type":"message.created","seq":"3","message":{"id":"message00000003","channelId":"channel","seq":"3","author":{"id":"author","name":"A","isGuest":false},"content":{"version":1,"type":"text","text":"hi"},"createdAt":"2026-01-01T00:21:00Z","clientMessageId":"00000000-0000-4000-8000-000000000003"}}}""")
            assertEquals("message:1:${MessageCall(null, false)}", deliveries.poll(2, TimeUnit.SECONDS))
            assertEquals("call:2:message00000001:${MessageCall("2026-01-01T00:20:00+00:00", true)}", deliveries.poll(2, TimeUnit.SECONDS))
            assertEquals("message:3:null", deliveries.poll(2, TimeUnit.SECONDS))
            assertNull(deliveries.poll(250, TimeUnit.MILLISECONDS))
            assertEquals(GatewayStatus.LIVE, gateway.status.value)
        } finally {
            socket?.close(1000, "done")
            gateway.close()
            server.close()
        }
    }
}
