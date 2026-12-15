package chat.caper.android.data

import chat.caper.android.model.*
import java.math.BigInteger
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.*
import okhttp3.*

internal fun reactionSequence(event: JsonObject, channelId: String): String {
    return profileJson.decodeFromJsonElement(ReactionUpdate.serializer(), event).validated(channelId).seq
}
internal fun pinSequence(event: JsonObject, channelId: String): String =
    profileJson.decodeFromJsonElement(PinUpdate.serializer(), event).validated(channelId).seq

/**
 * [GatewayClient.watchExtraPresence]'s most subscriptions. A connection allows 32 and closes past that:
 * chat, profiles, presence and up to 24 voice channels ([GatewayClient.watchMedia]) leave room for these 4.
 */
internal const val MAX_EXTRA_PRESENCE = EXTRA_WATCHED / PRESENCE_CHUNK
/** The fixed ID of the account-wide `profiles` subscription. */
internal const val PROFILES_SUBSCRIPTION = "profiles"
internal const val PROFILES_SUBSCRIBE = """{"type":"subscribe","id":"$PROFILES_SUBSCRIPTION","kind":"profiles"}"""
/** The account's notification events, carried by [ProfileFeedClient]'s socket. */
internal const val NOTIFICATIONS_SUBSCRIPTION = "notifications"
internal const val NOTIFICATIONS_SUBSCRIBE = """{"type":"subscribe","id":"$NOTIFICATIONS_SUBSCRIPTION","kind":"notifications"}"""
private val profileJson = Json { ignoreUnknownKeys = true }

/**
 * One `profiles` event: `profile.updated` (a person), `space.updated`, `space.permissions`, `notifications.updated`
 * (your account-level notification settings), `draft.updated` (one of your synced drafts) or
 * `scheduled.updated` (one of your scheduled messages).
 * Unknown types and malformed payloads are null, never fatal; absent picture or icon fields mean
 * it was removed.
 */
internal fun profileEvent(event: JsonObject, json: Json = profileJson): ProfileEvent? = runCatching {
    when ((event["type"] as? JsonPrimitive)?.content) {
        "notifications.updated" -> (event.getValue("settings") as JsonObject)
            .let { json.decodeFromJsonElement(NotificationSettings.serializer(), it) }
            .normalized().let { ProfileEvent.NotificationsChanged(it.copy(overrides = emptyList())) }
        "profile.updated" -> json.decodeFromJsonElement(ProfilePerson.serializer(), event.getValue("person"))
            .takeIf { it.id.isNotEmpty() }?.let { ProfileEvent.Person(it) }
        "space.updated" -> json.decodeFromJsonElement(Space.serializer(), event.getValue("space"))
            .takeIf { it.id.isNotEmpty() && it.name.isNotEmpty() }?.let { ProfileEvent.SpaceChanged(it) }
        "space.permissions" -> (event.getValue("spaceId") as JsonPrimitive).takeIf { it.isString && it.content.isNotEmpty() }
            ?.let { ProfileEvent.SpacePermissions(it.content) }
        "direct.updated" -> (event.getValue("conversationId") as JsonPrimitive).takeIf { it.isString && it.content.isNotEmpty() }
            ?.let { ProfileEvent.DirectUpdated(it.content) }
        "read.updated" -> (event.getValue("channelId") as JsonPrimitive).takeIf { it.isString && it.content.isNotEmpty() }
            ?.let { channel ->
                val spaceId = (event["spaceId"] as? JsonPrimitive)?.takeIf { it.isString && it.content.isNotEmpty() }?.content
                val threadRootId = (event["threadRootId"] as? JsonPrimitive)?.takeIf { it.isString && it.content.isNotEmpty() }?.content
                ProfileEvent.ReadUpdated(spaceId, channel.content, threadRootId)
            }
        "draft.updated" -> json.decodeFromJsonElement(ServerDraft.serializer(), event.getValue("draft"))
            .takeIf { it.channelId.isNotEmpty() && it.threadRootId?.isEmpty() != true && it.updatedAt.isNotEmpty() }
            ?.let { ProfileEvent.DraftUpdated(it) }
        "scheduled.updated" -> json.decodeFromJsonElement(ScheduledMessage.serializer(), event.getValue("scheduled"))
            .takeIf { it.id.isNotEmpty() && it.channelId.isNotEmpty() && it.status.isNotEmpty() }
            ?.let { ProfileEvent.ScheduledUpdated(it) }
        else -> null
    }
}.getOrNull()

class GatewayClient(
    private val baseUrl: String, private val token: String?, private val channelId: String,
    initialCursor: String, private val onMessage: (ChatMessage) -> Unit,
    private val onReaction: (ReactionUpdate) -> Unit = {},
    private val onAttachments: (AttachmentsUpdate) -> Unit = {},
    private val onAttachmentProgress: (AttachmentProgress) -> Unit = {},
    private val onEmbeds: (EmbedsUpdate) -> Unit = {},
    private val onPin: (PinUpdate) -> Unit = {},
    private val onForward: (ForwardUpdate) -> Unit = {},
    private val onEdit: (EditUpdate) -> Unit = {},
    private val onCall: (MessageCallUpdate) -> Unit = {},
    private val onTyping: (ChatAuthor, Boolean, String) -> Unit = { _, _, _ -> },
    private val onPresence: (PresenceSnapshot) -> Unit = {},
    /** A snapshot of one [watchExtraPresence] subscription: members past the space's first page, by id. */
    private val onExtraPresence: (PresenceSnapshot) -> Unit = {},
    private val onMedia: (String, List<Participant>, Long?) -> Unit = { _, _, _ -> },
    private val onMediaDenied: (String) -> Unit = {}, private val onMediaDisconnected: () -> Unit = {},
    private val onAccessDenied: () -> Unit, private val onResync: () -> Unit,
    /** Signed in: also subscribe to live profile and space changes ([PROFILES_SUBSCRIPTION]). */
    profiles: Boolean = false,
    private val onProfile: (ProfileEvent) -> Unit = {},
    private val json: Json = Json { ignoreUnknownKeys = true },
    private val client: OkHttpClient = SharedHttpClient.webSocket,
    private val helloTimeoutMs: Long = 10_000, private val receiveTimeoutMs: Long = 30_000,
    private val heartbeatIntervalMs: Long = 10_000, private val catchupTimeoutMs: Long = 15_000,
) : AutoCloseable {
    private data class Stream(
        val socket: WebSocket, var hello: Boolean = false, var chatSubscribed: Boolean = false,
        var chatPosition: String = "0", var chatReady: Boolean = false,
        val subscribed: MutableSet<String> = mutableSetOf(),
        val mediaPosition: MutableMap<String, Long> = mutableMapOf(),
        val mediaSeen: MutableSet<String> = mutableSetOf(),
        var pendingPresence: PresenceSnapshot? = null, var heartbeat: Job? = null,
        /** A candidate's [extraPresence] snapshots, applied once it takes over. */
        val pendingExtraPresence: MutableMap<String, PresenceSnapshot> = mutableMapOf(),
        var watchdog: Job? = null, var catchup: Job? = null,
    )
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val subscriptionId = UUID.randomUUID().toString()
    private var presenceSubscriptionId: String? = null
    private var presenceSpaceId: String? = null
    private var presenceUserIds = emptyList<String>()
    private var presenceAllMembers = false
    /** [watchExtraPresence]'s subscriptions: id to the member ids it watches, all in [extraPresenceSpaceId]. */
    private val extraPresence = mutableMapOf<String, List<String>>()
    private var extraPresenceSpaceId: String? = null
    private val mediaSubscriptions = mutableMapOf<String, String>()
    private val mediaRevisions = mutableMapOf<String, Long>()
    private var active: Stream? = null
    private var candidate: Stream? = null
    private var reconnect: Job? = null
    private var activityJob: Job? = null
    private var closed = false
    private var attempts = 0
    @Volatile private var lastActivityAt = System.currentTimeMillis()
    /** Cleared for good when an older gateway refuses the `profiles` kind: no retry loop, nothing torn down. */
    @Volatile private var profilesWanted = profiles && token != null
    @Volatile private var cursor = initialCursor
    @Volatile private var serverOffsetMs = 0L
    @Volatile private var idleTimeoutMs = 600_000L
    private val mutableStatus = MutableStateFlow(GatewayStatus.DISCONNECTED)
    val status: StateFlow<GatewayStatus> = mutableStatus

    fun start() = open(false)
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
                synchronized(this@GatewayClient) {
                    activityJob = null
                    val current = active?.takeIf { it.hello } ?: return@synchronized
                    val age = (System.currentTimeMillis() - lastActivityAt).coerceAtLeast(0)
                    current.socket.send("""{"type":"activity","activityAgeMs":$age}""")
                }
            }
        }
    }
    fun localPresence(now: Long = System.currentTimeMillis()) = when {
        mutableStatus.value != GatewayStatus.LIVE -> "offline"
        now - lastActivityAt >= idleTimeoutMs -> "idle"
        else -> "online"
    }

    /** Milliseconds until local presence transitions from online to idle, or null if already idle/offline. */
    fun msUntilIdle(now: Long = System.currentTimeMillis()): Long? = when {
        mutableStatus.value != GatewayStatus.LIVE -> null
        now - lastActivityAt >= idleTimeoutMs -> null
        else -> (idleTimeoutMs - (now - lastActivityAt)).coerceAtLeast(1_000L)
    }

    /** [force] subscribes again even when nothing changed, for a first snapshot that never came. */
    @Synchronized fun watchPresence(spaceId: String, userIds: List<String> = emptyList(), allMembers: Boolean = false, force: Boolean = false) {
        require(allMembers || userIds.size in 1..100) { "Presence supports 1 to 100 members." }
        if (!force && presenceSpaceId == spaceId && presenceUserIds == userIds.distinct() && presenceAllMembers == allMembers) return
        presenceAllMembers = allMembers
        val old = presenceSubscriptionId
        presenceSpaceId = spaceId; presenceUserIds = userIds.distinct(); presenceSubscriptionId = UUID.randomUUID().toString()
        streams().forEach { stream ->
            stream.pendingPresence = null
            if (stream.hello) old?.let { stream.socket.send("""{"type":"unsubscribe","id":"$it"}""") }
            old?.let { stream.subscribed.remove(it) }
            if (stream.hello) sendPresenceSubscription(stream.socket)
        }
    }

    /**
     * Live status by id for members past the space's first page, which `allMembers` covers: each of [groups]
     * (1 to 100 ids) is one subscription, at most [MAX_EXTRA_PRESENCE]. Unchanged groups keep their subscription;
     * an empty list stops them all. Their snapshots go to `onExtraPresence`.
     */
    @Synchronized fun watchExtraPresence(spaceId: String, groups: List<List<String>>) {
        require(groups.size <= MAX_EXTRA_PRESENCE && groups.all { it.size in 1..100 }) { "Too many presence subscriptions." }
        val desired = groups.map { it.distinct() }.distinct()
        val stale = if (spaceId != extraPresenceSpaceId) extraPresence.keys.toList() else extraPresence.filterValues { it !in desired }.keys.toList()
        stale.forEach { id ->
            extraPresence.remove(id)
            streams().forEach { s -> if (s.hello) s.socket.send("""{"type":"unsubscribe","id":"$id"}"""); s.subscribed.remove(id); s.pendingExtraPresence.remove(id) }
        }
        extraPresenceSpaceId = spaceId
        desired.filter { it !in extraPresence.values }.forEach { ids ->
            val id = UUID.randomUUID().toString(); extraPresence[id] = ids
            streams().filter { it.hello }.forEach { sendExtraPresenceSubscription(it.socket, id, ids) }
        }
    }

    fun watchMedia(channelIds: List<String>, demo: Boolean) {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) {
            require(channelIds.size <= 24)
            val desired = if (demo) listOf("") else channelIds.distinct().take(24)
            mediaSubscriptions.filterValues { it !in desired }.keys.toList().forEach { id ->
                streams().forEach { s -> if (s.hello) s.socket.send("""{"type":"unsubscribe","id":"$id"}"""); s.subscribed.remove(id); s.mediaPosition.remove(id) }
                val channel = mediaSubscriptions.remove(id)!!; mediaRevisions.remove(id)
                callbacks.add { onMedia(channel, emptyList(), null) }
            }
            desired.filter { it !in mediaSubscriptions.values }.forEach { channel ->
                val id = UUID.randomUUID().toString(); mediaSubscriptions[id] = channel
                streams().filter { it.hello }.forEach { sendMediaSubscription(it.socket, id, channel) }
            }
        }
        callbacks.forEach { it() }
    }

    private fun streams() = listOfNotNull(active, candidate)
    private fun sendMediaSubscription(ws: WebSocket, id: String, channel: String) = ws.send(buildJsonObject {
        put("type", "subscribe"); put("id", id); put("kind", "media"); if (channel.isNotEmpty()) put("channelId", channel)
    }.toString())

    @Synchronized private fun open(replacement: Boolean) {
        if (closed || if (replacement) candidate != null else active != null) return
        if (!replacement) mutableStatus.value = GatewayStatus.CONNECTING
        val request = Request.Builder().url(baseUrl.replaceFirst("https://", "wss://").replaceFirst("http://", "ws://") + "/api/chat/events")
            .apply { token?.let { header("Authorization", "Bearer $it") } }.build()
        val ws = client.newWebSocket(request, listener)
        val stream = Stream(ws, chatPosition = cursor)
        if (replacement) candidate = stream else active = stream
        armWatchdog(stream, helloTimeoutMs)
        if (replacement) stream.catchup = scope.launch { delay(catchupTimeoutMs); fail(stream, false) }
    }

    private val listener = object : WebSocketListener() {
        override fun onMessage(ws: WebSocket, text: String) {
            val stream = synchronized(this@GatewayClient) { streams().find { it.socket === ws } } ?: return
            if (text.length > 256 * 1024) return fail(stream, false)
            runCatching { receive(stream, json.parseToJsonElement(text).jsonObject) }.onFailure { fail(stream, false) }
        }
        override fun onClosing(ws: WebSocket, code: Int, reason: String) = findAndFail(ws, false)
        override fun onClosed(ws: WebSocket, code: Int, reason: String) = findAndFail(ws, false)
        override fun onFailure(ws: WebSocket, error: Throwable, response: Response?) {
            val denied = response?.code in setOf(401, 403, 404); findAndFail(ws, denied)
        }
    }
    private fun findAndFail(ws: WebSocket, terminal: Boolean) {
        val stream = synchronized(this) { streams().find { it.socket === ws } } ?: return
        fail(stream, terminal)
    }

    private fun receive(s: Stream, frame: JsonObject) {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) {
            if (s !== active && s !== candidate) return
            when (frame["type"]?.jsonPrimitive?.content) {
                "hello" -> {
                    require(!s.hello); s.hello = true; attempts = 0
                    serverOffsetMs = frame["serverTime"]?.jsonPrimitive?.content?.toLongOrNull()?.minus(System.currentTimeMillis()) ?: 0
                    frame["idleTimeoutSeconds"]?.jsonPrimitive?.content?.toLongOrNull()?.let { idleTimeoutMs = it * 1_000 }
                    s.chatPosition = cursor
                    val initialAge = (System.currentTimeMillis() - lastActivityAt).coerceAtLeast(0)
                    s.socket.send("""{"type":"heartbeat","activityAgeMs":$initialAge}""")
                    // `embeds`: this client draws link cards, so the gateway may send `message.embeds`.
                    s.socket.send("""{"type":"subscribe","id":"$subscriptionId","kind":"chat","channelId":"$channelId","after":"$cursor","embeds":true}""")
                    presenceSubscriptionId?.let { sendPresenceSubscription(s.socket) }
                    extraPresence.forEach { (id, ids) -> sendExtraPresenceSubscription(s.socket, id, ids) }
                    mediaSubscriptions.forEach { (id, channel) -> s.mediaPosition[id] = -1; sendMediaSubscription(s.socket, id, channel) }
                    if (profilesWanted) s.socket.send(PROFILES_SUBSCRIBE)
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
                "migrating" -> if (s === active) open(true) else failLocked(s, false, callbacks = callbacks)
                "subscribed" -> {
                    val id = frame["id"]?.jsonPrimitive?.content ?: return
                    if (id == subscriptionId) s.chatSubscribed = true else if (id == presenceSubscriptionId || id in mediaSubscriptions || id in extraPresence) s.subscribed.add(id)
                    if (s === active && id == subscriptionId) mutableStatus.value = GatewayStatus.LIVE
                    maybePromoteLocked(s, callbacks)
                }
                "event" -> receiveEventLocked(s, frame["id"]?.jsonPrimitive?.content ?: return, frame["event"]?.jsonObject ?: return, callbacks)
                "error" -> receiveErrorLocked(s, frame, callbacks)
            }
        }
        callbacks.forEach { it() }
    }

    private fun receiveEventLocked(s: Stream, id: String, event: JsonObject, callbacks: MutableList<() -> Unit>) {
        if (id == subscriptionId) when (event["type"]?.jsonPrimitive?.content) {
            "message.created" -> {
                val next = event["seq"]?.jsonPrimitive?.content ?: return
                val n = next.toBigIntegerOrNull() ?: error("Invalid sequence")
                val local = s.chatPosition.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == applied + BigInteger.ONE) {
                    val message = json.decodeFromJsonElement(ChatMessage.serializer(), event.getValue("message")).validated(channelId)
                    require(message.seq == next); cursor = next; callbacks.add { onMessage(message) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            "message.reactions" -> {
                val update = json.decodeFromJsonElement(ReactionUpdate.serializer(), event).validated(channelId)
                val next = update.seq
                val n = next.toBigIntegerOrNull() ?: error("Invalid sequence")
                val local = s.chatPosition.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == applied + BigInteger.ONE) {
                    cursor = next
                    callbacks.add { onReaction(update) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            "message.attachments" -> {
                val next = attachmentsSequence(event, channelId)
                val n = next.toBigIntegerOrNull() ?: error("Invalid sequence")
                val local = s.chatPosition.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == applied + BigInteger.ONE) {
                    val update = json.decodeFromJsonElement(AttachmentsUpdate.serializer(), event).validated(channelId)
                    cursor = next
                    callbacks.add { onAttachments(update) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            // A DM call record's final state, sequenced exactly like `message.attachments`.
            "message.call" -> {
                val next = callSequence(event, channelId)
                val n = next.toBigIntegerOrNull() ?: error("Invalid sequence")
                val local = s.chatPosition.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == applied + BigInteger.ONE) {
                    val update = json.decodeFromJsonElement(MessageCallUpdate.serializer(), event).validated(channelId)
                    cursor = next
                    callbacks.add { onCall(update) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            // Ephemeral and unsequenced like typing; a malformed one is dropped, never fatal.
            "attachment.progress" -> if (s === active) attachmentProgress(event, channelId)?.let { progress -> callbacks.add { onAttachmentProgress(progress) } }
            // Unsequenced too, and idempotent (applied only to its revision), so either stream of a handoff may deliver it.
            "message.embeds" -> embedsUpdate(event, channelId)?.let { update -> callbacks.add { onEmbeds(update) } }
            "message.pin" -> {
                val update = json.decodeFromJsonElement(PinUpdate.serializer(), event).validated(channelId)
                val next = update.seq
                val n = next.toBigIntegerOrNull() ?: error("Invalid sequence")
                val local = s.chatPosition.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigIntegerOrNull() ?: error("Invalid cursor")
                if (n == applied + BigInteger.ONE) {
                    cursor = next; callbacks.add { onPin(update) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            "message.forward" -> {
                val update = json.decodeFromJsonElement(ForwardUpdate.serializer(), event).validated(channelId)
                val next = update.seq
                val n = next.toBigInteger()
                val local = s.chatPosition.toBigInteger()
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = cursor.toBigInteger()
                if (n == applied + BigInteger.ONE) { cursor = next; callbacks.add { onForward(update) } }
                else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            "message.edited" -> {
                val update = json.decodeFromJsonElement(EditUpdate.serializer(), event).validated(channelId)
                val next = update.seq
                val n = BigInteger(next)
                val local = BigInteger(s.chatPosition)
                if (n == local + BigInteger.ONE) s.chatPosition = next else if (n > local) error("Non-contiguous replay")
                val applied = BigInteger(cursor)
                if (n == applied + BigInteger.ONE) {
                    cursor = next; callbacks.add { onEdit(update) }
                } else if (n > applied) error("Logical delivery gap")
                maybePromoteLocked(s, callbacks)
            }
            "typing.updated" -> if (s === active) {
                val authorJson = event.getValue("author").jsonObject
                // A malformed typing status drops only the status; the typist still shows with dots.
                val author = runCatching { json.decodeFromJsonElement(ChatAuthor.serializer(), authorJson) }.getOrNull()
                    ?: json.decodeFromJsonElement(ChatAuthor.serializer(), JsonObject(authorJson - "typingStatus"))
                val typing = event["typing"]?.jsonPrimitive?.content?.toBooleanStrictOrNull() ?: return
                val revision = event["revision"]?.jsonPrimitive?.content ?: return; require(revision.toLongOrNull() != null)
                callbacks.add { onTyping(author, typing, revision) }
            }
            "ready" -> { val checkpoint = event["cursor"]?.jsonPrimitive?.content ?: return; require(checkpoint == s.chatPosition); s.chatReady = true; maybePromoteLocked(s, callbacks) }
            // The cursor is too old to replay: stop this stream and reload history. Access is unchanged.
            "resync_required" -> if (s === active) { failLocked(s, true, revoked = false, callbacks = callbacks); callbacks.add(onResync) } else failLocked(s, false, callbacks = callbacks)
        } else if (id == PROFILES_SUBSCRIPTION) {
            // No replay and idempotent: only the live stream applies them, so a handoff can't reorder them.
            if (s === active) profileEvent(event, json)?.let { ev -> callbacks.add { onProfile(ev) } }
        } else if (id == presenceSubscriptionId && event["type"]?.jsonPrimitive?.content == "snapshot") {
            val snapshot = json.decodeFromJsonElement(PresenceSnapshot.serializer(), event)
            if (s === active) callbacks.add { onPresence(snapshot) } else { s.pendingPresence = snapshot; maybePromoteLocked(s, callbacks) }
        } else if (id in extraPresence) {
            if (event["type"]?.jsonPrimitive?.content != "snapshot") return
            val snapshot = json.decodeFromJsonElement(PresenceSnapshot.serializer(), event)
            // Optional for a handoff: a candidate keeps the latest and hands it over when it takes over.
            if (s === active) callbacks.add { onExtraPresence(snapshot) } else s.pendingExtraPresence[id] = snapshot
        } else {
            val channel = mediaSubscriptions[id] ?: return
            if (event["type"]?.jsonPrimitive?.content != "snapshot") return
            require(event["participants"]?.jsonArray?.all { "tracks" !in it.jsonObject } == true)
            val snapshot = json.decodeFromJsonElement(SpectatorSnapshot.serializer(), event); require(snapshot.revision >= 0)
            s.mediaSeen.add(id)
            if (snapshot.revision > (s.mediaPosition[id] ?: -1)) s.mediaPosition[id] = snapshot.revision
            if (snapshot.revision > (mediaRevisions[id] ?: -1)) {
                mediaRevisions[id] = snapshot.revision
                val participants = snapshot.participants.map { it.asParticipant() }
                val startedAt = snapshot.sessionStartedAt
                callbacks.add { onMedia(channel, participants, startedAt) }
            }
            maybePromoteLocked(s, callbacks)
        }
    }

    private fun receiveErrorLocked(s: Stream, frame: JsonObject, callbacks: MutableList<() -> Unit>) {
        val id = frame["id"]?.jsonPrimitive?.content ?: return
        if (id == PROFILES_SUBSCRIPTION) { profilesWanted = false; return }
        // Extra members' status is best effort: a refused subscription just ends, never the stream.
        if (id in extraPresence) { extraPresence.remove(id); streams().forEach { it.subscribed.remove(id); it.pendingExtraPresence.remove(id) }; return }
        val denied = frame["status"]?.jsonPrimitive?.content?.toIntOrNull() in setOf(401, 403, 404)
        if (s === candidate) return failLocked(s, false, callbacks = callbacks)
        if (id in mediaSubscriptions && denied) {
            val channel = mediaSubscriptions.remove(id) ?: return
            mediaRevisions.remove(id)
            callbacks.add { onMedia(channel, emptyList(), null) }
            callbacks.add { onMediaDenied(channel) }
        }
        else if (id == subscriptionId || id == presenceSubscriptionId) failLocked(s, denied, callbacks = callbacks)
        else failLocked(s, false, callbacks = callbacks)
    }

    private fun maybePromoteLocked(s: Stream, callbacks: MutableList<() -> Unit>) {
        if (s !== candidate || !s.hello || !s.chatSubscribed || !s.chatReady || s.chatPosition != cursor) return
        val required = mediaSubscriptions.keys + listOfNotNull(presenceSubscriptionId)
        if (!s.subscribed.containsAll(required) || !s.mediaSeen.containsAll(mediaSubscriptions.keys) ||
            (presenceSubscriptionId != null && s.pendingPresence == null) ||
            mediaSubscriptions.keys.any { (s.mediaPosition[it] ?: -1) < (mediaRevisions[it] ?: -1) }) return
        val old = active; candidate = null; active = s; s.catchup?.cancel(); mutableStatus.value = GatewayStatus.LIVE
        s.pendingPresence?.let { snap -> callbacks.add { onPresence(snap) } }; s.pendingPresence = null
        val extras = s.pendingExtraPresence.filterKeys { it in extraPresence }.values.toList()
        s.pendingExtraPresence.clear()
        extras.forEach { snap -> callbacks.add { onExtraPresence(snap) } }
        old?.let { dispose(it, "migration complete", graceful = true) }
    }

    fun sendTyping(chatToken: String, typing: Boolean) {
        val socket = synchronized(this) { active?.takeIf { it.hello }?.socket } ?: return
        socket.send(buildJsonObject {
            put("type", "command"); put("id", UUID.randomUUID().toString()); put("issuedAt", System.currentTimeMillis() + serverOffsetMs)
            put("method", "typing"); put("channelId", channelId); put("chatToken", chatToken); putJsonObject("body") { put("typing", typing) }
        }.toString())
    }
    private fun sendPresenceSubscription(ws: WebSocket) { val id = presenceSubscriptionId ?: return; val space = presenceSpaceId ?: return
        ws.send(buildJsonObject { put("type", "subscribe"); put("id", id); put("kind", "presence"); put("spaceId", space); if (presenceAllMembers) put("allMembers", true) else putJsonArray("userIds") { presenceUserIds.forEach { add(it) } } }.toString()) }
    private fun sendExtraPresenceSubscription(ws: WebSocket, id: String, ids: List<String>) { val space = extraPresenceSpaceId ?: return
        ws.send(buildJsonObject { put("type", "subscribe"); put("id", id); put("kind", "presence"); put("spaceId", space); putJsonArray("userIds") { ids.forEach { add(it) } } }.toString()) }
    private fun armWatchdog(s: Stream, timeout: Long) { s.watchdog?.cancel(); s.watchdog = scope.launch { delay(timeout); fail(s, false) } }
    private fun dispose(s: Stream, reason: String, graceful: Boolean = false) {
        s.heartbeat?.cancel(); s.watchdog?.cancel(); s.catchup?.cancel()
        if (!s.socket.close(1000, reason) || !graceful) s.socket.cancel()
    }

    /** [terminal] stops reconnecting; [revoked] also reports lost access (a terminal resync does not). */
    private fun fail(s: Stream, terminal: Boolean, revoked: Boolean = terminal) {
        val callbacks = ArrayList<() -> Unit>()
        synchronized(this) { failLocked(s, terminal, revoked, callbacks) }
        callbacks.forEach { it() }
    }

    private fun failLocked(s: Stream, terminal: Boolean, revoked: Boolean = terminal, callbacks: MutableList<() -> Unit>) {
        if (s !== active && s !== candidate) return
        if (s === candidate) {
            candidate = null
            dispose(s, "candidate failed")
            if (closed) return
            if (active != null) return scheduleCandidate()
            // The old stream already ended during the handoff, so nothing is live any more: publish
            // that (as an active failure does) instead of leaving LIVE and stale rosters up.
            mediaRevisions.clear(); callbacks.add(onMediaDisconnected); mutableStatus.value = GatewayStatus.DISCONNECTED
            scheduleActive()
            return
        }
        active = null; dispose(s, "stream failed")
        if (candidate != null && !terminal) { /* candidate remains isolated until it catches up */ return }
        if (terminal) { candidate?.let { dispose(it, "access ended") }; candidate = null }
        mediaRevisions.clear(); callbacks.add(onMediaDisconnected); mutableStatus.value = if (revoked) GatewayStatus.ERROR else GatewayStatus.DISCONNECTED
        if (revoked) callbacks.add(onAccessDenied) else if (!terminal && !closed) scheduleActive()
    }
    private fun scheduleCandidate() { if (reconnect?.isActive == true) return; val wait = nextBackoffLocked(); reconnect = scope.launch { delay(wait); synchronized(this@GatewayClient) { reconnect = null }; open(true) } }
    private fun scheduleActive() { if (reconnect?.isActive == true) return; val wait = nextBackoffLocked(); reconnect = scope.launch { delay(wait); synchronized(this@GatewayClient) { reconnect = null }; open(false) } }
    private fun nextBackoffLocked(): Long {
        val base = (250L shl attempts.coerceAtMost(7)).coerceAtMost(30_000)
        attempts++
        return (base * (0.75 + kotlin.random.Random.nextDouble() * 0.5)).toLong()
    }

    override fun close() {
        val notifyMediaDisconnected = synchronized(this) {
            closed = true
            reconnect?.cancel()
            activityJob?.cancel()
            activityJob = null
            val had = active != null || candidate != null
            streams().forEach { dispose(it, "channel closed") }
            active = null
            candidate = null
            mediaRevisions.clear()
            scope.cancel()
            mutableStatus.value = GatewayStatus.DISCONNECTED
            had
        }
        if (notifyMediaDisconnected) onMediaDisconnected()
    }
}
