package chat.caper.android.data

import chat.caper.android.model.ProfileEvent
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.*
import kotlinx.serialization.json.*
import okhttp3.*

/**
 * The account-wide [PROFILES_SUBSCRIPTION] feed on its own gateway socket, like Apple's
 * `profileGateway`: profile and space changes arrive with no conversation open (DMs only, the
 * Feedback inbox, a space with no joined channel) and through channel switches. Reconnects with
 * backoff and follows a `migrating` handoff. No replay: refetches repair what a gap missed, and
 * an event applied twice (both sockets during a handoff) changes nothing. Stops for good when
 * the gateway refuses the kind (an older gateway) or the sign-in.
 *
 * The same socket carries the account's [NOTIFICATIONS_SUBSCRIPTION]: each event calls [onNotification] with its
 * fields as strings, the same keys as an FCM push's data (the app refreshes unread state and rings DM calls), and [onNotificationsLive] reports whether it is subscribed, so timer polls can slow
 * down while it is. A gateway that refuses that kind only leaves it off.
 */
class ProfileFeedClient(
    private val baseUrl: String, private val token: String, private val onProfile: (ProfileEvent) -> Unit,
    private val onNotification: (Map<String, String>) -> Unit = {}, private val onNotificationsLive: (Boolean) -> Unit = {},
    /** Each time a socket's profiles subscription is ready (first connect, reconnects, handoffs): reload what has no replay. */
    private val onProfilesReady: () -> Unit = {},
    private val json: Json = Json { ignoreUnknownKeys = true },
    private val client: OkHttpClient = SharedHttpClient.webSocket,
    private val helloTimeoutMs: Long = 10_000, private val receiveTimeoutMs: Long = 30_000,
    private val heartbeatIntervalMs: Long = 10_000,
) : AutoCloseable {
    private class Stream(val socket: WebSocket) {
        var hello = false; var subscribed = false; var notifications = false; var notificationsSettled = false
        var heartbeat: Job? = null; var watchdog: Job? = null
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var active: Stream? = null
    /** A `migrating` replacement; takes over once subscribed. */
    private var candidate: Stream? = null
    private var reconnect: Job? = null
    private var candidateRetry: Job? = null
    private var activityJob: Job? = null
    private var closed = false
    private var attempts = 0
    @Volatile private var lastActivityAt = System.currentTimeMillis()
    @Volatile private var idleTimeoutMs = 600_000L
    private var live = false

    fun start() = open(false)
    /** Heartbeats and activity frames carry activity age like the conversation socket's, so presence reads the same. */
    fun reportActivity() {
        val now = System.currentTimeMillis()
        val wasIdle = now - lastActivityAt >= idleTimeoutMs
        lastActivityAt = now
        synchronized(this) {
            val stream = active?.takeIf { it.hello } ?: return
            if (wasIdle) {
                activityJob?.cancel()
                activityJob = null
                stream.socket.send("""{"type":"activity","activityAgeMs":0}""")
                return
            }
            if (activityJob?.isActive == true) return
            activityJob = scope.launch {
                delay(1_000)
                synchronized(this@ProfileFeedClient) {
                    activityJob = null
                    val current = active?.takeIf { it.hello } ?: return@synchronized
                    val age = (System.currentTimeMillis() - lastActivityAt).coerceAtLeast(0)
                    current.socket.send("""{"type":"activity","activityAgeMs":$age}""")
                }
            }
        }
    }

    @Synchronized private fun open(replacement: Boolean) {
        if (closed || (if (replacement) candidate else active) != null) return
        val request = Request.Builder().url(baseUrl.replaceFirst("https://", "wss://").replaceFirst("http://", "ws://") + "/api/chat/events")
            .header("Authorization", "Bearer $token").build()
        val stream = Stream(client.newWebSocket(request, listener))
        if (replacement) candidate = stream else active = stream
        armWatchdog(stream, helloTimeoutMs)
    }

    private val listener = object : WebSocketListener() {
        override fun onMessage(ws: WebSocket, text: String) {
            val stream = find(ws) ?: return
            if (text.length > 256 * 1024) return fail(stream, false)
            runCatching { receive(stream, json.parseToJsonElement(text).jsonObject) }.onFailure { fail(stream, false) }
        }
        override fun onClosing(ws: WebSocket, code: Int, reason: String) { find(ws)?.let { fail(it, false) } }
        override fun onClosed(ws: WebSocket, code: Int, reason: String) { find(ws)?.let { fail(it, false) } }
        override fun onFailure(ws: WebSocket, error: Throwable, response: Response?) {
            find(ws)?.let { fail(it, response?.code in setOf(401, 403, 404)) }
        }
    }
    @Synchronized private fun find(ws: WebSocket) = listOfNotNull(active, candidate).find { it.socket === ws }

    private fun receive(s: Stream, frame: JsonObject) {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) {
            if (s !== active && s !== candidate) return
            when (frame["type"]?.jsonPrimitive?.content) {
                "hello" -> {
                    require(!s.hello); s.hello = true
                    frame["idleTimeoutSeconds"]?.jsonPrimitive?.content?.toLongOrNull()?.let { idleTimeoutMs = it * 1_000 }
                    val initialAge = (System.currentTimeMillis() - lastActivityAt).coerceAtLeast(0)
                    s.socket.send("""{"type":"heartbeat","activityAgeMs":$initialAge}""")
                    s.socket.send(PROFILES_SUBSCRIBE)
                    s.socket.send(NOTIFICATIONS_SUBSCRIBE)
                    s.heartbeat = scope.launch {
                        while (true) {
                            delay(heartbeatIntervalMs)
                            val age = (System.currentTimeMillis() - lastActivityAt).coerceAtLeast(0)
                            if (!s.socket.send("""{"type":"heartbeat","activityAgeMs":$age}""")) {
                                fail(s, false)
                                break
                            }
                        }
                    }
                    armWatchdog(s, receiveTimeoutMs)
                }
                "heartbeat" -> armWatchdog(s, receiveTimeoutMs)
                "migrating" -> if (s === active) open(true) else failLocked(s, false, callbacks)
                "subscribed" -> when (frame["id"]?.jsonPrimitive?.content) {
                    PROFILES_SUBSCRIPTION -> {
                        s.subscribed = true; attempts = 0
                        if (s === candidate) maybePromoteLocked(s, callbacks)
                        else {
                            publishLiveLocked(callbacks)
                            callbacks.add { onProfilesReady() }
                        }
                    }
                    NOTIFICATIONS_SUBSCRIPTION -> {
                        s.notifications = true
                        s.notificationsSettled = true
                        if (s === candidate) maybePromoteLocked(s, callbacks)
                        else publishLiveLocked(callbacks)
                    }
                }
                "event" -> when (frame["id"]?.jsonPrimitive?.content) {
                    PROFILES_SUBSCRIPTION -> if (s === active) frame["event"]?.jsonObject?.let { ev ->
                        if ((ev["type"] as? JsonPrimitive)?.content == "resync_required") {
                            callbacks.add { onProfilesReady() }
                        } else {
                            profileEvent(ev, json)?.let { parsed -> callbacks.add { onProfile(parsed) } }
                        }
                    }
                    // A handoff's two sockets may both deliver it; the refresh it starts coalesces.
                    NOTIFICATIONS_SUBSCRIPTION -> {
                        val fields = frame["event"]?.let { it as? JsonObject }?.notificationFields().orEmpty()
                        callbacks.add { onNotification(fields) }
                    }
                }
                "error" -> if (frame["id"]?.jsonPrimitive?.content == PROFILES_SUBSCRIPTION) {
                    // A client error (an older gateway's unknown kind, a sign-in that ended) is final; an outage retries.
                    val status = frame["status"]?.jsonPrimitive?.content?.toIntOrNull() ?: 0
                    failLocked(s, status in 400..499, callbacks)
                } else if (frame["id"]?.jsonPrimitive?.content == NOTIFICATIONS_SUBSCRIPTION) {
                    s.notifications = false
                    s.notificationsSettled = true
                    if (s === candidate) maybePromoteLocked(s, callbacks)
                    else publishLiveLocked(callbacks)
                }
            }
        }
        callbacks.forEach { it() }
    }

    private fun maybePromoteLocked(s: Stream, callbacks: MutableList<() -> Unit>) {
        if (s !== candidate || !s.subscribed) return
        if (active?.notifications == true && !s.notificationsSettled) return
        val old = active
        active = s
        candidate = null
        candidateRetry?.cancel()
        candidateRetry = null
        old?.let { dispose(it, "migration complete", graceful = true) }
        publishLiveLocked(callbacks)
        callbacks.add { onProfilesReady() }
    }

    /** Live while the socket in use holds the notifications subscription. */
    private fun publishLiveLocked(callbacks: MutableList<() -> Unit>) {
        val now = !closed && active?.notifications == true
        if (now != live) {
            live = now
            callbacks.add { onNotificationsLive(now) }
        }
    }

    private fun armWatchdog(s: Stream, timeout: Long) { s.watchdog?.cancel(); s.watchdog = scope.launch { delay(timeout); fail(s, false) } }
    private fun dispose(s: Stream, reason: String, graceful: Boolean = false) {
        s.heartbeat?.cancel(); s.watchdog?.cancel()
        if (!s.socket.close(1000, reason) || !graceful) s.socket.cancel()
    }

    private fun nextBackoffLocked(): Long {
        val base = (250L shl attempts.coerceAtMost(7)).coerceAtMost(30_000); attempts++
        return (base * (0.75 + kotlin.random.Random.nextDouble() * 0.5)).toLong()
    }

    private fun fail(s: Stream, terminal: Boolean) {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) { failLocked(s, terminal, callbacks) }
        callbacks.forEach { it() }
    }

    private fun failLocked(s: Stream, terminal: Boolean, callbacks: MutableList<() -> Unit>) {
        if (terminal) { if (s === active || s === candidate) closeLocked(callbacks); return }
        if (s === candidate) {
            candidate = null
            dispose(s, "candidate failed")
            if (!closed && active != null && candidateRetry?.isActive != true) {
                val wait = nextBackoffLocked()
                candidateRetry = scope.launch {
                    delay(wait)
                    synchronized(this@ProfileFeedClient) { candidateRetry = null }
                    open(true)
                }
            }
            return
        }
        if (s !== active) return
        active = null; dispose(s, "stream failed")
        // A handoff in progress carries on as the live socket; it subscribes on its own hello.
        candidate?.let { active = it; candidate = null; candidateRetry?.cancel(); candidateRetry = null; publishLiveLocked(callbacks); return }
        publishLiveLocked(callbacks)
        if (closed || reconnect?.isActive == true) return
        val wait = nextBackoffLocked()
        reconnect = scope.launch { delay(wait); synchronized(this@ProfileFeedClient) { reconnect = null }; open(false) }
    }

    private fun closeLocked(callbacks: MutableList<() -> Unit>) {
        closed = true; reconnect?.cancel(); candidateRetry?.cancel(); activityJob?.cancel(); activityJob = null
        listOfNotNull(active, candidate).forEach { dispose(it, "signed out") }
        active = null; candidate = null; scope.cancel()
        publishLiveLocked(callbacks)
    }

    override fun close() {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) { closeLocked(callbacks) }
        callbacks.forEach { it() }
    }
}

/** A notification event's top-level values as strings (nulls, objects and arrays left out), like a push's data. */
internal fun JsonObject.notificationFields(): Map<String, String> =
    mapNotNull { (key, value) -> (value as? JsonPrimitive)?.takeIf { it !is JsonNull }?.let { key to it.content } }.toMap()
