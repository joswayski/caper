package chat.caper.android.data

import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString

/**
 * Live dictation (`/api/dictation/live`): the microphone streams to the API, which sends back the
 * words so far while the person speaks ([onText], on OkHttp's thread). Audio sent before the
 * socket opens waits (up to [BACKLOG_FRAMES]); any failure ends live mode, never the recording,
 * and [finish] answers null so the recording is posted instead. Thread-safe.
 */
class LiveDictation internal constructor(private val onText: (String) -> Unit) : WebSocketListener() {
    private var socket: WebSocket? = null
    private var open = false
    private var backlog: ArrayList<ByteString>? = ArrayList()
    private var finishing = false
    private val result = CompletableDeferred<String?>()

    /** Called once with the socket [this] listens to. */
    @Synchronized internal fun attach(socket: WebSocket) {
        this.socket = socket
        if (result.isCompleted) socket.cancel()
    }

    /** 16 kHz mono 16-bit samples (100 ms at a time). */
    @Synchronized fun send(pcm: ShortArray) {
        if (result.isCompleted || finishing) return
        val frame = pcmFrame(pcm)
        val ready = socket?.takeIf { open }
        val waiting = backlog
        when {
            ready != null -> if (!ready.send(frame)) settle(null)
            waiting != null && waiting.size < BACKLOG_FRAMES -> waiting.add(frame)
            // Too long to connect: the recording is sent at Done instead.
            else -> settle(null)
        }
    }

    /** Done: every word (empty: no speech), or null when the recording has to be sent instead. */
    suspend fun finish(): String? {
        synchronized(this) {
            if (!finishing && !result.isCompleted) {
                finishing = true
                if (open) socket?.send(DONE)
            }
        }
        return try { withTimeoutOrNull(FINISH_MS) { result.await() } }
        finally { settle(null) }
    }

    /** Discards: nothing more is shown or kept. */
    fun close() = settle(null)

    @Synchronized private fun settle(text: String?) {
        if (!result.complete(text)) return
        backlog = null
        socket?.let { if (open) it.close(1000, null) else it.cancel() }
    }

    @Synchronized override fun onOpen(webSocket: WebSocket, response: Response) {
        if (result.isCompleted) return
        open = true
        backlog?.forEach { webSocket.send(it) }
        backlog = null
        if (finishing) webSocket.send(DONE)
    }

    override fun onMessage(webSocket: WebSocket, text: String) {
        val message = runCatching { Json.parseToJsonElement(text) as? JsonObject }.getOrNull() ?: return
        val type = (message["type"] as? JsonPrimitive)?.takeIf { it.isString }?.content
        val words = (message["text"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
        when (type) {
            "text" -> if (synchronized(this) { !finishing && !result.isCompleted }) onText(words)
            "done" -> settle(words.trim())
            "failed" -> settle(null)
        }
    }

    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) = settle(null)
    override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = settle(null)
    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = settle(null)

    companion object {
        /** After Done, the last phrase gets this long before the recording is sent instead. */
        const val FINISH_MS = 15_000L
        /** Audio held while the socket opens: 10 s of 100 ms frames. */
        const val BACKLOG_FRAMES = 100
        private const val DONE = """{"type":"done"}"""

        /** [samples] as 16-bit little-endian PCM, the socket's binary frame. */
        fun pcmFrame(samples: ShortArray): ByteString {
            val bytes = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
            bytes.asShortBuffer().put(samples)
            return bytes.array().toByteString()
        }
    }
}
