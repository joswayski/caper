package chat.caper.android.data

import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.ByteString
import okio.ByteString.Companion.toByteString
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

/** Live dictation against a scripted `/api/dictation/live` (real sockets, so no virtual time). */
class LiveDictationTest {
    private val server = MockWebServer()
    private val received = LinkedBlockingQueue<Any>()
    private val words = LinkedBlockingQueue<String>()

    @After fun close() { server.close() }

    /** The API's side: [onOpen] and [onDone] answer; everything the client sends lands in [received]. */
    private fun script(onOpen: (WebSocket) -> Unit = {}, onDone: (WebSocket) -> Unit = {}) {
        server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) = onOpen(webSocket)
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) { received += bytes }
            override fun onMessage(webSocket: WebSocket, text: String) { received += text; if (text == """{"type":"done"}""") onDone(webSocket) }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { received += "closed"; webSocket.close(1000, null) }
        }))
    }

    private fun open() = CaperApi(baseUrl = server.url("/").toString()).liveDictation("account-secret") { words += it }

    @Test fun `audio from before the socket opened goes first, the words so far show, and Done answers the final words`() = runBlocking {
        script(
            onOpen = { it.send("""{"type":"text","text":"TEST"}""") },
            onDone = {
                // Words still arriving after Done are not shown; the final answer is.
                it.send("""{"type":"text","text":"TEST FIXTURE"}""")
                it.send("""{"type":"done","text":" TEST FIXTURE dictated "}""")
                it.close(1000, null)
            },
        )
        val live = open()
        live.send(shortArrayOf(1, -2))
        live.send(shortArrayOf(0x0102, Short.MIN_VALUE))
        assertEquals("TEST", words.poll(5, TimeUnit.SECONDS))
        assertEquals("TEST FIXTURE dictated", live.finish())
        assertEquals(byteArrayOf(1, 0, -2, -1).toByteString(), received.poll(5, TimeUnit.SECONDS))
        assertEquals(byteArrayOf(2, 1, 0, -128).toByteString(), received.poll(5, TimeUnit.SECONDS))
        assertEquals("""{"type":"done"}""", received.poll(5, TimeUnit.SECONDS))
        assertTrue(words.isEmpty())
        val upgrade = server.takeRequest()
        assertEquals("/api/dictation/live", upgrade.path)
        assertEquals("Bearer account-secret", upgrade.getHeader("Authorization"))
    }

    @Test fun `no speech is an empty answer, not a reason to send the recording`() = runBlocking {
        script(onDone = { it.send("""{"type":"done","text":""}""") })
        val live = open()
        live.send(ShortArray(1_600))
        assertEquals("", live.finish())
    }

    @Test fun `a failed phrase, a dropped socket or a refused upgrade sends the recording instead`() = runBlocking {
        script(onDone = { it.send("""{"type":"failed"}""") })
        assertNull(open().finish())

        script(onOpen = { it.close(1011, null) })
        val dropped = open()
        dropped.send(ShortArray(1_600))
        assertNull(dropped.finish())

        server.enqueue(MockResponse().setResponseCode(503).setBody("""{"error":"Dictation isn't available right now."}"""))
        val refused = open()
        refused.send(ShortArray(1_600))
        assertNull(refused.finish())
    }

    @Test fun `audio past the backlog while the socket opens ends live mode`() = runBlocking {
        // Never answers the upgrade.
        server.enqueue(MockResponse().setHeadersDelay(1, TimeUnit.MINUTES))
        val live = open()
        repeat(LiveDictation.BACKLOG_FRAMES + 1) { live.send(ShortArray(1_600)) }
        assertNull(live.finish())
    }

    @Test fun `closing discards the session`() = runBlocking {
        script()
        val live = open()
        live.send(ShortArray(1_600))
        assertTrue(received.poll(5, TimeUnit.SECONDS) is ByteString)
        live.close()
        assertEquals("closed", received.poll(5, TimeUnit.SECONDS))
        assertNull(live.finish())
    }
}
