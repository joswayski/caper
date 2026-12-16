package chat.caper.android.data

import chat.caper.android.BuildConfig
import chat.caper.android.model.*
import java.io.IOException
import java.util.UUID
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import java.security.KeyStore
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.asRequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import org.conscrypt.Conscrypt

/** Which app and release sends API requests, as `x-caper-client`: `android/2026.11.19.3`. */
internal const val CLIENT_LABEL = "android/" + BuildConfig.VERSION_NAME

/** [retryAfterSeconds]: a 429's wait, from its body or else its `Retry-After` header. */
class ApiException(
    val status: Int, override val message: String, val code: String? = null, val attemptsRemaining: Int? = null,
    val retryAfterSeconds: Int? = null,
) : IOException(message)

/** Process-wide OkHttpClient sharing one Dispatcher, ConnectionPool, and TaskRunner across API and WebSocket clients. */
internal object SharedHttpClient {
    val base: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .applyPostQuantumTls()
            .followRedirects(false)
            .followSslRedirects(false)
            .build()
    }
    val api: OkHttpClient by lazy {
        base.newBuilder()
            .callTimeout(java.time.Duration.ofSeconds(30))
            .build()
    }
    val webSocket: OkHttpClient by lazy {
        base.newBuilder()
            .readTimeout(0, java.util.concurrent.TimeUnit.MILLISECONDS)
            .build()
    }

    /**
     * Configures bundled Conscrypt (2.10+, which defaults to hybrid post-quantum
     * `X25519MLKEM768` key exchange) while keeping the platform `X509TrustManager`
     * so Android's `NetworkSecurityConfig` and Mainline root CA store remain active.
     * Falls back cleanly on host JVM unit tests where Android's native `.so` is absent.
     */
    internal fun OkHttpClient.Builder.applyPostQuantumTls(): OkHttpClient.Builder {
        val available = try {
            Conscrypt.isAvailable()
        } catch (_: Throwable) {
            false
        }
        if (!available) return this
        val trustManagerFactory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        trustManagerFactory.init(null as KeyStore?)
        val trustManager = trustManagerFactory.trustManagers
            .filterIsInstance<X509TrustManager>()
            .firstOrNull()
            ?: return this
        val provider = Conscrypt.newProvider()
        val sslContext = SSLContext.getInstance("TLS", provider)
        sslContext.init(null, arrayOf<TrustManager>(trustManager), null)
        return sslSocketFactory(sslContext.socketFactory, trustManager)
    }
}

class CaperApi(
    client: OkHttpClient = SharedHttpClient.api,
    baseUrl: String = BuildConfig.API_BASE_URL,
    @PublishedApi internal val json: Json = Json { ignoreUnknownKeys = true },
) {
    val baseUrl = canonicalApiOrigin(baseUrl)
    val client: OkHttpClient = client.newBuilder().addInterceptor { chain ->
        // Tell the API which app and release is calling, for its request logs;
        // storage, CDN and other hosts get nothing.
        val request = chain.request()
        chain.proceed(
            // this.baseUrl: the canonical origin, not the constructor's raw argument.
            if (request.url.toString().startsWith("${this.baseUrl}/")) {
                request.newBuilder().header("x-caper-client", CLIENT_LABEL).build()
            } else request,
        )
    }.build()
    suspend fun requestCode(email: String): Challenge = post("/api/auth/email/request", buildJsonObject { put("email", email.trim()) })
    suspend fun verifyCode(challenge: String, code: String): VerifyResult = post(
        "/api/auth/email/verify",
        buildJsonObject { put("challengeId", challenge); put("code", code.trim()); put("tokenTransport", "bearer") },
    )
    suspend fun me(token: String): Account = get("/api/account/me", token)
    suspend fun profile(token: String, username: String, displayName: String, avatar: ProfileAvatar? = null): Account = post(
        "/api/account/profile",
        buildJsonObject {
            put("username", username.trim()); put("displayName", displayName.trim())
            if (avatar != null) putJsonObject("avatar") {
                put("avatarId", avatar.avatarId); put("avatarAsset", avatar.avatarAsset)
                put("expectedAvatarId", avatar.expectedAvatarId); put("expectedAvatarAsset", avatar.expectedAvatarAsset)
            }
        }, token,
    )
    suspend fun logout(token: String) { request<Unit>("/api/auth/logout", "POST", token = token) }
    suspend fun reportSquishes(squishes: Int, flings: Int, token: String?) {
        var remainingSquishes = squishes.coerceAtLeast(0)
        var remainingFlings = flings.coerceAtLeast(0)
        while (remainingSquishes > 0 || remainingFlings > 0) {
            val batchSquishes = remainingSquishes.coerceAtMost(200)
            val batchFlings = remainingFlings.coerceAtMost(200)
            remainingSquishes -= batchSquishes
            remainingFlings -= batchFlings
            runCatching {
                request<Unit>(
                    "/api/squishes",
                    "POST",
                    token = token,
                    body = buildJsonObject {
                        put("squishes", batchSquishes)
                        put("flings", batchFlings)
                        put("client", "android")
                    }.toString(),
                )
            }
        }
    }
    suspend fun spaces(token: String): SpaceList = get("/api/spaces", token)
    /** Saves this account's spaces rail order (every space id, top to bottom), shared by every client. */
    suspend fun orderSpaces(token: String, spaceIds: List<String>) {
        request<Unit>("/api/spaces/order", "PUT", token, buildJsonObject { putJsonArray("spaces") { spaceIds.forEach { add(it) } } }.toString())
    }
    internal suspend fun activityInbox(token: String, filter: ActivityFilter, unread: Boolean, cursor: String?, through: ActivityItem? = null): ActivityPage {
        val query = "filter=${filter.wire}&unread=$unread" + (cursor?.let { "&cursor=${java.net.URLEncoder.encode(it, "UTF-8")}" } ?: "")
        var page: ActivityPage = get("/api/notifications/inbox?$query", token)
        val items = page.items.toMutableList()
        // Revalidate the loaded window so arrivals cannot leave gaps between pages.
        while (through != null && page.nextCursor != null && items.isNotEmpty() && items.none { it.id == through.id } &&
            java.time.Instant.parse(items.last().createdAt) >= java.time.Instant.parse(through.createdAt)) {
            page = activityInbox(token, filter, unread, page.nextCursor)
            items += page.items
        }
        return page.copy(items = items.distinctBy { it.id })
    }
    suspend fun readActivity(token: String, ids: List<String>): ActivityRead = post(
        "/api/notifications/inbox/read", buildJsonObject { putJsonArray("ids") { ids.forEach { add(it) } } }, token,
    )
    /** Mark as read from a system notification: the conversation (or thread) up to [message]. */
    suspend fun readFromNotification(token: String, message: String): NotificationActionResult {
        require(messageId.matches(message)) { "Invalid message ID." }
        return post("/api/notifications/messages/$message/read", null, token)
    }
    /** Reply from a system notification, where the in-app inbox would: in the thread, or as a reply. */
    suspend fun replyFromNotification(token: String, message: String, clientMessageId: String, text: String): NotificationActionResult {
        require(messageId.matches(message)) { "Invalid message ID." }
        return post("/api/notifications/messages/$message/reply",
            buildJsonObject { put("clientMessageId", clientMessageId); put("text", text) }, token)
    }
    suspend fun unreadSpaces(token: String): UnreadSpaces = get("/api/spaces/unread", token)
    suspend fun spaceVoiceActivity(token: String): SpaceVoiceActivity = get("/api/spaces/voice-activity", token)
    suspend fun unreadThreads(token: String, channel: String): UnreadThreads =
        get("/api/chat/channels/${channel.pathId()}/threads/unread", token)
    /** [markUnread]: Mark unread, which may move the read position back to [seq]. */
    suspend fun markThreadRead(token: String, channel: String, root: String, seq: String, markUnread: Boolean = false) {
        require(messageId.matches(root)) { "Invalid message ID." }
        require(canonicalSeq.matches(seq)) { "Invalid read sequence." }
        request<Unit>("/api/chat/channels/${channel.pathId()}/messages/$root/thread/read", "PUT", token, readBody(seq, markUnread))
    }
    suspend fun markChannelRead(token: String, space: String, channel: String, seq: String, markUnread: Boolean = false) {
        require(canonicalSeq.matches(seq)) { "Invalid read sequence." }
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/read", "POST", token, readBody(seq, markUnread))
    }
    @kotlinx.serialization.Serializable data class SpaceReadChannel(val id: String, val seq: String)
    @kotlinx.serialization.Serializable data class SpaceReadResponse(val channels: List<SpaceReadChannel> = emptyList())
    suspend fun markSpaceRead(token: String, space: String): SpaceReadResponse =
        request("/api/spaces/${space.pathId()}/read", "POST", token)
    @kotlinx.serialization.Serializable data class ThreadSubscription(val state: String, val participating: Boolean = false) {
        val isFollowing: Boolean get() = state == "following" || (state == "default" && participating)
    }
    suspend fun threadSubscription(token: String, channel: String, root: String): ThreadSubscription {
        require(messageId.matches(root)) { "Invalid message ID." }
        return get("/api/chat/channels/${channel.pathId()}/messages/$root/thread/subscription", token)
    }
    suspend fun setThreadSubscription(token: String, channel: String, root: String, state: String): ThreadSubscription {
        require(messageId.matches(root)) { "Invalid message ID." }
        return request(
            "/api/chat/channels/${channel.pathId()}/messages/$root/thread/subscription",
            "PUT",
            token,
            buildJsonObject { put("state", state) }.toString(),
        )
    }
    private fun readBody(seq: String, markUnread: Boolean) =
        buildJsonObject { put("seq", seq); if (markUnread) put("markUnread", true) }.toString()
    /** A message link's original and its space, or null when this account can't see it (the API's 404). */
    suspend fun resolveMessageLink(token: String, channel: String, message: String): ForwardSource? {
        require(messageId.matches(message)) { "Invalid message ID." }
        return try {
            get<ForwardSource>("/api/chat/message-links/${channel.pathId()}/$message", token)
                .also { require(it.message.id == message && it.message.channelId == channel) { "Message is unavailable." } }
        } catch (error: ApiException) { if (error.status == 404) null else throw error }
    }
    suspend fun search(token: String, query: SearchQuery): SearchPage = get(query.requestPath(), token)

    suspend fun searchCustomEmojis(
        token: String,
        query: String,
        spaceId: String? = null,
        limit: Int = 24,
    ): List<CustomEmojiSearchHit> {
        val trimmed = query.trim()
        if (trimmed.isEmpty()) return emptyList()
        val qs = buildList {
            add("q=${java.net.URLEncoder.encode(trimmed, "UTF-8")}")
            add("limit=${limit.coerceIn(1, 60)}")
            if (!spaceId.isNullOrBlank()) {
                add("spaceId=${java.net.URLEncoder.encode(spaceId, "UTF-8")}")
            }
        }.joinToString("&")
        return get<CustomEmojiSearchPage>("/api/emojis/search?$qs", token).items
    }

    suspend fun searchHistory(token: String, scope: SearchScope, spaceId: String?): List<SearchHistoryItem> {
        val qs = buildList {
            add("scope=${scope.wire}")
            if (scope == SearchScope.SPACE && !spaceId.isNullOrBlank()) {
                add("spaceId=${java.net.URLEncoder.encode(spaceId, "UTF-8")}")
            }
        }.joinToString("&")
        return get<SearchHistoryPage>("/api/search/history?$qs", token).items
    }

    suspend fun recordSearchHistory(
        token: String,
        scope: SearchScope,
        spaceId: String?,
        query: String,
        filters: SearchFilters,
        sort: SearchSort,
    ): SearchHistoryItem = post(
        "/api/search/history",
        buildJsonObject {
            put("scope", scope.wire)
            if (scope == SearchScope.SPACE && !spaceId.isNullOrBlank()) put("spaceId", spaceId)
            put("query", query.trim())
            put("sort", sort.wire)
            put(
                "filters",
                buildJsonObject {
                    if (filters.from.isNotEmpty()) putJsonArray("from") { filters.from.forEach { add(it) } }
                    if (filters.inChannels.isNotEmpty()) putJsonArray("inChannels") { filters.inChannels.forEach { add(it) } }
                    if (filters.mentions.isNotEmpty()) putJsonArray("mentions") { filters.mentions.forEach { add(it) } }
                    if (filters.has.isNotEmpty()) putJsonArray("has") { filters.has.forEach { add(it) } }
                    if (filters.authorType.isNotEmpty()) put("authorType", filters.authorType)
                    if (filters.pinned.isNotEmpty()) put("pinned", filters.pinned)
                    if (filters.after.isNotEmpty()) put("after", filters.after)
                    if (filters.before.isNotEmpty()) put("before", filters.before)
                },
            )
        },
        token,
    )

    suspend fun deleteSearchHistoryItem(token: String, id: String) {
        val encoded = java.net.URLEncoder.encode(id, "UTF-8")
        request<Unit>("/api/search/history/$encoded", "DELETE", token)
    }

    suspend fun clearSearchHistory(token: String, spaceId: String?) {
        val path = if (!spaceId.isNullOrBlank()) {
            "/api/search/history?spaceId=${java.net.URLEncoder.encode(spaceId, "UTF-8")}"
        } else {
            "/api/search/history"
        }
        request<Unit>(path, "DELETE", token)
    }

    suspend fun space(token: String, id: String): SpaceDetail = get("/api/spaces/${id.pathId()}", token)
    /** Where "joined the space" messages go (owner only): a public channel, or null to turn them off. */
    suspend fun setJoinChannel(token: String, space: String, channelId: String?): JoinChannel = request(
        "/api/spaces/${space.pathId()}/join-channel", "PUT", token,
        buildJsonObject { put("channelId", channelId?.pathId()) }.toString(),
    )
    /** The official Caper space and whether to offer it; `space` is null when there is none. */
    suspend fun officialSpace(token: String): OfficialSpace = get("/api/official-space", token)
    /** Joins the official space (or reopens it for a member) and answers the offer. */
    suspend fun joinOfficialSpace(token: String): OfficialSpaceJoin = post("/api/official-space/join", token = token)
    /** "Not now": the offer doesn't come back on any device. */
    suspend fun dismissOfficialSpace(token: String) { request<Unit>("/api/official-space/dismiss", "POST", token) }
    /** DMs and group DMs (`groups=1`), by latest activity; rows with neither a peer nor a group are dropped. */
    suspend fun directConversations(token: String): DirectConversationList = get<DirectConversationList>("/api/dms?groups=1", token)
        .let { list -> list.copy(conversations = list.conversations.filter { it.peer != null || it.group != null }) }
    /** Starts a group with [usernames] (two or more others), or reopens one with exactly these people unless [separate]. */
    suspend fun startGroupConversation(token: String, usernames: List<String>, separate: Boolean = false): DirectConversation = post<DirectConversation>(
        "/api/dms/groups", buildJsonObject { putJsonArray("usernames") { usernames.forEach { add(it.trim()) } }; put("new", separate) }, token,
    ).also { require(it.group != null) { "Couldn’t start the group. Try again." } }
    /** An empty [name] shows the members' names again. */
    suspend fun renameGroup(token: String, id: String, name: String): DirectConversation = request(
        "/api/dms/${id.pathId()}/group", "PATCH", token, buildJsonObject { put("name", name.trim().ifEmpty { null }) }.toString(),
    )
    suspend fun addGroupMembers(token: String, id: String, usernames: List<String>): DirectConversation = post(
        "/api/dms/${id.pathId()}/members", buildJsonObject { putJsonArray("usernames") { usernames.forEach { add(it.trim()) } } }, token,
    )
    /** Your own [account] leaves the group; the owner may remove anyone else. */
    suspend fun removeGroupMember(token: String, id: String, account: String) {
        request<Unit>("/api/dms/${id.pathId()}/members/${account.pathId()}", "DELETE", token)
    }
    suspend fun people(token: String): PeopleList = get("/api/people", token)
    suspend fun lookupDirectPerson(token: String, username: String): Person = post(
        "/api/dms/lookup", buildJsonObject { put("username", username.trim()) }, token,
    )
    suspend fun startDirectConversation(token: String, username: String): DirectConversation = post(
        "/api/dms", buildJsonObject { put("username", username.trim()) }, token,
    )
    suspend fun acceptDirectRequest(token: String, id: String): DirectConversation = post("/api/dms/${id.pathId()}/accept", token = token)
    suspend fun declineDirectRequest(token: String, id: String) { request<Unit>("/api/dms/${id.pathId()}/decline", "POST", token) }
    suspend fun blocks(token: String): BlockList = get("/api/blocks", token)
    suspend fun block(token: String, account: String) { request<Unit>("/api/blocks/${account.pathId()}", "PUT", token) }
    suspend fun unblock(token: String, account: String) { request<Unit>("/api/blocks/${account.pathId()}", "DELETE", token) }
    suspend fun directPrivacy(token: String): DirectPrivacy = get("/api/account/privacy", token)
    suspend fun setDirectPrivacy(token: String, value: String): DirectPrivacy = request(
        "/api/account/privacy", "PUT", token, buildJsonObject { put("directMessages", value) }.toString(),
    )
    suspend fun typingStatus(token: String): TypingStatus = get("/api/account/typing-status", token)
    suspend fun setTypingStatus(token: String, status: TypingStatus): TypingStatus = request(
        "/api/account/typing-status", "PUT", token,
        buildJsonObject {
            putJsonArray("emojis") { status.emojis.forEach { add(it) } }
            put("verb", status.verb)
        }.toString(),
    )
    suspend fun markDirectConversationRead(token: String, id: String, seq: String, markUnread: Boolean = false) {
        require(canonicalSeq.matches(seq)) { "Invalid read sequence." }
        request<Unit>("/api/dms/${id.pathId()}/read", "POST", token, readBody(seq, markUnread))
    }
    /**
     * Feedback team only (404 for everyone else): `@feedback` reports, newest first, 50 per
     * page; the inbox, or only archived threads with [archived].
     */
    suspend fun feedback(token: String, before: String? = null, archived: Boolean = false): FeedbackReports {
        val cursor = before?.let { requireNotNull(validFeedbackCursor(it)) { "Invalid cursor." } }
        val query = listOfNotNull("archived=true".takeIf { archived }, cursor?.let { "before=$it" }).joinToString("&")
        return get("/api/feedback" + (if (query.isEmpty()) "" else "?$query"), token)
    }
    /** Archives or restores every report in a thread, for the whole team. */
    suspend fun archiveFeedback(token: String, channel: String, threadRoot: String, archived: Boolean) {
        require(messageId.matches(threadRoot)) { "Invalid message ID." }
        request<Unit>("/api/feedback/archive", "PUT", token, buildJsonObject {
            put("channelId", channel.pathId()); put("threadRootId", threadRoot); put("archived", archived)
        }.toString())
    }
    /** The account's 500 most recently changed drafts, newest first; cleared ones have empty text (docs/media.md "Draft sync"). */
    suspend fun drafts(token: String): ServerDraftList = get("/api/drafts", token)
    /**
     * Saves a conversation's or thread's draft for the account's other devices; empty text and no files clears it.
     * [attachmentIds] (uploaded staged files, tile order) replaces its files; null leaves the server's files as they are.
     */
    suspend fun saveDraft(
        token: String, channel: String, threadRoot: String?, text: String,
        attachmentIds: List<String>? = null, spoilerAttachmentIds: List<String> = emptyList(),
    ): ServerDraft {
        if (threadRoot != null) require(messageId.matches(threadRoot)) { "Invalid message ID." }
        return request<ServerDraft>("/api/drafts", "PUT", token, buildJsonObject {
            put("channelId", channel.pathId()); threadRoot?.let { put("threadRootId", it) }; put("text", text)
            if (attachmentIds != null) {
                putJsonArray("attachmentIds") { attachmentIds.forEach { add(it.assetPathId()) } }
                putJsonArray("spoilerAttachmentIds") { spoilerAttachmentIds.filter { it in attachmentIds }.forEach { add(it) } }
            }
        }.toString())
    }

    /** Reports this device's IANA zone (`America/New_York`) for scheduling (docs/media.md "Scheduled messages"). */
    suspend fun setTimeZone(token: String, timeZone: String) {
        request<Unit>("/api/account/time-zone", "PUT", token, buildJsonObject { put("timeZone", timeZone) }.toString())
    }
    /** Who a message in [channel] reaches, by time zone, not counting you. */
    suspend fun conversationTimeZones(token: String, channel: String): ConversationTimeZones =
        get("/api/conversations/${channel.pathId()}/time-zones", token)
    /**
     * Schedules a message for [sendAt] with the conversation's chat token, like a send: the API checks it as a send
     * now and sends it then. [timeZone] is the zone the time was picked in. Retrying with the same
     * [clientMessageId] returns the first. [replyToId] makes it a reply to a message here; [forward] (a source
     * message) makes it a forward of that message, [text] being its note, with no files, reply or [suppressEmbeds].
     */
    suspend fun scheduleMessage(
        token: String, chatToken: String, channel: String, clientMessageId: UUID, text: String,
        attachmentIds: List<String>, spoilerAttachmentIds: List<String>, suppressEmbeds: Boolean,
        sendAt: java.time.Instant, timeZone: String, replyToId: String? = null, forward: ChatMessage? = null,
    ): ScheduledMessage {
        require(attachmentIds.size <= AttachmentPolicy.MAX_ATTACHMENTS) { "Attach up to 10 files." }
        require(attachmentIds.containsAll(spoilerAttachmentIds)) { "Spoilers must be attached files." }
        if (replyToId != null) require(messageId.matches(replyToId)) { "Invalid message ID." }
        require(forward == null || attachmentIds.isEmpty() && replyToId == null && !suppressEmbeds) { "A forward has no files, reply or embed choice." }
        return post<ScheduledMessage>(
            "/api/chat/channels/${channel.pathId()}/scheduled",
            buildJsonObject {
                put("clientMessageId", clientMessageId.toString()); put("text", text)
                if (attachmentIds.isNotEmpty()) putJsonArray("attachmentIds") { attachmentIds.forEach { add(it.assetPathId()) } }
                if (spoilerAttachmentIds.isNotEmpty()) putJsonArray("spoilerAttachmentIds") { spoilerAttachmentIds.forEach { add(it.assetPathId()) } }
                if (suppressEmbeds) put("suppressEmbeds", true)
                if (replyToId != null) put("replyToId", replyToId)
                if (forward != null) putJsonObject("forward") { put("sourceChannelId", forward.channelId); put("sourceMessageId", forward.id) }
                put("sendAt", sendAt.toString()); put("timeZone", timeZone)
            },
            token, mapOf("x-caper-chat-token" to chatToken),
        ).also { require(it.channelId == channel) { "Couldn’t schedule the message. Try again." } }
    }
    /** The account's pending and failed scheduled messages, soonest first. */
    suspend fun scheduledMessages(token: String): ScheduledMessageList = get("/api/scheduled-messages", token)
    /** Moves a scheduled message to [sendAt] (now sends it now); a failed one is pending again. */
    suspend fun rescheduleMessage(token: String, id: String, sendAt: java.time.Instant, timeZone: String): ScheduledMessage {
        require(messageId.matches(id)) { "Invalid scheduled message ID." }
        return request("/api/scheduled-messages/$id", "PATCH", token,
            buildJsonObject { put("sendAt", sendAt.toString()); put("timeZone", timeZone) }.toString())
    }
    /** Changes a scheduled message's text in place, keeping its time; the API checks it like a send. */
    suspend fun editScheduledMessage(token: String, id: String, text: String): ScheduledMessage {
        require(messageId.matches(id)) { "Invalid scheduled message ID." }
        return request("/api/scheduled-messages/$id", "PATCH", token, buildJsonObject { put("text", text) }.toString())
    }
    /** Cancels a scheduled message; its files stay staged until the usual unsent-file expiry. */
    suspend fun cancelScheduledMessage(token: String, id: String): ScheduledMessage {
        require(messageId.matches(id)) { "Invalid scheduled message ID." }
        return request("/api/scheduled-messages/$id", "DELETE", token)
    }

    /**
     * Downloads a signed file URL (a synced draft's file, to edit it) into [target], with no Caper credentials.
     * Fails rather than keep more than [maxBytes] or an empty file.
     */
    suspend fun download(url: String, target: java.io.File, maxBytes: Long) {
        // Plain HTTP only beside a loopback (fixture) API, which serves its files the same way.
        require(url.startsWith("https://") || baseUrl.startsWith("http://") && url.startsWith("http://")) { "Invalid file URL." }
        val call = client.newBuilder().callTimeout(java.time.Duration.ZERO).readTimeout(java.time.Duration.ofSeconds(30)).build()
            .newCall(Request.Builder().url(url).build())
        call.awaitDecoded { response ->
            if (!response.isSuccessful) throw ApiException(response.code, "Download failed (${response.code}).")
            target.parentFile?.mkdirs()
            var written = 0L
            response.body.byteStream().use { input ->
                java.io.FileOutputStream(target).use { output ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        written += read
                        if (written > maxBytes) throw IOException("The file is larger than expected.")
                        output.write(buffer, 0, read)
                    }
                }
            }
            if (written < 1) throw IOException("The file is empty.")
        }
    }
    suspend fun pushConfig(token: String): PushConfig = get("/api/push/config", token)
    /** KLIPY's client key and this account's customer id; 404 while GIFs are off. */
    suspend fun klipyConfig(token: String): KlipyConfig =
        get<KlipyConfig>("/api/klipy", token).also { require(it.valid) { "Couldn’t load GIFs. Try again." } }
    /** Registers this FCM token for the calling sign-in session; [appId] is the application ID. */
    suspend fun registerPush(token: String, deviceToken: String, appId: String) { request<Unit>("/api/push/devices", "POST", token, pushDevice(deviceToken, appId)) }
    suspend fun unregisterPush(token: String, deviceToken: String, appId: String) { request<Unit>("/api/push/devices", "DELETE", token, pushDevice(deviceToken, appId)) }
    private fun pushDevice(deviceToken: String, appId: String) =
        buildJsonObject { put("platform", "fcm"); put("token", deviceToken); put("appId", appId) }.toString()
    suspend fun notificationSettings(token: String): NotificationSettings =
        get<NotificationSettings>("/api/notifications/settings", token).normalized()
    /** Changes the account [level] and/or [mobile]; a null argument is left out and stays as it is. */
    suspend fun updateNotificationSettings(token: String, level: String? = null, mobile: String? = null, voiceStarted: Boolean? = null): NotificationSettings = request<NotificationSettings>(
        "/api/notifications/settings", "PUT", token,
        buildJsonObject { level?.let { put("level", it) }; mobile?.let { put("mobile", it) }; voiceStarted?.let { put("voiceStarted", it) } }.toString(),
    ).normalized()
    /** Do Not Disturb: [pausedUntil] null turns it off, else `forever` or an RFC 3339 time within the next year. */
    suspend fun setDoNotDisturb(token: String, pausedUntil: String?): NotificationSettings = request<NotificationSettings>(
        "/api/notifications/settings", "PUT", token, buildJsonObject { put("pausedUntil", pausedUntil) }.toString(),
    ).normalized()
    /** The account menu's status: [presence] (`online`, `idle` or `invisible`) and Do Not Disturb's [pausedUntil], set together. */
    suspend fun setStatus(token: String, presence: String, pausedUntil: String?): NotificationSettings = request<NotificationSettings>(
        "/api/notifications/settings", "PUT", token, buildJsonObject { put("presence", presence); put("pausedUntil", pausedUntil) }.toString(),
    ).normalized()
    suspend fun setSpaceNotifications(token: String, space: String, change: OverrideChange): NotificationOverride =
        setOverride("/api/spaces/${space.pathId()}/notifications", token, change, spaceKey(space))
    suspend fun setChannelNotifications(token: String, space: String, channel: String, change: OverrideChange): NotificationOverride =
        setOverride("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/notifications", token, change, channelKey(channel))
    suspend fun setDirectNotifications(token: String, conversation: String, change: OverrideChange): NotificationOverride =
        setOverride("/api/dms/${conversation.pathId()}/notifications", token, change, directKey(conversation))
    private suspend fun setOverride(path: String, token: String, change: OverrideChange, key: String): NotificationOverride {
        val result = request<NotificationOverride>(path, "PUT", token, change.body().toString()).normalized()
        require(result.key == key) { "Couldn’t save this notification setting. Try again." }
        return result
    }
    suspend fun general(): ChatHistory = get<ChatHistory>("/api/chat/general").let { checked("Couldn’t load messages. Try again.") { validatedHistory(it) } }
    suspend fun history(token: String?, channel: String, before: String? = null, after: String? = null, around: String? = null): ChatHistory {
        val query = historyQuery(before, after, around)
        val history: ChatHistory = get(
            "/api/chat/channels/${channel.pathId()}/messages$query", token,
        )
        return checked(if (after != null) "Couldn’t load newer messages." else "Couldn’t load messages. Try again.") { validatedHistory(history, channel) }
    }
    private fun historyQuery(before: String?, after: String?, around: String?): String {
        require(listOfNotNull(before, after, around).size <= 1) { "Use one history anchor." }
        if (around != null) { require(messageId.matches(around)); return "?around=$around" }
        val cursor = before ?: after ?: return ""
        require(canonicalSeq.matches(cursor)) { "Invalid history cursor." }
        return "?${if (before != null) "before" else "after"}=$cursor"
    }
    suspend fun thread(token: String?, channel: String, root: String, before: String? = null, after: String? = null, around: String? = null): ThreadHistory {
        require(messageId.matches(root)) { "Invalid message ID." }
        val page: ThreadHistory = get("/api/chat/channels/${channel.pathId()}/messages/$root/thread" + historyQuery(before, after, around), token)
        checked("Couldn’t load this thread. Try again.") {
            page.root.validated(channel)
            require(page.root.id == root && page.root.threadRootId == null) { "Invalid thread parent." }
            page.messages.forEach { it.validated(channel); require(it.threadRootId == root) { "Invalid thread reply." } }
        }
        return page
    }
    private fun validatedHistory(history: ChatHistory, expectedChannel: String? = history.channel?.id): ChatHistory {
        require(canonicalSeq.matches(history.cursor) && history.cursor.toLongOrNull() != null) { "Invalid history cursor." }
        val channel = requireNotNull(expectedChannel) { "History channel is missing." }
        history.messages.forEach { it.validated(channel) }
        history.pinnedMessages.forEach { it.validated(channel) }
        return history
    }
    suspend fun chatSession(token: String?, name: String): ChatSession = post(
        "/api/chat/session", buildJsonObject { put("name", name) }, token,
    )
    suspend fun forwardDestinations(token: String): ForwardDestinations = get("/api/chat/forward-destinations", token)

    suspend fun forward(token: String, chatToken: String, source: ChatMessage, destination: String, key: UUID, text: String): ChatMessage {
        val message: ChatMessage = post(
            "/api/chat/channels/${destination.pathId()}/forwards",
            buildJsonObject { put("sourceChannelId", source.channelId); put("sourceMessageId", source.id); put("clientMessageId", key.toString()); put("text", text) },
            token, mapOf("x-caper-chat-token" to chatToken),
        )
        return checked("Couldn’t forward the message. Try again.") {
            require(message.forward != null) { "Invalid forward." }
            message.validated(destination, expectedClientMessageId = key, expectedText = text)
        }
    }

    suspend fun forwardedConversation(token: String, source: ChatMessage, before: String? = null): ForwardConversation {
        require(messageId.matches(source.id)) { "Invalid message ID." }
        before?.let { require(canonicalSeq.matches(it)) { "Invalid cursor." } }
        val conversation: ForwardConversation = get("/api/chat/channels/${source.channelId.pathId()}/forwards/${source.id}/thread" + (before?.let { "?before=$it" } ?: ""), token)
        checked("Couldn’t open this conversation.") {
            require(canonicalSeq.matches(conversation.cursor)) { "Invalid source cursor." }
            conversation.root?.let { it.validated(it.channelId) }
            conversation.messages.forEach { it.validated(it.channelId) }
        }
        return conversation
    }

    suspend fun sendMessage(
        token: String?,
        chatToken: String,
        channel: String,
        author: ChatAuthor,
        clientMessageId: UUID,
        text: String,
        attachmentIds: List<String> = emptyList(),
        threadRootId: String? = null,
        broadcast: Boolean = false,
        replyToId: String? = null,
        spoilerAttachmentIds: List<String> = emptyList(),
        /** A KLIPY GIF, sent on its own: never with files, and the text may be empty. */
        gif: KlipyGif? = null,
        /** The composer's link card was removed: the message gets no cards. */
        suppressEmbeds: Boolean = false,
    ): ChatMessage {
        require(attachmentIds.size <= AttachmentPolicy.MAX_ATTACHMENTS) { "Attach up to 10 files." }
        require(attachmentIds.containsAll(spoilerAttachmentIds)) { "Spoilers must be attached files." }
        val message: ChatMessage = post(
            "/api/chat/channels/${channel.pathId()}/messages",
            buildJsonObject {
                put("clientMessageId", clientMessageId.toString()); put("text", text)
                // Only when non-empty: text-only requests keep their original idempotency hash.
                if (attachmentIds.isNotEmpty()) putJsonArray("attachmentIds") { attachmentIds.forEach { add(it.assetPathId()) } }
                if (spoilerAttachmentIds.isNotEmpty()) putJsonArray("spoilerAttachmentIds") { spoilerAttachmentIds.forEach { add(it.assetPathId()) } }
                if (threadRootId != null) { put("threadRootId", threadRootId); put("broadcast", broadcast) }
                if (replyToId != null) put("replyToId", replyToId)
                // Only when set, like the files: other requests keep their idempotency hash.
                if (suppressEmbeds) put("suppressEmbeds", true)
                if (gif != null) put("gif", gif.toJson())
            },
            token, mapOf("x-caper-chat-token" to chatToken),
        )
        // Every send failure reads after "may not have sent", so this says only what to do next.
        return checked("Check the conversation before sending again.") {
            require(message.threadRootId == threadRootId && message.broadcast == broadcast) { "Reply destination mismatch." }
            require(message.replyTo?.id == replyToId) { "Reply reference mismatch." }
            message.validated(channel, author, clientMessageId, text)
        }
    }

    /**
     * The card [url] will get once sent, for the composer (`POST /api/embeds/preview`, signed-in
     * accounts); null when it has none. Guests (401) and servers without previews (503) throw.
     */
    suspend fun embedPreview(token: String, url: String): ChatEmbed? {
        val body: kotlinx.serialization.json.JsonObject = post("/api/embeds/preview", buildJsonObject { put("url", url) }, token)
        return embedOf(body["embed"])
    }

    /** Succeeds only when uploads are configured; anything else hides the attach control. */
    suspend fun assetUsage(token: String): AssetUsage = get("/api/assets/usage", token)

    /** Speech to text for the draft (`POST /api/dictation`); the server keeps neither the audio nor the text. */
    suspend fun dictate(token: String, recording: java.io.File, contentType: String = "audio/mp4"): String {
        val request = Request.Builder().url("$baseUrl/api/dictation")
            .header("Authorization", "Bearer $token")
            .post(recording.asRequestBody(contentType.toMediaType()))
            .build()
        // Transcribing a long recording can take a while.
        val slow = client.newBuilder().callTimeout(java.time.Duration.ofSeconds(180)).build()
        return slow.newCall(request).awaitDecoded { response ->
            val text = response.body.string()
            if (!response.isSuccessful) {
                val detail = runCatching { json.decodeFromString<ErrorBody>(text) }.getOrNull()
                throw ApiException(response.code, detail?.error ?: "Request failed (${response.code}).", detail?.code)
            }
            json.decodeFromString<DictationResult>(text).text.trim()
        }
    }

    /** Opens live dictation (`/api/dictation/live`); [onText] gets the whole transcript so far whenever it changes. */
    fun liveDictation(token: String, onText: (String) -> Unit): LiveDictation {
        val session = LiveDictation(onText)
        val request = Request.Builder().url("$baseUrl/api/dictation/live")
            .header("Authorization", "Bearer $token")
            .build()
        // Open for the whole recording: words arrive only when they change.
        val open = client.newBuilder().callTimeout(java.time.Duration.ZERO).readTimeout(java.time.Duration.ZERO).build()
        session.attach(open.newWebSocket(request, session))
        return session
    }

    /**
     * Reserves one upload of the bytes this device will store (after compression): their exact
     * size, the picked file's size, measured dimensions/duration and an optional preview. A
     * [voice] recording adds its [waveform] (base64 peaks).
     */
    suspend fun createAsset(
        token: String, channel: String, filename: String, contentType: String, byteSize: Long,
        sourceByteSize: Long? = null, width: Int? = null, height: Int? = null, durationMs: Long? = null,
        previewContentType: String? = null, previewByteSize: Long? = null,
        voice: Boolean = false, waveform: String? = null,
    ): AssetReservation {
        val reservation: AssetReservation = post("/api/assets", buildJsonObject {
            put("channelId", channel.pathId()); put("filename", filename); put("contentType", contentType); put("byteSize", byteSize)
            sourceByteSize?.let { put("sourceByteSize", it) }
            width?.let { put("width", it) }; height?.let { put("height", it) }; durationMs?.let { put("durationMs", it) }
            // A recorded voice message (durationMs required); the server transcodes and transcribes it.
            if (voice) { put("voice", true); waveform?.let { put("waveform", it) } }
            if (previewContentType != null && previewByteSize != null) putJsonObject("preview") {
                put("contentType", previewContentType); put("byteSize", previewByteSize)
            }
            // Files larger than one part may come back with a multipart plan instead of one upload.
            put("multipart", true)
        }, token)
        reservation.id.assetPathId()
        val plan = reservation.multipart
        require(
            if (plan != null) plan.partBytes > 0 && plan.partCount.toLong() == (byteSize + plan.partBytes - 1) / plan.partBytes
            else reservation.upload?.let { it.method == "PUT" && it.url.isStorageUrl() } == true,
        ) { "Couldn’t upload this file. Try again." }
        reservation.previewUpload?.let { require(it.method == "PUT" && it.url.isStorageUrl()) { "Couldn’t upload this file. Try again." } }
        return reservation
    }

    /** Presigned PUTs for some [parts] (numbered from 1) of a multipart upload; only storage URLs are kept. */
    suspend fun assetParts(token: String, id: String, parts: List<Int>): Map<Int, PresignedUpload> {
        val response: AssetPartUrls = post(
            "/api/assets/${id.assetPathId()}/parts", buildJsonObject { putJsonArray("parts") { parts.forEach { add(it) } } }, token,
        )
        return response.parts.filter { it.number in parts && it.method == "PUT" && it.url.isStorageUrl() }
            .associate { it.number to PresignedUpload(it.method, it.url, it.headers) }
    }

    /** `409` means storage has not seen the upload yet; [AttachmentUploader] retries a few times. */
    suspend fun completeAsset(token: String, id: String): ChatAttachment =
        post("/api/assets/${id.assetPathId()}/complete", token = token)

    /**
     * Reserves your profile picture ([spaceId] null), the icon of a space you own, or an emoji
     * for a space ([purpose] `emoji`): the exact bytes, type and pixel size to upload. No
     * channel, preview or source size.
     */
    suspend fun createPicture(
        token: String, spaceId: String?, filename: String, contentType: String, byteSize: Long, width: Int, height: Int,
        purpose: String = if (spaceId == null) "avatar" else "spaceIcon",
    ): AssetReservation {
        val reservation: AssetReservation = post("/api/assets", buildJsonObject {
            put("purpose", purpose)
            if (spaceId != null) put("spaceId", spaceId.pathId())
            put("filename", filename); put("contentType", contentType); put("byteSize", byteSize)
            put("width", width); put("height", height)
        }, token)
        reservation.id.assetPathId()
        require(reservation.upload?.let { it.method == "PUT" && it.url.isStorageUrl() } == true) { "Couldn’t upload this file. Try again." }
        return reservation
    }

    /** Draft completion verifies the file without changing the account or broadcasting. */
    suspend fun completePicture(token: String, id: String, draft: Boolean = false): PictureCompletion =
        post("/api/assets/${id.assetPathId()}/complete" + if (draft) "?draft=true" else "", token = token)

    /** Back to the saved mascot; returns the account without a picture. */
    suspend fun removeAvatar(token: String): Account = request("/api/account/avatar", "DELETE", token)

    suspend fun regenerateAvatar(token: String): Account = request("/api/account/avatar/regenerate", "POST", token, body = "")

    suspend fun avatarHistory(token: String, cursor: String? = null): AvatarHistory =
        get("/api/account/avatar/history" + (cursor?.let { "?cursor=${it.assetPathId()}" } ?: ""), token)

    suspend fun selectAvatar(token: String, avatarAsset: String, expectedAvatarAsset: String?): Account =
        post("/api/account/avatar/select", buildJsonObject {
            put("avatarAsset", avatarAsset.assetPathId())
            put("expectedAvatarAsset", expectedAvatarAsset)
        }, token)

    /** Owner only (404 otherwise): back to the space's initial; returns the space without an icon. */
    suspend fun removeSpaceIcon(token: String, space: String): Space = request("/api/spaces/${space.pathId()}/icon", "DELETE", token)

    /** Best effort and independent of the cancelled upload job; expiry is the fallback. */
    suspend fun cancelAsset(token: String, id: String) {
        withContext(NonCancellable) {
            withTimeoutOrNull(5_000) {
                runCatching { post<Unit>("/api/assets/${id.assetPathId()}/cancel", token = token) }
            }
        }
    }

    /** Re-signed delivery URLs for attachments this account can still see (at most 100 per call). */
    suspend fun attachmentUrls(token: String, ids: List<String>): Map<String, AttachmentUrls> {
        require(ids.size in 1..100) { "Request 1 to 100 files." }
        val response: AttachmentUrlsResponse = post(
            "/api/assets/urls", buildJsonObject { putJsonArray("ids") { ids.forEach { add(it.assetPathId()) } } }, token,
        )
        return response.urls.filter { (id, urls) ->
            id in ids && (urls.url != null || urls.previewUrl != null) &&
                urls.url?.isStorageUrl() != false && urls.previewUrl?.isStorageUrl() != false
        }
    }

    /**
     * PUT bytes straight to storage with exactly the presigned headers and a fixed
     * Content-Length of [size]. No account or chat credential is attached, and redirects are
     * never followed. The body streams from [open] without holding the file in memory.
     */
    suspend fun putUpload(upload: PresignedUpload, size: Long, open: () -> java.io.InputStream, progress: (Long) -> Unit = {}) {
        val request = Request.Builder().url(upload.url).apply {
            upload.headers.forEach { (name, value) -> header(name, value) }
            put(StreamingUploadBody(size, open, progress))
        }.build()
        try {
            storageClient.newCall(request).awaitDecoded { response ->
                if (!response.isSuccessful) throw UploadException("Couldn’t upload this file (${response.code}). Try again.", transient = response.code >= 500)
            }
        } catch (error: UploadException) { throw error } catch (error: IOException) {
            throw UploadException("The upload was interrupted.", transient = true)
        }
    }

    private val storageClient: OkHttpClient by lazy {
        client.newBuilder().callTimeout(java.time.Duration.ZERO).readTimeout(java.time.Duration.ofSeconds(60))
            .writeTimeout(java.time.Duration.ofSeconds(60)).build()
    }

    suspend fun editMessage(
        token: String?,
        chatToken: String,
        channel: String,
        message: String,
        text: String,
        expectedRevision: Int,
        attachments: List<ChatAttachment>? = null,
        keptAttachmentCount: Int = attachments?.size ?: 0,
        gifSet: Boolean = false,
        gif: KlipyGif? = null,
    ): ChatMessage {
        require(messageId.matches(message) && expectedRevision > 0 && validEditText(text, keptAttachmentCount)) { "Invalid message edit." }
        val result: ChatMessage = request(
            "/api/chat/channels/${channel.pathId()}/messages/$message", "PUT", token,
            buildJsonObject {
                put("text", text)
                put("expectedRevision", expectedRevision)
                if (attachments != null) {
                    putJsonArray("attachments") {
                        attachments.forEach { file ->
                            add(buildJsonObject {
                                put("id", file.id)
                                put("spoiler", file.spoiler)
                            })
                        }
                    }
                }
                if (gifSet) {
                    put("gif", gif?.toJson() ?: kotlinx.serialization.json.JsonNull)
                }
            }.toString(),
            mapOf("x-caper-chat-token" to chatToken),
        )
        return checked("Couldn’t save your edit. Try again.") {
            require(result.id == message) { "Message identity mismatch." }
            result.validated(channel)
        }
    }

    /** Returns the tombstone; repeating it on a deleted message returns the same one. */
    suspend fun deleteMessage(token: String?, chatToken: String, channel: String, message: String): ChatMessage {
        require(messageId.matches(message)) { "Invalid message ID." }
        val result: ChatMessage = request(
            "/api/chat/channels/${channel.pathId()}/messages/$message", "DELETE", token,
            headers = mapOf("x-caper-chat-token" to chatToken),
        )
        return checked("Couldn’t delete the message. Try again.") {
            require(result.id == message) { "Message identity mismatch." }
            require(result.deletedAt != null) { "The message was not deleted." }
            result.validated(channel)
        }
    }

    suspend fun loadMessage(token: String?, channel: String, message: String): ChatMessage {
        require(messageId.matches(message)) { "Invalid message ID." }
        val result: ChatMessage = get("/api/chat/channels/${channel.pathId()}/messages/$message", token)
        return checked("Couldn’t load this message. Try again.") {
            require(result.id == message) { "Message identity mismatch." }
            result.validated(channel)
        }
    }

    suspend fun messageVersions(token: String?, channel: String, message: String, before: Int? = null): MessageVersions {
        require(messageId.matches(message) && (before == null || before > 0)) { "Invalid message history request." }
        val page: MessageVersions = get("/api/chat/channels/${channel.pathId()}/messages/$message/versions" + (before?.let { "?before=$it" } ?: ""), token)
        return checked("Couldn’t load message history. Try again.") { page.validated(message, before) }
    }

    suspend fun setReaction(token: String?, chatToken: String, channel: String, message: String, emoji: String, active: Boolean): ReactionUpdate {
        require(messageId.matches(message)) { "Invalid message ID." }
        val update: ReactionUpdate = request(
            "/api/chat/channels/${channel.pathId()}/messages/$message/reactions", "PUT", token,
            buildJsonObject { put("emoji", emoji); put("active", active) }.toString(),
            mapOf("x-caper-chat-token" to chatToken),
        )
        return checked("Couldn’t save your reaction. Try again.") { update.validated(channel, message) }
    }

    /** Who reacted, with the same read access and credentials as [history]. */
    suspend fun reactors(token: String?, channel: String, message: String): ReactorList {
        require(messageId.matches(message)) { "Invalid message ID." }
        val list: ReactorList = get("/api/chat/channels/${channel.pathId()}/messages/$message/reactions", token)
        return checked("Couldn’t load reactions.") { list.validated(message) }
    }

    suspend fun setPin(token: String?, chatToken: String, channel: String, message: String, active: Boolean): PinUpdate {
        require(messageId.matches(message)) { "Invalid message ID." }
        val update: PinUpdate = request(
            "/api/chat/channels/${channel.pathId()}/messages/$message/pin", "PUT", token,
            buildJsonObject { put("active", active) }.toString(), mapOf("x-caper-chat-token" to chatToken),
        )
        return checked("Couldn’t update the pin. Try again.") { update.validated(channel, message) }
    }

    /** Your spaces' custom emoji, in rail order, for reaction pickers and the Add emoji form. */
    suspend fun emojiCatalog(token: String): List<EmojiSpace> =
        emojiCatalogOf(get<kotlinx.serialization.json.JsonElement>("/api/emojis", token))

    /** Members only: a space's emoji with who added each, and what you may change. */
    suspend fun spaceEmojis(token: String, space: String): SpaceEmojiList =
        spaceEmojiListOf(get<kotlinx.serialization.json.JsonElement>("/api/spaces/${space.pathId()}/emojis", token))

    /** Names an uploaded emoji image ([asset]), adding it to the space. A retry with the same upload and name returns it again. */
    suspend fun addEmoji(token: String, space: String, asset: String, name: String): CustomEmoji = customEmojiOf(
        post<kotlinx.serialization.json.JsonElement>(
            "/api/spaces/${space.pathId()}/emojis", buildJsonObject { put("asset", asset.assetPathId()); put("name", name) }, token,
        ),
    ) ?: throw IOException("Your emoji couldn’t be added. Try again.")

    suspend fun renameEmoji(token: String, space: String, emoji: String, name: String): CustomEmoji = customEmojiOf(
        request<kotlinx.serialization.json.JsonElement>(
            "/api/spaces/${space.pathId()}/emojis/${emoji.pathId()}", "PATCH", token, buildJsonObject { put("name", name) }.toString(),
        ),
    ) ?: throw IOException("Your emoji couldn’t be renamed. Try again.")

    /** Already removed (`404`) counts as removed. */
    suspend fun removeEmoji(token: String, space: String, emoji: String) {
        try {
            request<Unit>("/api/spaces/${space.pathId()}/emojis/${emoji.pathId()}", "DELETE", token)
        } catch (error: ApiException) {
            if (error.status != 404) throw error
        }
    }

    /** Controls whether members can start reactions with this space's emoji in other spaces and DMs. */
    suspend fun setEmojiSharing(token: String, space: String, emojiSharing: Boolean): Boolean {
        val body = request<kotlinx.serialization.json.JsonElement>(
            "/api/spaces/${space.pathId()}/emoji-sharing",
            "PUT",
            token,
            buildJsonObject { put("emojiSharing", emojiSharing) }.toString(),
        )
        val obj = body as? kotlinx.serialization.json.JsonObject
        val flag = (obj?.get("emojiSharing") as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { !it.isString }?.content
        return when (flag) {
            "true" -> true
            "false" -> false
            else -> emojiSharing
        }
    }

    suspend fun createSpace(token: String, name: String): Space = post(
        "/api/spaces", buildJsonObject { put("name", spaceName(name)) }, token,
    )
    suspend fun updateSpace(token: String, id: String, name: String): Space = request(
        "/api/spaces/${id.pathId()}", "PATCH", token, buildJsonObject { put("name", spaceName(name)) }.toString(),
    )
    suspend fun deleteSpace(token: String, id: String) { request<Unit>("/api/spaces/${id.pathId()}", "DELETE", token) }
    /** [category]: create it listed under that category. */
    suspend fun createChannel(token: String, space: String, name: String, privateChannel: Boolean, category: String? = null): Channel = post(
        "/api/spaces/${space.pathId()}/channels",
        buildJsonObject { put("name", name); put("private", privateChannel); if (category != null) put("category", category) }, token,
    )
    /** Lists [channel] under [category], or under none when null. The channel PATCH can't move it. */
    suspend fun setChannelCategory(token: String, space: String, channel: String, category: String?) {
        request<Unit>(
            "/api/spaces/${space.pathId()}/channels/${channel.pathId()}/category", "PUT", token,
            buildJsonObject { put("category", category) }.toString(),
        )
    }
    suspend fun createCategory(token: String, space: String, name: String, emoji: String?): ChannelCategory = post(
        "/api/spaces/${space.pathId()}/categories", buildJsonObject { put("name", name.trim()); put("emoji", emoji) }, token,
    )
    suspend fun updateCategory(token: String, space: String, category: String, name: String, emoji: String?): ChannelCategory = request(
        "/api/spaces/${space.pathId()}/categories/${category.pathId()}", "PATCH", token,
        buildJsonObject { put("name", name.trim()); put("emoji", emoji) }.toString(),
    )
    /** Its channels stay, without a category. */
    suspend fun deleteCategory(token: String, space: String, category: String) {
        request<Unit>("/api/spaces/${space.pathId()}/categories/${category.pathId()}", "DELETE", token)
    }
    suspend fun updateChannel(token: String, space: String, channel: String, name: String, privateChannel: Boolean): Channel = request(
        "/api/spaces/${space.pathId()}/channels/${channel.pathId()}", "PATCH", token,
        buildJsonObject { put("name", name); put("private", privateChannel) }.toString(),
    )
    suspend fun deleteChannel(token: String, space: String, channel: String) {
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}", "DELETE", token)
    }
    suspend fun joinChannel(token: String, space: String, channel: String): Channel =
        post("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/membership", token = token)
    suspend fun leaveChannel(token: String, space: String, channel: String) {
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/membership", "DELETE", token)
    }
    suspend fun acceptChannelInvitation(token: String, space: String, channel: String): Channel =
        post("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/invitation", token = token)
    suspend fun declineChannelInvitation(token: String, space: String, channel: String) {
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/invitation", "DELETE", token)
    }
    suspend fun spaceMembers(token: String, space: String): MemberList = get("/api/spaces/${space.pathId()}/members", token)
    /** One page of members (owner first, then by username) after [after], or a whole-space search for [query]. */
    suspend fun memberPage(token: String, space: String, after: String? = null, query: String? = null): MemberPage {
        val params = listOfNotNull(after?.let { "after=${java.net.URLEncoder.encode(it, "UTF-8")}" },
            query?.takeIf { it.isNotBlank() }?.let { "q=${java.net.URLEncoder.encode(it, "UTF-8")}" })
        return get("/api/spaces/${space.pathId()}/members" + if (params.isEmpty()) "" else params.joinToString("&", "?"), token)
    }
    suspend fun addSpaceMember(token: String, space: String, username: String): Member = post(
        "/api/spaces/${space.pathId()}/members", buildJsonObject { put("username", username.trim()) }, token,
    )
    suspend fun spaceInvitations(token: String, space: String): MemberList =
        get("/api/spaces/${space.pathId()}/invitations", token)
    suspend fun cancelSpaceInvitation(token: String, space: String, user: String) {
        request<Unit>("/api/spaces/${space.pathId()}/invitations/${user.pathId()}", "DELETE", token)
    }
    suspend fun acceptSpaceInvitation(token: String, space: String): Space =
        post("/api/spaces/${space.pathId()}/invitation", token = token)
    suspend fun declineSpaceInvitation(token: String, space: String) {
        request<Unit>("/api/spaces/${space.pathId()}/invitation", "DELETE", token)
    }
    /** Works signed out too; [token] is sent when there is one. */
    suspend fun invitePreview(code: String, token: String? = null): InvitePreview = get("/api/invites/${code.invitePathCode()}", token)
    suspend fun joinInvite(token: String, code: String): InviteJoin = post("/api/invites/${code.invitePathCode()}/join", token = token)
    suspend fun inviteLinks(token: String, space: String): InviteLinkList = get("/api/spaces/${space.pathId()}/invite-links", token)
    suspend fun ensureDefaultInviteLink(token: String, space: String, channelId: String? = null): InviteLink =
        request("/api/spaces/${space.pathId()}/invite-links/default" + (channelId?.let { "?channelId=${it.pathId()}" } ?: ""), "POST", token, body = "")
    suspend fun regenerateInviteLink(token: String, space: String, code: String): InviteLink =
        request("/api/spaces/${space.pathId()}/invite-links/${code.invitePathCode()}/regenerate", "POST", token, body = "")
    /** Null [channelId] lands in the space's default channel; null [maxAge] (seconds) never expires; null [maxUses] has no limit. */
    suspend fun createInviteLink(token: String, space: String, channelId: String?, maxAge: Int?, maxUses: Int?): InviteLink = post(
        "/api/spaces/${space.pathId()}/invite-links",
        buildJsonObject { put("channelId", channelId); put("maxAge", maxAge); put("maxUses", maxUses) }, token,
    )
    suspend fun revokeInviteLink(token: String, space: String, code: String) {
        request<Unit>("/api/spaces/${space.pathId()}/invite-links/${code.invitePathCode()}", "DELETE", token)
    }
    /** The space's vanity link name, null without one (owners only). */
    suspend fun vanityLink(token: String, space: String): VanityLink = get("/api/spaces/${space.pathId()}/vanity-link", token)
    suspend fun setVanityLink(token: String, space: String, code: String): VanityLink =
        request("/api/spaces/${space.pathId()}/vanity-link", "PUT", token, body = buildJsonObject { put("code", code) }.toString())
    suspend fun removeVanityLink(token: String, space: String) {
        request<Unit>("/api/spaces/${space.pathId()}/vanity-link", "DELETE", token)
    }
    /** The shareable URL on this API's origin (production `https://caper.chat/invite/<code>`). */
    fun inviteUrl(code: String): String = inviteLinkUrl(baseUrl, code)
    suspend fun removeSpaceMember(token: String, space: String, member: String) {
        request<Unit>("/api/spaces/${space.pathId()}/members/${member.pathId()}", "DELETE", token)
    }
    /** A role just above `@everyone`; a [template] key from permissions.json fills the bits (and a blank name). */
    suspend fun createRole(token: String, space: String, name: String, color: Int?, permissions: Long?, template: String?): SpaceRole = post(
        "/api/spaces/${space.pathId()}/roles",
        buildJsonObject {
            put("name", name.trim())
            if (color != null) put("color", color)
            if (permissions != null) put("permissions", permissions.toString())
            if (template != null) put("template", template)
        }, token,
    )
    /** Null [name] or [permissions] leave them; with [setColor], [color] replaces the color (null clears it). */
    suspend fun updateRole(
        token: String, space: String, role: String, name: String? = null, color: Int? = null, setColor: Boolean = false, permissions: Long? = null,
    ): SpaceRole = request(
        "/api/spaces/${space.pathId()}/roles/${role.pathId()}", "PATCH", token,
        buildJsonObject {
            if (name != null) put("name", name.trim())
            if (setColor) put("color", color)
            if (permissions != null) put("permissions", permissions.toString())
        }.toString(),
    )
    suspend fun deleteRole(token: String, space: String, role: String) {
        request<Unit>("/api/spaces/${space.pathId()}/roles/${role.pathId()}", "DELETE", token)
    }
    /** Every role except `@everyone`, highest first. */
    suspend fun orderRoles(token: String, space: String, roleIds: List<String>) {
        request<Unit>("/api/spaces/${space.pathId()}/roles/order", "PUT", token,
            buildJsonObject { putJsonArray("roles") { roleIds.forEach { add(it.pathId()) } } }.toString())
    }
    suspend fun setMemberRoles(token: String, space: String, member: String, roleIds: List<String>): MemberRoles = request(
        "/api/spaces/${space.pathId()}/members/${member.pathId()}/roles", "PUT", token,
        buildJsonObject { putJsonArray("roleIds") { roleIds.forEach { add(it.pathId()) } } }.toString(),
    )
    /** `@everyone` first. */
    suspend fun channelOverwrites(token: String, space: String, channel: String): ChannelOverwriteList =
        get("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/overwrites", token)
    /** [type] is `role` or `member`; both bit sets zero removes it. */
    suspend fun setChannelOverwrite(token: String, space: String, channel: String, type: String, id: String, allow: Long, deny: Long): ChannelOverwrite {
        require(type == "role" || type == "member") { "Invalid overwrite type." }
        return request(
            "/api/spaces/${space.pathId()}/channels/${channel.pathId()}/overwrites/$type/${id.pathId()}", "PUT", token,
            buildJsonObject { put("allow", allow.toString()); put("deny", deny.toString()) }.toString(),
        )
    }
    suspend fun deleteChannelOverwrite(token: String, space: String, channel: String, type: String, id: String) {
        require(type == "role" || type == "member") { "Invalid overwrite type." }
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/overwrites/$type/${id.pathId()}", "DELETE", token)
    }
    /** Newest first, 50 per page; [before] is the previous page's `next`. */
    suspend fun auditLog(
        token: String,
        space: String,
        before: String? = null,
        action: String? = null,
        channelId: String? = null,
    ): AuditLogPage {
        val params = buildList {
            before?.takeIf { it.isNotEmpty() }?.let { add("before=${java.net.URLEncoder.encode(it, "UTF-8")}") }
            action?.takeIf { it.isNotEmpty() }?.let { add("action=${java.net.URLEncoder.encode(it, "UTF-8")}") }
            channelId?.takeIf { it.isNotEmpty() }?.let { add("channelId=${it.pathId()}") }
        }
        val query = if (params.isEmpty()) "" else "?" + params.joinToString("&")
        return get("/api/spaces/${space.pathId()}/audit-log$query", token)
    }
    suspend fun channelMembers(token: String, space: String, channel: String): MemberList =
        get("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/members", token)
    suspend fun addChannelMember(token: String, space: String, channel: String, username: String): Member = post(
        "/api/spaces/${space.pathId()}/channels/${channel.pathId()}/members",
        buildJsonObject { put("username", username.trim()) }, token,
    )
    suspend fun removeChannelMember(token: String, space: String, channel: String, member: String) {
        request<Unit>("/api/spaces/${space.pathId()}/channels/${channel.pathId()}/members/${member.pathId()}", "DELETE", token)
    }

    /** Web: GET `${mediaRoot}/status` — the channel's media root, or the demo root for General. */
    suspend fun mediaStatus(accountToken: String?, channel: String, demo: Boolean): MediaStatus =
        get(if (demo) "/api/media/status" else "/api/channels/${channel.pathId()}/media/status", accountToken.takeUnless { demo })

    suspend inline fun <reified T> media(
        accountToken: String?,
        channel: String,
        operation: String,
        body: kotlinx.serialization.json.JsonObject = buildJsonObject {},
        mediaToken: String? = null,
        demo: Boolean = false,
    ): T = post(
        if (demo) "/api/media/$operation" else "/api/channels/${channel.pathId()}/media/$operation", body, accountToken,
        mediaToken?.let { mapOf("x-caper-media-token" to it) } ?: emptyMap(),
    )

    suspend inline fun <reified T> get(path: String, token: String? = null): T = request(path, "GET", token)
    suspend inline fun <reified T> post(
        path: String,
        body: kotlinx.serialization.json.JsonObject? = null,
        token: String? = null,
        headers: Map<String, String> = emptyMap(),
    ): T = request(path, "POST", token, body?.toString(), headers)

    suspend inline fun <reified T> request(
        path: String,
        method: String,
        token: String? = null,
        body: String? = null,
        headers: Map<String, String> = emptyMap(),
    ): T {
        val request = Request.Builder().url(baseUrl + path).apply {
            token?.let { header("Authorization", "Bearer $it") }
            headers.forEach { (name, value) -> header(name, value) }
            val requestBody = body?.toRequestBody("application/json".toMediaType())
                ?: if (method in setOf("POST", "PUT", "PATCH")) "{}".toRequestBody("application/json".toMediaType()) else null
            method(method, requestBody)
        }.build()
        for (attempt in 0..3) {
            try {
                return client.newCall(request).awaitDecoded { response ->
                    val text = response.body.string()
                    if (!response.isSuccessful) {
                        val detail = runCatching { json.decodeFromString<ErrorBody>(text) }.getOrNull()
                        throw ApiException(response.code, detail?.error ?: "Request failed (${response.code}).", detail?.code, detail?.attemptsRemaining,
                            detail?.retryAfterSeconds ?: response.header("Retry-After")?.trim()?.toIntOrNull())
                    }
                    if (T::class == Unit::class || response.code == 204 || text.isBlank()) Unit as T
                    else json.decodeFromString(text)
                }
            } catch (error: ApiException) {
                // Explicit admission rejection before any server mutation: safe
                // to retry across a rolling API deploy with bounded backoff.
                if (error.status == 503 && error.code == "api_draining" && attempt < 3) {
                    kotlinx.coroutines.delay(250L shl attempt)
                    continue
                }
                throw error
            }
        }
        throw ApiException(503, "Caper is having trouble right now. Try again in a moment.", "api_draining")
    }

    fun json() = json
}

private val externalId = Regex("^[A-Za-z0-9]{12}$")
private val canonicalSeq = Regex("^(0|[1-9][0-9]*)$")
/** Attachments have 16-character IDs; profile pictures and space icons 20 (the API's `pictures::ID_LENGTH`). */
private val assetId = Regex("^[A-Za-z0-9]{16}([A-Za-z0-9]{4})?$")
fun String.assetPathId(): String = also { require(assetId.matches(it)) { "Invalid file ID." } }
private fun String.isStorageUrl() = startsWith("https://") || startsWith("http://")
/** Runs a response's checks; a failed one reads [message], what went wrong for the person, instead of the check's own wording. */
private inline fun <T> checked(message: String, block: () -> T): T =
    try { block() } catch (error: IllegalArgumentException) { throw IllegalArgumentException(message, error) }

/**
 * Streams exactly [size] bytes with upload progress. No content type: the presigned header is
 * set verbatim. A source that turns out shorter or longer than declared fails the upload
 * instead of sending bytes that do not match the signed length.
 */
private class StreamingUploadBody(
    private val size: Long, private val open: () -> java.io.InputStream, private val progress: (Long) -> Unit,
) : okhttp3.RequestBody() {
    override fun contentType(): okhttp3.MediaType? = null
    override fun contentLength(): Long = size
    override fun writeTo(sink: okio.BufferedSink) {
        open().use { input ->
            val buffer = ByteArray(64 * 1024)
            var sent = 0L
            while (sent < size) {
                val read = input.read(buffer, 0, minOf(buffer.size.toLong(), size - sent).toInt())
                if (read < 0) throw UploadException("The file changed while uploading.")
                sink.write(buffer, 0, read)
                sent += read
                progress(sent)
            }
            if (input.read() >= 0) throw UploadException("The file changed while uploading.")
        }
    }
}
private val messageId = Regex("^[A-Za-z0-9]{15}$")
fun String.pathId(): String = also { require(externalId.matches(it)) { "Invalid resource ID." } }
private fun String.invitePathCode(): String = also { require(isInviteCode(it)) { "Invalid invite code." } }

// OkHttp invokes onResponse on its IO dispatcher. Keep body reads and JSON
// decoding there: a slow body must not block the service's Main owner context.
// Cancellation remains registered until the entire body is consumed, so it
// cancels the socket even after headers have been delivered.
@PublishedApi internal suspend fun <T> Call.awaitDecoded(decode: (Response) -> T): T = suspendCancellableCoroutine { continuation ->
    continuation.invokeOnCancellation { cancel() }
    enqueue(object : Callback {
        override fun onFailure(call: Call, error: IOException) {
            if (continuation.isActive) continuation.resumeWithException(error)
        }
        override fun onResponse(call: Call, response: Response) {
            response.use {
                try {
                    val value = decode(it)
                    if (continuation.isActive) continuation.resume(value)
                } catch (error: Throwable) {
                    if (continuation.isActive) continuation.resumeWithException(error)
                }
            }
        }
    })
}
