package chat.caper.android

import android.Manifest
import android.app.Application
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import androidx.compose.runtime.Stable
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import chat.caper.android.data.*
import chat.caper.android.model.*
import chat.caper.android.push.CaperNotifications
import chat.caper.android.push.DoNotDisturbGate
import chat.caper.android.push.ForegroundConversation
import chat.caper.android.push.IncomingCall
import chat.caper.android.push.IncomingCalls
import chat.caper.android.push.PushPayload
import chat.caper.android.push.PushActivity
import chat.caper.android.push.PushOffer
import chat.caper.android.push.PushRegistration
import chat.caper.android.push.pushOffer
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceState
import java.io.File
import java.io.IOException
import java.time.Instant
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

private val ExternalIdRegex = Regex("^[A-Za-z0-9]{12}$")

@Stable
class CaperViewModel(application: Application) : AndroidViewModel(application) {
    private val api = CaperApi()
    private val activityMutable = MutableStateFlow(ActivityInboxState())
    internal val activityInbox: StateFlow<ActivityInboxState> = activityMutable
    private var activityRequest = 0L
    private var activityReactionRequest = 0L
    private var activityShown = false
    internal fun setActivityVisible(visible: Boolean) {
        activityShown = visible
        // Rows an open kept in place (read) leave Unread only once the inbox hides.
        if (!visible) activityMutable.value = activityMutable.value.let { inbox ->
            if (inbox.unreadOnly) inbox.copy(items = inbox.items.filter { it.unread }) else inbox
        }
    }
    private val activityTargets = boundedMap<String, ActivityItem>(256)

    internal fun toggleActivityReply(item: ActivityItem) {
        if (!item.canReply) return
        activityTargets[item.draftKey] = item
        val expanded = activityMutable.value.expanded
        activityMutable.value = activityMutable.value.copy(expanded = if (item.id in expanded) expanded - item.id else expanded + (item.id to item))
    }

    internal fun sendActivityReply(item: ActivityItem, gif: KlipyGif? = null, kind: KlipyKind? = null, query: String = ""): Boolean {
        val token = accountToken ?: return false
        if (!item.canReply || gif != null && mutable.value.klipy == null) return false
        val draft = profileDrafts[item.draftKey]
        if (if (gif == null) !draft.canSend else !draft.editable) return false
        val request = accountGeneration
        val media = draft.pendingGif ?: gif
        val config = mutable.value.klipy
        val shareQuery = if (draft.pendingGif != null) draft.pendingGifQuery else query
        viewModelScope.launch {
            val result = profileDrafts.sendActivity(item, token, profileChatSession(request),
                blocked = { mutable.value.blockedIds }, gif = gif, gifQuery = query)
            if (request != accountGeneration || result == null) return@launch
            activityMutable.value = activityMutable.value.let { it.copy(statuses = it.statuses + (item.id to "Reply sent")) }
            if (media == null) draft.files.forEach { discardDraftFiles(it.key) }
            else if (config != null) klipy.share(config, kind ?: if (media.sticker) KlipyKind.STICKERS else KlipyKind.GIFS,
                media.slug, shareQuery, klipyUserAgent())
            // Gateway updates the timeline. Do not navigate or acknowledge the inbox.
        }
        return true
    }

    internal fun reactToActivity(item: ActivityItem, emoji: String, active: Boolean = true) {
        val token = accountToken ?: return
        if (!item.canReply || item.id in activityMutable.value.reacting) return
        val request = accountGeneration
        val reactionRequest = ++activityReactionRequest
        activityMutable.value = activityMutable.value.let { it.copy(error = null, reacting = it.reacting + item.id, statuses = it.statuses - item.id) }
        viewModelScope.launch {
            try {
                val channel = profileDrafts.activityDestination(item, token) { mutable.value.blockedIds }
                val (session, _) = profileChatSession(request)()
                if (request != accountGeneration) return@launch
                val update = api.setReaction(token, session, channel, requireNotNull(item.messageId), emoji, active)
                // Chips show what the server now has; web confirms "Reaction added" / "Reaction removed".
                if (request == accountGeneration) activityMutable.value = activityMutable.value.let {
                    it.copy(reactions = it.reactions + (item.id to update.reactions), statuses = it.statuses + (item.id to if (active) "Reaction added" else "Reaction removed"))
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (request == accountGeneration && reactionRequest == activityReactionRequest)
                    activityMutable.value = activityMutable.value.copy(error = message(error))
            } finally {
                if (request == accountGeneration) activityMutable.value = activityMutable.value.let { it.copy(reacting = it.reacting - item.id) }
            }
        }
    }

    private suspend fun uploadProfileFiles(person: String, id: String?, username: String, token: String, keys: Set<String>) {
        val target = activityTargets[person]
        if (target != null) profileDrafts.uploadActivity(target, token, { mutable.value.blockedIds }, keys)
        else profileDrafts.upload(person, id, username, token,
            directs = { mutable.value.directConversations }, blocked = { mutable.value.blockedIds }, keys = keys)
    }

    internal fun filterActivity(filter: ActivityFilter, unreadOnly: Boolean) {
        val current = activityMutable.value
        // A different list has not answered yet; the same one keeps its answer while it reloads.
        activityMutable.value = current.copy(filter = filter, unreadOnly = unreadOnly,
            loaded = current.loaded && filter == current.filter && unreadOnly == current.unreadOnly)
        loadActivity()
    }

    internal fun loadActivity(more: Boolean = false, poll: Boolean = false) {
        val token = accountToken ?: return
        val current = activityMutable.value
        // Polling waits for reads in flight; a filter change does not.
        if (poll && (current.loading || current.busy > 0 || current.opening != null) || more && (current.loading || current.cursor == null)) return
        val epoch = accountGeneration; val request = ++activityRequest
        val reload = !more && !poll
        // A reload keeps the previous rows in place (stale) until the new page replaces them.
        activityMutable.value = current.copy(loading = true, error = null,
            stale = if (reload) current.visibleItems.isNotEmpty() else current.stale)
        viewModelScope.launch {
            try {
                val page = api.activityInbox(token, current.filter, current.unreadOnly, if (more) current.cursor else null,
                    through = if (poll) current.items.lastOrNull() else null)
                if (epoch != accountGeneration || request != activityRequest) return@launch
                val items = (if (more) activityMutable.value.items else emptyList()) + page.items
                activityMutable.value = activityMutable.value.copy(items = items.distinctBy { it.id },
                    cursor = page.nextCursor, unreadCount = page.unreadCount, loading = false, stale = false, loaded = true)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (epoch == accountGeneration && request == activityRequest) {
                    val failed = activityMutable.value
                    // Rows kept from the previous filter must not stand in for this one.
                    activityMutable.value = if (reload) failed.copy(items = emptyList(), cursor = null, loading = false, stale = false, loaded = true, error = message(error))
                        else failed.copy(loading = false, stale = false, loaded = true, error = message(error))
                }
            }
        }
    }

    /**
     * Marks every item in [group] read at once with one request and puts them all back if the save fails;
     * [open] also navigates to the group's oldest item, where the run starts, alongside the read rather
     * than after it. An opened row stays in place, read, for the inbox to close over instead of emptying first.
     */
    internal fun readActivity(group: ActivityGroup, open: Boolean = false, onOpened: () -> Unit = {}) {
        val token = accountToken ?: return
        val start = activityMutable.value
        // Stale rows are inert, and one open runs at a time.
        if (start.stale || open && start.opening != null) return
        val epoch = accountGeneration; val navigation = generation; val opening = conversationOpeningRevision
        ++activityRequest; ++unreadRevision
        val item = group.oldest
        val rows = group.items.map { row -> start.items.firstOrNull { it.id == row.id } ?: start.expanded[row.id] ?: row }
        val unreadIds = rows.filter { it.unread }.map { it.id }.toSet()
        val unread = unreadIds.isNotEmpty()
        // Where each row sat, so a failed save puts it back in place (ascending, so earlier rows land first).
        val positions = rows.map { row -> start.items.indexOfFirst { it.id == row.id } to row }
            .filter { it.first >= 0 }.sortedBy { it.first }
        val counted = minOf(unreadIds.size, start.unreadCount.coerceAtLeast(0))
        // Unread only drops read rows, except an opened one while the inbox still shows it.
        fun ActivityInboxState.withUnread(value: Boolean) = copy(
            expanded = expanded.mapValues { (_, row) -> if (row.id in unreadIds) row.copy(unread = value) else row },
            items = items.map { if (it.id in unreadIds) it.copy(unread = value) else it }
                .filter { !unreadOnly || it.unread || open && activityShown && it.id in unreadIds })
        activityMutable.value = (if (unread) start.withUnread(false) else start).copy(
            unreadCount = start.unreadCount - counted, busy = start.busy + if (unread) 1 else 0,
            opening = if (open) group.id else start.opening, loading = false, error = null)
        if (unread) viewModelScope.launch {
            try {
                val result = try { api.readActivity(token, group.ids) }
                catch (error: CancellationException) { throw error }
                catch (error: Throwable) {
                    if (epoch == accountGeneration) {
                        val now = activityMutable.value
                        val same = now.filter == start.filter && now.unreadOnly == start.unreadOnly
                        val restored = if (!same) now.items else now.items.toMutableList().apply {
                            positions.forEach { (index, row) -> if (none { it.id == row.id }) add(index.coerceAtMost(size), row) }
                        }
                        activityMutable.value = now.copy(items = restored, unreadCount = now.unreadCount + counted).withUnread(true)
                    }
                    throw error
                }
                if (epoch != accountGeneration) return@launch
                ++unreadRevision
                val now = activityMutable.value
                // A reload answered before this read landed must not bring the row back; with several
                // reads in flight, only the last reply's count includes them all.
                activityMutable.value = now.withUnread(false).copy(unreadCount = if (now.busy == 1) result.unreadCount else now.unreadCount)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (epoch == accountGeneration) activityMutable.value = activityMutable.value.copy(error = message(error))
            } finally {
                if (epoch == accountGeneration) activityMutable.value = activityMutable.value.let { it.copy(busy = it.busy - 1) }
            }
        }
        if (open) viewModelScope.launch {
            try {
                if (activityShown && navigation == generation && opening == conversationOpeningRevision) {
                    val channel = item.conversationId ?: item.channelId
                    require(item.spaceId != null || item.conversationId != null) { "This notification is no longer available." }
                    if (!item.kind.endsWith("invitation") && mutable.value.selectedChannel?.id != channel) {
                        if (item.conversationId != null && mutable.value.directConversations.none { it.id == channel }) {
                            val conversations = api.directConversations(token).conversations
                            if (epoch != accountGeneration || navigation != generation || opening != conversationOpeningRevision || !activityShown) return@launch
                            require(conversations.any { it.id == channel }) { "This conversation is no longer available." }
                            mutable.value = mutable.value.copy(directConversations = conversations)
                        } else if (item.spaceId != null) {
                            val detail = api.space(token, item.spaceId)
                            val spaces = if (mutable.value.spaces.none { it.id == item.spaceId }) api.spaces(token) else null
                            if (epoch != accountGeneration || navigation != generation || opening != conversationOpeningRevision || !activityShown) return@launch
                            require(detail.channels.any { it.id == channel }) { "This channel is no longer available." }
                            if (spaces != null) mutable.value = mutable.value.copy(spaces = spaces.spaces.keepingPermissions(mutable.value.spaces), invitations = spaces.invitations, limits = spaces.limits)
                            require(mutable.value.spaces.any { it.id == item.spaceId }) { "This space is no longer available." }
                        }
                    }
                    if (item.messageId != null && channel != null && !item.kind.endsWith("invitation")) {
                        if (mutable.value.selectedChannel?.id == channel) {
                            goToMessage(channel, item.messageId, item.threadRootId?.takeIf { it != item.messageId },
                                onFailed = { mutable.value = mutable.value.copy(error = mutable.value.messageContextError) }, onLoaded = {})
                        } else {
                            pendingFocus = FeedbackTarget(channel, item.spaceId, item.messageId, item.threadRootId)
                            openFromNotification(item.conversationId, item.spaceId, item.channelId, item.kind)
                        }
                    } else openFromNotification(item.conversationId, item.spaceId, item.channelId, item.kind)
                    onOpened()
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (epoch == accountGeneration) activityMutable.value = activityMutable.value.copy(error = message(error))
            } finally {
                if (epoch == accountGeneration) activityMutable.value = activityMutable.value.copy(opening = null)
            }
        }
    }
    internal val whatsNew = WhatsNewClient(application, api)
    internal val phoneUpdate = PhoneUpdateClient(application, api)
    internal fun refreshWhatsNew() { viewModelScope.launch { whatsNew.refresh() } }
    internal fun reportSquishes(squishes: Int, flings: Int) {
        if (squishes <= 0 && flings <= 0) return
        val token = accountToken
        viewModelScope.launch { api.reportSquishes(squishes, flings, token) }
    }
    private val tokens = TokenStore(application)
    private val mutable = MutableStateFlow(AppUiState())
    private var lastProfileRaw: AppUiState? = null
    private var lastProfileResolved: AppUiState? = null
    val state: StateFlow<AppUiState> = mutable.map { raw ->
        val resolved = raw.withAccountProfile(lastProfileRaw, lastProfileResolved)
        lastProfileRaw = raw
        lastProfileResolved = resolved
        resolved
    }.stateIn(viewModelScope, SharingStarted.Eagerly, mutable.value)
    private var accountToken: String? = null
    private var chatToken: String? = null
    private var inFlightChatSession: Pair<Long, Deferred<String?>>? = null
    private var chatAuthor: ChatAuthor? = null
    private var gateway: GatewayClient? = null
    private var gatewayKey: Triple<String?, String?, Boolean>? = null
    private var gatewayChannelRequest = 0L
    private var gatewayChannel = ""
    private var gatewayTarget: Pair<String, Boolean>? = null
    private var gatewayPaused: Pair<String, Boolean>? = null
    private var startupPrereqs: Job? = null
    private fun <K, V> boundedMap(limit: Int = 256): MutableMap<K, V> =
        object : LinkedHashMap<K, V>(minOf(limit, 64), 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, V>?): Boolean = size > limit
        }

    private fun boundedSet(limit: Int): MutableSet<String> =
        java.util.Collections.newSetFromMap(boundedMap<String, Boolean>(limit))

    private val presenceSnapshots = boundedMap<String, Map<String, String>>(128)
    /** Isolated from root [AppUiState] so member online/idle churn does not recompose the whole screen. */
    private val mutablePresence = MutableStateFlow<Map<String, String>>(emptyMap())
    val presence: StateFlow<Map<String, String>> = mutablePresence
    /** Isolated from root [AppUiState] so typing indicators only recompose their leaf slot. */
    private val mutableTypingAuthors = MutableStateFlow<List<ChatAuthor>>(emptyList())
    val typingAuthors: StateFlow<List<ChatAuthor>> = mutableTypingAuthors
    /** Live in-progress edit text kept off root [AppUiState] so keystrokes don't recompose the app. */
    private var liveComposerEditText: String? = null
    private var presenceTimeout: Job? = null
    /** The account-wide profiles feed: open while signed in, home and in the foreground. */
    private var profileFeed: ProfileFeedClient? = null
    private var profileFeedAccount = -1L
    private var gatewayStatus: Job? = null
    private var typingExpiry: Job? = null
    // Your own typing (web's setTyping): the wanted state, what the gateway last heard and when, and the idle stop.
    private var typingActive = false
    private var typingSent = false
    private var typingSentAt = 0L
    private var typingIdle: Job? = null
    private val typers = mutableMapOf<String, TypingAuthor>()
    private var generation = 0L
    private var historyAnchorRequest = 0L
    private var durableReplayCursor: String? = null
    private var refreshingHistory = false
    private var accountGeneration = 0L
    private var spaceAccessGeneration = 0L
    internal val accountEpoch: Long get() = accountGeneration
    // Saved off the main thread, in order; edits also save for the account's other devices (docs/media.md "Draft sync").
    private val draftWriter = java.util.concurrent.Executors.newSingleThreadExecutor()
    internal val drafts = ConversationDrafts(draftWriter).also {
        it.edited = { key, now -> if (now) flushDraft(key) else scheduleDraftSave(key) }
        it.changed = { scheduleDraftWrite() }
    }
    private var draftWrite: Job? = null
    private val draftSaveTimers = mutableMapOf<String, Job>()
    private val draftSaves = mutableMapOf<String, Job>()
    private val draftsAppliedMutable = MutableSharedFlow<String>(extraBufferCapacity = 64)
    /** Keys of drafts another device changed; the composer showing one takes its new text. */
    internal val draftsApplied: SharedFlow<String> = draftsAppliedMutable
    internal val profileDrafts = ProfileMessageDrafts(api)
    // Scheduled messages (docs/media.md "Scheduled messages").
    private val scheduledMutable = MutableStateFlow(ScheduledState())
    /** The account's pending and failed scheduled messages, soonest first. */
    internal val scheduledMessages: StateFlow<ScheduledState> = scheduledMutable
    /** Sent and canceled ones never come back, even from a list read before they finished. */
    private val scheduledFinished = boundedSet(256)
    /** Changes heard while the list reloads, applied over its answer. */
    private var scheduledHeard: MutableList<ScheduledMessage>? = null
    private var scheduledReload = 0L
    private var reportedTimeZone: String? = null
    private val timeZoneChanges = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: android.content.Context, intent: android.content.Intent) { reportTimeZone() }
    }.also {
        ContextCompat.registerReceiver(application, it, android.content.IntentFilter(android.content.Intent.ACTION_TIMEZONE_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    internal val spaceAccessEpoch: Long get() = spaceAccessGeneration
    private var voiceAuthorizationRequest = 0L
    private val pendingSends = PendingSendTracker()
    /** KLIPY is called from the device itself, without Caper credentials (docs/media.md "GIFs and stickers (KLIPY)"). */
    private val klipy = KlipyClient(api.client)
    /** The system WebView's user agent: KLIPY serves ads only to mobile user agents. Computed off Main once. */
    @Volatile private var cachedKlipyUserAgent: String? = null
    @Volatile private var klipyUserAgentLoaded = false
    private suspend fun klipyUserAgent(): String? {
        if (klipyUserAgentLoaded) return cachedKlipyUserAgent
        val resolved = withContext(Dispatchers.IO) {
            runCatching { android.webkit.WebSettings.getDefaultUserAgent(getApplication()) }.getOrNull()
        }
        cachedKlipyUserAgent = resolved
        klipyUserAgentLoaded = true
        return resolved
    }
    private val unloadedReactions = boundedMap<String, ReactionUpdate>(256)
    /** Parents whose last reply was deleted, by that deletion's sequence. */
    private val emptiedThreads = boundedMap<String, java.math.BigInteger>(256)
    private val unloadedAttachments = boundedMap<String, AttachmentsUpdate>(256)
    /** Link cards for messages not loaded yet, applied when they arrive (`data/Embeds.kt`). */
    private val unloadedEmbeds = linkedMapOf<String, EmbedsUpdate>()
    private data class ReactionIntent(val emoji: String, val active: Boolean, val version: Long, val custom: CustomEmoji? = null)
    private val reactionIntents = mutableMapOf<String, LinkedHashMap<String, ReactionIntent>>()
    private val reactionWorkers = mutableMapOf<String, Job>()
    private val authoritativeReactionMessages = boundedMap<String, ChatMessage>(512)
    private val reactorCache = ReactorCache()
    private val pinSnapshots = boundedMap<String, ChatMessage>(256)
    private val forwardSnapshots = linkedMapOf<String, ChatMessage>()
    private val editSnapshots = boundedMap<String, ChatMessage>(256)
    private var pinSnapshotCursor: String? = null
    private val pinWorkers = mutableMapOf<String, Job>()
    private var reactionIntentVersion = 0L
    private var directRefresh: Job? = null
    private var urlRefreshJob: Job? = null
    private var voiceActivityRefresh: Job? = null
    private var peopleRefresh: Job? = null
    private var pendingDirectIntent: String? = null
    private var pendingChannelIntent: Pair<String, String>? = null
    /** A `feedback` notification tapped before Home was ready; opened once it is. */
    private var pendingFeedback: FeedbackTarget? = null
    /** Nonzero while [loadHome] has not yet chosen what to open, so a tap waits for it instead of racing it. */
    private var homeRouting = 0L
    private var homeRoutingRequests = 0L
    /** A report to focus (its message and thread) once its conversation opens the usual way. */
    private var pendingFocus: FeedbackTarget? = null
    /** The last visit opened, for Try again. */
    private var lastVisit: FeedbackTarget? = null
    private var feedbackRequest = 0L
    private var pendingInvitationIntent: Triple<String, String, String?>? = null
    private var notificationRouteRevision = 0L
    private val conversationHistories = linkedMapOf<String, ChatHistory>()
    private var conversationHistoryJob: Job? = null
    private var openingConversationId: String? = null
    private var conversationOpeningRevision = 0L
    private var openingForward = false
    private var notificationEdits: NotificationEdits? = null
    private var foreground = false
    private val uploader = AttachmentUploader(api)
    private val preparer by lazy { AttachmentPreparer(application) }
    private val pictureUploader = PictureUploader(api)
    /** Profile picture and space icon changes in flight, by [AppUiState.pictureSaves] key. */
    private val pictureJobs = mutableMapOf<String, Job>()
    /** The `GET /api/emojis` refresh in flight; pickers opening meanwhile share it. */
    private var emojiCatalogJob: Job? = null
    private var emojiCatalogGeneration = -1L
    /** Client compression settings from `GET /api/assets/usage`. */
    private var compression = CompressionSettings()
    private val uploadJobs = mutableMapOf<String, Job>()
    private val draftDirectories = mutableMapOf<String, File>()
    private val preparedDrafts = mutableMapOf<String, PreparedAttachment>()
    /** Each draft's local copy of the picked original, which retries and edits prepare again. */
    private val pickedDrafts = mutableMapOf<String, PickedFile>()
    /** A draft's folder for files prepared since its latest edit: new each time, so no thumbnail shows a stale picture. */
    private val draftOutputs = mutableMapOf<String, File>()
    /** Conversation files removed in the last [REMOVAL_GRACE_MS]; profile files park in [profileDrafts]. */
    private val parkedDrafts = ParkedDrafts<AttachmentDraftTarget>()
    /** Each parked file's release, by draft key; adding the file again cancels it. */
    private val parkTimers = mutableMapOf<String, Job>()
    private var pendingNeedsUpload = false
    /** Drafts moved into the pending message; restored by Edit, deleted once confirmed. */
    private var pendingDrafts: List<DraftAttachmentUi> = emptyList()
    /** Messages sent while another was in flight, in order; each goes once the one before it is confirmed. */
    private var queuedSends: List<QueuedSend> = emptyList()
    /** The pending send's next automatic retry ([sendRetryDelayMs]), and how many it has used. */
    private var sendRetry: Job? = null
    private var sendRetries = 0
    private val directRequests = LatestRequest()
    /** The account's gateway notifications subscription is live: timer polls slow down ([shellPollIntervalMs]). */
    private val notificationsLive = MutableStateFlow(false)
    private var notificationsDropped = false
    private val urlRefresh = AttachmentUrlRefresh()
    private val urlQueue = linkedSetOf<String>()
    private var urlBatch: Job? = null
    private var threadRequest = 0L
    /** `profile.updated` events received so far, and each person's latest with its count (see [repairProfiles]). */
    private var profileEventCount = 0L
    private val profileEvents: MutableMap<String, Pair<Long, ProfilePerson>> =
        object : LinkedHashMap<String, Pair<Long, ProfilePerson>>(64, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Pair<Long, ProfilePerson>>?): Boolean = size > 512
        }
    private val uploadRoot = File(application.cacheDir, "attachment-uploads")
    private val uploadSession = File(uploadRoot, UUID.randomUUID().toString())
    private val threadPages: MutableMap<String, ThreadUi> =
        object : LinkedHashMap<String, ThreadUi>(16, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ThreadUi>?): Boolean = size > 16
        }
    private val threadPrefetches: MutableMap<String, Job> = mutableMapOf()
    private val threadSubscriptions: MutableMap<String, CaperApi.ThreadSubscription> =
        object : LinkedHashMap<String, CaperApi.ThreadSubscription>(32, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, CaperApi.ThreadSubscription>?): Boolean = size > 64
        }
    private val threadSubscriptionPrefetches: MutableSet<String> = mutableSetOf()
    /** Web/Apple: the channel last opened in each space, in memory; returning to the space reopens it. */
    private val lastChannelBySpace = boundedMap<String, String>(128)
    /** Web's membershipRevision: a background reconcile never applies a snapshot taken while a change here ran. */
    private var membershipChanges = 0
    private var membershipRevision = 0L
    private var membershipRefresh: Job? = null
    private var unreadRevision = 0L
    private var unreadRefreshScheduled: Job? = null
    private var inFlightUnreadSpaces: Pair<Long, Deferred<UnreadSpaces>>? = null
    private var unreadSpacesLoaded = false
    private val channelReads = boundedMap<String, String>(512)
    /** One read marker request per conversation at a time; events meanwhile coalesce into the next ([ReadMarkerQueue]). */
    private val channelReadQueue = ReadMarkerQueue<String>()
    private val directReadQueue = ReadMarkerQueue<Unit>()
    private var conversationVisible = true
    private var threadUnreadJob: Job? = null
    private var threadUnreadRevision = 0L
    private var threadUnreadDirty = false
    private val threadReadPending = mutableSetOf<String>()
    private var inviteLinkSequence = 0L
    /** An opened invite link that has not been shown yet; persisted briefly so switching to mail for a sign-in code survives process death. */
    private val pendingInviteLink = MutableStateFlow<InviteLinkRequest?>(null)
    private val onboardingPrefs by lazy { getApplication<Application>().getSharedPreferences("onboarding", Context.MODE_PRIVATE) }
    /** A message link waiting for sign-in: (channel, message). */
    private val pendingMessageLink = MutableStateFlow<Pair<String, String>?>(null)
    val messageLinkToOpen: StateFlow<Pair<String, String>?> =
        combine(pendingMessageLink, state) { link, current -> link?.takeIf { opensInviteLinks(current) } }
            .stateIn(viewModelScope, SharingStarted.Eagerly, null)
    /**
     * The opened invite link for "Join with invite link" to show, once someone with a finished
     * profile is home: a link opened while signed out or setting up a profile waits until then.
     */
    val inviteLinkToOpen: StateFlow<InviteLinkRequest?> =
        combine(pendingInviteLink, state) { link, current -> link?.takeIf { opensInviteLinks(current) } }
            .stateIn(viewModelScope, SharingStarted.Eagerly, null)
    /** What another app shared, until it goes into a conversation or is cancelled; in memory only. */
    private val pendingShare = MutableStateFlow<IncomingShare?>(null)
    /** The share whose conversation picker to show, once someone with a finished profile is home. */
    internal val shareToPlace: StateFlow<IncomingShare?> =
        combine(pendingShare, state) { share, current -> share?.takeIf { opensInviteLinks(current) } }
            .stateIn(viewModelScope, SharingStarted.Eagerly, null)
    private var shortcutsRefreshedAt = 0L

    init {
        restorePendingInviteLink()
        loadHome()
        // Working copies only matter to this process; drop any left by an earlier one.
        viewModelScope.launch(Dispatchers.IO) { uploadRoot.listFiles()?.filter { it != uploadSession }?.forEach { it.deleteRecursively() } }
        viewModelScope.launch { state.map { it.selectedChannel?.id }.distinctUntilChanged().collect { publishForegroundConversation(); refreshThreadUnread() } }
        viewModelScope.launch { PushActivity.received.collect { scheduleUnreadRefresh() } }
        // A DM call's push while the app is open rings here, like the live event.
        viewModelScope.launch { IncomingCalls.ringing.collect(::ringIncoming) }
        // Joining a DM's call (Accept, the header's Call, or elsewhere) answers its ring.
        viewModelScope.launch {
            VoiceCallService.state.map { voice -> voice.channelId?.takeIf { voice.direct && inVoice(voice) } }.distinctUntilChanged().collect { id ->
                if (id != null && mutable.value.incomingCall?.conversationId == id) answerIncoming()
            }
        }
        // The rail stops showing voice in a space you just left at once, not at the
        // next poll; a read once your leave has landed restores it if others remain.
        viewModelScope.launch {
            var previous: String? = null
            VoiceCallService.state.map { voice -> voice.spaceId?.takeIf { !voice.direct && inVoice(voice) } }.distinctUntilChanged().collectLatest { spaceId ->
                val left = previous
                previous = spaceId
                if (left == null) return@collectLatest
                mutable.value = mutable.value.copy(voiceActivitySpaceIds = mutable.value.voiceActivitySpaceIds - left)
                delay(2_000)
                voiceActivityRefresh?.cancel()
                refreshVoiceActivity()
            }
        }
        // Pushes check Do Not Disturb on disk, so they hold back even when this process isn't running.
        viewModelScope.launch {
            state.map { it.notificationSettings }.distinctUntilChanged().collect { settings ->
                if (settings != null) withContext(Dispatchers.IO) { DoNotDisturbGate.set(getApplication(), settings.pausedUntil) }
            }
        }
    }

    /** Releases off-screen conversation and thread caches under memory pressure or backgrounding. */
    fun trimMemory() {
        val current = mutable.value
        val keepConversation = current.selectedDirectId ?: current.selectedChannel?.id
        conversationHistories.entries.removeAll { it.key != keepConversation }
        val keepThread = current.thread?.rootId
        threadPages.entries.removeAll { it.key != keepThread }
        if (VoiceCallService.state.value.phase == VoiceState.Phase.IDLE) {
            SharedHttpClient.base.connectionPool.evictAll()
        }
    }

    private fun loadHome(clearStoredToken: Boolean = false) {
        val requestAccountGeneration = accountGeneration
        val routing = ++homeRoutingRequests
        homeRouting = routing
        notificationEdits = null
        lastChannelBySpace.clear()
        profileEvents.clear()
        cancelConversationOpening()
        conversationHistories.clear()
        mutablePresence.value = emptyMap()
        mutableTypingAuthors.value = emptyList()
        mutable.value = AppUiState(screen = SessionScreen.Loading, busy = true)
        viewModelScope.launch {
            try {
                // Android Keystore decryption is a binder round trip: keep it off the main thread at launch.
                val stored = withContext(Dispatchers.IO) {
                    if (clearStoredToken) {
                        tokens.clear()
                        null
                    } else {
                        tokens.read()
                    }
                }
                // The space list and DMs need only the token: fetch them beside the account, not after it.
                val spacesRequest = stored?.let { async { runCatching { api.spaces(it) } } }
                val directsRequest = stored?.let { async { runCatching { api.directConversations(it) } } }
                val account = if (stored == null) null else try {
                    api.me(stored).also { accountToken = stored }
                } catch (error: CancellationException) { throw error } catch (error: Throwable) {
                    if (error is ApiException && error.status == 401) {
                        withContext(Dispatchers.IO) { tokens.clear() }
                        accountToken = null
                        clearAccountCaches()
                        null
                    }
                    else {
                        // A failed load keeps the session, as on web: its status page offers Try again.
                        if (requestAccountGeneration == accountGeneration) mutable.value = AppUiState(screen = SessionScreen.Unavailable(null, message(error)))
                        return@launch
                    }
                }
                if (requestAccountGeneration != accountGeneration) return@launch
                if (account != null && (account.username == null || account.displayName == null)) {
                    mutable.value = AppUiState(screen = SessionScreen.Profile(account), account = account)
                    return@launch
                }
                if (account == null) {
                    mutable.value = AppUiState(screen = SessionScreen.SignedOut)
                    return@launch
                }
                // The account's unsent drafts, from before a restart or update too.
                drafts.openAsync(java.io.File(getApplication<Application>().noBackupFilesDir, "drafts"), account.id)
                if (requestAccountGeneration != accountGeneration) return@launch
                val list = try { requireNotNull(spacesRequest).await().getOrThrow() } catch (error: CancellationException) { throw error } catch (error: Throwable) {
                    if (requestAccountGeneration == accountGeneration)
                        mutable.value = AppUiState(screen = SessionScreen.Unavailable(account, message(error)), account = account)
                    return@launch
                }
                val directs = requireNotNull(directsRequest).await()
                if (requestAccountGeneration != accountGeneration) return@launch
                mutable.value = AppUiState(
                    screen = SessionScreen.Home, restoring = true, account = account,
                    spaces = list.spaces, invitations = list.invitations, limits = list.limits,
                    directConversations = directs.getOrNull()?.conversations.orEmpty(),
                    error = directs.exceptionOrNull()?.let(::message),
                )
                viewModelScope.launch {
                    delay(RESTORE_LIMIT_MS)
                    if (requestAccountGeneration == accountGeneration) finishRestoring()
                }
                syncProfileFeed()
                refreshBlocks()
                refreshNotificationSettings()
                checkOfficialSpace(requestAccountGeneration)
                if (requestAccountGeneration != accountGeneration) return@launch
                val sessionJob = viewModelScope.launch { createChatSession(requestAccountGeneration) }
                val uploadsJob = checkUploads(requestAccountGeneration)
                val klipyJob = checkKlipy(requestAccountGeneration)
                val draftsJob = reloadDrafts()
                val scheduledJob = reloadScheduled()
                startupPrereqs?.cancel()
                startupPrereqs = viewModelScope.launch {
                    listOfNotNull(sessionJob, uploadsJob, klipyJob, draftsJob, scheduledJob).joinAll()
                }
                reportTimeZone()
                shortcutsRefreshedAt = 0L
                refreshShareShortcuts()
                startDirectRefresh()
                viewModelScope.launch {
                    val pushOn = PushRegistration.isEnabled(getApplication())
                    if (requestAccountGeneration != accountGeneration) return@launch
                    if (pushOn) runCatching { PushRegistration.enable(getApplication()) }
                    else offerPush(account.id, requestAccountGeneration)
                }
                val pending = pendingDirectIntent?.let { id -> mutable.value.directConversations.firstOrNull { it.id == id } }
                val pendingChannel = pendingChannelIntent?.takeIf { (space, _) -> list.spaces.any { it.id == space } }
                pendingChannelIntent = null
                val feedback = pendingFeedback?.takeIf { account.feedbackTeam }
                pendingFeedback = null
                if (homeRouting == routing) homeRouting = 0
                val invite = pendingInvitationIntent
                pendingInvitationIntent = null
                if (feedback != null) { pendingDirectIntent = null; openFeedbackConversation(feedback) }
                else if (invite != null) { finishRestoring(); openFromNotification(null, invite.second, invite.third, invite.first) }
                else if (pending != null) { pendingDirectIntent = null; selectDirect(pending) }
                else if (pendingChannel != null) selectSpace(pendingChannel.first, pendingChannel.second)
                else {
                    // Launch reopens the last space and channel, as web does, instead of
                    // the first joined channel. selectSpace only reopens a still-joined one.
                    val saved = withContext(Dispatchers.IO) { SpaceLandings.load(getApplication(), account.id) }
                    if (requestAccountGeneration != accountGeneration) return@launch
                    val spaceId = initialSpaceId(list.spaces.map { it.id }, saved)
                    if (spaceId == null) finishRestoring()
                    else {
                        val savedChannel = saved?.takeIf { it.spaceId == spaceId }?.channelId
                        if (savedChannel != null) lastChannelBySpace[spaceId] = savedChannel
                        selectSpace(spaceId)
                    }
                }
            } catch (error: Throwable) {
                if (requestAccountGeneration == accountGeneration) {
                    mutable.value = AppUiState(screen = SessionScreen.SignedOut, error = message(error))
                }
            } finally {
                if (homeRouting == routing) homeRouting = 0
            }
        }
    }

    /** The status page's Try again: rerun the launch with the stored session. */
    fun retryLoading() = loadHome()

    fun showLogin() { mutable.value = mutable.value.copy(screen = SessionScreen.SignedOut, error = null) }

    // Sign-in requests keep the current error on screen until their result replaces it, so the form never jumps.
    fun requestCode(email: String) = launchAccountAction(keepError = true) { request ->
        val challenge = api.requestCode(email)
        val cooldownMillis = challenge.resendAfterSeconds?.coerceAtLeast(0)?.times(1_000L) ?: RESEND_COOLDOWN_MILLIS
        val resendsRemaining = challenge.resendsRemaining?.coerceAtLeast(0) ?: MAX_CODE_RESENDS
        val notice = codeStatusNotice(challenge.reused, resend = false, resendsRemaining, cooldownMillis)
        if (request == accountGeneration) mutable.value = mutable.value.copy(
            error = null,
            screen = SessionScreen.Verify(
                challenge.challengeId,
                email,
                sentAt = android.os.SystemClock.elapsedRealtime(),
                resendsRemaining = resendsRemaining,
                resendCooldownMillis = cooldownMillis,
                notice = notice,
            ),
        )
    }

    /**
     * "Resend code" and "Email me a new code": a new code for the same email entry. The new
     * challenge replaces the old one (fresh attempts) and restarts the resend wait. With no
     * resends left it is offered again once the server's wait ends, and the server decides.
     * A 429 sends nothing, so the current code step stays, with the error.
     */
    fun resendCode() = launchAccountAction(keepError = true) { request ->
        val screen = mutable.value.screen as? SessionScreen.Verify ?: return@launchAccountAction
        val challenge = api.requestCode(screen.email)
        val cooldownMillis = challenge.resendAfterSeconds?.coerceAtLeast(0)?.times(1_000L) ?: RESEND_COOLDOWN_MILLIS
        val resendsRemaining = challenge.resendsRemaining?.coerceAtLeast(0) ?: (screen.resendsRemaining - 1).coerceAtLeast(0)
        val notice = codeStatusNotice(challenge.reused, resend = true, resendsRemaining, cooldownMillis)
        if (request == accountGeneration && mutable.value.screen == screen) mutable.value = mutable.value.copy(
            error = null,
            screen = SessionScreen.Verify(
                challenge.challengeId,
                screen.email,
                resends = if (challenge.reused) screen.resends else screen.resends + 1,
                sentAt = android.os.SystemClock.elapsedRealtime(),
                resendsRemaining = resendsRemaining,
                resendCooldownMillis = cooldownMillis,
                notice = notice,
            ),
        )
    }

    fun verify(challenge: String, code: String) = launchAccountAction(keepError = true) { request ->
        val result = try { api.verifyCode(challenge, code) } catch (error: ApiException) {
            val screen = mutable.value.screen
            if (request == accountGeneration && error.status == 401 && screen is SessionScreen.Verify && screen.challengeId == challenge)
                mutable.value = mutable.value.copy(screen = screen.copy(attemptsRemaining = error.attemptsRemaining))
            throw error
        }
        if (request != accountGeneration) return@launchAccountAction
        clearAccountCaches()
        presenceSnapshots.clear()
        channelReads.clear(); channelReadQueue.clear(); directReadQueue.clear()
        activityTargets.clear()
        profileRecipients.clear()
        withContext(Dispatchers.IO) { tokens.write(result.token) }
        if (request != accountGeneration) return@launchAccountAction
        accountToken = result.token
        inFlightChatSession?.second?.cancel(); inFlightChatSession = null
        inFlightUnreadSpaces?.second?.cancel(); inFlightUnreadSpaces = null; unreadSpacesLoaded = false
        chatToken = null
        chatAuthor = null
        if (result.account.username == null || result.account.displayName == null) {
            mutable.value = AppUiState(screen = SessionScreen.Profile(result.account), account = result.account)
        } else loadHome()
    }

    fun saveProfile(username: String, displayName: String) = launchAccountAction { request ->
        val account = profileRequest { api.profile(requireAccountToken(), username, displayName) }
        if (request == accountGeneration) loadHome()
    }

    internal suspend fun updateProfile(username: String, displayName: String, draft: ProfileDraft, epoch: Long) {
        check(epoch == accountGeneration && draft.baseline.id == mutable.value.account?.id)
        check(!draft.picturePending) { "Finish preparing your picture before saving." }
        val token = requireAccountToken()
        draft.prepared?.let { picture ->
            if (draft.stagedAsset == null) {
                val staged = pictureUploader.upload(token, PictureTarget.Avatar, picture, draft = true)
                check(epoch == accountGeneration)
                // Completion's account is deliberately NOT applied: only the atomic save commits.
                draft.stagedAsset = staged.id
            }
        }
        val saved = profileRequest { api.profile(token, username, displayName, draft.avatar()) }
        check(epoch == accountGeneration)
        applyOwnAccount(saved)
        inFlightChatSession?.second?.cancel(); inFlightChatSession = null
        inFlightUnreadSpaces?.second?.cancel(); inFlightUnreadSpaces = null; unreadSpacesLoaded = false
        chatToken = null
        chatAuthor = null
        mutable.value = mutable.value.copy(chatAuthorId = null)
        // The profile is committed already; a chat-session failure must not turn it into a failed save.
        viewModelScope.launch { createChatSession(epoch) }
    }

    /**
     * Web: the server ends the session first (and with it this phone's push registration); if it
     * can't be reached you stay signed in and are told so, rather than holding a live session.
     */
    fun logout() {
        val token = accountToken ?: return signOutLocally()
        if (mutable.value.loggingOut) return
        val request = accountGeneration
        mutable.value = mutable.value.copy(loggingOut = true, error = null)
        viewModelScope.launch {
            val ended = try { api.logout(token); true }
            catch (error: CancellationException) { throw error }
            // An already-ended session is logged out.
            catch (error: ApiException) { error.status == 401 }
            catch (_: Throwable) { false }
            if (request != accountGeneration) return@launch
            if (ended) signOutLocally()
            else mutable.value = mutable.value.copy(loggingOut = false, error = "Couldn’t log out. Check your connection and try again.")
        }
    }

    private fun clearAccountCaches() {
        conversationHistories.clear()
        mutablePresence.value = emptyMap()
        profileEvents.clear()
        profileEventCount = 0L
        lastChannelBySpace.clear()
        threadReadPending.clear()
        notificationSaveOrder.clear()
        availabilityRequests.values.forEach { it.cancel() }
        availabilityRequests.clear()
        preparedVoice.clear()
    }

    private fun signOutLocally() {
        val token = accountToken
        VoiceCallService.stop(getApplication())
        ++accountGeneration
        ++activityRequest; activityMutable.value = ActivityInboxState()
        activityTargets.clear()
        activityShown = false
        ++spaceAccessGeneration
        invalidate()
        clearAccountCaches()
        presenceSnapshots.clear()
        // Signing out gives up every conversation's staged files.
        (mutable.value.attachmentDrafts.values.flatten() + parkedDrafts.releaseAll()).forEach { abandonDraft(it) }
        mutable.value = mutable.value.copy(attachmentDrafts = emptyMap(), attachmentErrors = emptyMap(), pictureSaves = emptyMap(),
            incomingCall = null, callJoinRequest = null)
        incomingTimeout?.cancel(); stopIncomingRingAudio(); callJoinTimeout?.cancel()
        pictureJobs.values.forEach { it.cancel() }; pictureJobs.clear()
        accountToken = null
        syncProfileFeed()
        inFlightChatSession?.second?.cancel(); inFlightChatSession = null
        inFlightUnreadSpaces?.second?.cancel(); inFlightUnreadSpaces = null; unreadSpacesLoaded = false
        chatToken = null
        chatAuthor = null
        channelReads.clear(); channelReadQueue.clear(); directReadQueue.clear(); ++unreadRevision
        pendingFeedback = null; pendingFocus = null; lastVisit = null; ++feedbackRequest
        directRefresh?.cancel(); directRefresh = null
        voiceActivityRefresh?.cancel(); voiceActivityRefresh = null
        mutable.value = mutable.value.copy(voiceActivitySpaceIds = emptySet())
        peopleRefresh?.cancel(); peopleRefresh = null
        draftSaveTimers.values.forEach { it.cancel() }; draftSaveTimers.clear()
        draftSaves.values.forEach { it.cancel() }; draftSaves.clear()
        drafts.clear()
        ++scheduledReload; scheduledHeard = null; scheduledFinished.clear(); reportedTimeZone = null
        scheduledMutable.value = ScheduledState()
        profileDrafts.clear().forEach { draft ->
            draft.attachment?.id?.let { id -> if (token != null) viewModelScope.launch(NonCancellable) { api.cancelAsset(token, id) } }
            discardDraftFiles(draft.key)
        }
        profileRecipients.clear()
        notificationEdits = null
        viewModelScope.launch(Dispatchers.IO) { DoNotDisturbGate.set(getApplication(), null) }
        pendingInvitationIntent = null
        pendingChannelIntent = null
        pendingDirectIntent = null
        pendingInviteLink.value = null
        clearPersistedInviteLink()
        pendingShare.value = null
        ShareShortcuts.clear(getApplication())
        // Local cleanup only: the server already revoked this session's push address.
        if (token != null) viewModelScope.launch { PushRegistration.disable(getApplication(), token) }
        loadHome(clearStoredToken = true)
    }

    /**
     * A notification tap: a DM by [conversationId], or a channel by [spaceId] and [channelId].
     * A `feedback` [kind] opens the visit view at [messageId] with the thread [threadRootId]
     * (or the message's own) open; invitations and message requests follow, then the rest.
     */
    fun openFromNotification(
        conversationId: String?, spaceId: String?, channelId: String?,
        kind: String? = null, messageId: String? = null, threadRootId: String? = null,
    ) {
        val id = ExternalIdRegex
        val routeRevision = ++notificationRouteRevision
        pendingInvitationIntent = null
        consumeNotificationInvitation()
        feedbackTargetFromNotification(kind, conversationId, spaceId, channelId, messageId, threadRootId)?.let { target ->
            val current = mutable.value
            val waiting = current.screen != SessionScreen.Home || current.account == null || homeRouting != 0L
            if (waiting || current.account?.feedbackTeam == true) {
                pendingDirectIntent = null; pendingChannelIntent = null
                if (waiting) pendingFeedback = target else openFeedbackConversation(target)
                return
            }
        }
        if (kind == "space.invitation" || kind == "channel.invitation") {
            if (conversationId != null || spaceId == null || !id.matches(spaceId) ||
                kind == "space.invitation" && channelId != null ||
                kind == "channel.invitation" && (channelId == null || !id.matches(channelId))) return
            pendingDirectIntent = null; pendingChannelIntent = null
            if (mutable.value.screen != SessionScreen.Home) {
                pendingInvitationIntent = Triple(kind, spaceId, channelId)
                return
            }
            val epoch = accountGeneration
            val navigation = generation
            val directNavigation = conversationOpeningRevision
            viewModelScope.launch {
                try {
                    val token = requireAccountToken()
                    val list = api.spaces(token)
                    if (epoch != accountGeneration || routeRevision != notificationRouteRevision ||
                        navigation != generation || directNavigation != conversationOpeningRevision) return@launch
                    mutable.value = mutable.value.copy(spaces = list.spaces.keepingPermissions(mutable.value.spaces), invitations = list.invitations, limits = list.limits)
                    if (kind == "space.invitation") {
                        val invitation = list.invitations.firstOrNull { it.id == spaceId }
                        mutable.value = mutable.value.copy(notificationInvitation = invitation,
                            error = if (invitation == null) "This invitation is no longer available." else null)
                    } else {
                        if (list.spaces.none { it.id == spaceId }) {
                            mutable.value = mutable.value.copy(error = "This invitation is no longer available.")
                            return@launch
                        }
                        val detail = api.space(token, spaceId)
                        if (epoch != accountGeneration || routeRevision != notificationRouteRevision ||
                            navigation != generation || directNavigation != conversationOpeningRevision) return@launch
                        if (detail.channelInvitations.none { it.channel.id == channelId }) {
                            mutable.value = mutable.value.copy(error = "This invitation is no longer available.")
                            return@launch
                        }
                        if (showsSpace(mutable.value, spaceId)) mutable.value = mutable.value.copy(selectedSpace = detail)
                        else selectSpace(spaceId)
                        mutable.value = mutable.value.copy(notificationBrowseSpace = spaceId)
                    }
                } catch (error: Throwable) {
                    if (epoch == accountGeneration && routeRevision == notificationRouteRevision && navigation == generation &&
                        directNavigation == conversationOpeningRevision) mutable.value = mutable.value.copy(error = message(error))
                }
            }
            return
        }
        if (conversationId != null) {
            if (!id.matches(conversationId)) return
            pendingChannelIntent = null
            mutable.value.directConversations.firstOrNull { it.id == conversationId }?.let(::selectDirect)
                ?: run { pendingDirectIntent = conversationId; refreshDirectConversations() }
            return
        }
        if (spaceId == null || channelId == null || !id.matches(spaceId) || !id.matches(channelId)) return
        pendingDirectIntent = null
        val current = mutable.value
        if (current.screen != SessionScreen.Home) { pendingChannelIntent = spaceId to channelId; return }
        if (current.selectedChannel?.id == channelId) return
        val loaded = current.selectedSpace?.takeIf { it.space.id == spaceId }?.channels?.firstOrNull { it.id == channelId }
        if (loaded != null) selectChannel(loaded) else selectSpace(spaceId, channelId)
    }

    /**
     * An invite link opened from another app (`https://caper.chat/invite/<code>` or
     * `caper://invite/<code>`): "Join with invite link" opens with it and loads its preview, now or
     * after sign-in and profile setup ([inviteLinkToOpen]). A newer link replaces one still
     * waiting; anything that is not an invite link is ignored.
     */
    fun openInviteLink(url: String) {
        val code = inviteCode(url) ?: return
        val trimmed = url.trim()
        pendingInviteLink.value = InviteLinkRequest(trimmed, code, ++inviteLinkSequence)
        onboardingPrefs.edit()
            .putString(PENDING_INVITE_URL_KEY, trimmed)
            .putLong(PENDING_INVITE_AT_KEY, System.currentTimeMillis())
            .apply()
    }

    private fun restorePendingInviteLink() {
        val savedUrl = onboardingPrefs.getString(PENDING_INVITE_URL_KEY, null) ?: return
        val savedAt = onboardingPrefs.getLong(PENDING_INVITE_AT_KEY, 0L)
        val fresh = System.currentTimeMillis() - savedAt in 0 until PENDING_INVITE_TTL_MS
        val code = if (fresh) inviteCode(savedUrl) else null
        if (code != null) {
            pendingInviteLink.value = InviteLinkRequest(savedUrl, code, ++inviteLinkSequence)
        } else {
            clearPersistedInviteLink()
        }
    }

    private fun clearPersistedInviteLink() {
        onboardingPrefs.edit()
            .remove(PENDING_INVITE_URL_KEY)
            .remove(PENDING_INVITE_AT_KEY)
            .apply()
    }

    /**
     * Files, text or links shared from another app ([ShareActivity]). A Sharing Shortcut names its
     * conversation and goes straight there; otherwise [shareToPlace] asks which one. A newer
     * share replaces one still waiting.
     */
    internal fun receiveShare(share: IncomingShare) {
        val target = share.target
        if (target == null) { pendingShare.value = share; return }
        pendingShare.value = null
        placeShare(share, target)
    }

    internal fun cancelShare(share: IncomingShare) { pendingShare.compareAndSet(share, null) }

    /** Recent channels and DMs first (`GET /api/chat/forward-destinations` orders them). */
    internal suspend fun shareDestinations(): List<ForwardDestination> {
        val destinations = forwardDestinations()
        publishShareShortcuts(destinations)
        return destinations
    }

    /**
     * Opens [target]'s conversation with the shared files staged in its composer, where the
     * attachment editor, spoilers and removal work as for picked files, and the shared text after
     * its draft. Nothing is sent until you press Send.
     */
    internal fun placeShare(share: IncomingShare, target: ShareTarget) {
        pendingShare.compareAndSet(share, null)
        val epoch = accountGeneration
        val selected = mutable.value.selectedChannel?.id == target.channelId && mutable.value.thread == null
        if (share.text.isNotEmpty()) {
            // An open composer takes the text at its cursor; another conversation's draft gets it appended.
            if (selected) mutable.value = mutable.value.copy(composerFocusRequest = chat.caper.android.model.ComposerFocusRequest(
                target.channelId, null, UUID.randomUUID().toString(), typed = share.text))
            else drafts[target.channelId] = Sharing.appendText(drafts[target.channelId], share.text)
        }
        if (target.direct) openFromNotification(target.channelId, null, null)
        else openFromNotification(null, target.spaceId, target.channelId)
        if (share.uris.isEmpty()) return
        val draftTarget = AttachmentDraftTarget(target.channelId)
        viewModelScope.launch {
            // The upload check answers shortly after home loads.
            val ready = withTimeoutOrNull(15_000) { state.first { it.uploadsChecked || epoch != accountGeneration } }
            if (epoch != accountGeneration) return@launch
            if (ready?.uploadsEnabled != true) {
                setAttachmentDrafts(draftTarget, mutable.value.attachmentDrafts[draftTarget].orEmpty(), "File uploads are unavailable right now. The shared files weren’t attached.")
                return@launch
            }
            addAttachments(share.uris, draftTarget, epoch)
        }
    }

    /**
     * Sharing Shortcuts for the most recent conversations ([ShareShortcuts]). Refreshed when home
     * loads and when you leave the app (at most once a minute), so recent sends rise to the top.
     */
    private fun refreshShareShortcuts() {
        if (accountToken == null || System.currentTimeMillis() - shortcutsRefreshedAt < 60_000) return
        shortcutsRefreshedAt = System.currentTimeMillis()
        val epoch = accountGeneration
        viewModelScope.launch {
            val destinations = try { forwardDestinations() } catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) { return@launch }
            if (epoch == accountGeneration) publishShareShortcuts(destinations)
        }
    }

    private fun publishShareShortcuts(destinations: List<ForwardDestination>) {
        val epoch = accountGeneration
        val self = mutable.value.account?.id
        // A group's shortcut shows one of its other members, like the front of its row's picture.
        val avatars = mutable.value.directConversations.associate { it.id to (it.peer ?: it.group?.others(self)?.firstOrNull())?.avatarId }
        viewModelScope.launch {
            try { if (epoch == accountGeneration) ShareShortcuts.publish(getApplication(), destinations, avatars) }
            catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) {}
        }
    }

    /** The dialog opened for [request]; a newer link that arrived meanwhile still waits. */
    fun inviteLinkShown(request: InviteLinkRequest) {
        if (pendingInviteLink.compareAndSet(request, null)) {
            clearPersistedInviteLink()
        }
    }

    fun consumeNotificationInvitation() {
        mutable.value = mutable.value.copy(notificationInvitation = null, notificationBrowseSpace = null)
    }

    suspend fun canEnablePush(): Boolean {
        val token = accountToken ?: return false
        val epoch = accountGeneration
        return runCatching { "fcm" in api.pushConfig(token).platforms }.getOrDefault(false) && epoch == accountGeneration
    }

    /** Turns on push for this sign-in session; [done] gets the error to show, or null. */
    fun enablePush(done: (String?) -> Unit) {
        val request = accountGeneration
        val accountId = mutable.value.account?.id
        viewModelScope.launch {
            val error = try { PushRegistration.enable(getApplication()); null }
            catch (error: CancellationException) { throw error }
            catch (error: Throwable) { friendlyError(error, "Notifications could not be enabled.") }
            if (error == null && accountId != null) withContext(Dispatchers.IO) { PushRegistration.setTurnedOff(getApplication(), accountId, false) }
            if (request == accountGeneration) done(error)
        }
    }

    /** Turns push off on this phone and remembers it, so opening the app doesn't turn it back on. */
    fun disablePush(done: () -> Unit) {
        val token = accountToken
        val accountId = mutable.value.account?.id
        viewModelScope.launch {
            if (accountId != null) withContext(Dispatchers.IO) { PushRegistration.setTurnedOff(getApplication(), accountId, true) }
            PushRegistration.disable(getApplication(), token)
            done()
        }
    }

    /** Push is on by default (see [pushOffer]); this runs each time the app opens with an account. */
    private fun offerPush(accountId: String, request: Long) {
        val app = getApplication<Application>()
        if (!BuildConfig.FIREBASE_ENABLED) return
        viewModelScope.launch {
            if (withContext(Dispatchers.IO) { PushRegistration.turnedOff(app, accountId) }) return@launch
            val offered = canEnablePush()
            if (request != accountGeneration) return@launch
            val permitted = Build.VERSION.SDK_INT < 33 ||
                ContextCompat.checkSelfPermission(app, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
            val (turnedOff, asked) = withContext(Dispatchers.IO) {
                PushRegistration.turnedOff(app, accountId) to PushRegistration.asked(app, accountId)
            }
            if (request != accountGeneration) return@launch
            when (pushOffer(BuildConfig.FIREBASE_ENABLED, turnedOff, offered, permitted, asked)) {
                PushOffer.ENABLE -> runCatching { PushRegistration.enable(app) }
                PushOffer.ASK -> mutable.value = mutable.value.copy(pushPrompt = true)
                PushOffer.NONE -> Unit
            }
        }
    }

    /** The activity is showing the prompt [offerPush] asked for. App open never asks this account again. */
    fun pushPromptShown() {
        val accountId = mutable.value.account?.id
        if (accountId != null) viewModelScope.launch(Dispatchers.IO) { PushRegistration.markAsked(getApplication(), accountId) }
        mutable.value = mutable.value.copy(pushPrompt = false)
    }

    /** The answer to that prompt, for the account that was signed in when it was shown ([epoch]). */
    fun pushPromptAnswered(granted: Boolean, epoch: Long) {
        if (granted && epoch == accountGeneration) enablePush { }
    }

    /**
     * Opens a space at [preferredChannelId] when it has one, otherwise the channel you last opened there, otherwise
     * its first joined channel; [notice] is shown once it opens. Choosing the space already shown keeps it.
     */
    fun selectSpace(id: String, preferredChannelId: String? = null, notice: String? = null) {
        cancelConversationOpening()
        if (mutable.value.spaces.none { it.id == id }) return
        if (preferredChannelId == null && showsSpace(mutable.value, id)) {
            if (mutable.value.openingSpaceId != null) {
                ++generation
                mutable.value = mutable.value.copy(openingSpaceId = null)
            }
            return
        }
        rememberConversationHistory()
        ++spaceAccessGeneration
        val request = ++generation
        val hasCurrentSpace = mutable.value.selectedSpace != null
        if (!hasCurrentSpace) {
            closeChannel(clearPending = true)
            mutable.value = mutable.value.copy(
                openingSpaceId = id,
                deniedVoiceChannels = emptySet(),
                busy = true, error = null, openError = null, pendingSpaceInvitations = emptyList(), inviteLinks = emptyList(),
            )
        } else {
            // Keep the displayed space, conversation, and buttons steady until the target space is ready.
            mutable.value = mutable.value.copy(openingSpaceId = id, error = null, openError = null)
        }
        viewModelScope.launch {
            try {
                val since = profileEventCount
                // The landing channel is usually known before the space's channel list arrives: fetch its
                // history beside the detail. It is used only if the detail lands there, so access is still
                // decided by the detail first.
                val guess = (preferredChannelId ?: lastChannelBySpace[id])?.takeIf { it !in conversationHistories && pendingFocus?.channelId != it }
                val guessedHistory = guess?.let { channel -> async { runCatching { api.history(accountToken, channel) } } }
                val detail = api.space(requireAccountToken(), id)
                if (request != generation) return@launch
                val landing = spaceLandingChannel(detail.channels, preferredChannelId, lastChannelBySpace[id])
                if (landing == null && hasCurrentSpace) closeChannel(clearPending = true)
                // While restoring, the loading screen waits for the landing conversation too.
                mutable.value = mutable.value.copy(
                    selectedSpace = detail,
                    openingSpaceId = null,
                    deniedVoiceChannels = emptySet(),
                    pendingSpaceInvitations = emptyList(),
                    inviteLinks = emptyList(),
                    busy = false,
                    restoring = mutable.value.restoring && landing != null,
                )
                // Before a cached conversation of this space opens.
                repairProfiles(detail.members.map { it.profile() }, since)
                landing?.let { selectChannel(it, guessedHistory?.takeIf { _ -> it.id == guess }) }
                notice?.let { mutable.value = mutable.value.copy(error = it) }
            } catch (error: Throwable) {
                if (request == generation) {
                    if (error is ApiException && error.status == 404) removeUnavailableSpace(id)
                    else { retryOpen = { selectSpace(id, preferredChannelId) }; mutable.value = mutable.value.copy(openingSpaceId = null, busy = false, restoring = false, openError = message(error)) }
                }
            }
        }
    }

    private fun removeUnavailableSpace(id: String) {
        VoiceCallService.stopIfSpace(getApplication(), id)
        presenceSnapshots.remove(id)
        conversationHistories.entries.removeAll { it.value.space?.id == id }
        ++spaceAccessGeneration
        closeChannel(clearPending = true)
        mutable.value = mutable.value.copy(
            spaces = mutable.value.spaces.filter { it.id != id }, selectedSpace = null, openingSpaceId = null,
            busy = false, restoring = false, openError = null, error = "This space is no longer available.",
        )
    }

    private var retryOpen: (() -> Unit)? = null

    /** Web's Retry opening: repeats the space selection that failed. */
    fun retryOpening() { retryOpen?.invoke() }

    /** [prefetched]: this channel's history, already requested (see [selectSpace]); a failed one is fetched again. */
    fun selectChannel(channel: Channel, prefetched: Deferred<Result<ChatHistory>>? = null) {
        if (openingConversationId == channel.id) return
        cancelConversationOpening()
        // Choosing the conversation already shown keeps it, with its draft, scroll and live connection.
        if (showsChannel(mutable.value, channel)) {
            if (mutable.value.selectedChannel != channel) mutable.value = mutable.value.copy(selectedChannel = channel)
            return
        }
        val request = generation
        val accountRequest = accountGeneration
        val navigation = conversationOpeningRevision
        openingConversationId = channel.id
        mutable.value = mutable.value.copy(error = null, openError = null)
        // A first, uncached load still needs a skeleton. Otherwise keep the
        // displayed title, history, draft and gateway until the target is ready.
        if (mutable.value.selectedChannel == null && channel.id !in conversationHistories)
            mutable.value = mutable.value.copy(selectedChannel = channel, messagesLoading = true)
        conversationHistoryJob = viewModelScope.launch {
            try {
                val report = pendingFocus?.takeIf { it.channelId == channel.id }
                // Reuse the live cached unread snapshot on instant cached switches when live
                // notifications are connected and no unread refresh is pending, avoiding a network
                // round trip while still preserving channelVisitUnread before markConversationRead.
                val instantCachedVisitUnread = !channel.direct && report == null &&
                    channel.id in conversationHistories &&
                    notificationsLive.value && !notificationsDropped && unreadSpacesLoaded &&
                    inFlightUnreadSpaces?.second?.isActive != true &&
                    unreadRefreshScheduled?.isActive != true
                val cachedVisitUnread = if (instantCachedVisitUnread) {
                    mutable.value.unreadSpaces.asSequence()
                        .flatMap { it.channels.asSequence() }
                        .firstOrNull { it.id == channel.id }
                } else null
                // Otherwise fetched beside the history (coalesced with any in-flight unreadSpaces
                // request) and awaited before installing history or acknowledging reads.
                val visitUnreadRequest = if (!channel.direct && !instantCachedVisitUnread) async {
                    runCatching {
                        fetchUnreadSpaces(requireAccountToken(), accountRequest).spaces
                            .flatMap { it.channels }
                            .firstOrNull { it.id == channel.id }
                    }
                } else null
                val history = if (report != null) api.history(accountToken, channel.id, around = report.thread)
                    else conversationHistories[channel.id] ?: prefetched?.await()?.getOrNull() ?: api.history(accountToken, channel.id)
                val visitUnread = if (instantCachedVisitUnread) cachedVisitUnread
                    else visitUnreadRequest?.await()?.getOrElse { if (it is CancellationException) throw it else null }
                if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return@launch
                require(history.channel?.id == channel.id && history.space?.id == channel.spaceId) { "Couldn’t open this conversation." }
                rememberConversationHistory()
                openingConversationId = null
                conversationHistoryJob = null
                val committed = ++generation
                if (!channel.direct) lastChannelBySpace[channel.spaceId] = channel.id
                if (!channel.direct && channel.joined) mutable.value.account?.id?.let { accountId ->
                    viewModelScope.launch(Dispatchers.IO) {
                        SpaceLandings.save(getApplication(), accountId, SpaceLanding(channel.spaceId, channel.id))
                    }
                }
                val sameSpaceGateway = !channel.direct && channel.joined &&
                    mutable.value.selectedChannel?.spaceId == channel.spaceId &&
                    mutable.value.selectedChannel?.joined == true &&
                    gateway != null &&
                    gatewayKey == Triple(accountToken, mutable.value.selectedSpace?.takeIf { !it.space.demo }?.space?.id, true)
                closeChannel(
                    clearPending = true,
                    nextChannel = channel,
                    nextDirectId = null,
                    nextVisitUnread = visitUnread,
                    keepGateway = sameSpaceGateway,
                )
                renewDraftUploads(channel.id)
                installHistoryPins(history)
                if (mutable.value.restoring) {
                    coroutineScope {
                        launch { withTimeoutOrNull(2_500L) { startupPrereqs?.join() } }
                        launch { preloadLandingMedia(history.messages) }
                    }
                    // Already committed: only a newer conversation or account replaces it. Re-choosing the
                    // space or conversation behind the loading screen must not leave it empty.
                    if (committed != generation || accountRequest != accountGeneration) return@launch
                }
                mutable.value = mutable.value.copy(messages = mergeTimelinePins(history.messages), hasMoreMessages = history.hasMore, busy = false, messagesLoading = false, restoring = false)
                openGateway(channel.id, history.cursor, committed, channel.joined)
                applyPendingFocus(channel.id, history)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return@launch
                if (error is ApiException && error.status in listOf(401, 403, 404)) conversationHistories.remove(channel.id)
                if (mutable.value.selectedChannel?.id == channel.id && mutable.value.messagesLoading) {
                    if (error is ApiException && error.status in listOf(401, 403, 404)) { revokeChannel(); finishRestoring() }
                    else mutable.value = mutable.value.copy(busy = false, messagesLoading = false, restoring = false, messagesError = message(error))
                    return@launch
                }
                // A failed target must not revoke or clear the conversation still displayed.
                retryOpen = { selectChannel(channel) }
                mutable.value = mutable.value.copy(busy = false, restoring = false, openError = message(error))
            } finally {
                if (navigation == conversationOpeningRevision) { openingConversationId = null; conversationHistoryJob = null }
            }
        }
    }

    fun selectDirect(conversation: DirectConversation) {
        if (openingConversationId == conversation.id) return
        cancelConversationOpening()
        if (mutable.value.selectedDirectId == conversation.id && mutable.value.messagesError == null) return
        val request = generation
        val accountRequest = accountGeneration
        val navigation = conversationOpeningRevision
        openingConversationId = conversation.id
        mutable.value = mutable.value.copy(error = null)
        conversationHistoryJob = viewModelScope.launch {
            try {
                val report = pendingFocus?.takeIf { it.channelId == conversation.id }
                val history = if (report != null) api.history(requireAccountToken(), conversation.id, around = report.thread)
                    else conversationHistories[conversation.id] ?: api.history(requireAccountToken(), conversation.id)
                if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return@launch
                require(history.space?.id == "" && history.channel?.id == conversation.id && history.channel?.direct == true) { "Couldn’t open this conversation." }
                rememberConversationHistory()
                openingConversationId = null
                conversationHistoryJob = null
                val committed = ++generation
                val channel = Channel(conversation.id, "", (mutable.value.directConversations.firstOrNull { it.id == conversation.id } ?: conversation).title, private = true, direct = true)
                closeChannel(
                    clearPending = true,
                    nextChannel = channel,
                    nextDirectId = conversation.id,
                )
                renewDraftUploads(channel.id)
                installHistoryPins(history)
                if (mutable.value.restoring) {
                    coroutineScope {
                        launch { withTimeoutOrNull(2_500L) { startupPrereqs?.join() } }
                        launch { preloadLandingMedia(history.messages) }
                    }
                    // Already committed: only a newer conversation or account replaces it. Re-choosing the
                    // space or conversation behind the loading screen must not leave it empty.
                    if (committed != generation || accountRequest != accountGeneration) return@launch
                }
                mutable.value = mutable.value.copy(messages = mergeTimelinePins(history.messages), hasMoreMessages = history.hasMore, busy = false, messagesLoading = false, restoring = false)
                openGateway(conversation.id, history.cursor, committed)
                refreshPeople()
                applyPendingFocus(conversation.id, history)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (request == generation && accountRequest == accountGeneration && navigation == conversationOpeningRevision) {
                    if (error is ApiException && error.status in listOf(401, 403, 404)) conversationHistories.remove(conversation.id)
                    mutable.value = mutable.value.copy(busy = false, restoring = false, error = message(error))
                }
            } finally {
                if (navigation == conversationOpeningRevision) { openingConversationId = null; conversationHistoryJob = null }
            }
        }
    }

    private fun cancelConversationOpening() {
        conversationOpeningRevision++
        if (openingConversationId != null) mutable.value = mutable.value.copy(busy = false)
        if (openingConversationId == mutable.value.selectedChannel?.id && mutable.value.messagesLoading)
            mutable.value = mutable.value.copy(selectedChannel = null, messagesLoading = false)
        openingConversationId = null
        conversationHistoryJob?.cancel(); conversationHistoryJob = null
    }

    private fun rememberConversationHistory() {
        val state = mutable.value
        val channel = state.selectedChannel ?: return
        val id = channel.id
        val cursor = durableReplayCursor ?: return
        val accessible = if (channel.direct) state.directConversations.any { it.id == id }
            else state.spaces.any { it.id == channel.spaceId } && state.selectedSpace?.channels?.any { it.id == id } == true
        if (!accessible || state.visit != null || state.messagesError != null || state.messagesLoading || state.contextStart != null || state.hasNewerMessages) {
            conversationHistories.remove(id)
            return
        }
        conversationHistories.remove(id)
        val all = authoritativeMessages().filter { (it.threadRootId == null || it.broadcast) && it.id !in state.threadOnlyRows }
        val truncated = all.size > 100
        val kept = if (truncated) all.takeLast(100) else all
        conversationHistories[id] = ChatHistory(
            messages = kept,
            cursor = cursor, hasMore = state.hasMoreMessages || truncated,
            pinnedMessages = pinSnapshots.values.filter { it.pin != null },
            space = ChatRoom(channel.spaceId, if (channel.direct) "Direct messages" else state.selectedSpace?.space?.name.orEmpty()),
            channel = ChatRoom(id, channel.name, direct = channel.direct),
        )
        while (conversationHistories.size > 20) conversationHistories.remove(conversationHistories.keys.first())
    }

    fun lookupDirectPerson(username: String, found: (Person) -> Unit, failed: (String) -> Unit) = launchAction { request ->
        try {
            val person = api.lookupDirectPerson(requireAccountToken(), username)
            if (request == accountGeneration) found(person)
        } catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(message(error)) }
    }

    fun startDirect(username: String, done: () -> Unit = {}, failed: ((String) -> Unit)? = null) = launchAction { request ->
        try { openDirectByUsername(username, request, done) }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) {
            if (failed == null) throw error
            if (request == accountGeneration) failed(message(error))
        }
    }

    /** `POST /api/dms` by username (it returns an existing DM), then opens it unless you navigated meanwhile. */
    private suspend fun openDirectByUsername(username: String, request: Long, done: () -> Unit, fromProfile: Boolean = false) {
        val navigation = generation
        val directNavigation = conversationOpeningRevision
        val token = requireAccountToken()
        // Profile navigation previews even an uncached incoming request. Creating
        // an existing request would accept it before the user sees its controls.
        val existing = if (fromProfile) api.directConversations(token).conversations.firstOrNull {
            it.peer?.username.equals(username, ignoreCase = true)
        } else null
        if (request != accountGeneration) return
        val conversation = existing ?: api.startDirectConversation(token, username)
        if (request != accountGeneration) return
        mutable.value = mutable.value.copy(directConversations = mergeDirects(mutable.value.directConversations, listOf(conversation)))
        if (navigation == generation && directNavigation == conversationOpeningRevision) { done(); selectDirect(conversation) }
    }

    /**
     * The mention card's Open conversation: opens a loaded DM with that person, otherwise the
     * same create-by-username flow, reporting failures to the card instead of the app.
     */
    fun messageMentioned(id: String?, username: String, done: () -> Unit, failed: (String) -> Unit) {
        val existing = mutable.value.directConversations.firstOrNull { val peer = it.peer ?: return@firstOrNull false; if (id != null) peer.id == id else peer.username.equals(username, ignoreCase = true) }
        if (existing != null) {
            done()
            if (mutable.value.selectedDirectId != existing.id) selectDirect(existing)
            return
        }
        val request = accountGeneration
        viewModelScope.launch {
            try { openDirectByUsername(username, request, done, fromProfile = true) }
            catch (error: CancellationException) { throw error }
            catch (error: Throwable) { if (request == accountGeneration) failed(message(error)) }
        }
    }

    /** Send posts the draft; picker media posts alone. Open the DM only after confirmation. */
    internal fun sendProfileMessage(person: String, id: String?, username: String, done: () -> Unit,
        gif: KlipyGif? = null, kind: KlipyKind? = null, query: String = ""): Boolean {
        val token = accountToken ?: return false
        if (gif != null && (!profileDrafts[person].editable || mutable.value.klipy == null)) return false
        if (gif == null && !profileDrafts[person].canSend) return false
        val request = accountGeneration
        val navigation = generation
        val directNavigation = conversationOpeningRevision
        val media = gif ?: profileDrafts[person].pendingGif
        val shareQuery = if (profileDrafts[person].pendingGif != null) profileDrafts[person].pendingGifQuery else query
        val files = if (media == null) profileDrafts[person].files else emptyList()
        val config = mutable.value.klipy
        viewModelScope.launch {
            val result = profileDrafts.send(person, id, username, token, session = profileChatSession(request),
                directs = { mutable.value.directConversations }, blocked = { mutable.value.blockedIds }, gif = gif, gifQuery = query)
            if (request != accountGeneration) return@launch
            if (result == null) {
                if (profileDrafts[person].error == directMessageError(DM_BLOCKED)) { refreshBlocks(); refreshDirectConversations() }
                return@launch
            }
            files.forEach { discardDraftFiles(it.key) }
            if (media != null && config != null) viewModelScope.launch {
                klipy.share(config, kind ?: if (media.sticker) KlipyKind.STICKERS else KlipyKind.GIFS, media.slug, shareQuery, klipyUserAgent())
            }
            profileMessageSent(result.first, result.second, navigation, directNavigation, done)
        }
        return true
    }

    /**
     * The profile card's voice message: a [recording] sent to that person's DM on its own (the
     * draft's text and files stay), then the same as after Send: the DM opens and [done] closes the card.
     */
    internal fun sendProfileVoice(person: String, id: String?, username: String, recording: File, durationMs: Long, waveform: String?, done: () -> Unit) {
        val token = accountToken
        if (token == null || !mutable.value.uploadsEnabled || !profileDrafts[person].editable || profileDrafts.voiceKey(person) != null ||
            durationMs !in 1..VoiceMessages.MAX_DURATION_MS) {
            recording.delete(); return
        }
        val key = UUID.randomUUID().toString()
        val prepared = adoptRecording(key, recording, durationMs, waveform)
            ?: return profileDrafts.error(person, "Couldn’t save the voice message.")
        val request = accountGeneration
        val navigation = generation
        val directNavigation = conversationOpeningRevision
        val activity = activityTargets[person]
        deliverProfileVoice(person, key, request, navigation, directNavigation, done) {
            if (activity != null) profileDrafts.activityVoice(activity, token, profileChatSession(request),
                { mutable.value.blockedIds }, key to prepared)
            else profileDrafts.sendVoice(person, id, username, token, key, prepared, session = profileChatSession(request),
                directs = { mutable.value.directConversations }, blocked = { mutable.value.blockedIds })
        }
    }

    /** Retry on the card's waiting voice message: the same upload, and the same message once a send may have arrived. */
    internal fun retryProfileVoice(person: String, id: String?, username: String, done: () -> Unit) {
        val token = accountToken ?: return
        val key = profileDrafts.voiceKey(person) ?: return
        val request = accountGeneration
        val navigation = generation
        val directNavigation = conversationOpeningRevision
        val activity = activityTargets[person]
        deliverProfileVoice(person, key, request, navigation, directNavigation, done) {
            if (activity != null) profileDrafts.activityVoice(activity, token, profileChatSession(request), { mutable.value.blockedIds })
            else profileDrafts.retryVoice(person, id, username, token, session = profileChatSession(request),
                directs = { mutable.value.directConversations }, blocked = { mutable.value.blockedIds })
        }
    }

    /** Discard on the card's waiting voice message: its upload is cancelled and the recording deleted. */
    internal fun discardProfileVoice(person: String) {
        val token = accountToken
        viewModelScope.launch { profileDrafts.discardVoice(person, token)?.let(::discardDraftFiles) }
    }

    /** The recording's copy goes once it is sent or dropped; one that failed waits for Retry or Discard. */
    private fun deliverProfileVoice(
        person: String, key: String, request: Long, navigation: Long, directNavigation: Long, done: () -> Unit,
        attempt: suspend () -> Pair<DirectConversation?, ChatMessage>?,
    ) {
        viewModelScope.launch {
            try {
                val result = attempt()
                if (request != accountGeneration) return@launch
                if (result == null) {
                    if (profileDrafts[person].error == directMessageError(DM_BLOCKED)) { refreshBlocks(); refreshDirectConversations() }
                    return@launch
                }
                result.first?.let { profileMessageSent(it, result.second, navigation, directNavigation, done) }
            } finally {
                if (profileDrafts.voiceKey(person) != key) discardDraftFiles(key)
            }
        }
    }

    private fun profileChatSession(request: Long): suspend () -> Pair<String, ChatAuthor> = {
        val capability = createChatSession(request) ?: error("Not connected to chat.")
        capability to requireNotNull(chatAuthor)
    }

    /** After a confirmed profile message: list the DM, show the message if it is open, and open it unless you navigated meanwhile. */
    private fun profileMessageSent(conversation: DirectConversation, sent: ChatMessage, navigation: Long, directNavigation: Long, done: () -> Unit) {
        mutable.value = mutable.value.copy(directConversations = mergeDirects(mutable.value.directConversations, listOf(conversation)))
        if (mutable.value.selectedChannel?.id == conversation.id) addMessage(sent)
        conversationHistories.remove(conversation.id)
        if (navigation == generation && directNavigation == conversationOpeningRevision) {
            done()
            selectDirect(conversation)
        }
    }

    /** Opens the signed-in account's notes, creating the real DM on first use. */
    fun openSelfDirect() {
        val account = mutable.value.account ?: return
        mutable.value.directConversations.firstOrNull { it.isSelf(account.id) }?.let(::selectDirect)
            ?: account.username?.let { startDirect(it) }
    }

    // --- Group DMs (docs/media.md "Group DMs") -------------------------------------------------------

    /**
     * `POST /api/dms/groups` with two or more others: reopens the group with exactly these people unless
     * [separate] (Start a new group), then opens it unless you navigated meanwhile.
     */
    fun startGroup(usernames: List<String>, separate: Boolean, done: () -> Unit, failed: (String) -> Unit) = launchAction { request ->
        try {
            val navigation = generation
            val directNavigation = conversationOpeningRevision
            val conversation = api.startGroupConversation(requireAccountToken(), usernames, separate)
            if (request != accountGeneration) return@launchAction
            mutable.value = mutable.value.copy(directConversations = mergeDirects(mutable.value.directConversations, listOf(conversation)))
            if (navigation == generation && directNavigation == conversationOpeningRevision) { done(); selectDirect(conversation) }
        } catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(message(error)) }
    }

    /** A group's new name or members: its row, and the open conversation's title. */
    private fun replaceGroup(conversation: DirectConversation) {
        val state = mutable.value
        if (state.directConversations.none { it.id == conversation.id }) return
        // An older poll in flight must not bring back what this change replaced.
        directRequests.next()
        val open = state.selectedChannel?.takeIf { it.direct && it.id == conversation.id }
        mutable.value = state.copy(
            directConversations = state.directConversations.map { if (it.id == conversation.id) conversation else it },
            selectedChannel = open?.copy(name = conversation.title) ?: state.selectedChannel,
        )
    }

    /** Any member renames; an empty [name] shows the members' names again. */
    fun renameGroup(conversation: DirectConversation, name: String, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        val updated = api.renameGroup(token, conversation.id, name)
        if (request != accountGeneration) return@accountRequest
        require(updated.id == conversation.id && updated.group != null) { "Couldn’t rename the group. Try again." }
        replaceGroup(updated); done()
    }

    /** Any member adds people they have an accepted DM with, up to [GROUP_MEMBER_LIMIT]. */
    fun addGroupMember(conversation: DirectConversation, username: String, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        val updated = api.addGroupMembers(token, conversation.id, listOf(username))
        if (request != accountGeneration) return@accountRequest
        require(updated.id == conversation.id && updated.group != null) { "Couldn’t add them to the group. Try again." }
        replaceGroup(updated); done()
    }

    /** The owner removes someone else; the group stays open with them gone. */
    fun removeGroupMember(conversation: DirectConversation, member: DirectPeer, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        api.removeGroupMember(token, conversation.id, member.id)
        if (request != accountGeneration) return@accountRequest
        val current = mutable.value.directConversations.firstOrNull { it.id == conversation.id } ?: conversation
        val group = current.group ?: return@accountRequest
        replaceGroup(current.copy(group = group.withMembers(group.members.filter { it.id != member.id }, mutable.value.account?.id)))
        done()
        refreshDirectConversations()
    }

    /**
     * Leaves a group: it leaves the list (and the screen, when open, toward the space's first channel).
     * Messages stay; anyone still in it can add you back.
     */
    fun leaveGroup(conversation: DirectConversation, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        val account = requireNotNull(mutable.value.account) { "Sign in required." }
        api.removeGroupMember(token, conversation.id, account.id)
        if (request != accountGeneration) return@accountRequest
        val id = conversation.id
        conversationHistories.remove(id)
        if (openingConversationId == id) cancelConversationOpening()
        directRequests.next()
        mutable.value = mutable.value.copy(directConversations = mutable.value.directConversations.filter { it.id != id })
        done()
        if (mutable.value.selectedDirectId != id) return@accountRequest
        val channel = mutable.value.selectedSpace?.channels?.firstOrNull { it.joined }
        if (channel != null) selectChannel(channel) else invalidate()
    }

    // --- Feedback (team members) -----------------------------------------------------------------

    /** Shows the Feedback inbox in place of the conversation and reloads its first page. */
    fun openFeedbackInbox() {
        if (mutable.value.account?.feedbackTeam != true) return
        cancelConversationOpening()
        rememberConversationHistory()
        pendingFocus = null
        ++generation
        closeChannel(clearPending = true)
        // The sidebar row always opens the inbox, not the archive.
        val inbox = mutable.value.feedback.let { if (it.wanted) FeedbackInboxUi() else it }
        mutable.value = mutable.value.copy(feedbackShown = true, feedback = inbox, error = null, openError = null, busy = false)
        refreshFeedback()
    }

    /** The inbox's first page again (on open, pull to refresh, and after a reply in a visit). */
    fun refreshFeedback() = loadFeedback(first = true)

    fun loadMoreFeedback() = loadFeedback(first = false)

    /** The inbox, or archived threads ([archived]), from their first page. */
    fun showArchivedFeedback(archived: Boolean) {
        val inbox = mutable.value.feedback
        if (inbox.wanted == archived) return
        // The current list stays until the other arrives, so the page never flashes "Loading feedback…" between them.
        mutable.value = mutable.value.copy(feedback = inbox.copy(switching = archived != inbox.archived))
        refreshFeedback()
    }

    /**
     * Archives (or, from the archive, restores) [report]'s whole thread for the team. The
     * thread leaves the list at once; only a failure reloads the list, keeping the error on show.
     */
    fun setFeedbackArchived(report: FeedbackReport, archived: Boolean) {
        val token = accountToken ?: return
        val account = accountGeneration
        val inbox = mutable.value.feedback
        // Drops any page in flight, which could still list the thread.
        ++feedbackRequest
        mutable.value = mutable.value.copy(feedback = inbox.copy(reports = withoutThread(inbox.reports, report), loading = false, loadingMore = false, error = null))
        viewModelScope.launch {
            val error = try { api.archiveFeedback(token, report.channel.id, report.threadRootId, archived); null }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Throwable) { failure }
            if (account != accountGeneration) return@launch
            if (error != null) loadFeedback(first = true, notice = message(error))
        }
    }

    private fun loadFeedback(first: Boolean, notice: String? = null) {
        val token = accountToken ?: return
        val current = mutable.value
        if (current.account?.feedbackTeam != true) return
        val inbox = current.feedback
        val cursor = inbox.cursor
        val archived = inbox.wanted
        if (!first && (cursor == null || inbox.loading || inbox.loadingMore || inbox.switching)) return
        // A first page supersedes anything in flight; a next page waits for it.
        val request = ++feedbackRequest
        val account = accountGeneration
        mutable.value = current.copy(feedback = if (first) inbox.copy(loading = true, loadingMore = false, error = notice) else inbox.copy(loadingMore = true, error = null))
        viewModelScope.launch {
            try {
                val page = api.feedback(token, if (first) null else cursor, archived)
                if (account != accountGeneration || request != feedbackRequest || mutable.value.feedback.wanted != archived) return@launch
                val shown = mutable.value.feedback
                // Switching lists replaces this one whole, title and all, at once.
                mutable.value = mutable.value.copy(feedback = shown.copy(
                    reports = mergeFeedbackPage(if (shown.switching) emptyList() else shown.reports, page, first), cursor = validFeedbackCursor(page.cursor),
                    loaded = true, loading = false, loadingMore = false, error = notice, archived = archived, switching = false,
                ))
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (account != accountGeneration || request != feedbackRequest) return@launch
                if (error is ApiException && error.status == 404) {
                    // Not (or no longer) on the team: the inbox goes away.
                    mutable.value = mutable.value.copy(
                        account = mutable.value.account?.copy(feedbackTeam = false), feedback = FeedbackInboxUi(), feedbackShown = false,
                    )
                } else mutable.value = mutable.value.copy(feedback = mutable.value.feedback.copy(loading = false, loadingMore = false, switching = false, error = notice ?: message(error)))
            }
        }
    }

    /** An inbox row: visit its conversation at the reported message. */
    fun openFeedbackReport(report: FeedbackReport) { feedbackTarget(report)?.let(::openFeedbackConversation) }

    /**
     * Opens [target]'s conversation by ID, even when it is in none of your lists. The server's
     * `visitor` flag means you are not in it: it opens as a visit, where you take part like a
     * member (typing, pins, voice in space channels) but have no member list, membership,
     * settings or read markers. A conversation you are in after all opens the usual
     * way when your lists have it. Only a reported reply opens its existing thread.
     */
    private fun openFeedbackConversation(target: FeedbackTarget) {
        val token = accountToken ?: return
        cancelConversationOpening()
        rememberConversationHistory()
        lastVisit = target
        pendingFocus = null
        val request = ++generation
        val accountRequest = accountGeneration
        closeChannel(clearPending = true)
        val direct = target.spaceId == null
        mutable.value = mutable.value.copy(
            selectedChannel = Channel(target.channelId, target.spaceId.orEmpty(), target.channelName.orEmpty(), private = true, direct = direct),
            visit = VisitUi(target.channelId, target.spaceId, target.spaceName, target.channelName.orEmpty(), direct, reporter = target.reporter),
            messagesLoading = true, busy = false, error = null, openError = null,
        )
        viewModelScope.launch {
            try {
                val history = api.history(token, target.channelId, around = target.thread)
                if (request != generation || accountRequest != accountGeneration) return@launch
                val room = requireNotNull(history.channel) { "Conversation is unavailable." }
                require(room.id == target.channelId) { "Couldn’t open this conversation." }
                val spaceId = history.space?.id?.takeIf { it.isNotEmpty() }
                if (!history.visitor && openAsMember(target, room.direct, spaceId)) return@launch
                val visit = VisitUi(target.channelId, spaceId, history.space?.name?.takeIf { spaceId != null }, room.name, room.direct,
                    visitor = history.visitor, reporter = target.reporter)
                val channel = Channel(target.channelId, spaceId.orEmpty(), room.name, private = true, direct = room.direct)
                installHistoryPins(history)
                mutable.value = mutable.value.copy(
                    selectedChannel = channel, visit = visit,
                    messages = mergeTimelinePins(history.messages), hasMoreMessages = history.hasMore,
                    busy = false, messagesLoading = false, messagesError = null, restoring = false,
                )
                // Visitors take part like members: live updates, typing and (space channels) voice rosters.
                openGateway(channel.id, history.cursor, request)
                focusReport(target, history)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (request != generation || accountRequest != accountGeneration) return@launch
                if (error is ApiException && error.status in listOf(401, 403, 404)) {
                    ++generation
                    closeChannel(clearPending = true)
                    mutable.value = mutable.value.copy(feedbackShown = mutable.value.account?.feedbackTeam == true, restoring = false,
                        error = "This conversation is no longer available.")
                } else mutable.value = mutable.value.copy(busy = false, messagesLoading = false, restoring = false, messagesError = message(error))
            }
        }
    }

    /** A reported conversation you are in: open it from your lists, then focus the report. False when they lack it. */
    private fun openAsMember(target: FeedbackTarget, direct: Boolean, spaceId: String?): Boolean {
        val current = mutable.value
        if (direct) {
            val conversation = current.directConversations.firstOrNull { it.id == target.channelId } ?: return false
            pendingFocus = target
            selectDirect(conversation)
            return true
        }
        if (spaceId == null || current.spaces.none { it.id == spaceId }) return false
        pendingFocus = target
        selectSpace(spaceId, target.channelId)
        return true
    }

    /** Focuses a report waiting for [channelId] to open (see [openAsMember]); any other conversation drops it. */
    private fun applyPendingFocus(channelId: String, history: ChatHistory) {
        val target = pendingFocus ?: return
        pendingFocus = null
        if (target.channelId == channelId) focusReport(target, history)
    }

    /** Root reports stay in the conversation; only reported replies open a thread. */
    private fun focusReport(target: FeedbackTarget, history: ChatHistory) {
        mutable.value = mutable.value.copy(
            contextStart = history.messages.firstOrNull()?.seq,
            contextEnd = if (history.hasNewer) history.messages.lastOrNull()?.seq else null,
            hasNewerMessages = history.hasNewer,
        )
        if (target.replyRoot != null) {
            goToMessage(target.channelId, target.messageId, target.replyRoot) {}
        } else if (history.messages.any { it.id == target.messageId }) {
            mutable.value = mutable.value.copy(thread = null, focusedMessageId = target.messageId,
                focusRevision = mutable.value.focusRevision + 1)
        } else {
            mutable.value = mutable.value.copy(messagesError = "Couldn’t load messages. Try again.")
        }
    }

    /** Back from a visit: the Feedback inbox, refreshed. */
    fun closeVisit() {
        if (mutable.value.visit == null) return
        pendingFocus = null
        ++generation
        closeChannel(clearPending = true)
        if (mutable.value.account?.feedbackTeam == true) {
            mutable.value = mutable.value.copy(feedbackShown = true)
            refreshFeedback()
        }
    }

    /**
     * Refreshes `/api/people` for DM mentions and the space-invite and new-DM username
     * suggestions; the previous list (or the DM peer) stays until it succeeds.
     */
    fun refreshPeople() {
        val token = accountToken ?: return
        val request = accountGeneration
        peopleRefresh?.cancel()
        peopleRefresh = viewModelScope.launch {
            val since = profileEventCount
            runCatching { api.people(token) }.onSuccess { result ->
                if (request == accountGeneration) {
                    mutable.value = mutable.value.copy(people = result.people)
                    repairProfiles(result.people.map { it.profile() }, since)
                }
            }
        }
    }

    fun refreshDirectConversations() {
        val token = accountToken ?: return
        val request = accountGeneration
        // Polls, pushes and returns to the app overlap: a slower, older reply must not undo a newer one.
        val ticket = directRequests.next()
        val snapshotStartedAt = System.currentTimeMillis()
        viewModelScope.launch {
            val since = profileEventCount
            runCatching { api.directConversations(token) }.onSuccess { result ->
                if (request == accountGeneration && directRequests.isLatest(ticket)) {
                    // An unchanged poll keeps the same list, so rows reading it (every message's profile lookups) skip.
                    if (result.conversations != mutable.value.directConversations) mutable.value = mutable.value.copy(directConversations = result.conversations)
                    result.conversations.filter { it.readSeq == it.lastSeq }.forEach {
                        CaperNotifications.reconcileReadDirect(getApplication(), it.id, snapshotStartedAt)
                    }
                    repairProfiles(result.conversations.flatMap { conversation -> conversation.people.map { it.profile() } }, since)
                    pendingDirectIntent?.let { id -> result.conversations.firstOrNull { it.id == id } }?.let {
                        pendingDirectIntent = null
                        selectDirect(it)
                    }
                }
            }
        }
    }

    /** A tap on "Message requests": the explicit choice wins over following the open request. */
    fun setRequestsOpen(open: Boolean) { mutable.value = mutable.value.copy(requestsOpen = open) }

    /** Accept: the request joins the main list and the composer replaces the request bar. */
    fun acceptRequest(conversation: DirectConversation, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        val accepted = api.acceptDirectRequest(token, conversation.id)
        if (request != accountGeneration) return@accountRequest
        val directs = mutable.value.directConversations.map { if (it.id == conversation.id) accepted.copy(lastSeq = maxSeq(it.lastSeq, accepted.lastSeq)) else it }
        mutable.value = mutable.value.copy(directConversations = directs, requestsOpen = mutable.value.requestsOpen.takeIf { messageRequests(directs).isNotEmpty() })
    }

    /** Decline hides the request from you only; the sender is not told. */
    fun declineRequest(conversation: DirectConversation, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        api.declineDirectRequest(token, conversation.id)
        if (request != accountGeneration) return@accountRequest
        removeRequest(conversation.id)
        done()
    }

    /** Drops a declined (or blocked) request and leaves it if it is open, back toward the requests list. */
    private fun removeRequest(id: String) {
        conversationHistories.remove(id)
        if (openingConversationId == id) cancelConversationOpening()
        val directs = mutable.value.directConversations.filter { it.id != id }
        mutable.value = mutable.value.copy(directConversations = directs, requestsOpen = if (messageRequests(directs).isNotEmpty()) true else null)
        if (mutable.value.selectedDirectId != id) return
        val channel = mutable.value.selectedSpace?.channels?.firstOrNull { it.joined }
        if (channel != null) selectChannel(channel) else invalidate()
    }

    fun refreshBlocks() {
        val token = accountToken ?: return
        val request = accountGeneration
        viewModelScope.launch {
            try {
                val since = profileEventCount
                val blocks = api.blocks(token).blocks
                if (request == accountGeneration) {
                    mutable.value = mutable.value.copy(blocks = blocks, blocksError = null, blocksLoaded = true)
                    repairProfiles(blocks.map { it.profile() }, since)
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) { if (request == accountGeneration) mutable.value = mutable.value.copy(blocksError = message(error)) }
        }
    }

    /** Who a message's author is, for blocking: the best name this client already has. */
    fun blockTarget(author: ChatAuthor): BlockedAccount {
        val card = authorCard(author, mutable.value)
        return BlockedAccount(author.id, card.username.orEmpty(), card.displayName ?: author.name,
            card.avatarId, card.avatarAsset, card.avatarUrl, card.admin, card.team)
    }

    /** Blocks [account] everywhere you share; a pending request from them is declined too. */
    fun block(account: BlockedAccount, done: () -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        require(account.canBlock) { "Caper admins and the Caper team can't be blocked." }
        api.block(token, account.id)
        if (request != accountGeneration) return@accountRequest
        val current = mutable.value
        val declined = current.directConversations.filter { it.peer?.id == account.id && it.incoming }.map { it.id }
        mutableTypingAuthors.value = mutableTypingAuthors.value.filter { it.id != account.id }
        mutable.value = current.copy(
            blocks = listOf(account) + current.blocks.filter { it.id != account.id },
            directConversations = current.directConversations.map { if (it.peer?.id == account.id) it.copy(blocked = true) else it },
            typingAuthors = current.typingAuthors.filter { it.id != account.id },
        )
        declined.forEach(::removeRequest)
        done()
        refreshBlocks()
    }

    fun unblock(accountId: String, failed: (String) -> Unit = { mutable.value = mutable.value.copy(error = it) }) = accountRequest(failed) { token, request ->
        api.unblock(token, accountId)
        if (request != accountGeneration) return@accountRequest
        mutable.value = mutable.value.copy(
            blocks = mutable.value.blocks.filter { it.id != accountId },
            directConversations = mutable.value.directConversations.map { if (it.peer?.id == accountId) it.copy(blocked = false) else it },
        )
        refreshBlocks()
    }

    suspend fun directPrivacy(): String = api.directPrivacy(requireAccountToken()).directMessages

    suspend fun setDirectPrivacy(value: String): String {
        require(directPrivacyOptions.any { it.first == value }) { "Unknown privacy setting." }
        return api.setDirectPrivacy(requireAccountToken(), value).directMessages
    }

    /** Settings → Typing status: the saved emoji and word others see while you type. */
    suspend fun typingStatus(): TypingStatus = api.typingStatus(requireAccountToken())

    suspend fun setTypingStatus(status: TypingStatus): TypingStatus = api.setTypingStatus(requireAccountToken(), status)

    /**
     * The DM or channel on screen while the app is in the foreground: its pushes show
     * nothing, and its notification is cleared.
     */
    private fun publishForegroundConversation() {
        val id = mutable.value.selectedChannel?.id.takeIf { foreground }
        ForegroundConversation.id = id
        if (id != null) runCatching { CaperNotifications.cancel(getApplication(), id) }
    }

    /** Loads notification settings after sign-in and when settings or menus open. */
    fun refreshNotificationSettings() {
        val token = accountToken ?: return
        val request = accountGeneration
        viewModelScope.launch {
            try {
                val settings = api.notificationSettings(token)
                if (request != accountGeneration) return@launch
                val edits = notificationEdits?.apply { loaded(settings) } ?: NotificationEdits(settings).also { notificationEdits = it }
                mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSettingsError = null)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (request == accountGeneration && mutable.value.notificationSettings == null)
                    mutable.value = mutable.value.copy(notificationSettingsError = "Couldn’t load notification settings.")
            }
        }
    }

    fun setNotificationLevel(level: String) = editNotifications(ACCOUNT_LEVEL_KEY, { it.copy(level = level) }) { token ->
        val saved = api.updateNotificationSettings(token, level = level).level
        return@editNotifications { it.copy(level = saved) }
    }

    fun setMobileNotifications(mobile: String) = editNotifications(MOBILE_KEY, { it.copy(mobile = mobile) }) { token ->
        val saved = api.updateNotificationSettings(token, mobile = mobile).mobile
        return@editNotifications { it.copy(mobile = saved) }
    }

    fun setVoiceStartedNotifications(enabled: Boolean) = editNotifications(VOICE_KEY, { it.copy(voiceStarted = enabled) }) { token ->
        val saved = api.updateNotificationSettings(token, voiceStarted = enabled).voiceStarted
        return@editNotifications { it.copy(voiceStarted = saved) }
    }

    /** Do Not Disturb: a [DndPreset]'s `pausedUntil`, or null to turn it off. */
    fun setDoNotDisturb(pausedUntil: String?) = editNotifications(PAUSE_KEY, { it.copy(pausedUntil = pausedUntil) }, DND_SAVE_ERROR) { token ->
        val saved = api.setDoNotDisturb(token, pausedUntil).pausedUntil
        return@editNotifications { it.copy(pausedUntil = saved) }
    }

    /** The account menu's status: [presence] and Do Not Disturb's [pausedUntil] together; [saved] runs once the server has both. */
    fun setStatus(presence: String, pausedUntil: String?, saved: () -> Unit = {}) =
        editNotifications(STATUS_KEY, { it.copy(presence = presence, pausedUntil = pausedUntil) }, STATUS_SAVE_ERROR, saved) { token ->
            val answer = api.setStatus(token, presence, pausedUntil)
            return@editNotifications { it.copy(presence = answer.presence, pausedUntil = answer.pausedUntil) }
        }

    fun setSpaceNotifications(spaceId: String, change: OverrideChange) =
        editOverride(NotificationOverride(spaceId = spaceId), change) { api.setSpaceNotifications(it, spaceId, change) }

    fun setChannelNotifications(spaceId: String, channelId: String, change: OverrideChange) =
        editOverride(NotificationOverride(spaceId = spaceId, channelId = channelId), change) { api.setChannelNotifications(it, spaceId, channelId, change) }

    fun setDirectNotifications(conversationId: String, change: OverrideChange) =
        editOverride(NotificationOverride(conversationId = conversationId), change) { api.setDirectNotifications(it, conversationId, change) }

    fun dismissNotificationError(key: String) { mutable.value = mutable.value.copy(notificationErrors = mutable.value.notificationErrors - key) }

    private fun editOverride(scope: NotificationOverride, change: OverrideChange, save: suspend (String) -> NotificationOverride) {
        val key = scope.key
        editNotifications(key, { it.withOverride(key, (it.override(key) ?: scope).applying(change)) }) { token ->
            val saved = save(token)
            return@editNotifications { it.withOverride(key, saved) }
        }
    }

    private val notificationSaveOrder = boundedMap<String, Mutex>(256)

    /** Shows [edit] at once, saves it ([saved] runs then), and puts [key] back with a short error when the save fails. */
    private fun editNotifications(
        key: String,
        edit: (NotificationSettings) -> NotificationSettings,
        failure: String = NOTIFICATION_SAVE_ERROR,
        saved: () -> Unit = {},
        save: suspend (String) -> (NotificationSettings) -> NotificationSettings,
    ) {
        val token = accountToken ?: return
        val edits = notificationEdits ?: return
        val request = accountGeneration
        val ticket = edits.begin(key, edit)
        val order = notificationSaveOrder.getOrPut(key) { Mutex() }
        mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSaving = edits.saving, notificationErrors = mutable.value.notificationErrors - key)
        viewModelScope.launch {
            try {
                // One save per setting at a time, in the order chosen, so a quick toggle
                // and back lands as the last choice.
                val answer = order.withLock { save(token) }
                if (request != accountGeneration) return@launch
                edits.succeeded(key, ticket, answer)
                mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSaving = edits.saving)
                saved()
            } catch (error: CancellationException) {
                if (request == accountGeneration) {
                    edits.failed(key, ticket)
                    mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSaving = edits.saving)
                }
                throw error
            }
            catch (error: Throwable) {
                if (request != accountGeneration) return@launch
                edits.failed(key, ticket)
                mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSaving = edits.saving, notificationErrors = mutable.value.notificationErrors + (key to failure))
            }
        }
    }

    private fun accountRequest(failed: (String) -> Unit, block: suspend (String, Long) -> Unit) = viewModelScope.launch {
        val request = accountGeneration
        try { block(requireAccountToken(), request) }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(message(error)) }
    }

    private fun startDirectRefresh(immediate: Boolean = true) {
        directRefresh?.cancel()
        directRefresh = null
        if (!foreground) return
        if (immediate) {
            refreshUnreadSpaces()
            refreshVoiceActivity()
        }
        directRefresh = viewModelScope.launch {
            // Restarts on every change: a drop goes back to the short interval at once.
            notificationsLive.collectLatest { live ->
                // Live again after a drop: one refresh covers what the gap may have missed. (A return to the app
                // reopens the feed on purpose and refreshes in setForeground instead.)
                if (live && notificationsDropped) { notificationsDropped = false; refreshShell() }
                // While live, `space.permissions` reports every change to the open space: only the list is polled.
                while (true) { delay(shellPollIntervalMs(live)); if (foreground) refreshShell(withDetail = !live) }
            }
        }
    }

    /** What the timer polls: voice activity, the DM list, unread state (with threads) and the space list and, [withDetail], the open space. */
    private fun refreshShell(withDetail: Boolean = true) {
        refreshVoiceActivity(); refreshDirectConversations(); refreshUnreadSpaces(); refreshMembership(withDetail)
    }

    private fun refreshVoiceActivity() {
        val token = accountToken ?: return
        if (voiceActivityRefresh?.isActive == true) return
        val account = accountGeneration
        voiceActivityRefresh = viewModelScope.launch {
            try {
                val snapshot = api.spaceVoiceActivity(token)
                if (account == accountGeneration) mutable.value = mutable.value.copy(voiceActivitySpaceIds = snapshot.spaceIds.toSet())
            } catch (error: CancellationException) { throw error }
            catch (_: Throwable) {
                if (account == accountGeneration) mutable.value = mutable.value.copy(voiceActivitySpaceIds = emptySet())
            }
        }
    }

    /** Pushes refresh unread state between polls; a burst coalesces into one request about a second after the first. */
    private fun scheduleUnreadRefresh() {
        if (accountToken == null || unreadRefreshScheduled?.isActive == true) return
        // A push for a new DM updates the badge here; the DM list's unread dot refreshes with it.
        unreadRefreshScheduled = viewModelScope.launch { delay(1_000); refreshUnreadSpaces(); refreshDirectConversations() }
    }

    /** Coalesces concurrent `GET /api/spaces/unread` calls for the same account session. */
    private suspend fun fetchUnreadSpaces(token: String, requestAccountGeneration: Long = accountGeneration): UnreadSpaces {
        inFlightUnreadSpaces?.takeIf { it.first == requestAccountGeneration && it.second.isActive }?.let {
            return it.second.await()
        }
        val request = viewModelScope.async { api.unreadSpaces(token) }
        inFlightUnreadSpaces = requestAccountGeneration to request
        return try {
            request.await()
        } finally {
            if (inFlightUnreadSpaces?.second === request) inFlightUnreadSpaces = null
        }
    }

    private fun refreshUnreadSpaces() {
        refreshThreadUnread()
        val token = accountToken ?: return
        val account = accountGeneration; val revision = ++unreadRevision
        val snapshotStartedAt = System.currentTimeMillis()
        viewModelScope.launch {
            runCatching { fetchUnreadSpaces(token, account) }.onSuccess {
                if (account == accountGeneration && revision == unreadRevision) {
                    unreadSpacesLoaded = true
                    mutable.value = mutable.value.copy(unreadSpaces = it.spaces, feedbackWaiting = it.feedbackWaiting)
                    val previousUnread = activityMutable.value.unreadCount
                    it.badgeCount?.let { count -> activityMutable.value = activityMutable.value.copy(unreadCount = count) }
                    // A closed inbox loads ahead until it has answered and whenever its count changes,
                    // so opening it shows these notifications (or "all caught up") at once instead of a loading state.
                    if (activityShown || !activityMutable.value.loaded || activityMutable.value.unreadCount != previousUnread) loadActivity(poll = true)
                    CaperNotifications.reconcileReadChannels(getApplication(), it.spaces.flatMap { space -> space.channels.map { channel -> channel.id } }.toSet(), snapshotStartedAt)
                    if (!mutable.value.messagesLoading) mutable.value.selectedChannel?.id?.let { id -> markConversationRead(id, durableReplayCursor) }
                }
            }
        }
    }

    private fun refreshThreadUnread() {
        threadUnreadDirty = true
        if (threadUnreadJob?.isActive == true) return
        threadUnreadJob = viewModelScope.launch {
            delay(300)
            while (threadUnreadDirty) {
                threadUnreadDirty = false
                val token = accountToken ?: break
                val channel = mutable.value.selectedChannel?.id ?: break
                val account = accountGeneration
                val revision = threadUnreadRevision
                runCatching { api.unreadThreads(token, channel) }.onSuccess { result ->
                    if (account == accountGeneration && channel == mutable.value.selectedChannel?.id && revision == threadUnreadRevision)
                        mutable.value = mutable.value.copy(unreadThreads = result.threads.associate { it.rootId to it.seq })
                }
            }
        }
    }

    /** Called only when a reply's bottom is visible, never for loaded/prefetched history. */
    fun threadReplyVisible(channel: String, root: String, seq: String) {
        val current = mutable.value
        val thread = current.thread ?: return
        if (!foreground || !conversationVisible || activityShown || current.screen != SessionScreen.Home || current.visit != null ||
            current.selectedChannel?.id != channel || thread.rootId != root || thread.loading || thread.hasNewer) return
        val unread = current.unreadThreads[root] ?: return
        if (seq.toBigInteger() < unread.toBigInteger()) return
        if (current.markedUnread?.rootId == root) return
        val token = accountToken ?: return
        val account = accountGeneration
        val revision = threadUnreadRevision
        val key = "$account:$channel:$root"
        if (!threadReadPending.add(key)) return
        viewModelScope.launch {
            try {
                api.markThreadRead(token, channel, root, seq)
                if (account == accountGeneration && channel == mutable.value.selectedChannel?.id && revision == threadUnreadRevision) {
                    ++threadUnreadRevision
                    mutable.value = mutable.value.copy(unreadThreads = mutable.value.unreadThreads.filter { (id, latest) ->
                        id != root || latest.toBigInteger() > seq.toBigInteger()
                    })
                    refreshThreadUnread()
                }
            } catch (error: CancellationException) { throw error }
            catch (_: Throwable) { /* The visible-row callback retries; never clear on failure. */ }
            finally { threadReadPending.remove(key) }
        }
    }

    /** The quick switcher (Ctrl+K) or the keyboard shortcuts sheet (Ctrl+/), while one is open. */
    internal val keyboardSheet = MutableStateFlow<KeyboardSheet?>(null)

    /** Its key opens a sheet, or closes it again; the other sheet gives way. */
    internal fun toggleKeyboardSheet(sheet: KeyboardSheet) { keyboardSheet.value = if (keyboardSheet.value == sheet) null else sheet }

    /** Other spaces' details for the open quick switcher, read again each time it opens (as on web). */
    internal val switcherSpaces = MutableStateFlow<List<SpaceDetail>>(emptyList())

    /** Loads other spaces' channels for the switcher that just opened: one request per space, listed as each arrives. */
    internal fun loadSwitcherSpaces() {
        switcherSpaces.value = emptyList()
        val token = accountToken ?: return
        val account = accountGeneration
        val open = mutable.value.selectedSpace?.space?.id
        mutable.value.spaces.filter { !it.demo && it.id != open }.forEach { space ->
            viewModelScope.launch {
                val detail = runCatching { api.space(token, space.id) }.getOrNull() ?: return@launch
                if (account == accountGeneration) switcherSpaces.value = switcherSpaces.value.filter { it.space.id != detail.space.id } + detail
            }
        }
    }

    /** Listed in the sidebar with an unread dot: not muted, not blocked. */
    private fun listedUnread(direct: DirectConversation, state: AppUiState, now: Instant) =
        directUnread(direct) && direct.peer?.id !in state.blockedIds && state.notificationSettings?.directMuted(direct.id, now) != true

    /** Every quick switcher destination: the open space's joined channels, DMs (requests count as unread), spaces, then people without a DM. */
    internal fun switcherItems(): List<SwitcherItem> {
        val state = mutable.value
        val now = Instant.now()
        val unreadChannels = state.unreadSpaces.flatMapTo(HashSet()) { space -> space.channels.map { it.id } }
        val items = mutableListOf<SwitcherItem>()
        val open = state.selectedSpace?.takeIf { it.space.id.isNotEmpty() }
        val seen = HashSet<String>()
        (listOfNotNull(open) + switcherSpaces.value.filter { it.space.id != open?.space?.id }).forEach { detail ->
            detail.channels.filter { it.joined && seen.add(it.id) }.forEach { channel ->
                items += SwitcherItem("channel:${channel.id}", channel.name, emptyList(), detail.space.name, channel.id in unreadChannels,
                    SwitcherItem.Target.OpenChannel(detail.space.id, channel))
            }
        }
        state.directConversations.forEach { direct ->
            val group = direct.group
            val peer = direct.peer
            // Groups by title, found by any member's username too.
            if (group != null) items += SwitcherItem("dm:${direct.id}", group.title, group.members.map { it.username },
                "Group", listedUnread(direct, state, now), SwitcherItem.Target.Direct(direct.id))
            else if (peer != null) {
                val own = peer.id == state.account?.id
                items += SwitcherItem("dm:${direct.id}", if (own) "${peer.displayName} (you)" else peer.displayName, listOf(peer.username),
                    "@${peer.username}", direct.incoming || listedUnread(direct, state, now), SwitcherItem.Target.Direct(direct.id))
            }
        }
        state.spaces.filter { !it.demo }.forEach { space ->
            items += SwitcherItem("space:${space.id}", space.name, emptyList(), "Space", state.unreadSpaces.any { it.id == space.id }, SwitcherItem.Target.OpenSpace(space.id))
        }
        val peers = state.directConversations.mapNotNullTo(HashSet()) { it.peer?.id }
        val blocked = state.blockedIds
        state.people.orEmpty().filter { it.id != state.account?.id && it.id !in peers && it.id !in blocked }.forEach { person ->
            items += SwitcherItem("person:${person.id}", person.displayName, listOf(person.username), "@${person.username}", false, SwitcherItem.Target.Person(person.username))
        }
        return items
    }

    internal fun rankSwitcherItems(items: List<SwitcherItem>, query: String): List<SwitcherItem> =
        KeyboardNavigation.rank(items.map { (listOf(it.name) + it.alternates) to it.unread }, query).take(50).map { items[it] }

    internal fun openSwitcherItem(item: SwitcherItem) {
        val state = mutable.value
        when (val target = item.target) {
            is SwitcherItem.Target.OpenChannel ->
                if (target.spaceId == state.selectedSpace?.space?.id) state.selectedSpace?.channels?.firstOrNull { it.id == target.channel.id }?.let { selectChannel(it) }
                else selectSpace(target.spaceId, preferredChannelId = target.channel.id)
            is SwitcherItem.Target.Direct -> state.directConversations.firstOrNull { it.id == target.id }?.let(::selectDirect)
            is SwitcherItem.Target.OpenSpace -> selectSpace(target.id)
            is SwitcherItem.Target.Person -> startDirect(target.username)
        }
    }

    /**
     * Alt+Up/Down: the previous or next conversation in the sidebar's order (the open space's
     * joined channels, then your notes and DMs); with [unreadOnly], the previous or next unread one.
     */
    fun stepConversation(forward: Boolean, unreadOnly: Boolean) {
        val state = mutable.value
        val now = Instant.now()
        val unreadChannels = state.unreadSpaces.flatMapTo(HashSet()) { space -> space.channels.map { it.id } }
        val channels = state.selectedSpace?.takeIf { it.space.id.isNotEmpty() }?.channels?.filter { it.joined }.orEmpty()
        val directs = mainDirects(state.directConversations).sortedBy { !it.isSelf(state.account?.id) }
        val unread = channels.map { it.id in unreadChannels } + directs.map { listedUnread(it, state, now) }
        val current = state.selectedDirectId?.let { id -> directs.indexOfFirst { it.id == id }.takeIf { it >= 0 }?.plus(channels.size) }
            ?: state.selectedChannel?.id?.takeIf { state.selectedDirectId == null }?.let { id -> channels.indexOfFirst { it.id == id }.takeIf { it >= 0 } }
        val next = KeyboardNavigation.adjacent(unread, current, forward, unreadOnly) ?: return
        if (next < channels.size) selectChannel(channels[next]) else selectDirect(directs[next - channels.size])
    }

    /**
     * Esc, or the unread banner's Mark as read ([fromBanner], which applies with a thread open beside the channel):
     * the open conversation read up to its latest message, even while scrolled back, and its divider gone. True when
     * it was unread.
     */
    fun markOpenConversationRead(fromBanner: Boolean = false): Boolean {
        val state = mutable.value
        if (state.account == null || state.visit != null || (state.thread != null && !fromBanner)) return false
        val markedHere = state.markedUnread?.let { it.channelId == state.selectedChannel?.id && it.rootId == null } == true
        state.selectedDirectId?.let { id ->
            val direct = state.directConversations.firstOrNull { it.id == id }?.takeIf { markedHere || directUnread(it) } ?: return false
            if (markedHere) mutable.value = mutable.value.copy(markedUnread = null)
            markDirectRead(id, direct.lastSeq)
            return true
        }
        val space = state.selectedSpace?.space?.id?.takeIf { it.isNotEmpty() } ?: return false
        val id = state.selectedChannel?.id ?: return false
        val entry = state.unreadSpaces.firstOrNull { it.id == space }?.channels?.firstOrNull { it.id == id }
        if (!markedHere && entry == null && state.channelVisitUnread == null) return false
        mutable.value = mutable.value.copy(
            markedUnread = state.markedUnread?.takeUnless { it.channelId == id && it.rootId == null },
            channelVisitUnread = null,
        )
        entry?.let { sendChannelRead(space, id, it.lastSeq) }
        return true
    }

    /**
     * Mark unread: moves the read position to just before [message] in the open channel or DM, or
     * in the open thread when [inThread], synced through the server. Null when not offered: threads
     * keep unread state only for people who started or replied in them.
     */
    fun markUnreadAction(message: ChatMessage, inThread: Boolean): (() -> Unit)? {
        val current = mutable.value
        val channel = current.selectedChannel ?: return null
        if (current.account == null || current.visit != null || current.feedbackShown || !channel.joined || current.selectedDirect?.incoming == true || message.deletedAt != null || isJoin(message)) return null
        val own = current.chatAuthorId ?: current.account.id
        val root = if (inThread) current.thread?.rootId ?: return null else null
        if (root != null && current.messages.none { (it.id == root || it.threadRootId == root) && it.author.id == own }) return null
        if (root == null && current.selectedDirectId == null && current.selectedSpace?.space?.id.isNullOrEmpty()) return null
        return { markUnread(channel.id, root, message) }
    }

    private fun markUnread(channel: String, root: String?, message: ChatMessage) {
        val token = accountToken ?: return
        val seq = (message.seq.toBigInteger() - java.math.BigInteger.ONE).max(java.math.BigInteger.ZERO).toString()
        val marked = MarkedUnread(channel, root, message.id)
        val space = mutable.value.selectedSpace?.space?.id
        val direct = mutable.value.selectedDirectId == channel
        val account = accountGeneration
        mutable.value = mutable.value.copy(markedUnread = marked)
        if (root == null && !direct) channelReadQueue.discard(channel)
        viewModelScope.launch {
            try {
                when {
                    root != null -> api.markThreadRead(token, channel, root, seq, markUnread = true)
                    direct -> api.markDirectConversationRead(token, channel, seq, markUnread = true)
                    else -> api.markChannelRead(token, requireNotNull(space), channel, seq, markUnread = true)
                }
                if (account != accountGeneration) return@launch
                if (root == null && !direct) channelReads[channel] = seq
                ++unreadRevision; ++threadUnreadRevision
                if (direct) refreshDirectConversations()
                refreshUnreadSpaces(); refreshThreadUnread()
            } catch (error: CancellationException) { throw error }
            catch (_: Throwable) {
                if (account != accountGeneration) return@launch
                if (mutable.value.markedUnread == marked) mutable.value = mutable.value.copy(markedUnread = null)
                mutable.value = mutable.value.copy(error = "Couldn’t mark unread. Try again.")
            }
        }
    }

    fun setConversationVisible(visible: Boolean) {
        conversationVisible = visible
        if (visible && !mutable.value.messagesLoading) mutable.value.selectedChannel?.id?.let { markConversationRead(it, durableReplayCursor) }
    }

    private fun markConversationRead(id: String, seq: String?) {
        if (seq == null) return
        if (openingConversationId == id) return
        val current = mutable.value
        // A visit never marks anything read: the team member is not in the conversation.
        if (current.visit != null) return
        if (!foreground || !conversationVisible || activityShown || current.selectedChannel?.id != id || current.selectedDirect?.incoming == true) return
        // An older window (jumped to a reply or search result) is not the latest, for channels and DMs alike.
        if (current.hasNewerMessages) return
        // Marked unread this visit: stays unread until the reader leaves it.
        if (current.markedUnread?.let { it.channelId == id && it.rootId == null } == true) return
        if (current.selectedDirectId == id) { markDirectRead(id, seq); return }
        val space = current.selectedSpace?.space?.id?.takeIf { it.isNotEmpty() } ?: return
        sendChannelRead(space, id, seq)
    }

    private fun sendChannelRead(space: String, id: String, seq: String) {
        val token = accountToken ?: return
        if ((channelReads[id] ?: "0").toBigInteger() >= seq.toBigInteger()) return
        // A burst of events sends one request, then the newest that arrived meanwhile,
        // at most once a second (web's pace).
        if (!channelReadQueue.start(id, seq, space)) return
        val account = accountGeneration
        val started = android.os.SystemClock.elapsedRealtime()
        viewModelScope.launch {
            runCatching { api.markChannelRead(token, space, id, seq) }.onSuccess {
                if (account != accountGeneration) return@onSuccess
                ++unreadRevision
                channelReads[id] = maxOf((channelReads[id] ?: "0").toBigInteger(), seq.toBigInteger()).toString()
                mutable.value = mutable.value.copy(unreadSpaces = mutable.value.unreadSpaces.map { entry ->
                    if (entry.id != space) entry else entry.copy(channels = entry.channels.filter { it.id != id || it.lastSeq.toBigInteger() > seq.toBigInteger() })
                }.filter { it.channels.isNotEmpty() })
            }
            delay((CHANNEL_READ_SPACING_MS - (android.os.SystemClock.elapsedRealtime() - started)).coerceAtLeast(0))
            if (account == accountGeneration) channelReadQueue.finish(id)?.let { (next, nextSpace) -> sendChannelRead(nextSpace, id, next) }
        }
    }

    fun markSpaceRead(space: String) {
        val token = accountToken ?: return
        if (space.isEmpty()) return
        val account = accountGeneration
        ++unreadRevision
        mutable.value = mutable.value.copy(unreadSpaces = mutable.value.unreadSpaces.filter { it.id != space })
        viewModelScope.launch {
            runCatching { api.markSpaceRead(token, space) }.onSuccess { response ->
                if (account != accountGeneration) return@onSuccess
                for (ch in response.channels) {
                    channelReads[ch.id] = maxOf((channelReads[ch.id] ?: "0").toBigInteger(), ch.seq.toBigInteger()).toString()
                }
            }
        }
    }

    /**
     * Web's membership reconcile, every 15 seconds and on returning to the app: invitations, and spaces or channels
     * changed elsewhere, appear without a restart. A change made here meanwhile wins over the older snapshot, and a
     * failed read keeps what is shown: an outage is not revocation.
     */
    private fun refreshMembership(withDetail: Boolean = true) {
        val token = accountToken ?: return
        val start = mutable.value
        if (!foreground || start.screen != SessionScreen.Home || start.busy || membershipChanges > 0 || membershipRefresh?.isActive == true) return
        val account = accountGeneration
        val revision = membershipRevision
        fun unchanged() = account == accountGeneration && revision == membershipRevision && membershipChanges == 0
        membershipRefresh = viewModelScope.launch {
            try {
                val list = api.spaces(token)
                val known = mutable.value
                if (!unchanged() || known.spaces != start.spaces || known.invitations != start.invitations) return@launch
                val available = list.spaces.map { it.id }.toSet()
                lastChannelBySpace.keys.retainAll(available)
                conversationHistories.entries.removeAll { it.value.space?.id?.let { id -> id.isNotEmpty() && id !in available } == true }
                mutable.value = known.copy(spaces = list.spaces.keepingPermissions(known.spaces), invitations = list.invitations, limits = list.limits)
                val open = known.selectedSpace?.space?.id ?: return@launch
                if (open !in available) {
                    // Removed from the open space elsewhere, or it was deleted.
                    val notice = "This space is no longer available."
                    // A DM, a visit or the Feedback inbox stays open; only the sidebar loses the space.
                    if (known.selectedDirectId != null || known.visit != null || known.feedbackShown) {
                        VoiceCallService.stopIfSpace(getApplication(), open)
                        ++spaceAccessGeneration
                        mutable.value = mutable.value.copy(selectedSpace = null, error = notice)
                    } else {
                        ++generation
                        removeUnavailableSpace(open)
                        list.spaces.firstOrNull()?.let { selectSpace(it.id, notice = notice) }
                    }
                    return@launch
                }
                if (!withDetail || known.selectedDirectId != null || known.visit != null || known.feedbackShown) return@launch
                val navigation = generation
                val since = profileEventCount
                val detail = api.space(token, open)
                val current = mutable.value
                if (!unchanged() || navigation != generation || current.busy || current.selectedSpace?.space?.id != open || current.selectedDirectId != null ||
                    current.visit != null || current.feedbackShown || detail == current.selectedSpace) return@launch
                replaceDetail(detail)
                repairProfiles(detail.members.map { it.profile() }, since)
                val selected = current.selectedChannel
                val retained = selected?.let { channel -> detail.channels.firstOrNull { it.id == channel.id } }
                if (selected != null && retained != null) {
                    // Joined or left elsewhere: reopen with or without the composer. Otherwise only its name or privacy changed.
                    if (retained.joined != selected.joined) selectChannel(retained) else mutable.value = mutable.value.copy(selectedChannel = retained)
                } else {
                    // Deleted, or private access removed, elsewhere (or nothing was open): the first joined channel, as web.
                    selected?.let { VoiceCallService.stopIfChannel(getApplication(), it.id) }
                    val next = detail.channels.firstOrNull { it.joined }
                    if (next != null) selectChannel(next) else if (selected != null) { ++generation; closeChannel(clearPending = true) }
                }
            } catch (error: CancellationException) { throw error }
            catch (_: Throwable) { /* An outage is not revocation; keep known navigation. */ }
        }
    }

    fun setForeground(active: Boolean) {
        foreground = active
        IncomingCalls.foreground = active
        VoiceCallService.setForeground(active)
        publishForegroundConversation()
        syncProfileFeed()
        if (!active) {
            directRefresh?.cancel()
            directRefresh = null
            urlRefreshJob?.cancel()
            urlRefreshJob = null
            presenceTimeout?.cancel()
            presenceTimeout = null
            gatewayStatus?.cancel()
            gatewayStatus = null
            if (gateway != null) {
                gatewayPaused = gatewayTarget
                gateway?.close()
                gateway = null
                gatewayKey = null
            }
            refreshShareShortcuts()
            drafts.flush()
            drafts.dirtyKeys().forEach(::flushDraft)
            return
        }
        val paused = gatewayPaused
        gatewayPaused = null
        if (paused != null && gateway == null && mutable.value.selectedChannel?.id == paused.first) {
            openGateway(paused.first, durableReplayCursor ?: "0", generation, paused.second)
        }
        if (accountToken != null) startDirectRefresh(immediate = false)
        refreshDirectConversations()
        refreshExpiringUrls()
        urlRefreshJob?.cancel()
        // Message file links live 1–2 hours and refresh 10 minutes before expiry; checking every
        // 5 minutes while foregrounded keeps a long-open screen inside that window.
        urlRefreshJob = viewModelScope.launch { while (true) { delay(5 * 60_000L); if (foreground) refreshExpiringUrls() } }
        // The zone may have changed while away.
        reportTimeZone()
        mutable.value.selectedChannel?.id?.let { renewDraftUploads(it) }
        if (mutable.value.pendingMessage?.uploadFailed == true) retryPending()
        refreshMembership()
        refreshUnreadSpaces()
        refreshVoiceActivity()
        // `notifications.updated` has no replay: Do Not Disturb may have changed elsewhere meanwhile.
        refreshNotificationSettings()
        val current = mutable.value
        if (!current.messagesLoading) current.selectedChannel?.id?.let { markConversationRead(it, durableReplayCursor) }
    }

    private fun markDirectRead(id: String, seq: String) {
        if (foreground) sendDirectRead(id, seq)
    }

    /**
     * Like [sendChannelRead]: nothing goes when the DM is already read that far, and a burst of events sends one
     * request, then the newest that arrived meanwhile (even if the app went to the background since).
     */
    private fun sendDirectRead(id: String, seq: String) {
        val token = accountToken ?: return
        val read = mutable.value.directConversations.firstOrNull { it.id == id }?.readSeq
        if (read != null && read.toBigInteger() >= seq.toBigInteger()) return
        if (!directReadQueue.start(id, seq, Unit)) return
        val request = accountGeneration
        viewModelScope.launch {
            runCatching { api.markDirectConversationRead(token, id, seq) }.onSuccess {
                if (request == accountGeneration) mutable.value = mutable.value.copy(directConversations = mutable.value.directConversations.map {
                    if (it.id == id) it.copy(
                        readSeq = maxOf(it.readSeq.toBigInteger(), seq.toBigInteger()).toString(),
                        lastSeq = maxOf(it.lastSeq.toBigInteger(), seq.toBigInteger()).toString(),
                    ) else it
                })
            }
            if (request == accountGeneration) directReadQueue.finish(id)?.let { (next) -> sendDirectRead(id, next) }
        }
    }

    private var incomingTimeout: Job? = null
    private var incomingRingJob: Job? = null
    private var incomingRingStream: Int = 0
    private var callJoinTimeout: Job? = null

    private fun stopIncomingRingAudio() {
        val hadJob = incomingRingJob != null
        incomingRingJob?.cancel()
        incomingRingJob = null
        if (hadJob || incomingRingStream != 0) {
            VoiceCallService.existingSounds()?.stop(incomingRingStream, chat.caper.android.voice.VoiceSound.RINGTONE)
            incomingRingStream = 0
        }
        VoiceCallService.setIncomingRinging(false)
    }

    /**
     * Rings [call] in the app until it is answered, declined or its ring ends. Not for a call you
     * are in, one you placed (another of your devices), or a DM you can't call; a DM not listed
     * yet (a new group) still rings.
     */
    private fun ringIncoming(call: IncomingCall) {
        val state = mutable.value
        val account = state.account ?: return
        if (state.screen != SessionScreen.Home || call.senderId == account.id || IncomingCalls.inCall(call.conversationId)) return
        if (state.directConversations.firstOrNull { it.id == call.conversationId }?.callable(account.id, state.blockedIds) == false) return
        val remaining = call.expiresAt - System.currentTimeMillis()
        if (remaining <= 0) return
        mutable.value = state.copy(incomingCall = call)
        incomingTimeout?.cancel()
        stopIncomingRingAudio()
        VoiceCallService.setIncomingRinging(true)
        incomingRingJob = viewModelScope.launch {
            val soundPlayer = VoiceCallService.sharedSounds(getApplication())
            while (isActive && mutable.value.incomingCall == call) {
                soundPlayer?.stop(incomingRingStream, chat.caper.android.voice.VoiceSound.RINGTONE)
                incomingRingStream = soundPlayer?.playStream(
                    chat.caper.android.voice.VoiceSound.RINGTONE,
                    VoiceCallService.state.value.outputVolume,
                ) ?: 0
                delay(3_000L)
            }
        }
        incomingTimeout = viewModelScope.launch {
            delay(remaining)
            if (mutable.value.incomingCall == call) {
                stopIncomingRingAudio()
                mutable.value = mutable.value.copy(incomingCall = null)
            }
        }
    }

    /** The ring goes, in the app and in the notification shade. */
    private fun answerIncoming() {
        val call = mutable.value.incomingCall ?: return
        incomingTimeout?.cancel(); incomingTimeout = null
        stopIncomingRingAudio()
        mutable.value = mutable.value.copy(incomingCall = null)
        IncomingCalls.cancel(getApplication(), call.conversationId)
    }

    /** Decline is local: the ring stops here and the call carries on without you. */
    fun declineIncomingCall() = answerIncoming()

    /** Accept: opens the DM and asks the home screen to join its call. */
    fun acceptIncomingCall() {
        val call = mutable.value.incomingCall ?: return
        answerIncoming()
        openFromNotification(call.conversationId, null, null, "voice.started")
        requestCallJoin(call.conversationId)
    }

    /**
     * Join [conversationId]'s call once the DM is listed (from a notification's Accept, the app may
     * still be loading). The home screen holds the microphone permission and does the join; an
     * unanswered request lapses after 30 s.
     */
    fun requestCallJoin(conversationId: String) {
        if (!ExternalIdRegex.matches(conversationId)) return
        IncomingCalls.cancel(getApplication(), conversationId)
        mutable.value = mutable.value.copy(callJoinRequest = conversationId)
        callJoinTimeout?.cancel()
        callJoinTimeout = viewModelScope.launch {
            delay(30_000)
            if (mutable.value.callJoinRequest == conversationId) mutable.value = mutable.value.copy(callJoinRequest = null)
        }
    }

    /** The home screen took (or gave up) [conversationId]'s join request. */
    fun consumeCallJoinRequest(conversationId: String) {
        if (mutable.value.callJoinRequest != conversationId) return
        callJoinTimeout?.cancel(); callJoinTimeout = null
        mutable.value = mutable.value.copy(callJoinRequest = null)
    }

    fun openVoiceChannel(voice: VoiceState, onOpened: () -> Unit = {}) {
        // A DM's call opens that DM.
        if (voice.direct && inVoice(voice)) {
            val id = checkNotNull(voice.channelId)
            if (mutable.value.selectedDirectId == id && mutable.value.visit == null && !mutable.value.feedbackShown) { onOpened(); return }
            mutable.value.directConversations.firstOrNull { it.id == id }?.let { selectDirect(it); onOpened() }
            return
        }
        val spaceId = voice.spaceId ?: return
        val channelId = voice.channelId ?: return
        val context = VoiceNavigationContext(generation, accountGeneration, VoiceCallService.navigationEpoch(), spaceId, channelId)
        if (!context.isCurrent(generation, accountGeneration, VoiceCallService.navigationEpoch(), VoiceCallService.state.value)) return
        if (mutable.value.selectedSpace?.space?.id == spaceId && mutable.value.selectedChannel?.id == channelId ||
            mutable.value.visit?.channelId == channelId) {
            onOpened()
            return
        }
        // A call in a visited channel: visit it again.
        if (mutable.value.spaces.none { it.id == spaceId }) {
            lastVisit?.takeIf { it.channelId == channelId && it.spaceId == spaceId }?.let { openFeedbackConversation(it); onOpened() }
            return
        }
        val token = accountToken
        val spaces = mutable.value.spaces
        viewModelScope.launch {
            try {
                val destination = readVoiceDestination(api, token, spaces, spaceId, channelId) ?: return@launch
                if (!context.isCurrent(generation, accountGeneration, VoiceCallService.navigationEpoch(), VoiceCallService.state.value)) return@launch
                val previousSpace = mutable.value.selectedSpace?.space?.id
                val request = ++generation
                if (previousSpace != spaceId) ++spaceAccessGeneration
                closeChannel(clearPending = true)
                installHistoryPins(destination.history)
                mutable.value = mutable.value.copy(
                    selectedSpace = destination.detail, selectedChannel = destination.channel,
                    messages = mergeTimelinePins(destination.history.messages), hasMoreMessages = destination.history.hasMore,
                    deniedVoiceChannels = if (previousSpace == spaceId) mutable.value.deniedVoiceChannels else emptySet(),
                    busy = false, error = null,
                )
                renewDraftUploads(destination.channel.id)
                openGateway(channelId, destination.history.cursor, request)
                onOpened()
            } catch (error: Throwable) {
                // A denied or failed destination must not revoke the channel being read.
                if (context.isCurrent(generation, accountGeneration, VoiceCallService.navigationEpoch(), VoiceCallService.state.value) &&
                    error !is ApiException) fail(error)
            }
        }
    }

    /** Web's Try again (failed first load) and Retry (failed refresh). */
    fun retryMessages() {
        val current = mutable.value
        val channel = current.selectedChannel ?: return
        if (current.messagesError != null) {
            if (current.visit != null) lastVisit?.takeIf { it.channelId == channel.id }?.let(::openFeedbackConversation)
            else if (channel.direct) current.directConversations.firstOrNull { it.id == channel.id }?.let(::selectDirect)
            else selectChannel(channel)
        }
        else if (current.refreshError != null || current.hasNewerMessages) resyncChannel(channel.id)
    }

    fun loadOlder() {
        val channel = mutable.value.selectedChannel ?: return
        val before = mutable.value.channelMessages.firstOrNull()?.seq ?: return
        val request = generation
        val anchorRequest = historyAnchorRequest
        if (refreshingHistory || !mutable.value.hasMoreMessages || mutable.value.loadingOlder) return
        mutable.value = mutable.value.copy(loadingOlder = true, olderError = null)
        viewModelScope.launch {
            try {
                val history = api.history(accountToken, channel.id, before)
                if (request != generation || anchorRequest != historyAnchorRequest) return@launch
                val newer = authoritativeMessages()
                mutable.value = mutable.value.copy(
                    messages = projectMessages(mergeTimelinePins(mergeMessages(newer, history.messages, unloadedReactions, unloadedAttachments, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))), hasMoreMessages = history.hasMore,
                    threadOnlyRows = mutable.value.threadOnlyRows - history.messages.map { it.id }.toSet(),
                    contextStart = if (mutable.value.contextStart != null) history.messages.firstOrNull()?.seq ?: mutable.value.contextStart else null,
                    loadingOlder = false,
                )
            } catch (error: Throwable) {
                if (request == generation && anchorRequest == historyAnchorRequest) mutable.value = mutable.value.copy(loadingOlder = false, olderError = message(error))
            }
        }
    }

    fun openForwardedConversation(wrapper: ChatMessage, readOnly: () -> Unit, onOpened: () -> Unit = {}) {
        if (openingForward) return
        openingForward = true
        val request = generation; val accountRequest = accountGeneration; val navigation = conversationOpeningRevision
        viewModelScope.launch {
            try {
                val conversation = forwardedConversation(wrapper)
                if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return@launch
                val source = conversation.source
                if (source == null) { readOnly(); return@launch }
                require(source.message.id == conversation.root?.id && source.message.channelId == conversation.root?.channelId) { "Conversation is unavailable." }
                // A forward's View conversation opens the original's thread.
                openSource(source, request, accountRequest, navigation) {
                    if (source.message.threadRootId == null) openThread(source.message.id)
                    onOpened()
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (request == generation && accountRequest == accountGeneration && navigation == conversationOpeningRevision)
                    mutable.value = mutable.value.copy(error = "Couldn’t open the conversation. Try again.")
            } finally { openingForward = false }
        }
    }

    /**
     * A message link (`caper.chat/m/<channel>/<message>` or `caper://m/...`, tapped in a message, a
     * link card or another app): opens the message in its conversation once the API confirms this
     * account can see it, now or after sign-in ([messageLinkToOpen]). Anything else is ignored.
     */
    fun openMessageLink(url: String) {
        val link = messageLink(url) ?: return
        pendingMessageLink.value = link
    }

    /** Called once Home shows for a signed-in account; a link waiting from launch opens then. */
    fun openPendingMessageLink() {
        val link = pendingMessageLink.value ?: return
        if (!opensInviteLinks(mutable.value) || openingForward) return
        pendingMessageLink.value = null
        openingForward = true
        val request = generation; val accountRequest = accountGeneration; val navigation = conversationOpeningRevision
        viewModelScope.launch {
            try {
                val source = api.resolveMessageLink(requireAccountToken(), link.first, link.second)
                if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return@launch
                when {
                    source == null -> mutable.value = mutable.value.copy(error = "You can’t view that message.")
                    source.message.deletedAt != null -> mutable.value = mutable.value.copy(error = JUMP_DELETED)
                    // Like an inbox row: highlight the message; only a reply opens its thread.
                    else -> openSource(source, request, accountRequest, navigation) {}
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (request == generation && accountRequest == accountGeneration && navigation == conversationOpeningRevision)
                    mutable.value = mutable.value.copy(error = "Couldn’t open that message. Try again.")
            } finally { openingForward = false }
        }
    }

    /** Hybrid/multimodal search across spaces and DMs. */
    internal suspend fun searchMessages(query: chat.caper.android.data.SearchQuery): chat.caper.android.data.SearchPage =
        api.search(requireAccountToken(), query)

    internal suspend fun searchHistory(scope: chat.caper.android.data.SearchScope, spaceId: String?): List<chat.caper.android.data.SearchHistoryItem> =
        runCatching { api.searchHistory(requireAccountToken(), scope, spaceId) }.getOrDefault(emptyList())

    internal suspend fun recordSearchHistory(
        scope: chat.caper.android.data.SearchScope,
        spaceId: String?,
        query: String,
        filters: chat.caper.android.data.SearchFilters,
        sort: chat.caper.android.data.SearchSort,
    ): chat.caper.android.data.SearchHistoryItem? =
        runCatching { api.recordSearchHistory(requireAccountToken(), scope, spaceId, query, filters, sort) }.getOrNull()

    internal suspend fun deleteSearchHistoryItem(id: String) {
        runCatching { api.deleteSearchHistoryItem(requireAccountToken(), id) }
    }

    internal suspend fun clearSearchHistory(spaceId: String?) {
        runCatching { api.clearSearchHistory(requireAccountToken(), spaceId) }
    }

    /** Message links resolve here: `{spaceId, message}`, or null when this account can't see it. */
    suspend fun resolveMessageLink(channel: String, message: String): ForwardSource? =
        api.resolveMessageLink(requireAccountToken(), channel, message)

    /** Switches to [source]'s conversation if needed, then loads and highlights its message. */
    private suspend fun openSource(source: ForwardSource, request: Long, accountRequest: Long, navigation: Long, onOpened: () -> Unit) {
        val token = requireAccountToken()
        val target = source.message
        if (mutable.value.selectedChannel?.id != target.channelId) {
            // Prepare before replacing the destination, just as voice-context navigation does.
            val detail = source.spaceId?.let { api.space(token, it) }
            val direct = if (detail == null) api.directConversations(token).conversations.first { it.id == target.channelId } else null
            val channel = detail?.channels?.first { it.id == target.channelId }
                ?: Channel(target.channelId, "", requireNotNull(direct).title, private = true, direct = true)
            val history = api.history(token, target.channelId)
            require(history.channel?.id == target.channelId && history.space?.id == (source.spaceId ?: "")) { "Conversation is unavailable." }
            if (request != generation || accountRequest != accountGeneration || navigation != conversationOpeningRevision) return
            rememberConversationHistory(); cancelConversationOpening()
            val previousSpace = mutable.value.selectedSpace?.space?.id
            val committed = ++generation
            if (detail != null && previousSpace != detail.space.id) ++spaceAccessGeneration
            closeChannel(clearPending = true)
            if (detail != null) lastChannelBySpace[detail.space.id] = channel.id
            installHistoryPins(history)
            mutable.value = mutable.value.copy(
                selectedSpace = detail ?: mutable.value.selectedSpace, selectedChannel = channel, selectedDirectId = direct?.id,
                directConversations = if (direct == null) mutable.value.directConversations else mutable.value.directConversations.filter { it.id != direct.id } + direct,
                messages = mergeTimelinePins(history.messages), hasMoreMessages = history.hasMore,
                deniedVoiceChannels = if (detail == null || previousSpace == detail.space.id) mutable.value.deniedVoiceChannels else emptySet(),
                busy = false, error = null, messagesLoading = false,
            )
            renewDraftUploads(channel.id)
            openGateway(channel.id, history.cursor, committed, channel.joined && direct?.incoming != true)
            if (direct != null) refreshPeople()
        }
        goToMessage(target, notify = true) { onOpened() }
    }

    /** [notify]: also show a failure as the app's notice, for jumps made where the Pins list (and its error) isn't shown. */
    fun goToMessage(target: ChatMessage, notify: Boolean = false, onLoaded: () -> Unit) {
        goToMessage(target.channelId, target.id, target.threadRootId,
            onFailed = { if (notify) mutable.value = mutable.value.copy(error = mutable.value.messageContextError) }, onLoaded = onLoaded)
    }

    /** Opens the original of a reply quote in the open conversation, or says it's unavailable. */
    fun openReply(reference: MessageReply) {
        val channel = mutable.value.selectedChannel?.id ?: return
        goToMessage(channel, reference.id, reference.threadRootId,
            onFailed = { mutable.value = mutable.value.copy(error = mutable.value.messageContextError) }, onLoaded = {})
    }

    /** Loads [targetId]'s context: around it in the conversation, or in its thread [root] (which opens). */
    private fun goToMessage(channelId: String, targetId: String, root: String?, onFailed: () -> Unit = {}, onLoaded: () -> Unit) {
        val channel = mutable.value.selectedChannel?.id ?: return
        if (channelId != channel || mutable.value.loadingMessageContext || refreshingHistory) return
        // Already in the conversation (a reply's original a few rows up): just scroll to it.
        if (root == null && mutable.value.channelMessages.any { it.id == targetId && it.deletedAt == null }) {
            ++threadRequest
            mutable.value = mutable.value.copy(thread = null, messageContextError = null,
                focusedMessageId = targetId, focusRevision = mutable.value.focusRevision + 1)
            onLoaded()
            return
        }
        val request = generation; val anchor = ++historyAnchorRequest
        mutable.value = mutable.value.copy(loadingMessageContext = true, messageContextError = null, loadingOlder = false, loadingNewer = false)
        viewModelScope.launch {
            try {
                val page = if (root == null) api.history(accountToken, channel, around = targetId) else null
                val threadPage = if (root != null) api.thread(accountToken, channel, root, around = targetId) else null
                if (request != generation || anchor != historyAnchorRequest) return@launch
                val context = page?.messages ?: requireNotNull(threadPage).messages
                require(context.any { it.id == targetId }) { "Couldn’t load messages. Try again." }
                // Deleted since the quote or pin was drawn: deleted rows aren't shown, so say so and stay put.
                require(context.none { it.id == targetId && it.deletedAt != null }) { JUMP_DELETED }
                val loaded = mutable.value.messages.map { it.id }.toSet()
                val incoming = threadPage?.let { listOf(it.root) + context } ?: context
                ++threadRequest
                val cachedSub = root?.let { threadSubscriptions[it] }
                mutable.value = mutable.value.copy(
                    messages = projectMessages(mergeTimelinePins(mergeMessages(authoritativeMessages(), incoming, unloadedReactions, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))),
                    thread = threadPage?.let { ThreadUi(requireNotNull(root), loading = false, hasMore = it.hasMore, before = context.firstOrNull()?.seq,
                        hasNewer = it.hasNewer, after = context.lastOrNull()?.seq, windowStart = context.firstOrNull()?.seq, windowEnd = if (it.hasNewer) context.lastOrNull()?.seq else null,
                        subscriptionState = cachedSub?.state, subscriptionParticipating = cachedSub?.participating ?: false) },
                    threadOnlyRows = if (root == null) mutable.value.threadOnlyRows - context.map { it.id }.toSet() else mutable.value.threadOnlyRows + incoming.filter { it.id !in loaded && (it.threadRootId == null || it.broadcast) }.map { it.id },
                    contextStart = page?.messages?.firstOrNull()?.seq ?: mutable.value.contextStart,
                    contextEnd = if (page != null) if (page.hasNewer) context.lastOrNull()?.seq else null else mutable.value.contextEnd,
                    hasMoreMessages = page?.hasMore ?: mutable.value.hasMoreMessages,
                    hasNewerMessages = page?.hasNewer ?: mutable.value.hasNewerMessages,
                    focusedMessageId = targetId, focusRevision = mutable.value.focusRevision + 1,
                    loadingMessageContext = false, loadingOlder = false, loadingNewer = false,
                )
                mutable.value.thread?.let {
                    threadPages[it.rootId] = it
                    if (cachedSub == null) loadThreadSubscription(it.rootId)
                }
                onLoaded()
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (request == generation && anchor == historyAnchorRequest) {
                    mutable.value = mutable.value.copy(loadingMessageContext = false, messageContextError = message(error))
                    onFailed()
                }
            }
        }
    }

    fun loadNewer() {
        val channel = mutable.value.selectedChannel?.id ?: return
        val after = mutable.value.channelMessages.lastOrNull()?.seq ?: return
        if (!mutable.value.hasNewerMessages || mutable.value.loadingNewer || refreshingHistory) return
        val request = generation; val anchor = historyAnchorRequest
        mutable.value = mutable.value.copy(loadingNewer = true, newerError = null)
        viewModelScope.launch {
            try {
                val page = api.history(accountToken, channel, after = after)
                if (request != generation || anchor != historyAnchorRequest) return@launch
                mutable.value = mutable.value.copy(
                    messages = projectMessages(mergeTimelinePins(mergeMessages(authoritativeMessages(), page.messages, unloadedReactions, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))),
                    threadOnlyRows = mutable.value.threadOnlyRows - page.messages.map { it.id }.toSet(),
                    contextEnd = if (page.hasNewer) page.messages.lastOrNull()?.seq ?: after else null,
                    hasNewerMessages = page.hasNewer, loadingNewer = false,
                )
            } catch (error: Throwable) {
                if (request == generation && anchor == historyAnchorRequest) mutable.value = mutable.value.copy(loadingNewer = false, newerError = message(error))
            }
        }
    }

    private val availabilityRequests = mutableMapOf<String, Job>()

    /** Fetch `${mediaRoot}/status` independently for each stable channel action. */
    fun checkVoiceAvailability(channel: Channel? = mutable.value.selectedChannel) {
        val current = mutable.value
        channel ?: return
        if (visitedVoiceChannel() == channel.id) return checkVisitedVoice(channel.id)
        if (channel.direct) return checkDirectCall(channel.id)
        val detail = current.selectedSpace ?: return
        if (!channel.joined || detail.channels.none { it.id == channel.id && it.joined }) return
        val spaceId = detail.space.id
        val demo = detail.space.demo
        val key = voiceRootKey(demo, channel.id)
        val token = accountToken
        val accountRequest = accountGeneration
        availabilityRequests[key]?.cancel()
        availabilityRequests[key] = viewModelScope.launch {
            val enabled = withTimeoutOrNull(10_000) {
                runCatching { api.mediaStatus(token, channel.id, demo).enabled }.getOrElse { if (it is kotlinx.coroutines.CancellationException) throw it; false }
            } ?: false
            if (accountRequest == accountGeneration && mutable.value.selectedSpace?.let { it.space.id == spaceId && it.channels.any { item -> item.id == channel.id } } == true)
                mutable.value = mutable.value.copy(voiceAvailability = mutable.value.voiceAvailability + (key to enabled))
        }
    }

    /** A visited space channel, whose voice a team member may join like a member (never a DM). */
    private fun visitedVoiceChannel(): String? = mutable.value.visit?.takeIf { !it.direct && it.spaceId != null }?.channelId

    /** Voice rosters to watch: the open callable DM's call, a visited space channel, and the open space's joined channels. */
    private fun mediaChannels(detail: SpaceDetail?): List<String> =
        (listOfNotNull(mutable.value.callableDirect?.id, visitedVoiceChannel()) + detail?.channels?.filter { it.joined }?.map { it.id }.orEmpty()).distinct().take(24)

    /** The demo space's single media root never applies while a DM is open. */
    private fun mediaDemo(detail: SpaceDetail?): Boolean = detail?.space?.demo == true && mutable.value.selectedDirectId == null

    /** A callable DM's media status (its call), kept while that DM stays listed and callable. */
    private fun checkDirectCall(conversationId: String) {
        val state = mutable.value
        if (state.directConversations.none { it.id == conversationId && it.callable(state.account?.id, state.blockedIds) }) return
        val token = accountToken ?: return
        val accountRequest = accountGeneration
        availabilityRequests[conversationId]?.cancel()
        availabilityRequests[conversationId] = viewModelScope.launch {
            val enabled = withTimeoutOrNull(10_000) {
                runCatching { api.mediaStatus(token, conversationId, false).enabled }.getOrElse { if (it is kotlinx.coroutines.CancellationException) throw it; false }
            } ?: false
            if (accountRequest == accountGeneration && mutable.value.directConversations.any { it.id == conversationId })
                mutable.value = mutable.value.copy(voiceAvailability = mutable.value.voiceAvailability + (conversationId to enabled))
        }
    }

    /** The visited channel's media status, kept while that visit stays open. */
    private fun checkVisitedVoice(channelId: String) {
        val token = accountToken
        val accountRequest = accountGeneration
        availabilityRequests[channelId]?.cancel()
        availabilityRequests[channelId] = viewModelScope.launch {
            val enabled = withTimeoutOrNull(10_000) {
                runCatching { api.mediaStatus(token, channelId, false).enabled }.getOrElse { if (it is kotlinx.coroutines.CancellationException) throw it; false }
            } ?: false
            if (accountRequest == accountGeneration && visitedVoiceChannel() == channelId)
                mutable.value = mutable.value.copy(voiceAvailability = mutable.value.voiceAvailability + (channelId to enabled))
        }
    }

    private val preparedVoice = boundedMap<String, Long>(128)

    /**
     * Web's `media.prepare` when a signed-in member reaches for Join: the API
     * keeps the session 8 s, so reissue at most every 4 s. The public demo
     * creates on join; failures only mean an ordinary join.
     */
    fun prepareVoiceJoin(channel: Channel) {
        val current = mutable.value
        val token = accountToken ?: return
        // A DM you can call prepares its call the same way.
        val direct = channel.direct && current.callableDirect?.id == channel.id
        if (direct) { if (current.voiceAvailable(channel) != true || channel.id in current.deniedVoiceChannels) return }
        else if (current.selectedSpace?.space?.demo != false || current.voiceAvailable(channel) != true ||
            !channel.joined || current.selectedSpace.channels.none { it.id == channel.id && it.joined } || channel.id in current.deniedVoiceChannels ||
            !current.selectedSpace.channelBits(channel.id, current.account?.id).holds(Permission.CONNECT)) return
        val now = android.os.SystemClock.elapsedRealtime()
        if (preparedVoice[channel.id]?.let { now - it < 4_000 } == true) return
        preparedVoice[channel.id] = now
        viewModelScope.launch {
            runCatching { api.media<Unit>(token, channel.id, "prepare") }
                .onFailure { if (it is kotlinx.coroutines.CancellationException) throw it }
        }
    }

    fun reportActivity() { gateway?.reportActivity(); profileFeed?.reportActivity() }
    fun localPresence(): String = gateway?.localPresence() ?: "offline"
    fun msUntilIdle(): Long? = gateway?.msUntilIdle()

    /**
     * Opens the profiles feed once signed in and home, and closes it on logout or in the
     * background (the foreground refreshes repair what it missed meanwhile). A new sign-in
     * gets a new socket; events from an earlier one are dropped.
     */
    private fun syncProfileFeed() {
        val token = accountToken
        val wanted = foreground && token != null && mutable.value.account != null && mutable.value.screen == SessionScreen.Home
        if (wanted && profileFeed != null && profileFeedAccount == accountGeneration) return
        // Detached first, so closing it on purpose (background, sign-out) is not a drop.
        val old = profileFeed; profileFeed = null; old?.close()
        notificationsLive.value = false
        if (!wanted || token == null) return
        val request = accountGeneration
        profileFeedAccount = request
        lateinit var feed: ProfileFeedClient
        feed = ProfileFeedClient(api.baseUrl, token,
            onProfile = { event -> viewModelScope.launch { if (request == accountGeneration) receiveProfile(event) } },
            // A notification refreshes unread state like a push does.
            // A DM call's event also rings, once, for what is left of its ring.
            onNotification = { event -> viewModelScope.launch {
                if (request != accountGeneration) return@launch
                scheduleUnreadRefresh()
                val now = System.currentTimeMillis()
                val sentAt = event["createdAt"]?.let { runCatching { java.time.Instant.parse(it).toEpochMilli() }.getOrNull() }
                PushPayload.parse(event)?.let { IncomingCall.from(it, sentAt, now) }?.takeIf { IncomingCalls.claim(it) }?.let(::ringIncoming)
            } },
            onNotificationsLive = { live -> viewModelScope.launch {
                if (profileFeed !== feed) return@launch
                if (!live) notificationsDropped = true
                notificationsLive.value = live
            } },
            onProfilesReady = { viewModelScope.launch { if (profileFeed === feed && request == accountGeneration) { reloadDrafts(); reloadScheduled() } } },
        )
        profileFeed = feed.also { it.start() }
    }

    // --- Scheduled messages (docs/media.md "Scheduled messages") -------------------------------

    /** A change from `scheduled.updated` or made here: upserted by id; sent and canceled ones leave the list. */
    private fun applyScheduled(item: ScheduledMessage) {
        if (!item.listed()) scheduledFinished += item.id
        scheduledHeard?.add(item)
        scheduledMutable.value = scheduledMutable.value.let { it.copy(items = upsertScheduled(it.items, item, scheduledFinished)) }
    }

    /** `scheduled.updated` has no replay: once the profiles subscription is ready, the server's list fills in what it missed. */
    private fun reloadScheduled(): Job? {
        val token = accountToken ?: return null
        val account = accountGeneration
        val request = ++scheduledReload
        val heard = mutableListOf<ScheduledMessage>().also { scheduledHeard = it }
        return viewModelScope.launch {
            val list = try { api.scheduledMessages(token) } catch (error: CancellationException) { throw error } catch (_: Throwable) {
                if (request == scheduledReload) scheduledHeard = null
                return@launch
            }
            if (account != accountGeneration || request != scheduledReload) return@launch
            scheduledHeard = null
            scheduledMutable.value = scheduledMutable.value.copy(items = mergeScheduledReload(list.scheduled, heard, scheduledFinished))
        }
    }

    /** Tells the API this device's zone at startup and whenever it changes; a device without an IANA zone says nothing. */
    private fun reportTimeZone() {
        val token = accountToken ?: return
        val zone = deviceTimeZone() ?: return
        if (zone == reportedTimeZone) return
        reportedTimeZone = zone
        val account = accountGeneration
        viewModelScope.launch {
            try { api.setTimeZone(token, zone) }
            catch (error: CancellationException) { throw error }
            catch (_: Throwable) { if (account == accountGeneration && reportedTimeZone == zone) reportedTimeZone = null }
        }
    }

    /** Who a message in [channelId] reaches, by time zone; null when unknown. */
    internal suspend fun conversationTimeZones(channelId: String): ConversationTimeZones? {
        val token = accountToken ?: return null
        return try { api.conversationTimeZones(token, channelId) } catch (error: CancellationException) { throw error } catch (_: Throwable) { null }
    }

    /**
     * Schedules the open conversation's composer, [text], its uploaded files and its reply, for [at] picked in [zone].
     * Its files leave the composer without being cancelled (they stay staged for the scheduled message); [scheduled]
     * runs once the API accepts it, so the composer clears, and the cleared draft saves at once. False when nothing went.
     */
    internal fun scheduleDraft(text: String, at: Instant, zone: String, suppressEmbeds: Boolean, scheduled: () -> Unit): Boolean {
        val channel = mutable.value.selectedChannel?.takeIf { it.joined } ?: return false
        val token = accountToken ?: return false
        if (scheduledMutable.value.scheduling) return false
        val target = AttachmentDraftTarget(channel.id)
        val files = mutable.value.attachmentDrafts[target].orEmpty()
        if (text.isBlank() && files.isEmpty()) return false
        if (files.any { it.attachment == null || it.error != null }) {
            scheduledMutable.value = scheduledMutable.value.copy(error = "Wait for your files to finish uploading.")
            return false
        }
        val ids = files.mapNotNull { it.attachment?.id }
        val keys = files.map { it.key }.toSet()
        val reply = mutable.value.replyTargets["channel"]?.id
        val account = accountGeneration
        val key = UUID.randomUUID()
        scheduledMutable.value = scheduledMutable.value.copy(scheduling = true, error = null)
        viewModelScope.launch {
            try {
                val capability = chatToken ?: createChatSession(account) ?: throw IOException("Not connected to chat.")
                val item = try {
                    api.scheduleMessage(token, capability, channel.id, key, text, ids, files.filter { it.spoiler }.mapNotNull { it.attachment?.id }, suppressEmbeds, at, zone, replyToId = reply)
                } catch (error: IOException) {
                    // An unknown outcome is retried once with the same key, which returns the first.
                    if (error is ApiException) throw error
                    delay(250)
                    api.scheduleMessage(token, capability, channel.id, key, text, ids, files.filter { it.spoiler }.mapNotNull { it.attachment?.id }, suppressEmbeds, at, zone, replyToId = reply)
                }
                if (account != accountGeneration) return@launch
                applyScheduled(item)
                // The files are the scheduled message's now: off the composer (and its synced draft), not cancelled.
                setAttachmentDrafts(target, mutable.value.attachmentDrafts[target].orEmpty().filter { it.key !in keys })
                keys.forEach(::discardDraftFiles)
                // The reply went with it, unless another was picked meanwhile.
                if (reply != null && mutable.value.selectedChannel?.id == channel.id && mutable.value.replyTargets["channel"]?.id == reply) cancelReply()
                scheduled()
                flushDraft(ConversationDrafts.key(target))
                // No confirmation: the message shows in the conversation's scheduled list, opened if it was collapsed.
                scheduledMutable.value = scheduledMutable.value.copy(scheduledCount = scheduledMutable.value.scheduledCount + 1)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (error is ApiException && error.status == 401) chatToken = null
                if (account == accountGeneration) scheduledMutable.value = scheduledMutable.value.copy(error = message(error))
            } finally {
                if (account == accountGeneration) scheduledMutable.value = scheduledMutable.value.copy(scheduling = false)
            }
        }
        return true
    }

    /**
     * Schedules a forward of [source] into [destination] for [at] picked in [zone], [text] being its note, with the
     * chat token like a forward send. An unknown outcome is retried once with the same [key], which returns the first.
     */
    internal suspend fun scheduleForward(source: ChatMessage, destination: String, key: UUID, text: String, at: Instant, zone: String): ScheduledMessage {
        val epoch = accountGeneration
        val token = requireNotNull(accountToken) { "Sign in required." }
        val capability = chatToken ?: createChatSession(epoch) ?: error("Not connected to chat.")
        require(epoch == accountGeneration) { "Account changed." }
        val item = try {
            api.scheduleMessage(token, capability, destination, key, text, emptyList(), emptyList(), false, at, zone, forward = source)
        } catch (error: IOException) {
            if (error is ApiException) { if (error.status == 401 && epoch == accountGeneration) chatToken = null; throw error }
            delay(250)
            api.scheduleMessage(token, capability, destination, key, text, emptyList(), emptyList(), false, at, zone, forward = source)
        }
        if (epoch == accountGeneration) applyScheduled(item)
        return item
    }

    /** `Scheduled for <when>.`, briefly, once a forward is scheduled (the composer's show in its scheduled list instead). */
    internal fun confirmScheduled(at: Instant) {
        val hour24 = chat.caper.android.data.TimeFormatStore.hour24(getApplication())
        android.widget.Toast.makeText(getApplication(), scheduledConfirmation(at, java.time.ZoneId.systemDefault(), hour24), android.widget.Toast.LENGTH_SHORT).show()
    }

    /** Send now: moved to the current time, which the API sends at once. */
    internal fun sendScheduledNow(item: ScheduledMessage) = rescheduleScheduled(item, Instant.now(), item.timeZone)
    internal fun rescheduleScheduled(item: ScheduledMessage, at: Instant, zone: String) = scheduledAction(item) { api.rescheduleMessage(it, item.id, at, zone) }
    internal fun deleteScheduled(item: ScheduledMessage) = scheduledAction(item) { api.cancelScheduledMessage(it, item.id) }

    /** Edit: changes the message's [text] in place, keeping its time; [saved] runs once the API accepts it. */
    internal fun editScheduled(item: ScheduledMessage, text: String, saved: () -> Unit) {
        if (!item.canSaveText(text)) return
        scheduledAction(item, saved) { api.editScheduledMessage(it, item.id, text) }
    }

    private fun scheduledAction(item: ScheduledMessage, done: () -> Unit = {}, call: suspend (String) -> ScheduledMessage) {
        val token = accountToken ?: return
        if (item.id in scheduledMutable.value.busy) return
        val account = accountGeneration
        scheduledMutable.value = scheduledMutable.value.let { it.copy(busy = it.busy + item.id, error = null) }
        viewModelScope.launch {
            try {
                val result = call(token)
                if (account == accountGeneration) { applyScheduled(result); done() }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (account != accountGeneration) return@launch
                scheduledMutable.value = scheduledMutable.value.copy(error = message(error))
                // Already sent, canceled or gone elsewhere: the server's list says which.
                if (error is ApiException && error.status == 404) reloadScheduled()
            } finally {
                if (account == accountGeneration) scheduledMutable.value = scheduledMutable.value.let { it.copy(busy = it.busy - item.id) }
            }
        }
    }

    internal fun dismissScheduledError() { scheduledMutable.value = scheduledMutable.value.copy(error = null) }

    /** `draft.updated` has no replay: once the profiles subscription is ready, the server's drafts fill in what it missed. */
    private fun reloadDrafts(): Job? {
        val token = accountToken ?: return null
        val account = accountGeneration
        return viewModelScope.launch {
            val list = try { api.drafts(token) } catch (error: CancellationException) { throw error } catch (_: Throwable) { return@launch }
            if (account != accountGeneration) return@launch
            val merge = drafts.merge(list.drafts)
            val applied = merge.applied.map { it.key }.toSet()
            merge.applied.forEach(::showServerDraft)
            list.drafts.filter { ConversationDrafts.key(it) !in applied }.forEach(::refreshSyncedUrls)
            merge.saves.forEach(::flushDraft)
        }
    }

    /** A server draft applied: the composer showing it takes its text, and its files become the composer's tiles. */
    private fun showServerDraft(applied: DraftApplied) {
        if (applied.textChanged) draftsAppliedMutable.tryEmit(applied.key)
        val local = mutable.value.attachmentDrafts[applied.target].orEmpty()
        val merge = reconcileDraftTiles(local, applied.attachments) { UUID.randomUUID().toString() }
        // Files another device removed or sent leave this composer without cancelling the upload: that
        // device may still be sending it, and unsent files expire on the server anyway.
        merge.dropped.forEach { discardDraftFiles(it.key) }
        if (merge.tiles != local) setAttachmentDrafts(applied.target, merge.tiles, mutable.value.attachmentErrors[applied.target])
    }

    /** Fresh signatures for the synced tiles of a server draft that didn't apply; the tiles themselves stay. */
    private fun refreshSyncedUrls(draft: ServerDraft) {
        val target = AttachmentDraftTarget(draft.channelId, draft.threadRootId)
        val local = mutable.value.attachmentDrafts[target] ?: return
        val fresh = refreshSyncedTiles(local, draft.attachments.filter { it.isValid() })
        if (fresh != local) setAttachmentDrafts(target, fresh, mutable.value.attachmentErrors[target])
    }

    /** [target]'s uploaded files as its draft saves them; a change is an edit like typing (docs/media.md "Draft sync" rule 4). */
    private fun syncDraftFiles(target: AttachmentDraftTarget) {
        if (accountToken == null) return
        if (mutable.value.composerEdit != null && stashedEditTarget == target) return
        drafts.setFiles(target, DraftFiles.of(mutable.value.attachmentDrafts[target].orEmpty()))
    }

    /**
     * The drafts file is written [DRAFT_WRITE_DELAY_MS] after the last change rather than on every keystroke; going to
     * the background and [onCleared] write it at once, so a process ended in the background loses nothing.
     */
    private fun scheduleDraftWrite() {
        draftWrite?.cancel()
        draftWrite = viewModelScope.launch { delay(DRAFT_WRITE_DELAY_MS); drafts.flush() }
    }

    /** About a second after typing stops, an edited draft saves for the account's other devices. */
    private fun scheduleDraftSave(key: String) {
        draftSaveTimers.remove(key)?.cancel()
        if (accountToken == null) return
        draftSaveTimers[key] = viewModelScope.launch { delay(DRAFT_SAVE_DELAY_MS); draftSaveTimers.remove(key); flushDraft(key) }
    }

    /**
     * Saves [key]'s unsaved edits now (also on leaving its conversation or thread, going to the background and
     * sending). Saves for one draft go one at a time, in order: one in flight saves the newest text when it lands.
     * A failed save stays dirty for the next edit or reconnect.
     */
    internal fun flushDraft(key: String) {
        draftSaveTimers.remove(key)?.cancel()
        val token = accountToken ?: return
        if (draftSaves[key]?.isActive == true) return
        val account = accountGeneration
        draftSaves[key] = viewModelScope.launch {
            while (account == accountGeneration) {
                val save = drafts.pendingSave(key) ?: break
                val result = try { api.saveDraft(token, save.channelId, save.threadRootId, save.text, save.files?.ids, save.files?.spoilers.orEmpty()) }
                catch (error: CancellationException) { throw error }
                catch (error: Throwable) {
                    // Refused for good (no access, too long, not a server conversation): it stays on this device.
                    if (account == accountGeneration && (error is IllegalArgumentException || error is ApiException && error.status in setOf(400, 404))) drafts.abandon(save)
                    break
                }
                if (account == accountGeneration) drafts.saved(save, result)?.let(::showServerDraft)
            }
        }
    }

    /** Web: a start goes out at most every [TYPING_PULSE_MS], and [TYPING_INTERVAL_MS] without typing sends the stop. */
    fun setTyping(active: Boolean) {
        typingIdle?.cancel(); typingIdle = null
        typingActive = active
        if (active) typingIdle = viewModelScope.launch { delay(TYPING_INTERVAL_MS); typingIdle = null; setTyping(false) }
        flushTyping()
    }

    private fun flushTyping() {
        val token = chatToken ?: return
        val connection = gateway ?: return
        val active = typingActive
        if (!active && !typingSent) return
        val now = android.os.SystemClock.elapsedRealtime()
        if (active && typingSent && now - typingSentAt < TYPING_PULSE_MS) return
        typingSent = active; typingSentAt = now
        connection.sendTyping(token, active)
    }

    private var quickReactionRefresh: Job? = null

    /** A reaction can change your most used: reread the account's quick reactions once a burst settles. */
    private fun refreshQuickReactions() {
        quickReactionRefresh?.cancel()
        val token = accountToken ?: return
        val requestAccountGeneration = accountGeneration
        quickReactionRefresh = viewModelScope.launch {
            delay(2_000)
            val fresh = runCatching { api.me(token) }.getOrNull() ?: return@launch
            val account = mutable.value.account
            if (requestAccountGeneration != accountGeneration || account == null || account.id != fresh.id) return@launch
            mutable.value = mutable.value.copy(account = account.copy(quickReactions = fresh.quickReactions))
        }
    }

    fun setReaction(messageId: String, emoji: String, active: Boolean) {
        val channel = mutable.value.selectedChannel?.takeIf { it.joined } ?: return
        val key = "$messageId:$emoji"
        val target = (mutable.value.messages + mutable.value.pinnedMessages).firstOrNull { it.id == messageId } ?: return
        val own = mutable.value.chatAuthorId ?: mutable.value.account?.id ?: return
        authoritativeReactionMessages.putIfAbsent(messageId, target)
        // Keep a custom emoji's details: the message's own, or the catalog's for a new group.
        val custom = target.reactions.firstOrNull { it.emoji == emoji }?.custom ?: catalogEmoji(mutable.value.emojiSpaces, emoji)
        reactionIntents.getOrPut(messageId) { linkedMapOf() }[emoji] = ReactionIntent(emoji, active, ++reactionIntentVersion, custom)
        mutable.value = mutable.value.copy(reactionSaves = mutable.value.reactionSaves + (key to ReactionSaveUi(emoji, active, custom = custom)))
        projectPendingReaction(messageId, own)
        if (reactionWorkers[messageId]?.isActive == true) return
        val request = generation
        val requestAccountGeneration = accountGeneration
        val token = accountToken
        reactionWorkers[messageId] = viewModelScope.launch {
            while (true) {
                val intent = reactionIntents[messageId]?.values?.firstOrNull() ?: break
                try {
                    val capability = chatToken ?: createChatSession(requestAccountGeneration) ?: throw IllegalStateException("Not connected to chat.")
                    if (requestAccountGeneration != accountGeneration || token != accountToken || request != generation ||
                        mutable.value.selectedChannel?.let { it.id == channel.id && it.joined } != true) break
                    val update = api.setReaction(token, capability, channel.id, messageId, intent.emoji, intent.active)
                    if (request != generation || mutable.value.selectedChannel?.id != channel.id) break
                    receiveReaction(update, sequenced = false)
                    val current = reactionIntents[messageId]?.get(intent.emoji)
                    if (current?.version == intent.version) {
                        reactionIntents[messageId]?.remove(intent.emoji)
                        mutable.value = mutable.value.copy(reactionSaves = mutable.value.reactionSaves - "$messageId:${intent.emoji}")
                    }
                    projectPendingReaction(messageId, own)
                    if (intent.active) refreshQuickReactions()
                } catch (error: Throwable) {
                    if (error is kotlinx.coroutines.CancellationException) throw error
                    if (request == generation) {
                        if (lostChannel(error)) revokeChannel()
                        else {
                            val current = reactionIntents[messageId]?.get(intent.emoji)
                            if (current?.version == intent.version) {
                                reactionIntents[messageId]?.remove(intent.emoji)
                                mutable.value = mutable.value.copy(reactionSaves = mutable.value.reactionSaves +
                                    ("$messageId:${intent.emoji}" to ReactionSaveUi(intent.emoji, intent.active, false, message(error), intent.custom)))
                                projectPendingReaction(messageId, own)
                            }
                        }
                    }
                }
            }
            if (request == generation) {
                reactionIntents[messageId]?.takeIf { it.isEmpty() }?.let { reactionIntents.remove(messageId) }
                reactionWorkers.remove(messageId)
            }
        }
    }

    fun setPin(messageId: String, active: Boolean) {
        val channel = mutable.value.selectedChannel?.takeIf { it.joined } ?: return
        if (pinWorkers[messageId]?.isActive == true) return
        val target = (mutable.value.messages + mutable.value.pinnedMessages).firstOrNull { it.id == messageId } ?: return
        val own = chatAuthor ?: mutable.value.account?.let {
            ChatAuthor(it.id, it.displayName ?: it.username ?: "You", false, it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl)
        } ?: return
        val request = generation
        mutable.value = mutable.value.copy(
            pinSaves = mutable.value.pinSaves + (messageId to PinSaveUi(active)),
            pinIntents = mutable.value.pinIntents + (messageId to PinIntentUi(target, if (active) MessagePin(own, Instant.now().toString()) else null)),
        )
        pinWorkers[messageId] = viewModelScope.launch {
            try {
                val capability = chatToken ?: createChatSession(accountGeneration) ?: error("Not connected to chat.")
                if (request != generation || mutable.value.selectedChannel?.id != channel.id) return@launch
                val update = api.setPin(accountToken, capability, channel.id, messageId, active)
                if (request == generation && mutable.value.selectedChannel?.id == channel.id) {
                    receivePin(update, sequenced = false)
                    mutable.value = mutable.value.copy(pinSaves = mutable.value.pinSaves - messageId)
                    // Web's brief "Message pinned." confirmation.
                    android.widget.Toast.makeText(getApplication(), if (active) "Message pinned." else "Message unpinned.", android.widget.Toast.LENGTH_SHORT).show()
                }
            } catch (error: Throwable) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                if (request == generation) {
                    if (lostChannel(error)) revokeChannel()
                    else mutable.value = mutable.value.copy(pinSaves = mutable.value.pinSaves + (messageId to PinSaveUi(active, false, message(error))))
                }
            } finally {
                if (request == generation) {
                    pinWorkers.remove(messageId)
                    mutable.value = mutable.value.copy(pinIntents = mutable.value.pinIntents - messageId)
                }
            }
        }
    }

    fun retryPin(messageId: String) { mutable.value.pinSaves[messageId]?.let { setPin(messageId, it.active) } }
    fun dismissPinError(messageId: String) { mutable.value = mutable.value.copy(pinSaves = mutable.value.pinSaves - messageId) }

    suspend fun forwardDestinations(): List<ForwardDestination> = api.forwardDestinations(requireNotNull(accountToken) { "Sign in required." }).destinations

    suspend fun forward(source: ChatMessage, destination: String, key: java.util.UUID, text: String): ChatMessage {
        val epoch = accountGeneration
        val token = requireNotNull(accountToken) { "Sign in required." }
        val capability = chatToken ?: createChatSession(epoch) ?: error("Not connected to chat.")
        require(epoch == accountGeneration) { "Account changed." }
        val message = api.forward(token, capability, source, destination, key, text)
        if (epoch == accountGeneration && mutable.value.selectedChannel?.id == destination) addMessage(message)
        return message
    }

    suspend fun forwardedConversation(source: ChatMessage, before: String? = null): ForwardConversation =
        api.forwardedConversation(requireNotNull(accountToken) { "Sign in required." }, source, before)

    private fun authoritativeMessages(): List<ChatMessage> = mutable.value.messages.map {
        authoritativeReactionMessages[it.id] ?: it
    }

    private fun projectMessages(messages: List<ChatMessage>): List<ChatMessage> {
        val own = mutable.value.chatAuthorId ?: mutable.value.account?.id
        return messages.map { message ->
            if (message.id in authoritativeReactionMessages) authoritativeReactionMessages[message.id] = message
            val intents = reactionIntents[message.id]?.values.orEmpty().map { ReactionSaveUi(it.emoji, it.active, custom = it.custom) }
            if (own == null) message else projectReactionIntents(message, own, intents)
        }
    }

    private fun projectPendingReaction(messageId: String, own: String) {
        val authoritative = authoritativeReactionMessages[messageId] ?: return
        val intents = reactionIntents[messageId]?.values.orEmpty().map { ReactionSaveUi(it.emoji, it.active, custom = it.custom) }
        fun project(message: ChatMessage): ChatMessage = if (message.id == messageId)
            projectReactionIntents(message.copy(reactions = authoritative.reactions, reactionSeq = authoritative.reactionSeq), own, intents)
        else message
        mutable.value = mutable.value.copy(
            messages = mutable.value.messages.map(::project),
            pinnedMessages = mutable.value.pinnedMessages.map(::project),
        )
    }

    fun retryReaction(messageId: String, emoji: String) {
        val save = mutable.value.reactionSaves["$messageId:$emoji"] ?: return
        setReaction(messageId, emoji, save.active)
    }

    fun dismissReactionError(messageId: String, emoji: String) {
        val key = "$messageId:$emoji"
        mutable.value = mutable.value.copy(reactionSaves = mutable.value.reactionSaves - key)
    }

    /** Who reacted to [message] in the open conversation, reused until its reaction revision changes. */
    suspend fun reactors(message: ChatMessage): ReactorList {
        reactorCache.get(message.id, message.reactionSeq)?.let { return it }
        val channel = mutable.value.selectedChannel?.takeIf { it.id == message.channelId }
            ?: throw IllegalStateException("This conversation is no longer open.")
        val requestAccountGeneration = accountGeneration
        val list = api.reactors(accountToken, channel.id, message.id)
        check(requestAccountGeneration == accountGeneration && mutable.value.selectedChannel?.id == channel.id) {
            "This conversation is no longer open."
        }
        reactorCache.put(list)
        return list
    }

    internal fun authorizeVoiceJoin(intent: VoiceJoinIntent, onAuthorized: () -> Unit, onFailure: (String) -> Unit) {
        val request = ++voiceAuthorizationRequest
        val spaceRequest = spaceAccessGeneration
        val token = accountToken
        viewModelScope.launch {
            try {
                // The cached sidebar listing is not an authorization decision. Check fresh
                // server access before start() synchronously replaces a healthy current call.
                // A visited channel (its space is not yours) is checked through its own media status.
                // A DM's call: its media status, which the server refuses for requests, notes and blocks.
                val accessible = if (intent.spaceId == null) {
                    val enabled = try { api.mediaStatus(checkNotNull(token), intent.channelId, false).enabled }
                        catch (error: ApiException) { if (error.status in listOf(403, 404)) false else throw error }
                    if (enabled) setOf(intent.channelId) else emptySet()
                } else if (!intent.demo && visitedVoiceChannel() == intent.channelId && mutable.value.visit?.spaceId == intent.spaceId) {
                    if (api.mediaStatus(checkNotNull(token), intent.channelId, false).enabled) setOf(intent.channelId) else emptySet()
                } else api.space(checkNotNull(token), intent.spaceId).let { detail ->
                    if (detail.space.id != intent.spaceId) emptySet() else detail.channels.filter { it.joined }.mapTo(mutableSetOf()) { it.id }
                }
                if (request != voiceAuthorizationRequest || spaceRequest != spaceAccessGeneration ||
                    !intent.isCurrent(mutable.value, accountGeneration) ||
                    !VoiceCallService.joinAuthorizationCurrent(intent.controlEpoch)) return@launch
                if (intent.isCurrent(mutable.value, accountGeneration, accessible)) onAuthorized()
                else {
                    mutable.value = mutable.value.copy(
                        deniedVoiceChannels = mutable.value.deniedVoiceChannels + intent.channelId,
                        voiceRosters = mutable.value.voiceRosters - intent.channelId,
                        voiceSessionStartedAt = mutable.value.voiceSessionStartedAt - intent.channelId,
                    )
                    onFailure(if (intent.spaceId == null) "You can’t call in this conversation." else "Voice is not available in this channel.")
                }
            } catch (error: Throwable) {
                if (request == voiceAuthorizationRequest && spaceRequest == spaceAccessGeneration &&
                    intent.isCurrent(mutable.value, accountGeneration) &&
                    VoiceCallService.joinAuthorizationCurrent(intent.controlEpoch)) {
                    onFailure(message(error))
                }
            }
        }
    }

    fun closeThread(refocus: Boolean = true) {
        uploadSend?.cancel(); ++threadRequest
        if (mutable.value.composerEdit?.rootId != null) cancelEditing()
        // Its reply box goes with it: focus returns to the channel composer, as on web and Win32.
        val channel = mutable.value.selectedChannel?.id
        mutable.value = mutable.value.copy(thread = null, markedUnread = mutable.value.markedUnread?.takeIf { it.rootId == null }, composerFocusRequest = if (refocus && channel != null)
            chat.caper.android.model.ComposerFocusRequest(channel, null, java.util.UUID.randomUUID().toString(), keyboardOnly = true) else null)
    }

    /** After a sheet, dialog or Pins over the conversation closes, unless a reply already asked for focus. */
    fun returnFocusToComposer(root: String?) {
        val state = mutable.value
        val channel = state.selectedChannel?.id ?: return
        if (state.composerFocusRequest?.keyboardOnly == false) return
        mutable.value = state.copy(composerFocusRequest = chat.caper.android.model.ComposerFocusRequest(channel, root, java.util.UUID.randomUUID().toString(), keyboardOnly = true))
    }

    /** Narrow Browse or the member drawer covers the composers (set by the UI each composition). */
    var composerCovered = false
    /** A screen (settings, profile editor, dialogs) covers the conversation. */
    var overlayShown = false

    /** Type to compose: hardware-keyboard text typed while nothing had focus goes to the open composer. */
    fun typeToCompose(text: String): Boolean {
        val state = mutable.value
        val channel = state.selectedChannel?.id ?: return false
        if (composerCovered || overlayShown || !state.canParticipate || state.pendingMessage != null) return false
        val previous = state.composerFocusRequest?.takeIf { it.keyboardOnly }?.typed.orEmpty()
        mutable.value = state.copy(composerFocusRequest = chat.caper.android.model.ComposerFocusRequest(channel, state.thread?.rootId, java.util.UUID.randomUUID().toString(), keyboardOnly = true, typed = previous + text))
        return true
    }

    fun replyInThread(message: ChatMessage) {
        val state = mutable.value
        if (message.channelId != state.selectedChannel?.id) return
        val root = message.threadRootId ?: message.id
        openThread(root)
        if (state.canParticipate && state.pendingMessage == null) requestComposerFocus(message.channelId, root)
    }

    private fun requestComposerFocus(channelId: String, root: String?) {
        mutable.value = mutable.value.copy(composerFocusRequest = chat.caper.android.model.ComposerFocusRequest(channelId, root, java.util.UUID.randomUUID().toString()))
    }

    fun consumeComposerFocus(id: String) {
        if (mutable.value.composerFocusRequest?.id == id) mutable.value = mutable.value.copy(composerFocusRequest = null)
    }

    fun prefetchThread(root: String) {
        if (root.isEmpty()) return
        val channel = mutable.value.selectedChannel?.id ?: return
        val channelRequest = generation
        if (threadPages[root] == null && threadPrefetches[root]?.isActive != true) {
            threadPrefetches[root] = viewModelScope.launch {
                try {
                    val page = api.thread(accountToken, channel, root, before = null, after = null)
                    if (channelRequest != generation || mutable.value.selectedChannel?.id != channel) return@launch
                    val rows = listOf(page.root) + page.messages
                    val loaded = mutable.value.messages.map { it.id }.toSet()
                    val cachedSub = threadSubscriptions[root]
                    val pageState = ThreadUi(
                        rootId = root,
                        loading = false,
                        hasMore = page.hasMore,
                        before = page.messages.firstOrNull()?.seq,
                        hasNewer = page.hasNewer,
                        after = page.messages.lastOrNull()?.seq,
                        windowStart = page.messages.firstOrNull()?.seq,
                        windowEnd = if (page.hasNewer) page.messages.lastOrNull()?.seq else null,
                        subscriptionState = cachedSub?.state,
                        subscriptionParticipating = cachedSub?.participating ?: false,
                    )
                    threadPages[root] = pageState
                    val active = mutable.value.thread?.takeIf { it.rootId == root }
                    mutable.value = mutable.value.copy(
                        messages = projectMessages(mergeTimelinePins(mergeMessages(authoritativeMessages(), rows, unloadedReactions, unloadedAttachments, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))),
                        threadOnlyRows = mutable.value.threadOnlyRows + rows.filter { it.id !in loaded && (it.threadRootId == null || it.broadcast) }.map { it.id },
                        thread = active?.let {
                            pageState.copy(
                                subscriptionState = active.subscriptionState ?: pageState.subscriptionState,
                                subscriptionParticipating = if (active.subscriptionState != null) active.subscriptionParticipating else pageState.subscriptionParticipating,
                                subscriptionSaving = active.subscriptionSaving,
                            )
                        } ?: mutable.value.thread,
                    )
                } catch (error: Throwable) {
                    if (error is CancellationException) throw error
                    // Prefetch errors stay silent; opening the thread retries explicitly.
                } finally {
                    threadPrefetches.remove(root)
                }
            }
        }
        loadThreadSubscription(root)
    }

    fun openThread(root: String) {
        if (mutable.value.thread?.rootId == root) return
        uploadSend?.cancel()
        val request = ++threadRequest
        val channelRequest = generation
        val cached = threadPages[root]
        val cachedSub = threadSubscriptions[root]
        val pendingPrefetch = if (cached == null) threadPrefetches[root]?.takeIf { it.isActive } else null
        val initial = (cached ?: ThreadUi(root, loading = true)).let {
            if (cachedSub != null && it.subscriptionState == null) it.copy(
                subscriptionState = cachedSub.state,
                subscriptionParticipating = cachedSub.participating,
                subscriptionSaving = false,
            ) else it
        }
        mutable.value = mutable.value.copy(thread = initial, composerFocusRequest = null)
        mutable.value.selectedChannel?.id?.let { renewDraftUploads(it) }
        if (cachedSub == null) loadThreadSubscription(root)
        if (pendingPrefetch != null) {
            viewModelScope.launch {
                pendingPrefetch.join()
                if (request != threadRequest || channelRequest != generation || mutable.value.thread?.rootId != root) return@launch
                if (threadPages[root] == null) loadThread()
            }
        } else if (cached == null) {
            loadThread()
        }
    }

    private fun loadThreadSubscription(root: String) {
        val token = accountToken ?: return
        val channel = mutable.value.selectedChannel?.id ?: return
        if (threadSubscriptions[root] != null || !threadSubscriptionPrefetches.add(root)) return
        val channelRequest = generation
        viewModelScope.launch {
            try {
                runCatching { api.threadSubscription(token, channel, root) }.onSuccess { sub ->
                    if (channelRequest != generation || mutable.value.selectedChannel?.id != channel) return@onSuccess
                    threadSubscriptions[root] = sub
                    threadPages[root]?.let { page ->
                        threadPages[root] = page.copy(subscriptionState = sub.state, subscriptionParticipating = sub.participating)
                    }
                    val cur = mutable.value.thread?.takeIf { it.rootId == root } ?: return@onSuccess
                    mutable.value = mutable.value.copy(thread = cur.copy(
                        subscriptionState = sub.state,
                        subscriptionParticipating = sub.participating,
                        subscriptionSaving = false,
                    ))
                }
            } finally {
                threadSubscriptionPrefetches.remove(root)
            }
        }
    }

    fun toggleThreadSubscription() {
        val token = accountToken ?: return
        val channel = mutable.value.selectedChannel?.id ?: return
        val thread = mutable.value.thread ?: return
        if (thread.subscriptionState == null || thread.subscriptionSaving) return
        val next = if (thread.isFollowing) "muted" else "following"
        val channelRequest = generation
        mutable.value = mutable.value.copy(thread = thread.copy(subscriptionSaving = true))
        viewModelScope.launch {
            runCatching { api.setThreadSubscription(token, channel, thread.rootId, next) }.onSuccess { sub ->
                if (channelRequest != generation) return@onSuccess
                threadSubscriptions[thread.rootId] = sub
                threadPages[thread.rootId]?.let { page ->
                    threadPages[thread.rootId] = page.copy(subscriptionState = sub.state, subscriptionParticipating = sub.participating)
                }
                if (mutable.value.thread?.rootId != thread.rootId) return@onSuccess
                val cur = mutable.value.thread ?: return@onSuccess
                mutable.value = mutable.value.copy(thread = cur.copy(
                    subscriptionState = sub.state,
                    subscriptionParticipating = sub.participating,
                    subscriptionSaving = false,
                ))
            }.onFailure {
                if (channelRequest != generation || mutable.value.thread?.rootId != thread.rootId) return@onFailure
                val cur = mutable.value.thread ?: return@onFailure
                mutable.value = mutable.value.copy(thread = cur.copy(subscriptionSaving = false))
            }
        }
    }

    fun loadThread(older: Boolean = false, newer: Boolean = false) {
        val thread = mutable.value.thread ?: return
        val channel = mutable.value.selectedChannel?.id ?: return
        val request = ++threadRequest
        val channelRequest = generation
        mutable.value = mutable.value.copy(thread = thread.copy(loading = true, error = null))
        viewModelScope.launch {
            try {
                val page = api.thread(accountToken, channel, thread.rootId, if (older) thread.before else null, after = if (newer) thread.after else null)
                if (request != threadRequest || channelRequest != generation || mutable.value.thread?.rootId != thread.rootId) return@launch
                val rows = listOf(page.root) + page.messages
                val loaded = mutable.value.messages.map { it.id }.toSet()
                val pageState = thread.copy(loading = false, error = null, failedOlder = false, failedNewer = false,
                    hasMore = if (newer) thread.hasMore else page.hasMore,
                    before = if (newer) thread.before else page.messages.firstOrNull()?.seq ?: if (older) thread.before else null,
                    hasNewer = if (older) thread.hasNewer else page.hasNewer,
                    after = if (older) thread.after else page.messages.lastOrNull()?.seq ?: if (newer) thread.after else null,
                    windowStart = if (newer) thread.windowStart else page.messages.firstOrNull()?.seq ?: if (older) thread.windowStart else null,
                    windowEnd = if (older) thread.windowEnd else if (page.hasNewer) page.messages.lastOrNull()?.seq else null)
                threadPages[thread.rootId] = pageState
                mutable.value = mutable.value.copy(
                    messages = projectMessages(mergeTimelinePins(mergeMessages(authoritativeMessages(), rows, unloadedReactions, unloadedAttachments, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))),
                    threadOnlyRows = mutable.value.threadOnlyRows + rows.filter { it.id !in loaded && (it.threadRootId == null || it.broadcast) }.map { it.id },
                    thread = pageState,
                )
            } catch (error: Throwable) {
                if (request != threadRequest || channelRequest != generation) return@launch
                if (error is ApiException && error.status in listOf(401, 403, 404)) { closeThread(refocus = false); resyncChannel(channel) }
                else mutable.value = mutable.value.copy(thread = thread.copy(loading = false, error = message(error), failedOlder = older, failedNewer = newer))
            }
        }
    }

    fun replyTo(message: ChatMessage, inThread: Boolean = false) {
        val state = mutable.value
        if (!state.canParticipate || state.pendingMessage != null || message.channelId != state.selectedChannel?.id || message.deletedAt != null) return
        val root = if (inThread) state.thread?.rootId ?: return else if (message.threadRootId != null && !message.broadcast) message.threadRootId else null
        val key = root ?: "channel"
        val text = message.content.text.ifEmpty { if (message.forward != null) "Forwarded message" else message.content.gif?.let { if (it.sticker) "Sticker" else "GIF" } ?: "" }
        val excerpt = text.substring(0, text.offsetByCodePoints(0, minOf(200, text.codePointCount(0, text.length))))
        val reference = MessageReply(message.id, message.author, excerpt, message.content.attachments.isNotEmpty(), message.threadRootId,
            fullText = text.takeIf { it.codePointCount(0, it.length) > 200 }, attachments = message.content.attachments, mentions = message.content.mentions,
            gif = message.content.gif, embeds = if (message.content.suppressEmbeds) emptyList() else message.content.embeds, event = message.content.event)
        mutable.value = state.copy(replyTargets = state.replyTargets + (key to reference))
        if (!inThread && root != null) openThread(root)
        if (root == null && mutable.value.thread != null) closeThread()
        requestComposerFocus(message.channelId, root)
    }

    fun cancelReply(root: String = "channel") { mutable.value = mutable.value.copy(replyTargets = mutable.value.replyTargets - root) }

    private var uploadSend: Job? = null

    /** Preflight leaves the whole selection in the composer until every upload is ready. */
    fun send(text: String, confirmed: () -> Unit = {}, threadRootId: String? = null, broadcast: Boolean = false,
        unchanged: () -> Boolean = { true }, accepted: () -> Unit = {},
        /** The composer's link card was removed: sent with `suppressEmbeds`. */
        suppressEmbeds: Boolean = false,
        /** The composer's loaded card for [text], shown on the pending row and until the server's cards arrive. */
        embeds: List<ChatEmbed> = emptyList(),
    ): Boolean {
        if (uploadSend?.isActive == true) return false
        val channel = mutable.value.selectedChannel?.takeIf { it.joined } ?: return false
        // Another message is still on its way: this one goes after it, in order, instead of being refused.
        if (mutable.value.pendingMessage != null || queuedSends.isNotEmpty()) return enqueue(channel, text, confirmed, threadRootId, broadcast, suppressEmbeds, embeds)
        val target = AttachmentDraftTarget(channel.id, threadRootId)
        val files = mutable.value.attachmentDrafts[target].orEmpty()
        if (mutable.value.pendingMessage == null && files.any { it.attachment == null }) {
            val request = generation
            val account = accountGeneration
            val thread = threadRequest
            val reply = mutable.value.replyTargets[threadRootId ?: "channel"]?.id
            val keys = files.map { it.key }
            // Started once assigned, so the wait's end can tell whether a later send replaced it.
            lateinit var waiting: Job
            waiting = viewModelScope.launch(start = CoroutineStart.LAZY) {
                try {
                    files.filter { it.attachment == null && uploadJobs[it.key]?.isActive != true }.forEach { retryDraft(it.key) }
                    keys.mapNotNull { uploadJobs[it] }.forEach { it.join() }
                } finally {
                    if (uploadSend === waiting) mutable.value = mutable.value.copy(uploadSendTarget = null)
                }
                if (request != generation || account != accountGeneration) return@launch
                if (chatAuthor == null && createChatSession(account) == null) return@launch
                val current = mutable.value
                if (request != generation || account != accountGeneration || current.selectedChannel?.id != channel.id ||
                    (threadRootId != null && (thread != threadRequest || current.thread?.rootId != threadRootId)) || !unchanged() ||
                    current.replyTargets[threadRootId ?: "channel"]?.id != reply ||
                    current.pendingMessage != null || !current.canParticipate) return@launch
                val ready = current.attachmentDrafts[target].orEmpty()
                if (ready.map { it.key } != keys || ready.any { it.attachment == null || it.error != null }) return@launch
                if (sendReady(text, confirmed, threadRootId, broadcast, suppressEmbeds = suppressEmbeds, embeds = embeds)) accepted()
            }
            uploadSend = waiting
            mutable.value = mutable.value.copy(uploadSendTarget = target)
            waiting.start()
            return false
        }
        return sendReady(text, confirmed, threadRootId, broadcast, suppressEmbeds = suppressEmbeds, embeds = embeds)
    }

    /**
     * Returns false when nothing was sent, so the composer keeps its text and files. A [voice]
     * recording is sent on its own instead of the composer's files, which stay where they are.
     * A [gif] goes alone too.
     */
    private fun sendReady(text: String, confirmed: () -> Unit, threadRootId: String?, broadcast: Boolean, voice: VoiceSend? = null, gif: KlipyGif? = null, suppressEmbeds: Boolean = false, embeds: List<ChatEmbed> = emptyList(), queued: QueuedSend? = null): Boolean {
        if (mutable.value.pendingMessage?.let { it.error == null || it.rejected } == true) return false
        if (mutable.value.pendingMessage?.let { it.threadRootId != threadRootId } == true) return false
        val channel = mutable.value.selectedChannel?.takeIf { it.joined } ?: return false
        val target = AttachmentDraftTarget(channel.id, threadRootId)
        val drafts = queued?.drafts ?: if (gif != null) emptyList() else voice?.let { listOf(it.draft) } ?: mutable.value.attachmentDrafts[target].orEmpty()
        val author = chatAuthor ?: run {
            if (voice != null || text.isBlank() && drafts.isEmpty()) return false
            // The session is still being created (or failed earlier): create
            // it now and send once it exists, instead of refusing the message.
            val request = generation
            val accountRequest = accountGeneration
            viewModelScope.launch {
                val session = createChatSession(accountRequest)
                if (request != generation || accountRequest != accountGeneration || mutable.value.selectedChannel?.id != channel.id) return@launch
                if (session != null && chatAuthor != null) send(text, confirmed, threadRootId, broadcast, suppressEmbeds = suppressEmbeds, embeds = embeds)
                else fail(IllegalStateException("Not connected to chat."))
            }
            return true
        }
        // An unknown outcome must be retried with the same ID, text and files.
        val retry = pendingSends.retrying(channel.id, author)
        if (voice != null && retry != null) return false
        val files = if (retry != null) mutable.value.pendingMessage?.attachments.orEmpty() else if (voice != null) listOf(voice.placeholder) else {
            if (drafts.any { it.attachment == null }) {
                return false
            }
            // Pending messages show the local compressed copies until the server's message arrives (synced tiles, their signed URLs).
            drafts.mapNotNull { draft -> draft.attachment?.let { it.copy(status = "ready", url = draft.localUrl ?: it.url, previewUrl = draft.thumbnail ?: it.previewUrl, spoiler = draft.spoiler) } }
        }
        if (retry == null && text.isBlank() && files.isEmpty() && gif == null) return false
        val replyTo = if (queued != null) queued.ui.replyTo else mutable.value.replyTargets[threadRootId ?: "channel"]
        var operation = pendingSends.begin(channel.id, author, text, files.map { it.id }, threadRootId, broadcast, replyTo, files.filter { it.spoiler }.map { it.id }, gif = gif, suppressEmbeds = suppressEmbeds, embeds = embeds,
            id = queued?.let { UUID.fromString(it.ui.clientMessageId) } ?: UUID.randomUUID(), confirmed = confirmed)
        if (retry == null) {
            sendRetry?.cancel(); sendRetries = 0
            pendingDrafts = drafts
            // A recording uploads only once it is sending, before the message itself.
            pendingNeedsUpload = voice != null || drafts.any { uploadStale(it) }
        }
        // A queued message's files and reply left the composer when it was queued.
        if (retry == null && voice == null && gif == null && queued == null) {
            // If a server ever reports these as processing, this device shows its own picked images
            // (the working copies are deleted once the send is confirmed; the picked URI is not).
            val local = drafts.mapNotNull { draft -> draft.attachment?.id?.let { id -> draft.pickedImage?.takeIf { draft.edit == null }?.let { id to it } } }
            setAttachmentDrafts(target, emptyList())
            // Sending saves at once, so other devices drop the files; with text, clearing the composer saves it.
            if (text.isBlank()) flushDraft(ConversationDrafts.key(target))
            mutable.value = mutable.value.copy(
                localAttachmentPreviews = (mutable.value.localAttachmentPreviews + local).entries.toList().takeLast(64).associate { it.key to it.value },
            )
        }
        mutable.value = mutable.value.copy(replyTargets = if (queued != null) mutable.value.replyTargets else mutable.value.replyTargets - (threadRootId ?: "channel"), pendingMessage = PendingMessageUi(
            operation.id.toString(), operation.text, author, queued?.ui?.createdAt ?: Instant.now().toString(), attachments = files,
            threadRootId = operation.threadRootId, broadcast = operation.broadcast, replyTo = operation.replyTo, gif = operation.gif, embeds = operation.embeds,
        ))
        viewModelScope.launch {
            try {
                val capability = chatToken ?: createChatSession(accountGeneration) ?: return@launch
                var recovered = false
                var sent: ChatMessage
                while (true) {
                    if (pendingNeedsUpload) {
                        val token = accountToken ?: throw CancellationException()
                        val refreshed = pendingDrafts.map { uploadDraft(it.key, token, channel.id) }
                        if (!ownsPending(operation.id, channel.id)) return@launch
                        operation = pendingSends.replaceAttachments(operation.id, refreshed.map { it.id }) ?: return@launch
                        pendingNeedsUpload = false
                        mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(
                            clientMessageId = operation.id.toString(), attachments = refreshed.mapIndexed { index, attachment ->
                                val draft = pendingDrafts[index]
                                attachment.copy(url = draft.localUrl, previewUrl = draft.thumbnail, status = "ready", spoiler = draft.spoiler)
                            }, error = null, uploadFailed = false,
                        ))
                    }
                    try {
                        sent = retryUnknownSend {
                            api.sendMessage(accountToken, capability, channel.id, author, operation.id, operation.text,
                                operation.attachmentIds, operation.threadRootId, operation.broadcast, operation.replyTo?.id, operation.spoilerAttachmentIds, operation.gif,
                                operation.suppressEmbeds)
                        }
                        break
                    } catch (error: ApiException) {
                        if (error.code != "attachment_unavailable" || error.status != 409) throw error
                        if (!ownsPending(operation.id, channel.id)) return@launch
                        pendingNeedsUpload = true
                        pendingDrafts = pendingDrafts.map { it.copy(uploadedAt = 0) }
                        if (recovered) throw UploadException("Failed to upload.")
                        recovered = true
                    }
                }
                // A resync (a new generation) keeps the same conversation and pending row: confirm it all the same.
                if (mutable.value.selectedChannel?.id == channel.id) {
                    addMessage(sent)
                    confirmPending(sent)
                }
            } catch (error: Throwable) {
                if (!ownsPending(operation.id, channel.id)) return@launch
                if (pendingNeedsUpload) {
                    mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(
                        error = "Failed to upload.", uploadFailed = true, rejected = false,
                    ))
                    if (transientSendFailure(error)) scheduleSendRetry()
                    return@launch
                }
                // A DM privacy or block refusal keeps the conversation; it is not a lost channel.
                if (error is ApiException && directMessageError(error.code) != null) {
                    pendingSends.definitiveFailure(operation.id)
                    mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(error = message(error), rejected = true))
                    if (error.code == DM_BLOCKED) { refreshBlocks(); refreshDirectConversations() }
                    return@launch
                }
                if (error is ApiException && error.status == 401) chatToken = null
                if (error is ApiException) when (classifySendFailure(error.status)) {
                    SendFailure.REVOKED -> {
                        pendingSends.definitiveFailure(operation.id)
                        if (lostChannel(error)) revokeChannel()
                        else mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(error = message(error), rejected = true))
                    }
                    SendFailure.DEFINITIVE -> {
                        pendingSends.definitiveFailure(operation.id)
                        mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(error = message(error), rejected = true))
                    }
                    SendFailure.UNKNOWN -> mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(error = message(error)))
                } else mutable.value = mutable.value.copy(pendingMessage = mutable.value.pendingMessage?.copy(error = message(error)))
                if (transientSendFailure(error)) scheduleSendRetry()
            }
        }
        return true
    }

    /** The send [id] still owns the pending row of the open conversation [channelId]. */
    private fun ownsPending(id: UUID, channelId: String) =
        mutable.value.pendingMessage?.clientMessageId == id.toString() && mutable.value.selectedChannel?.id == channelId

    /** Resends the unconfirmed (or upload-failed) pending message unchanged, with its client message ID. */
    fun retryPending() {
        val pending = mutable.value.pendingMessage?.takeIf { it.error != null && !it.rejected } ?: return
        sendRetry?.cancel()
        sendReady(pending.text, {}, pending.threadRootId, pending.broadcast)
    }

    /** After 3, 10 and 30 seconds an unconfirmed send goes again by itself; then it waits for Retry send. */
    private fun scheduleSendRetry() {
        val id = mutable.value.pendingMessage?.clientMessageId ?: return
        val wait = sendRetryDelayMs(sendRetries) ?: return
        sendRetries++
        sendRetry?.cancel()
        sendRetry = viewModelScope.launch {
            delay(wait)
            if (mutable.value.pendingMessage?.clientMessageId == id) retryPending()
        }
    }

    /** One message waiting behind the pending send: its row, conversation, files and confirmation. */
    private data class QueuedSend(val ui: PendingMessageUi, val channelId: String, val drafts: List<DraftAttachmentUi>, val suppressEmbeds: Boolean, val confirmed: () -> Unit)

    private fun setQueue(queue: List<QueuedSend>) {
        queuedSends = queue
        mutable.value = mutable.value.copy(queuedMessages = queue.map { it.ui })
    }

    /**
     * Queues a message behind the one in flight, taking its text, files and reply out of the composer. Refused (the
     * composer keeps it) behind a rejected message, which waits for Edit or Dismiss, or while its files still upload.
     */
    private fun enqueue(channel: Channel, text: String, confirmed: () -> Unit, threadRootId: String?, broadcast: Boolean, suppressEmbeds: Boolean, embeds: List<ChatEmbed>): Boolean {
        if (mutable.value.pendingMessage?.rejected == true || !mutable.value.canParticipate) return false
        val author = chatAuthor ?: return false
        val target = AttachmentDraftTarget(channel.id, threadRootId)
        val drafts = mutable.value.attachmentDrafts[target].orEmpty()
        if (drafts.any { it.attachment == null } || text.isBlank() && drafts.isEmpty()) return false
        val files = drafts.mapNotNull { draft -> draft.attachment?.copy(status = "ready", url = draft.localUrl, previewUrl = draft.thumbnail, spoiler = draft.spoiler) }
        val key = threadRootId ?: "channel"
        val ui = PendingMessageUi(UUID.randomUUID().toString(), text, author, Instant.now().toString(), attachments = files, threadRootId = threadRootId,
            broadcast = broadcast, replyTo = mutable.value.replyTargets[key], embeds = if (suppressEmbeds) emptyList() else embeds)
        setAttachmentDrafts(target, emptyList())
        mutable.value = mutable.value.copy(replyTargets = mutable.value.replyTargets - key)
        setQueue(queuedSends + QueuedSend(ui, channel.id, drafts, suppressEmbeds, confirmed))
        return true
    }

    /** The pending send settled: the next queued message goes. */
    private fun sendNextQueued() {
        if (mutable.value.pendingMessage != null) return
        val next = queuedSends.firstOrNull() ?: return
        setQueue(queuedSends.drop(1))
        if (next.channelId != mutable.value.selectedChannel?.id ||
            !sendReady(next.ui.text, next.confirmed, next.ui.threadRootId, next.ui.broadcast, suppressEmbeds = next.suppressEmbeds, embeds = next.ui.embeds, queued = next)) {
            // It could not start (the session is gone): back to the composer rather than lost.
            restoreQueued(listOf(next) + queuedSends)
        }
    }

    /** Unsent queued messages go back into their own composer (channel or thread): text, files and nothing else. */
    private fun restoreQueued(queue: List<QueuedSend>) {
        if (queue.isEmpty()) return
        setQueue(emptyList())
        queue.groupBy { AttachmentDraftTarget(it.channelId, it.ui.threadRootId) }.forEach { (target, sends) ->
            val key = ConversationDrafts.key(target)
            drafts[key] = restoredDraft(drafts[key], sends.map { it.ui.text })
            val files = mutable.value.attachmentDrafts[target].orEmpty() + sends.flatMap { it.drafts }
            files.drop(AttachmentPolicy.MAX_ATTACHMENTS).forEach { abandonDraft(it) }
            setAttachmentDrafts(target, files.take(AttachmentPolicy.MAX_ATTACHMENTS))
        }
    }

    /** A recording on its way: its working copy (as a draft only the pending message holds) and how it shows meanwhile. */
    private data class VoiceSend(val draft: DraftAttachmentUi, val placeholder: ChatAttachment)

    private var voiceSend: Job? = null

    /**
     * Sends a recorded voice message ([recording], an AAC/MP4 file this takes over) on its own:
     * the composer's text and files stay, the reply target is honoured. The pending message shows
     * the local recording while it uploads (uncompressed, with `voice`, its duration and
     * [waveform]) and sends; a failed upload offers Retry like any pending file.
     */
    /** The words in a dictation [recording]; throws an [IOException] whose message is the reason to show. */
    internal suspend fun dictate(recording: File): String {
        val token = accountToken ?: throw IOException(VoiceMessages.dictationError(401))
        return try { api.dictate(token, recording, VoiceMessages.UPLOAD_TYPE) }
        catch (error: ApiException) { throw IOException(VoiceMessages.dictationError(error.status)) }
        catch (error: kotlinx.coroutines.CancellationException) { throw error }
        catch (_: Exception) { throw IOException(VoiceMessages.dictationError(null)) }
    }

    /** Live dictation's words while speaking ([onText], on any thread); null when signed out or it can't open. */
    internal fun liveDictation(onText: (String) -> Unit): LiveDictation? {
        val token = accountToken ?: return null
        return runCatching { api.liveDictation(token, onText) }.getOrNull()
    }

    fun sendVoice(recording: File, durationMs: Long, waveform: String?, threadRootId: String? = null, broadcast: Boolean = false) {
        val state = mutable.value
        val channel = state.selectedChannel?.takeIf { it.joined }
        val edit = state.composerEdit
        if (channel != null && edit != null && edit.message.channelId == channel.id && edit.rootId == threadRootId) {
            stageVoice(recording, durationMs, waveform, AttachmentDraftTarget(channel.id, threadRootId))
            return
        }
        if (channel == null || accountToken == null || !state.canParticipate || !state.uploadsEnabled ||
            (threadRootId != null && state.thread?.rootId != threadRootId) || durationMs !in 1..VoiceMessages.MAX_DURATION_MS) {
            recording.delete(); return
        }
        val target = AttachmentDraftTarget(channel.id, threadRootId)
        if (state.pendingMessage != null || uploadSend?.isActive == true || voiceSend?.isActive == true) {
            recording.delete()
            voiceError(target, "Wait for your last message to send, then record again.")
            return
        }
        val key = UUID.randomUUID().toString()
        val prepared = adoptRecording(key, recording, durationMs, waveform)
            ?: return voiceError(target, "Couldn’t save the voice message.")
        preparedDrafts[key] = prepared
        val file = prepared.file
        val local = Uri.fromFile(file).toString()
        val voice = VoiceSend(
            DraftAttachmentUi(key, VoiceMessages.LABEL, "audio", sourceSize = file.length(), storedSize = file.length(), localUrl = local, compressing = false),
            ChatAttachment(key, "audio", VoiceMessages.UPLOAD_TYPE, VoiceMessages.LABEL, file.length(), durationMs = durationMs,
                status = "ready", url = local, voice = true, waveform = waveform),
        )
        mutable.value = mutable.value.copy(attachmentErrors = mutable.value.attachmentErrors - target)
        val request = generation
        val account = accountGeneration
        val thread = threadRequest
        voiceSend = viewModelScope.launch {
            if (chatAuthor == null && createChatSession(account) == null) { discardDraftFiles(key); return@launch }
            val current = mutable.value
            val stale = request != generation || account != accountGeneration || current.selectedChannel?.id != channel.id ||
                (threadRootId != null && (thread != threadRequest || current.thread?.rootId != threadRootId)) || !current.canParticipate
            if (stale || !sendReady("", {}, threadRootId, broadcast, voice)) {
                discardDraftFiles(key)
                if (!stale) voiceError(target, "Wait for your last message to send, then record again.")
            }
        }
    }

    /**
     * Moves a finished recording into this session's upload folder as [key]'s working copy, which
     * [discardDraftFiles] deletes, ready to upload as recorded: no compression, `voice` with its
     * duration and waveform. Null (the recording deleted) when it cannot be kept.
     */
    private fun adoptRecording(key: String, recording: File, durationMs: Long, waveform: String?): PreparedAttachment? {
        val directory = File(uploadSession, key)
        val file = File(directory, VoiceMessages.UPLOAD_NAME)
        val moved = runCatching {
            directory.mkdirs()
            recording.renameTo(file) || run { recording.copyTo(file, overwrite = true); recording.delete(); true }
        }.getOrDefault(false)
        if (!moved || file.length() < 1) {
            recording.delete(); directory.deleteRecursively()
            return null
        }
        draftDirectories[key] = directory
        return PreparedAttachment(file, VoiceMessages.UPLOAD_NAME, VoiceMessages.UPLOAD_TYPE, "audio", file.length(),
            durationMs = durationMs, voice = true, waveform = waveform)
    }

    /**
     * Stages a finished recording in [target]'s composer (the default when stopping): a voice chip
     * beside the staged files, uploading at once (so transcription starts before Send) and sent
     * with the text and files by the normal Send. One per message; Remove cancels and deletes it.
     */
    fun stageVoice(recording: File, durationMs: Long, waveform: String?, target: AttachmentDraftTarget) {
        val state = mutable.value
        val files = state.attachmentDrafts[target].orEmpty()
        if (accountToken == null || !state.uploadsEnabled || state.selectedChannel?.id != target.channelId || !state.canParticipate ||
            durationMs !in 1..VoiceMessages.MAX_DURATION_MS || files.any { it.voice }) {
            recording.delete(); return
        }
        if (files.size >= AttachmentPolicy.MAX_ATTACHMENTS) {
            recording.delete()
            return setAttachmentDrafts(target, files, "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files.")
        }
        val key = UUID.randomUUID().toString()
        val prepared = adoptRecording(key, recording, durationMs, waveform)
            ?: return voiceError(target, "Couldn’t save the voice message.")
        preparedDrafts[key] = prepared
        setAttachmentDrafts(target, files + voiceDraft(key, prepared))
        retryDraft(key)
    }

    /** The composer chip for a staged recording. */
    private fun voiceDraft(key: String, prepared: PreparedAttachment) = DraftAttachmentUi(
        key, VoiceMessages.LABEL, "audio", sourceSize = prepared.file.length(), storedSize = prepared.file.length(),
        localUrl = Uri.fromFile(prepared.file).toString(), compressing = false,
        voice = true, durationMs = prepared.durationMs, waveform = prepared.waveform,
    )

    /**
     * The profile card's staged recording: a voice chip among the card's files, uploaded to that
     * person's DM at once like the card's other files and sent with the text by Send.
     */
    internal fun stageProfileVoice(person: String, id: String?, username: String, recording: File, durationMs: Long, waveform: String?) {
        val token = accountToken
        val draft = profileDrafts[person]
        if (token == null || !mutable.value.uploadsEnabled || !draft.editable || draft.files.any { it.voice } ||
            durationMs !in 1..VoiceMessages.MAX_DURATION_MS) {
            recording.delete(); return
        }
        val key = UUID.randomUUID().toString()
        val prepared = adoptRecording(key, recording, durationMs, waveform)
            ?: return profileDrafts.error(person, "Couldn’t save the voice message.")
        if (profileDrafts.add(person, listOf(voiceDraft(key, prepared))).isEmpty()) { discardDraftFiles(key); return }
        profileDrafts.ready(person, key, prepared)
        profileRecipients[person] = id to username
        val request = accountGeneration
        uploadJobs[key] = viewModelScope.launch {
            try {
                uploadProfileFiles(person, id, username, token, setOf(key))
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                if (request != accountGeneration) return@launch
                val message = (error as? ApiException)?.code?.let(::directMessageError)
                    ?: if (error is IllegalStateException) friendlyError(error) else AttachmentPolicy.uploadErrorMessage(error)
                updateDraft(key, person) { it.copy(error = message, compressing = false) }
            } finally {
                if (uploadJobs[key] === coroutineContext[Job]) uploadJobs.remove(key)
            }
        }
    }

    private fun voiceError(target: AttachmentDraftTarget, message: String) {
        mutable.value = mutable.value.copy(attachmentErrors = mutable.value.attachmentErrors + (target to message))
    }

    /** Edit restores a rejected message's files to the composer; Dismiss drops them. */
    fun discardPending(restoreFiles: Boolean = false, restoreReply: Boolean = restoreFiles): String? {
        val pending = mutable.value.pendingMessage ?: return null
        if (!pending.rejected) return null
        val channel = mutable.value.selectedChannel?.id ?: return null
        val target = AttachmentDraftTarget(channel, pending.threadRootId)
        val drafts = mutable.value.attachmentDrafts[target].orEmpty()
        pendingSends.clear()
        val candidates = if (restoreFiles) pendingDrafts + drafts else drafts
        val kept = candidates.take(AttachmentPolicy.MAX_ATTACHMENTS)
        ((pendingDrafts + drafts).filter { it !in kept } + parkedDrafts.releaseAll { it == target }).forEach { abandonDraft(it) }
        pendingDrafts = emptyList()
        pendingNeedsUpload = false
        val targets = if (restoreReply && pending.replyTo != null) mutable.value.replyTargets + ((pending.threadRootId ?: "channel") to pending.replyTo) else mutable.value.replyTargets
        setAttachmentDrafts(target, kept)
        mutable.value = mutable.value.copy(pendingMessage = null, replyTargets = targets)
        sendNextQueued()
        return pending.text
    }

    // --- Attachments ---------------------------------------------------------------------------

    private fun checkUploads(request: Long): Job? {
        val token = accountToken ?: return null
        return viewModelScope.launch {
            val usage = try { api.assetUsage(token) } catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) { null }
            if (request != accountGeneration) return@launch
            usage?.let { compression = it.compression }
            mutable.value = mutable.value.copy(uploadsEnabled = usage != null, uploadsChecked = true)
        }
    }

    /** `GET /api/klipy`: any failure (404 while GIFs are off) keeps the GIF button hidden. */
    private fun checkKlipy(request: Long): Job? {
        val token = accountToken ?: return null
        return viewModelScope.launch {
            val config = try { api.klipyConfig(token) } catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) { null }
            if (request == accountGeneration) mutable.value = mutable.value.copy(klipy = config)
        }
    }

    /** Warms recent attachment previews and embed images into Coil before the loading screen clears. */
    private suspend fun preloadLandingMedia(messages: List<ChatMessage>) {
        val recent = messages.takeLast(12)
        if (recent.isEmpty()) return
        val app = getApplication<Application>()
        val loader = AttachmentImages.loader(app)
        val framePx = (360 * app.resources.displayMetrics.density).toInt()
        val requests = LinkedHashMap<String, coil3.request.ImageRequest>()
        fun addEmbed(url: String?, maxPx: Int = framePx) {
            if (url.isNullOrBlank() || !isWebLink(url) || requests.size >= 16) return
            val key = "embed:$url"
            requests.putIfAbsent(
                key,
                AttachmentImages.request(app, url, key)
                    .newBuilder()
                    .size(maxPx, maxPx)
                    .scale(coil3.size.Scale.FIT)
                    .precision(coil3.size.Precision.INEXACT)
                    .build(),
            )
        }
        for (message in recent) {
            if (message.deletedAt != null) continue
            for (attachment in message.content.attachments) {
                if (requests.size >= 16) break
                if (attachment.unavailable || attachment.spoiler || attachment.state == AttachmentState.FAILED) continue
                // The timeline's own request (`AttachmentImage`, key `<id>:display`): a still image's
                // preview or original, or a video's poster. GIFs load with their own decoder and key.
                val url = when {
                    attachment.kind == "image" && attachment.contentType != "image/gif" -> attachment.previewUrl ?: attachment.url
                    attachment.kind == "video" -> attachment.previewUrl
                    else -> null
                } ?: continue
                val key = "${attachment.id}:display"
                // Decoded no larger than the biggest frame it shows in (360 dp), not at full resolution.
                requests.putIfAbsent(
                    key,
                    AttachmentImages.request(app, url, key).newBuilder().size(framePx, framePx).scale(coil3.size.Scale.FILL).build(),
                )
            }
            for (embed in message.content.embeds) {
                for (block in embed.blocks) {
                    when (block) {
                        is EmbedBlock.Author -> addEmbed(block.icon, (48 * app.resources.displayMetrics.density).toInt().coerceAtLeast(48))
                        is EmbedBlock.Images -> block.items.forEach { addEmbed(it.url) }
                        is EmbedBlock.Video -> addEmbed(block.poster)
                        is EmbedBlock.Player -> addEmbed(block.poster)
                        is EmbedBlock.Title, is EmbedBlock.Text, is EmbedBlock.Footer -> Unit
                    }
                }
            }
        }
        if (requests.isEmpty()) return
        withTimeoutOrNull(1_500L) {
            coroutineScope {
                requests.values.map { req ->
                    launch(Dispatchers.IO) { runCatching { loader.execute(req) } }
                }.joinAll()
            }
        }
    }

    /** One picker page straight from KLIPY: trending for a blank [query], otherwise search. */
    internal suspend fun klipyPage(kind: KlipyKind, query: String, page: Int, ads: KlipyAdRequest?): KlipyPage {
        val config = mutable.value.klipy ?: throw IOException("GIFs are unavailable.")
        return klipy.page(config, kind, query, page, java.util.Locale.getDefault().country, ads, klipyUserAgent())
    }

    /**
     * Sends a picked GIF at once as its own message to the open conversation, or to [threadRootId]
     * with [broadcast] as the thread composer would, quoting that composer's reply target. The
     * composer's text and files stay. KLIPY's share trigger follows the confirmed send.
     */
    fun sendGif(gif: KlipyGif, kind: KlipyKind, query: String, threadRootId: String? = null, broadcast: Boolean = false): Boolean {
        val state = mutable.value
        val config = state.klipy ?: return false
        if (uploadSend?.isActive == true || state.pendingMessage != null || !state.canParticipate) return false
        val channel = state.selectedChannel?.takeIf { it.joined } ?: return false
        val author = chatAuthor ?: return false
        if (pendingSends.retrying(channel.id, author) != null) return false
        if (threadRootId != null && state.thread?.rootId != threadRootId) return false
        val shared = { viewModelScope.launch { klipy.share(config, kind, gif.slug, query, klipyUserAgent()) }; Unit }
        return sendReady("", shared, threadRootId, broadcast, gif = gif)
    }

    /**
     * Picked files: prepare, upload and hold as composer drafts. The jobs let keyboard
     * input retain its temporary URI grants until asynchronous file access has finished.
     */
    fun addAttachments(uris: List<Uri>, target: AttachmentDraftTarget, epoch: Long = accountGeneration): List<Job> {
        if (epoch != accountGeneration) return emptyList()
        return addAttachments(uris, null, target)
    }

    private val profileRecipients = boundedMap<String, Pair<String?, String>>(256)

    internal fun addProfileAttachments(person: String, id: String?, username: String, uris: List<Uri>): List<Job> {
        profileRecipients[person] = id to username
        return addAttachments(uris, person)
    }

    /** Clipboard providers grant URI access; copy the bytes locally just like picked files. */
    internal fun pasteProfileAttachments(person: String, id: String?, username: String) {
        val clipboard = getApplication<Application>().getSystemService(ClipboardManager::class.java)
        val clip = clipboard.primaryClip
        val uris = (0 until (clip?.itemCount ?: 0)).mapNotNull { clip?.getItemAt(it)?.uri }
            .filter { it.scheme == "content" }.distinct()
        if (uris.isEmpty()) profileDrafts.error(person, "No files on the clipboard. Copy a file or use Attach files.")
        else addProfileAttachments(person, id, username, uris)
    }

    private fun addAttachments(uris: List<Uri>, person: String?, target: AttachmentDraftTarget? = null): List<Job> {
        val current = mutable.value
        if ((person == null && target == null) || accountToken == null) return emptyList()
        if (person == null && current.selectedChannel?.id == target?.channelId && !current.canParticipate) return emptyList()
        if (!current.uploadsEnabled || uris.isEmpty()) return emptyList()
        if (person != null && !profileDrafts[person].editable) return emptyList()
        val files = if (person == null) current.attachmentDrafts[target].orEmpty() else profileDrafts[person].files
        val room = AttachmentPolicy.MAX_ATTACHMENTS - files.size
        if (room <= 0) {
            if (person == null) setAttachmentDrafts(requireNotNull(target), files, "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files.")
            else profileDrafts.error(person, "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files.")
            return emptyList()
        }
        val error = if (uris.size > room) "Only $room more file${if (room == 1) "" else "s"} can be attached." else null
        val settings = compression
        val request = accountGeneration
        val jobs = mutableListOf<Job>()
        uris.take(room).forEach { uri ->
            // The same file removed here moments ago comes back as it was, upload and all.
            val restored = if (person == null) parkedDrafts.restore(requireNotNull(target), uri.toString()) else profileDrafts.restore(person, uri.toString())
            if (restored != null) {
                parkTimers.remove(restored.key)?.cancel()
                if (person == null) setAttachmentDrafts(requireNotNull(target), mutable.value.attachmentDrafts[target].orEmpty() + restored, error)
                // Only resumes an upload that stopped without failing; a running or finished one is left as it is.
                if (restored.attachment == null && restored.error == null && uploadJobs[restored.key]?.isActive != true) {
                    if (person == null) retryDraft(restored.key) else prepareProfileDraft(person, restored.key, settings, request)
                }
                uploadJobs[restored.key]?.let(jobs::add)
                return@forEach
            }
            val key = UUID.randomUUID().toString()
            val directory = File(uploadSession, key)
            draftDirectories[key] = directory
            val draft = DraftAttachmentUi(key, "File", "file", pickedUri = uri.toString())
            if (person == null) {
                setAttachmentDrafts(requireNotNull(target), mutable.value.attachmentDrafts[target].orEmpty() + draft, error)
                retryDraft(key)
                uploadJobs[key]?.let(jobs::add)
                return@forEach
            }
            // Resolve a destination and upload without touching navigation or the chat composer.
            profileDrafts.add(person, listOf(draft))
            prepareProfileDraft(person, key, settings, request)
            uploadJobs[key]?.let(jobs::add)
        }
        if (person != null && uris.size > room) profileDrafts.error(person, "Only $room more file${if (room == 1) "" else "s"} can be attached.")
        return jobs
    }

    /** Copies a profile file (once), prepares its edit, and eagerly uploads it. */
    private fun prepareProfileDraft(person: String, key: String, settings: CompressionSettings = compression, request: Long = accountGeneration) {
        val directory = draftDirectories[key] ?: return
        val uri = profileDrafts[person].files.find { it.key == key }?.pickedUri?.let(Uri::parse) ?: return
        uploadJobs[key] = viewModelScope.launch {
            try {
                if (profileDrafts[person].files.find { it.key == key }?.localUrl == null) {
                    val picked = pickedDrafts[key] ?: preparer.copy(uri, directory).also { copy -> recordPicked(key, person, uri, copy) }
                    val edit = profileDrafts[person].files.find { it.key == key }?.edit
                    val prepared = preparer.prepare(picked, settings, draftOutput(key, directory), progressReporter(key, person), edit)
                    if (request != accountGeneration) return@launch
                    profileDrafts.ready(person, key, prepared)
                    updateDraft(key, person) {
                        it.copy(
                            name = prepared.name, kind = prepared.kind, storedSize = prepared.file.length(), compressing = false, progress = 0f,
                            thumbnail = (prepared.preview ?: prepared.file.takeIf { prepared.kind == "image" })?.let { file -> Uri.fromFile(file).toString() } ?: it.thumbnail,
                            localUrl = Uri.fromFile(prepared.file).toString(),
                        )
                    }
                }
                val (id, username) = profileRecipients[person] ?: return@launch
                val token = accountToken ?: return@launch
                uploadProfileFiles(person, id, username, token, setOf(key))
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                val message = (error as? ApiException)?.code?.let(::directMessageError)
                    ?: if (error is IllegalStateException) friendlyError(error) else AttachmentPolicy.uploadErrorMessage(error)
                updateDraft(key, person) { it.copy(error = message, compressing = false) }
            } finally {
                // An edit may already have replaced this job with the next one.
                if (uploadJobs[key] === coroutineContext[Job]) uploadJobs.remove(key)
            }
        }
    }

    /** Records the local copy of [key]'s picked file: its name, kind, original and whether the editor can open it. */
    private suspend fun recordPicked(key: String, person: String?, uri: Uri, picked: PickedFile) {
        pickedDrafts[key] = picked
        val editKind = preparer.editableKind(picked)
        val image = picked.contentType.startsWith("image/")
        updateDraft(key, person) {
            it.copy(
                name = picked.name, kind = AttachmentPolicy.kind(picked.contentType), sourceSize = picked.source.length(),
                original = Uri.fromFile(picked.source).toString(), editKind = editKind,
                // An edited file keeps the editor's render until its own preview is ready.
                thumbnail = if (it.edit != null) it.thumbnail else if (image) Uri.fromFile(picked.source).toString() else null,
                pickedImage = if (image) uri.toString() else null,
            )
        }
    }

    /** Where [key] prepares its files: the draft folder, or the fresh folder of its latest edit. */
    private fun draftOutput(key: String, directory: File): File = (draftOutputs[key] ?: directory).apply { mkdirs() }

    private fun renewDraftUploads(channelId: String) {
        // Renew anything that failed or expired while the conversation was closed.
        // A synced tile's failure is its download for editing, retried only from its tile.
        val files = mutable.value.attachmentDrafts.filterKeys { it.channelId == channelId }.values.flatten().filter { !it.synced }
        files.filter { it.error != null || uploadStale(it) }.forEach { retryDraft(it.key) }
    }

    private fun setAttachmentDrafts(target: AttachmentDraftTarget, files: List<DraftAttachmentUi>, error: String? = null) {
        mutable.value = mutable.value.copy(
            attachmentDrafts = if (files.isEmpty()) mutable.value.attachmentDrafts - target else mutable.value.attachmentDrafts + (target to files),
            attachmentErrors = if (error == null) mutable.value.attachmentErrors - target else mutable.value.attachmentErrors + (target to error),
        )
        syncDraftFiles(target)
    }

    /** Gives up a conversation's regular and thread files when it can no longer be used. */
    private fun dropChannelDrafts(channelId: String) {
        (mutable.value.attachmentDrafts.filterKeys { it.channelId == channelId }.values.flatten() +
            parkedDrafts.releaseAll { it.channelId == channelId }).forEach { abandonDraft(it) }
        mutable.value = mutable.value.copy(
            attachmentDrafts = mutable.value.attachmentDrafts.filterKeys { it.channelId != channelId },
            attachmentErrors = mutable.value.attachmentErrors.filterKeys { it.channelId != channelId },
        )
    }

    /** Open, sending, stashed and parked drafts: an upload continues while its file is in any of them. */
    private fun knownDrafts() = mutable.value.attachmentDrafts.values.flatten() + pendingDrafts + queuedSends.flatMap { it.drafts } + parkedDrafts.drafts()

    /** Uploads at least 23 hours old go up again silently; a synced tile has no local original to upload (its draft keeps it alive). */
    private fun uploadStale(draft: DraftAttachmentUi) = !draft.synced && draft.uploadedAt?.let { System.currentTimeMillis() - it >= 23 * 60 * 60 * 1000L } == true

    fun retryDraft(key: String) {
        val target = mutable.value.attachmentDrafts.entries.find { it.value.any { draft -> draft.key == key } }?.key ?: return
        val token = accountToken ?: return
        if (uploadJobs[key]?.isActive == true) return
        if (mutable.value.attachmentDrafts.getValue(target).find { it.key == key }?.synced == true) return downloadDraft(key)
        uploadJobs[key] = viewModelScope.launch {
            try { uploadDraft(key, token, target.channelId) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (error: Throwable) {
                // Edits that cannot be applied say so; nothing unedited is uploaded instead.
                val message = (error as? UploadException)?.message?.takeIf { it == AttachmentEdits.FAILED } ?: "Failed to upload."
                updateDraft(key) { it.copy(error = message, compressing = false) }
            }
            // An edit may already have replaced this job with the next one.
            finally { if (uploadJobs[key] === coroutineContext[Job]) uploadJobs.remove(key) }
        }
    }

    /**
     * Edit on a synced tile: downloads its file (signed URL, no credentials) into the tile's folder in the app cache,
     * where the editor opens it like a picked original; the edit then uploads as a new file in that tile. A failed
     * download shows the tile's failure state, and Retry downloads again. The tile still sends by its ID meanwhile.
     */
    internal fun downloadDraft(key: String) {
        val draft = mutable.value.attachmentDrafts.values.flatten().find { it.key == key } ?: return
        val file = draft.attachment ?: return
        if (!draft.synced || draft.original != null || uploadJobs[key]?.isActive == true) return
        val request = accountGeneration
        updateDraft(key) { it.copy(error = null) }
        uploadJobs[key] = viewModelScope.launch {
            try {
                val directory = draftDirectories.getOrPut(key) { File(uploadSession, key) }
                val source = File(directory, "source")
                api.download(requireNotNull(file.url) { "No file URL." }, source, file.size.takeIf { it > 0 } ?: Long.MAX_VALUE)
                val picked = PickedFile(source, file.name, file.contentType)
                val editKind = preparer.editableKind(picked)
                if (request != accountGeneration || knownDrafts().none { it.key == key }) throw CancellationException()
                pickedDrafts[key] = picked
                updateDraft(key) { it.copy(original = Uri.fromFile(source).toString(), editKind = editKind, error = null) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Throwable) {
                if (request == accountGeneration) updateDraft(key) { it.copy(error = "Failed to download.") }
            } finally {
                if (uploadJobs[key] === coroutineContext[Job]) uploadJobs.remove(key)
            }
        }
    }

    private suspend fun uploadDraft(key: String, token: String, channel: String): ChatAttachment {
        val draft = knownDrafts().find { it.key == key } ?: throw CancellationException()
        if (draft.attachment != null && !uploadStale(draft)) return draft.attachment
        updateDraft(key) { it.copy(attachment = null, error = null, progress = 0f) }
        draft.attachment?.let { api.cancelAsset(token, it.id) }
        val prepared = preparedDrafts[key] ?: run {
            // Copied once from the picked file, or downloaded to edit a synced tile (which has no picked URI).
            val copied = pickedDrafts[key]
            val uri = if (copied == null) Uri.parse(draft.pickedUri ?: throw UploadException("Failed to upload.")) else null
            val directory = draftDirectories[key] ?: throw CancellationException()
            val picked = copied ?: requireNotNull(uri).let { source ->
                preparer.copy(source, directory).also { copy ->
                    if (knownDrafts().none { it.key == key }) throw CancellationException()
                    recordPicked(key, null, source, copy)
                }
            }
            val edit = knownDrafts().find { it.key == key }?.edit
            preparer.prepare(picked, compression, draftOutput(key, directory), progressReporter(key), edit).also {
                if (knownDrafts().none { it.key == key }) throw CancellationException()
                preparedDrafts[key] = it
            }
        }
        updateDraft(key) { it.copy(name = if (it.voice) it.name else prepared.name, kind = prepared.kind, storedSize = prepared.file.length(),
            compressing = false, progress = 0f, localUrl = Uri.fromFile(prepared.file).toString(),
            thumbnail = (prepared.preview ?: prepared.file.takeIf { prepared.kind == "image" })?.let { file -> Uri.fromFile(file).toString() } ?: it.thumbnail) }
        val attachment = uploader.upload(token, channel, prepared, progressReporter(key))
        if (knownDrafts().none { it.key == key }) {
            api.cancelAsset(token, attachment.id)
            throw CancellationException()
        }
        updateDraft(key) { it.copy(attachment = attachment, progress = 1f, uploadedAt = System.currentTimeMillis(), error = null) }
        return attachment
    }

    /**
     * Saves [edit] for a composer file (null returns it to the original): its preparation, upload
     * and reservation stop, and the original is prepared again with the edit and uploaded
     * (docs/media.md "Editing attachments before sending"). [preview], the editor's render of the
     * edit, is the thumbnail until the edited file is ready. No change just closes the editor.
     */
    fun editDraft(key: String, edit: AttachmentEdit?, preview: Bitmap? = null) {
        val draft = mutable.value.attachmentDrafts.values.flatten().find { it.key == key }
        if (draft == null || draft.editKind == null || AttachmentEdits.same(draft.edit, edit)) { preview?.recycle(); return }
        // A synced tile edits its downloaded copy (see [downloadDraft]); its file stays with the device that picked it.
        if (draft.synced && draft.original == null) { preview?.recycle(); return }
        val next = edit?.takeIf { AttachmentEdits.isEdited(it) }
        val token = accountToken
        val id = draft.attachment?.id?.takeUnless { draft.synced }
        if (token != null && id != null) viewModelScope.launch(NonCancellable) { api.cancelAsset(token, id) }
        restartDraft(key, null, preview)
        // The edit uploads as this device's own new file in the same tile.
        updateDraft(key) {
            it.copy(
                edit = next, attachment = null, uploadedAt = null, localUrl = null, storedSize = null, compressing = true, progress = 0f, error = null,
                thumbnail = if (next == null && it.kind == "image") it.original else null, synced = false,
            )
        }
        retryDraft(key)
    }

    /** [editDraft] for a profile card's file, prepared and uploaded again immediately. */
    internal fun editProfileAttachment(person: String, key: String, edit: AttachmentEdit?, preview: Bitmap? = null) {
        val draft = profileDrafts[person].files.find { it.key == key }
        if (!profileDrafts[person].editable || draft == null || draft.editKind == null || AttachmentEdits.same(draft.edit, edit)) { preview?.recycle(); return }
        val next = edit?.takeIf { AttachmentEdits.isEdited(it) }
        val token = accountToken
        val id = draft.attachment?.id
        if (token != null && id != null) viewModelScope.launch(NonCancellable) { api.cancelAsset(token, id) }
        profileDrafts.unprepare(key)
        restartDraft(key, person, preview)
        updateDraft(key, person) {
            it.copy(
                edit = next, attachment = null, localUrl = null, storedSize = null, compressing = true, progress = 0f, error = null,
                thumbnail = if (next == null && it.kind == "image") it.original else null,
            )
        }
        prepareProfileDraft(person, key)
    }

    /** A profile file that could not be prepared (for instance its edit) tries again. */
    internal fun retryProfileAttachment(person: String, key: String) {
        if (profileDrafts[person].files.none { it.key == key }) return
        if (!profileDrafts[person].editable || uploadJobs[key]?.isActive == true) return
        updateDraft(key, person) { it.copy(error = null, compressing = it.localUrl == null, progress = 0f) }
        prepareProfileDraft(person, key)
    }

    /**
     * Stops [key]'s preparation or upload and points its next preparation at a fresh folder,
     * where [preview] is written and shown until that preparation finishes.
     */
    private fun restartDraft(key: String, person: String?, preview: Bitmap?) {
        val job = uploadJobs.remove(key)
        job?.cancel()
        preparedDrafts.remove(key)
        val directory = draftDirectories[key] ?: run { preview?.recycle(); return }
        val previous = draftOutputs[key]
        val output = File(directory, "edit-${UUID.randomUUID()}")
        draftOutputs[key] = output
        // Files prepared before this edit are unused now (the original `source` stays); the
        // cancelled preparation may still be writing them.
        viewModelScope.launch(Dispatchers.IO) {
            job?.join()
            if (previous != null) previous.deleteRecursively()
            else directory.listFiles { file -> file.isFile && file.name != "source" }?.forEach { it.delete() }
        }
        if (preview == null) return
        viewModelScope.launch {
            val written = withContext(Dispatchers.IO) {
                try { File(output.apply { mkdirs() }, "edited.webp").takeIf { EditPainter.writePreview(preview, it) } } finally { preview.recycle() }
            }
            if (written != null && draftOutputs[key] == output) updateDraft(key, person) {
                if (it.localUrl == null && it.edit != null) it.copy(thumbnail = Uri.fromFile(written).toString()) else it
            }
        }
    }

    fun toggleDraftSpoiler(key: String) {
        updateDraft(key) { it.copy(spoiler = !it.spoiler) }
    }

    internal fun toggleProfileAttachmentSpoiler(person: String, key: String) {
        profileDrafts.updateFile(person, key) { it.copy(spoiler = !it.spoiler) }
    }

    fun removeDraft(key: String) {
        val entry = mutable.value.attachmentDrafts.entries.find { it.value.any { draft -> draft.key == key } } ?: return
        entry.value.find { it.key == key }?.let { releaseDraft(entry.key, it) }
        setAttachmentDrafts(entry.key, entry.value.filter { it.key != key })
    }

    /** What Remove does with a file leaving [target]'s composer: parked for a moment, else released. */
    private fun releaseDraft(target: AttachmentDraftTarget, draft: DraftAttachmentUi) {
        if (!draft.synced && parkedDrafts.park(target, draft)) releaseLater(draft.key, parkedDrafts::release) else abandonDraft(draft)
    }

    /** Releases parked [key] (taken out by [take]) once [REMOVAL_GRACE_MS] passes without the same file being added back. */
    private fun releaseLater(key: String, take: (String) -> DraftAttachmentUi?) {
        parkTimers.remove(key)?.cancel()
        parkTimers[key] = viewModelScope.launch {
            delay(REMOVAL_GRACE_MS)
            parkTimers.remove(key)
            take(key)?.let { abandonDraft(it) }
        }
    }

    private fun abandonDraft(draft: DraftAttachmentUi) {
        val token = accountToken
        // Another device picked a synced file: only its tile (and any copy downloaded to edit) goes from here.
        val id = draft.attachment?.id?.takeUnless { draft.synced }
        if (token != null && id != null) viewModelScope.launch(NonCancellable) { api.cancelAsset(token, id) }
        discardDraftFiles(draft.key)
    }

    internal fun removeProfileAttachment(person: String, key: String) {
        val draft = profileDrafts[person].files.find { it.key == key } ?: return
        if (profileDrafts.park(person, key)) releaseLater(key, profileDrafts::release)
        else if (profileDrafts.remove(person, key)) abandonDraft(draft)
    }

    /** Stops an unfinished upload and deletes its working copies; the API expires reservations never sent. */
    private fun discardDraftFiles(key: String) {
        parkTimers.remove(key)?.cancel()
        uploadJobs.remove(key)?.cancel()
        preparedDrafts.remove(key)
        pickedDrafts.remove(key)
        draftOutputs.remove(key)
        draftDirectories.remove(key)?.let { directory -> viewModelScope.launch(Dispatchers.IO) { directory.deleteRecursively() } }
    }

    private fun updateDraft(key: String, person: String? = null, change: (DraftAttachmentUi) -> DraftAttachmentUi) {
        if (person != null) { profileDrafts.updateFile(person, key, change); return }
        parkedDrafts.update(key, change)
        mutable.value = mutable.value.copy(attachmentDrafts = mutable.value.attachmentDrafts.mapValues { (_, files) ->
            files.map { if (it.key == key) change(it) else it }
        })
        pendingDrafts = pendingDrafts.map { if (it.key == key) change(it) else it }
        // A finished upload or a spoiler mark changes what the draft saves.
        mutable.value.attachmentDrafts.filterValues { files -> files.any { it.key == key } }.keys.forEach(::syncDraftFiles)
    }

    /** Compression/upload progress arrives off the main thread; post at most every 1%. */
    private fun progressReporter(key: String, person: String? = null): (Float) -> Unit {
        var last = -1f
        return { fraction ->
            if (fraction - last >= 0.01f || fraction >= 1f) {
                last = fraction
                viewModelScope.launch(Dispatchers.Main) { updateDraft(key, person) { if (it.attachment == null) it.copy(progress = fraction) else it } }
            }
        }
    }

    /** A 403/404 (or expired) media load asks for new signatures once per file. */
    fun reportAttachmentFailure(attachment: ChatAttachment, status: Int?) {
        if (urlRefresh.afterLoadFailure(attachment, status)) requestAttachmentUrls(listOf(attachment.id))
    }

    private fun refreshExpiringUrls() {
        val current = mutable.value
        val attachments = current.messages.flatMap { it.content.attachments }.map { it.withFreshUrls(current.freshAttachmentUrls[it.id]) }
        requestAttachmentUrls(urlRefresh.expiring(attachments))
    }

    private fun requestAttachmentUrls(ids: List<String>) {
        val valid = ids.filter { runCatching { it.assetPathId() }.isSuccess }
        if (valid.isEmpty() || accountToken == null) return
        urlQueue += valid
        if (urlBatch?.isActive == true) return
        val request = generation
        urlBatch = viewModelScope.launch {
            delay(250)
            while (urlQueue.isNotEmpty() && request == generation) {
                val batch = urlQueue.take(100)
                urlQueue.removeAll(batch.toSet())
                val token = accountToken ?: break
                val urls = try { api.attachmentUrls(token, batch) } catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) { continue }
                if (request != generation) break
                if (urls.isNotEmpty()) mutable.value = mutable.value.copy(freshAttachmentUrls = mutable.value.freshAttachmentUrls + urls)
            }
        }
    }

    private suspend fun retryUnknownSend(block: suspend () -> ChatMessage): ChatMessage = try { block() } catch (error: IOException) {
        if (error is ApiException) throw error
        delay(250)
        block()
    }

    private suspend fun createChatSession(requestAccountGeneration: Long): String? {
        if (requestAccountGeneration != accountGeneration) return null
        if (chatToken != null) return chatToken
        inFlightChatSession?.takeIf { it.first == requestAccountGeneration && it.second.isActive }?.let {
            return it.second.await()
        }
        val request = viewModelScope.async {
            try {
                val name = mutable.value.account?.displayName ?: "Guest"
                val session = api.chatSession(accountToken, name)
                if (requestAccountGeneration != accountGeneration) return@async null
                val account = mutable.value.account
                if (account != null) require(session.author.id == account.id && !session.author.isGuest) { "Couldn’t connect to chat. Try again." }
                chatToken = session.token
                chatAuthor = session.author
                mutable.value = mutable.value.copy(sessionError = null, chatAuthorId = session.author.id)
                session.token
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Throwable) {
                if (requestAccountGeneration == accountGeneration) mutable.value = mutable.value.copy(sessionError = message(error))
                null
            }
        }
        inFlightChatSession = requestAccountGeneration to request
        return try {
            request.await()
        } finally {
            if (inFlightChatSession?.second === request) inFlightChatSession = null
        }
    }

    /** Web's Reconnect. */
    fun retrySession() { viewModelScope.launch { createChatSession(accountGeneration) } }

    /**
     * The card [url] will get once sent, for the composer (web's `fetchPreview`). Null when signed
     * out, when it has none, and on any error (401, 503, offline): the composer then shows nothing.
     */
    suspend fun linkPreview(url: String): ChatEmbed? {
        val token = accountToken ?: return null
        return try { api.embedPreview(token, url) } catch (cancelled: CancellationException) { throw cancelled } catch (_: Throwable) { null }
    }

    private fun openGateway(channel: String, cursor: String, request: Long, participating: Boolean = true) {
        durableReplayCursor = cursor
        gatewayTarget = channel to participating
        gatewayPaused = null
        markConversationRead(channel, cursor)
        if (!foreground) {
            gatewayPaused = channel to participating
            return
        }
        val presenceSpace = mutable.value.selectedSpace?.takeIf { participating && !it.space.demo }?.space?.id
        val nextKey = Triple(accountToken, presenceSpace, participating)
        val existing = gateway
        if (existing != null && gatewayKey == nextKey) {
            gatewayChannelRequest = request
            gatewayChannel = channel
            existing.switchChannel(channel, cursor)
            return
        }
        gateway?.close(); gateway = null
        gatewayKey = nextKey
        gatewayChannelRequest = request
        gatewayChannel = channel
        val cachedPresence = presenceSpace?.let { presenceSnapshots[it] }
        mutablePresence.value = cachedPresence.orEmpty()
        mutable.value = mutable.value.copy(presenceLoading = presenceSpace != null && cachedPresence == null, presenceLive = false)
        presenceTimeout?.cancel()
        presenceTimeout = viewModelScope.launch {
            delay(10_000)
            if (generation != gatewayChannelRequest) return@launch
            mutable.value = mutable.value.copy(presenceLoading = false)
            // No first snapshot yet: subscribe again with backoff rather than stay blank.
            // A snapshot cancels this job; an ended feed reconnects the stream.
            if (presenceSpace == null) return@launch
            var retries = 0
            while (generation == gatewayChannelRequest) {
                watchVisiblePresence(force = true)
                retries++
                delay(minOf(5_000L shl minOf(retries, 4), 60_000L))
            }
        }
        val connection = GatewayClient(
            baseUrl = api.baseUrl, token = accountToken, channelId = channel, initialCursor = cursor,
            // Profile and space changes come from the account-wide [profileFeed], not per conversation.
            onMessage = { value -> viewModelScope.launch {
                if (generation == gatewayChannelRequest) {
                    durableReplayCursor = value.seq
                    addMessage(value)
                }
            } },
            onReaction = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveReaction(value) } },
            onAttachments = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveAttachments(value) } },
            onAttachmentProgress = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveAttachmentProgress(value) } },
            onEmbeds = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveEmbeds(value) } },
            onPin = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receivePin(value) } },
            onForward = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveForward(value) } },
            onEdit = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveEdit(value) } },
            onCall = { value -> viewModelScope.launch { if (generation == gatewayChannelRequest) receiveCall(value) } },
            onTyping = { author, active, revision -> viewModelScope.launch { if (participating && generation == gatewayChannelRequest) receiveTyping(author, active, revision) } },
            onPresence = { snapshot -> viewModelScope.launch {
                if (participating && generation == gatewayChannelRequest) {
                    val statuses = snapshot.members.associate { it.userId to it.shown }
                    if (presenceSpace != null) presenceSnapshots[presenceSpace] = statuses
                    presenceTimeout?.cancel()
                    mutablePresence.value = statuses
                    if (mutable.value.presenceLoading || !mutable.value.presenceLive) {
                        mutable.value = mutable.value.copy(presenceLoading = false, presenceLive = true)
                    }
                }
            } },
            onExtraPresence = { snapshot -> viewModelScope.launch {
                if (!participating || generation != gatewayChannelRequest) return@launch
                val pages = mutable.value.selectedSpace?.let { currentMemberPages(it, mutable.value.memberPages) }
                if (pages == null || pages.spaceId != presenceSpace) return@launch
                mutable.value = mutable.value.copy(memberPages = pages.copy(statuses = pages.statuses + snapshot.members.associate { it.userId to it.shown }))
            } },
            onMedia = { channelId, people, sessionStartedAt -> viewModelScope.launch {
                if (participating && generation == gatewayChannelRequest && (channelId.isEmpty() && mutable.value.selectedSpace?.space?.demo == true ||
                    (mutable.value.selectedSpace?.channels?.any { it.id == channelId } == true || visitedVoiceChannel() == channelId ||
                        mutable.value.callableDirect?.id == channelId) &&
                    channelId !in mutable.value.deniedVoiceChannels)) {
                    mutable.value = mutable.value.copy(
                        voiceRosters = mutable.value.voiceRosters + (channelId to people),
                        voiceSessionStartedAt = if (sessionStartedAt == null) mutable.value.voiceSessionStartedAt - channelId
                            else mutable.value.voiceSessionStartedAt + (channelId to sessionStartedAt),
                    )
                }
            } },
            onMediaDenied = { channelId -> viewModelScope.launch {
                if (generation == gatewayChannelRequest) {
                    VoiceCallService.stopIfChannel(getApplication(), channelId)
                    mutable.value = mutable.value.copy(
                        voiceRosters = mutable.value.voiceRosters - channelId,
                        voiceSessionStartedAt = mutable.value.voiceSessionStartedAt - channelId,
                        deniedVoiceChannels = mutable.value.deniedVoiceChannels + channelId,
                    )
                }
            } },
            onMediaDisconnected = { viewModelScope.launch {
                if (generation == gatewayChannelRequest && gatewayPaused == null) {
                    mutable.value = mutable.value.copy(voiceRosters = emptyMap(), voiceSessionStartedAt = emptyMap())
                }
            } },
            onAccessDenied = { viewModelScope.launch { if (generation == gatewayChannelRequest) revokeChannel() } },
            onResync = { viewModelScope.launch { if (generation == gatewayChannelRequest) resyncChannel(gatewayChannel) } },
        )
        gateway = connection
        gatewayStatus?.cancel()
        gatewayStatus = viewModelScope.launch {
            var wasLive = false
            connection.status.collect { status ->
                if (generation != gatewayChannelRequest) return@collect
                mutable.value = mutable.value.copy(gateway = status,
                    presenceLive = mutable.value.presenceLive && status == GatewayStatus.LIVE,
                    presenceLoading = mutable.value.presenceLoading && status != GatewayStatus.ERROR)
                if (status == GatewayStatus.LIVE && !wasLive) retryUnconfirmedSend()
                wasLive = status == GatewayStatus.LIVE
            }
        }
        connection.start()
        if (participating) watchVisiblePresence()
        val detail = mutable.value.selectedSpace
        if (participating && (detail != null || mutable.value.visit != null || mutable.value.callableDirect != null)) connection.watchMedia(mediaChannels(detail), mediaDemo(detail))
    }

    /**
     * The connection is back: a send that failed with an unknown outcome (a network drop) or a failed upload goes
     * again, with the same client message ID, so the server keeps at most one copy. Rejected sends wait for Edit.
     */
    private fun retryUnconfirmedSend() {
        val pending = mutable.value.pendingMessage?.takeIf { it.error != null && !it.rejected } ?: return
        val channel = mutable.value.selectedChannel ?: return
        val author = chatAuthor ?: return
        if (pendingSends.retrying(channel.id, author) == null || uploadSend?.isActive == true) return
        retryPending()
    }

    private fun watchVisiblePresence(force: Boolean = false) {
        val detail = mutable.value.selectedSpace ?: return
        if (detail.space.demo || accountToken == null || detail.members.isEmpty()) return
        gateway?.watchPresence(detail.space.id, allMembers = true, force = force)
        watchExtraPresence()
    }

    /**
     * Live status by id for members a large space's list loaded past its first page (which `allMembers` covers),
     * at most [EXTRA_WATCHED] in subscriptions of [PRESENCE_CHUNK]; none for a small space.
     */
    private fun watchExtraPresence() {
        val detail = mutable.value.selectedSpace ?: return
        if (detail.space.demo || accountToken == null) return
        val ids = currentMemberPages(detail, mutable.value.memberPages)?.watched(detail.members.mapTo(HashSet()) { it.id }).orEmpty()
        gateway?.watchExtraPresence(detail.space.id, presenceChunks(ids))
    }

    /** A large space's member list reached its end (or Show more members): the next page, once at a time. */
    fun loadMoreMembers() {
        val detail = mutable.value.selectedSpace ?: return
        val pages = currentMemberPages(detail, mutable.value.memberPages) ?: return
        val after = pages.next ?: return
        val token = accountToken ?: return
        if (pages.loading) return
        val account = accountGeneration
        mutable.value = mutable.value.copy(memberPages = pages.copy(loading = true))
        viewModelScope.launch {
            val page = try { api.memberPage(token, detail.space.id, after = after) }
                catch (error: CancellationException) { throw error } catch (_: Throwable) { null }
            val selected = mutable.value.selectedSpace ?: return@launch
            val current = currentMemberPages(selected, mutable.value.memberPages)
            if (account != accountGeneration || current?.spaceId != detail.space.id || current.next != after) return@launch
            // A failed page just stops loading: Show more members tries again.
            mutable.value = mutable.value.copy(memberPages = if (page == null) current.copy(loading = false)
                else current.appended(page, selected.members.mapTo(HashSet()) { it.id }))
            watchExtraPresence()
        }
    }

    /** A large space's member search, already debounced: the server searches the whole space; blank ends it. */
    fun searchMembers(query: String) {
        val detail = mutable.value.selectedSpace ?: return
        val pages = currentMemberPages(detail, mutable.value.memberPages) ?: return
        val key = searchKey(query)
        if (key == pages.query) return
        mutable.value = mutable.value.copy(memberPages = pages.copy(query = key, found = null))
        if (key.isEmpty()) return watchExtraPresence()
        val token = accountToken ?: return
        val account = accountGeneration
        viewModelScope.launch {
            // A failed search shows no matches, as on web.
            val found = try { api.memberPage(token, detail.space.id, query = key).members }
                catch (error: CancellationException) { throw error } catch (_: Throwable) { emptyList() }
            val selected = mutable.value.selectedSpace ?: return@launch
            val current = currentMemberPages(selected, mutable.value.memberPages)
            if (account != accountGeneration || current?.spaceId != detail.space.id || current.query != key) return@launch
            mutable.value = mutable.value.copy(memberPages = current.copy(found = found))
            watchExtraPresence()
        }
    }

    private fun receiveTyping(author: ChatAuthor, active: Boolean, revision: String) {
        if (author.id == chatAuthor?.id) return
        val next = revision.toLongOrNull() ?: return
        val old = typers[author.id]
        if (old != null && next <= old.revision) return
        if (old == null && typers.size >= 64) return
        // Keep stop revisions until expiry so delayed starts cannot revive typing.
        typers[author.id] = TypingAuthor(author, next, System.currentTimeMillis() + 6_000, active)
        refreshTypers()
    }

    private fun refreshTypers() {
        val now = System.currentTimeMillis()
        typers.entries.removeAll { it.value.expiresAt <= now }
        val blocked = mutable.value.blockedIds
        mutableTypingAuthors.value = typers.values.filter { it.typing && it.author.id != chatAuthor?.id && it.author.id !in blocked }.map { it.author }
        typingExpiry?.cancel()
        val next = typers.values.minOfOrNull { it.expiresAt } ?: return
        typingExpiry = viewModelScope.launch { delay((next - now).coerceAtLeast(1)); refreshTypers() }
    }

    private fun addMessage(message: ChatMessage) {
        if (message.channelId != mutable.value.selectedChannel?.id) return
        if (message.threadRootId != null) refreshThreadUnread()
        // The send this confirms keeps the card its row already showed until the server's own arrive.
        val shown = pendingSends.matching(message)?.let { withPendingEmbeds(message, it.embeds) } ?: message
        val current = mutable.value.messages
        val lastSeq = current.lastOrNull()?.seq
        if (shown.threadRootId == null && shown.thread == null &&
            shown.id !in unloadedReactions && shown.id !in unloadedAttachments && shown.id !in unloadedEmbeds &&
            shown.id !in pinSnapshots && shown.id !in forwardSnapshots && shown.id !in editSnapshots &&
            shown.id !in authoritativeReactionMessages && shown.id !in reactionIntents &&
            shown.id !in emptiedThreads &&
            (lastSeq == null || compareSeqStrings(shown.seq, lastSeq) > 0) &&
            current.none { it.id == shown.id }
        ) {
            val appended = overlayPin(shown, null, pinSnapshotCursor)
            mutable.value = mutable.value.copy(messages = current + appended)
            confirmPending(message)
            markConversationRead(message.channelId, message.seq)
            return
        }
        val messages = authoritativeMessages()
        mutable.value = mutable.value.copy(messages = projectMessages(mergeTimelinePins(mergeMessages(messages, listOf(shown), unloadedReactions, unloadedAttachments, unseenEmbeds = unloadedEmbeds, emptiedThreads = emptiedThreads))))
        confirmPending(message)
        markConversationRead(message.channelId, message.seq)
    }

    private fun receiveReaction(update: ReactionUpdate, sequenced: Boolean = true) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = replayCursorAfterReaction(durableReplayCursor, update, sequenced)
        if (sequenced) markConversationRead(update.channelId, update.seq)
        pinSnapshots[update.messageId]?.let { pinSnapshots[update.messageId] = mergeReaction(it, update) }
        val current = authoritativeReactionMessages[update.messageId]
            ?: (mutable.value.messages + mutable.value.pinnedMessages).firstOrNull { it.id == update.messageId }
        if (current == null) {
            if (!cacheUnseenReaction(unloadedReactions, update)) {
                mutable.value.selectedChannel?.id?.let(::resyncChannel)
                return
            }
            return
        }
        val authoritative = mergeReaction(current, update)
        authoritativeReactionMessages[update.messageId] = authoritative
        mutable.value = mutable.value.copy(
            messages = mutable.value.messages.mapRetaining { mergeReaction(it, update) },
            pinnedMessages = mutable.value.pinnedMessages.mapRetaining { mergeReaction(it, update) },
        )
        val own = mutable.value.chatAuthorId ?: mutable.value.account?.id
        if (own != null) projectPendingReaction(update.messageId, own)
    }

    private inline fun <T> List<T>.mapRetaining(transform: (T) -> T): List<T> {
        var copy: ArrayList<T>? = null
        for (i in indices) {
            val item = this[i]
            val next = transform(item)
            if (copy != null) {
                copy.add(next)
            } else if (next !== item) {
                copy = ArrayList<T>(size).apply {
                    for (j in 0 until i) add(this@mapRetaining[j])
                    add(next)
                }
            }
        }
        return copy ?: this
    }

    /** `message.attachments`: sequenced exactly like reactions, replacing the message's files. */
    private fun receiveAttachments(update: AttachmentsUpdate) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = update.seq
        markConversationRead(update.channelId, update.seq)
        // Pinned snapshots can hold messages outside the loaded page; keep their files current too.
        pinSnapshots[update.messageId]?.let { pinSnapshots[update.messageId] = mergeAttachments(it, update) }
        val pinned = mutable.value.pinnedMessages.mapRetaining { mergeAttachments(it, update) }
        if (mutable.value.messages.none { it.id == update.messageId }) {
            if (pinned !== mutable.value.pinnedMessages) {
                mutable.value = mutable.value.copy(pinnedMessages = pinned)
            }
            if (!cacheUnseenAttachments(unloadedAttachments, update)) mutable.value.selectedChannel?.id?.let(::resyncChannel)
            return
        }
        authoritativeReactionMessages[update.messageId]?.let { authoritativeReactionMessages[update.messageId] = mergeAttachments(it, update) }
        val settled = update.attachments.filter { it.state != AttachmentState.PROCESSING }.map { it.id }.toSet()
        mutable.value = mutable.value.copy(
            messages = mutable.value.messages.mapRetaining { mergeAttachments(it, update) },
            pinnedMessages = pinned,
            attachmentProgress = mutable.value.attachmentProgress - settled,
        )
    }

    /**
     * `message.call`: sequenced like attachments, replacing only a loaded call record's `call`.
     * An unloaded record is ignored; its history page carries the final state.
     */
    private fun receiveCall(update: MessageCallUpdate) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = update.seq
        markConversationRead(update.channelId, update.seq)
        pinSnapshots[update.messageId]?.let { pinSnapshots[update.messageId] = mergeCall(it, update) }
        editSnapshots[update.messageId]?.let { editSnapshots[update.messageId] = mergeCall(it, update) }
        authoritativeReactionMessages[update.messageId]?.let { authoritativeReactionMessages[update.messageId] = mergeCall(it, update) }
        val messages = mutable.value.messages.mapRetaining { mergeCall(it, update) }
        val pinned = mutable.value.pinnedMessages.mapRetaining { mergeCall(it, update) }
        if (messages !== mutable.value.messages || pinned !== mutable.value.pinnedMessages) {
            mutable.value = mutable.value.copy(messages = messages, pinnedMessages = pinned)
        }
    }

    /**
     * `message.embeds`: link cards for one revision, unsequenced. Applied only to that revision of a
     * live message (and its pinned copies); a message not loaded yet takes them when it arrives.
     */
    private fun receiveEmbeds(update: EmbedsUpdate) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        pinSnapshots[update.messageId]?.let { pinSnapshots[update.messageId] = withEmbeds(it, update) }
        editSnapshots[update.messageId]?.let { editSnapshots[update.messageId] = withEmbeds(it, update) }
        authoritativeReactionMessages[update.messageId]?.let { authoritativeReactionMessages[update.messageId] = withEmbeds(it, update) }
        val pinned = mutable.value.pinnedMessages.mapRetaining { withEmbeds(it, update) }
        if (mutable.value.messages.none { it.id == update.messageId }) {
            cacheUnseenEmbeds(unloadedEmbeds, update)
            if (pinned !== mutable.value.pinnedMessages) {
                mutable.value = mutable.value.copy(pinnedMessages = pinned)
            }
            return
        }
        val messages = mutable.value.messages.mapRetaining { withEmbeds(it, update) }
        if (messages !== mutable.value.messages || pinned !== mutable.value.pinnedMessages) {
            mutable.value = mutable.value.copy(messages = messages, pinnedMessages = pinned)
        }
    }

    /** Ephemeral processing percent, like typing: latest value wins and nothing is replayed. */
    private fun receiveAttachmentProgress(progress: AttachmentProgress) {
        val current = mutable.value
        val processing = current.messages.firstOrNull { it.id == progress.messageId }?.content?.attachments
            ?.any { it.id == progress.attachmentId && it.state == AttachmentState.PROCESSING } == true
        if (!processing || current.attachmentProgress[progress.attachmentId] == progress.percent) return
        if (progress.attachmentId !in current.attachmentProgress && current.attachmentProgress.size >= 256) return
        mutable.value = current.copy(attachmentProgress = current.attachmentProgress + (progress.attachmentId to progress.percent))
    }

    private fun receiveEdit(update: EditUpdate) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = update.seq
        markConversationRead(update.channelId, update.seq)
        applyEditSnapshot(update.message)
    }

    // HTTP confirmations update content only; they are not delivery/read cursors.
    private fun applyEditSnapshot(message: ChatMessage) {
        val loadedIds = (mutable.value.messages + mutable.value.pinnedMessages).map { it.id }.toSet()
        if (!cacheEditSnapshot(editSnapshots, message, loadedIds)) {
            resyncChannel(message.channelId)
            return
        }
        authoritativeReactionMessages[message.id]?.let { authoritativeReactionMessages[message.id] = mergeEdit(it, message) }
        pinSnapshots[message.id]?.let { pinSnapshots[message.id] = mergeEdit(it, message) }
        forwardSnapshots[message.id]?.let { forwardSnapshots[message.id] = mergeEdit(it, message) }
        val deleted = message.deletedAt != null
        val messages = mutable.value.messages.map { mergeEdit(it, message).let { merged -> if (deleted) quoteDeleted(merged, message.id) else merged } }
        // A deleted reply leaves its thread's count: it carries the new summary, or none once it was the last.
        val thread = message.threadRootId.takeIf { deleted }
        val summary = thread?.let { threadSummaries(messages + message, emptiedThreads)[it] }
        mutable.value = mutable.value.copy(
            messages = if (thread == null) messages else messages.map { if ((it.threadRootId ?: it.id) != thread || it.thread == summary) it else it.copy(thread = summary) },
            pinnedMessages = mutable.value.pinnedMessages.map { mergeEdit(it, message).let { merged -> if (deleted) quoteDeleted(merged, message.id) else merged } },
            // The server refuses quoting a deleted message, so a reply in progress lets it go.
            replyTargets = if (deleted) mutable.value.replyTargets.filterValues { it.id != message.id } else mutable.value.replyTargets,
        )
        if (deleted && mutable.value.composerEdit?.message?.id == message.id) cancelEditing()
    }

    private var stashedEditTarget: AttachmentDraftTarget? = null
    private var stashedEditFiles: List<DraftAttachmentUi> = emptyList()
    private var stashedEditReply: Pair<String, MessageReply?>? = null

    /** Starts editing [message] directly in the channel or thread composer. */
    fun startEditing(message: ChatMessage, inThread: Boolean = false) {
        val current = mutable.value
        val latest = current.displayedMessages.firstOrNull { it.id == message.id } ?: message
        if (!canEdit(latest)) return
        if (current.composerEdit != null) cancelEditing()
        val state = mutable.value
        val root = if (inThread) state.thread?.rootId else if (latest.threadRootId != null && !latest.broadcast) latest.threadRootId else null
        val target = AttachmentDraftTarget(latest.channelId, root)
        val replyKey = root ?: "channel"
        stashedEditTarget = target
        stashedEditFiles = state.attachmentDrafts[target].orEmpty()
        stashedEditReply = replyKey to state.replyTargets[replyKey]
        val seeded = latest.content.attachments.map { syncedDraftTile("edit:${it.id}", it) }
        val nextDrafts = state.attachmentDrafts + (target to seeded)
        val nextErrors = state.attachmentErrors - target
        val nextReplies = state.replyTargets - replyKey
        val focus = ComposerFocusRequest(latest.channelId, root, UUID.randomUUID().toString())
        liveComposerEditText = latest.content.text
        mutable.value = state.copy(
            attachmentDrafts = nextDrafts,
            attachmentErrors = nextErrors,
            replyTargets = nextReplies,
            composerEdit = ComposerEditState(latest, rootId = root),
            composerFocusRequest = focus,
        )
        if (root == null && state.thread != null) closeThread(refocus = false)
        else if (!inThread && root != null && state.thread?.rootId != root) openThread(root)
    }

    fun currentComposerEditText(edit: ComposerEditState): String = liveComposerEditText ?: edit.text

    fun updateComposerEditText(text: String) {
        if (mutable.value.composerEdit == null) return
        liveComposerEditText = text
    }

    fun setComposerEditGif(gif: KlipyGif, kind: KlipyKind, query: String): Boolean {
        val current = mutable.value.composerEdit ?: return false
        if (current.saving) return false
        mutable.value = mutable.value.copy(composerEdit = current.copy(gif = gif, gifKind = kind, gifQuery = query, error = null))
        return true
    }

    fun removeComposerEditGif() {
        val current = mutable.value.composerEdit ?: return
        if (current.saving) return
        mutable.value = mutable.value.copy(composerEdit = current.copy(gif = null, gifKind = null, gifQuery = null))
    }

    fun cancelEditing() {
        val edit = mutable.value.composerEdit ?: return
        val target = stashedEditTarget
        val stashedFiles = stashedEditFiles
        val stashedReply = stashedEditReply
        stashedEditTarget = null
        stashedEditFiles = emptyList()
        stashedEditReply = null
        liveComposerEditText = null
        val state = mutable.value
        val nextDrafts = if (target != null) {
            state.attachmentDrafts[target].orEmpty().forEach { abandonDraft(it) }
            if (stashedFiles.isEmpty()) state.attachmentDrafts - target else state.attachmentDrafts + (target to stashedFiles)
        } else state.attachmentDrafts
        val nextErrors = if (target != null) state.attachmentErrors - target else state.attachmentErrors
        val nextReplies = if (stashedReply != null) {
            val (key, ref) = stashedReply
            if (ref != null) state.replyTargets + (key to ref) else state.replyTargets - key
        } else state.replyTargets
        mutable.value = state.copy(
            composerEdit = null,
            attachmentDrafts = nextDrafts,
            attachmentErrors = nextErrors,
            replyTargets = nextReplies,
        )
    }

    fun saveComposerEdit() {
        val edit = mutable.value.composerEdit ?: return
        if (edit.saving) return
        val target = AttachmentDraftTarget(edit.message.channelId, edit.rootId)
        val currentFiles = mutable.value.attachmentDrafts[target].orEmpty()
        if (currentFiles.any { it.error != null }) {
            mutable.value = mutable.value.copy(composerEdit = edit.copy(error = "Retry or remove the files that failed to upload."))
            return
        }
        val editText = liveComposerEditText ?: edit.text
        val pending = currentFiles.filter { !it.synced && (it.compressing || it.attachment == null) }
        mutable.value = mutable.value.copy(composerEdit = edit.copy(text = editText, saving = true, waitingUploads = pending.isNotEmpty(), error = null))
        viewModelScope.launch {
            try {
                if (pending.isNotEmpty()) {
                    pending.forEach { file -> uploadJobs[file.key]?.join() }
                }
                val active = mutable.value.composerEdit?.takeIf { it.message.id == edit.message.id } ?: return@launch
                val files = mutable.value.attachmentDrafts[target].orEmpty()
                if (files.any { it.error != null || it.attachment == null }) {
                    mutable.value = mutable.value.copy(composerEdit = active.copy(saving = false, waitingUploads = false, error = "Retry or remove the files that failed to upload."))
                    return@launch
                }
                val next = files.mapNotNull { file -> file.attachment?.copy(spoiler = file.spoiler) }
                val keptCount = next.size + if (active.gif != null) 1 else 0
                if (!validEditText(active.text, keptCount)) {
                    mutable.value = mutable.value.copy(composerEdit = active.copy(saving = false, waitingUploads = false))
                    return@launch
                }
                val orig = active.message.content.attachments
                val changed = next.size != orig.size || next.zip(orig).any { (a, b) -> a.id != b.id || a.spoiler != b.spoiler }
                val gifChanged = active.gif != active.message.content.gif
                editMessage(active.message, active.text, if (changed) next else null, gifSet = gifChanged, gif = active.gif)
                if (gifChanged && active.gif != null && active.gifKind != null && active.gifQuery != null) {
                    mutable.value.klipy?.let { config ->
                        viewModelScope.launch { klipy.share(config, active.gifKind, active.gif.slug, active.gifQuery, klipyUserAgent()) }
                    }
                }
                if (mutable.value.composerEdit?.message?.id != active.message.id) return@launch
                val restoreTarget = stashedEditTarget
                val restoreFiles = stashedEditFiles
                val restoreReply = stashedEditReply
                stashedEditTarget = null
                stashedEditFiles = emptyList()
                stashedEditReply = null
                liveComposerEditText = null
                val state = mutable.value
                val nextDrafts = if (restoreTarget != null) {
                    // Uploads are now attached to the edited message; drop local scratch files without cancelling server assets.
                    state.attachmentDrafts[restoreTarget].orEmpty().forEach { discardDraftFiles(it.key) }
                    if (restoreFiles.isEmpty()) state.attachmentDrafts - restoreTarget else state.attachmentDrafts + (restoreTarget to restoreFiles)
                } else state.attachmentDrafts
                val nextReplies = if (restoreReply != null) {
                    val (key, ref) = restoreReply
                    if (ref != null) state.replyTargets + (key to ref) else state.replyTargets - key
                } else state.replyTargets
                mutable.value = state.copy(
                    composerEdit = null,
                    attachmentDrafts = nextDrafts,
                    attachmentErrors = if (restoreTarget != null) state.attachmentErrors - restoreTarget else state.attachmentErrors,
                    replyTargets = nextReplies,
                )
            } catch (failure: CancellationException) {
                throw failure
            } catch (failure: Exception) {
                val active = mutable.value.composerEdit?.takeIf { it.message.id == edit.message.id } ?: return@launch
                mutable.value = mutable.value.copy(
                    composerEdit = active.copy(
                        saving = false,
                        waitingUploads = false,
                        error = friendlyError(failure, "Edit could not be saved. Your draft is kept."),
                    ),
                )
            }
        }
    }

    fun reloadComposerEdit() {
        val edit = mutable.value.composerEdit ?: return
        if (edit.saving) return
        val target = AttachmentDraftTarget(edit.message.channelId, edit.rootId)
        mutable.value = mutable.value.copy(composerEdit = edit.copy(saving = true, error = null))
        viewModelScope.launch {
            try {
                val latest = reloadMessage(edit.message)
                val active = mutable.value.composerEdit?.takeIf { it.message.id == edit.message.id } ?: return@launch
                mutable.value.attachmentDrafts[target].orEmpty().forEach { abandonDraft(it) }
                val seeded = latest.content.attachments.map { syncedDraftTile("edit:${it.id}", it) }
                liveComposerEditText = latest.content.text
                mutable.value = mutable.value.copy(
                    attachmentDrafts = mutable.value.attachmentDrafts + (target to seeded),
                    attachmentErrors = mutable.value.attachmentErrors - target,
                    composerEdit = active.copy(
                        message = latest,
                        text = latest.content.text,
                        gif = latest.content.gif,
                        gifKind = null,
                        gifQuery = null,
                        focusKey = UUID.randomUUID().toString(),
                        saving = false,
                        waitingUploads = false,
                        error = null,
                    ),
                )
            } catch (failure: CancellationException) {
                throw failure
            } catch (failure: Exception) {
                val active = mutable.value.composerEdit?.takeIf { it.message.id == edit.message.id } ?: return@launch
                mutable.value = mutable.value.copy(
                    composerEdit = active.copy(saving = false, error = friendlyError(failure, "Couldn’t load the latest version.")),
                )
            }
        }
    }

    fun canEdit(message: ChatMessage): Boolean = message.forward == null && message.deletedAt == null && message.call == null && !isJoin(message) && mutable.value.canParticipate &&
        mutable.value.selectedChannel?.id == message.channelId &&
        chatAuthor?.let { !it.isGuest && it.id == message.author.id } == true

    /**
     * Up in an empty composer: starts inline editing for your newest message in the channel timeline, or in
     * the open thread [root], when Edit message would be offered for it. False leaves the key alone.
     */
    fun editLast(root: String?): Boolean {
        val state = mutable.value
        if (state.composerEdit != null) return false
        if (root != null && state.thread?.rootId != root) return false
        val candidates = if (root == null) state.channelMessages else state.messages
        val message = lastEditableMessage(candidates, chatAuthor?.id, root)?.takeIf(::canEdit) ?: return false
        val presented = state.displayedMessages.firstOrNull { it.id == message.id } ?: message
        startEditing(presented, inThread = root != null)
        return true
    }

    suspend fun editMessage(
        message: ChatMessage,
        text: String,
        attachments: List<ChatAttachment>? = null,
        gifSet: Boolean = false,
        gif: KlipyGif? = null,
    ): Unit {
        check(canEdit(message)) { "Only the author can edit while participating." }
        check(message.id !in mutable.value.editIntents) { "This message is already being saved." }
        val request = generation
        val authorId = requireNotNull(chatAuthor).id
        mutable.value = mutable.value.copy(editIntents = mutable.value.editIntents + (message.id to EditIntentUi(text, message.revision)))
        try {
            val capability = chatToken ?: createChatSession(accountGeneration) ?: error("Not connected to chat.")
            val keptCount = (attachments?.size ?: message.content.attachments.size) +
                if ((if (gifSet) gif else message.content.gif) != null) 1 else 0
            val result = try {
                api.editMessage(accountToken, capability, message.channelId, message.id, text, message.revision, attachments, keptCount, gifSet, gif)
            } catch (error: ApiException) {
                if (error.status == 401 && chatToken == capability) chatToken = null
                throw error
            }
            if (request != generation || !canEdit(message)) throw kotlinx.coroutines.CancellationException()
            require(result.author.id == authorId) { "Couldn’t save your edit. Try again." }
            applyEditSnapshot(result)
        } finally {
            if (request == generation) mutable.value = mutable.value.copy(editIntents = mutable.value.editIntents - message.id)
        }
    }

    /** Forwards included: the author may delete anything they sent; Manage messages deletes other people's in a space channel. */
    fun canDelete(message: ChatMessage): Boolean = message.deletedAt == null && mutable.value.canParticipate &&
        mutable.value.selectedChannel?.id == message.channelId &&
        chatAuthor?.let { !it.isGuest && (it.id == message.author.id || mutable.value.channelBits?.holds(Permission.MANAGE_MESSAGES) == true) } == true

    suspend fun deleteMessage(message: ChatMessage): Unit {
        check(canDelete(message)) { "Only the author or a moderator can delete while participating." }
        val request = generation
        val authorId = message.author.id
        val capability = chatToken ?: createChatSession(accountGeneration) ?: error("Not connected to chat.")
        val result = try {
            api.deleteMessage(accountToken, capability, message.channelId, message.id)
        } catch (error: ApiException) {
            if (error.status == 401 && chatToken == capability) chatToken = null
            throw error
        }
        if (request != generation || mutable.value.selectedChannel?.id != message.channelId) throw kotlinx.coroutines.CancellationException()
        require(result.author.id == authorId) { "Couldn’t delete the message. Try again." }
        applyEditSnapshot(result)
    }

    suspend fun reloadMessage(message: ChatMessage): ChatMessage {
        val request = generation
        val result = api.loadMessage(accountToken, message.channelId, message.id)
        if (request != generation || mutable.value.selectedChannel?.id != message.channelId) throw kotlinx.coroutines.CancellationException()
        applyEditSnapshot(result)
        return result
    }

    suspend fun messageVersions(message: ChatMessage, before: Int? = null): MessageVersions {
        val request = generation
        val result = api.messageVersions(accountToken, message.channelId, message.id, before)
        if (request != generation || mutable.value.selectedChannel?.id != message.channelId) throw kotlinx.coroutines.CancellationException()
        return result
    }

    private fun receivePin(update: PinUpdate, sequenced: Boolean = true) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = replayCursorAfterPin(durableReplayCursor, update, sequenced)
        if (sequenced) markConversationRead(update.channelId, update.seq)
        update.message.reactionSeq?.let { seq ->
            receiveReaction(ReactionUpdate("message.reactions", 1, update.channelId, seq, update.message.id, update.message.reactions), sequenced = false)
        }
        if (pinSnapshotCursor?.let { update.seq.toBigInteger() <= it.toBigInteger() } == true) return
        val old = pinSnapshots[update.message.id]
        val candidate = overlayReactions(overlayEdit(update.message))
        val merged = if (old == null) candidate else mergeReaction(mergeEdit(mergePin(old, candidate), candidate), candidate)
        pinSnapshots[update.message.id] = merged
        authoritativeReactionMessages[merged.id]?.let { authoritativeReactionMessages[merged.id] = mergeReaction(mergeEdit(mergePin(it, merged), merged), merged) }
        mutable.value = mutable.value.copy(
            messages = mutable.value.messages.map { if (it.id == merged.id) mergeReaction(mergeEdit(mergePin(it, merged), merged), merged) else it },
            pinnedMessages = pinSnapshots.values.filter { it.pin != null }.sortedByDescending { it.pinSeq?.toBigIntegerOrNull() },
        )
        val own = mutable.value.chatAuthorId ?: mutable.value.account?.id
        if (own != null) projectPendingReaction(merged.id, own)
    }

    private fun receiveForward(update: ForwardUpdate) {
        if (update.channelId != mutable.value.selectedChannel?.id) return
        durableReplayCursor = update.seq
        markConversationRead(update.channelId, update.seq)
        val previous = forwardSnapshots[update.message.id] ?: mutable.value.messages.firstOrNull { it.id == update.message.id }
        val snapshot = previous?.let { mergeForward(it, update.message) } ?: update.message
        forwardSnapshots[update.message.id] = snapshot
        if (forwardSnapshots.size > 256) forwardSnapshots.remove(forwardSnapshots.keys.first())
        authoritativeReactionMessages[snapshot.id]?.let { authoritativeReactionMessages[snapshot.id] = mergeForward(it, snapshot) }
        pinSnapshots[snapshot.id]?.let { pinSnapshots[snapshot.id] = mergeForward(it, snapshot) }
        mutable.value = mutable.value.copy(
            messages = mutable.value.messages.map { mergeForward(it, snapshot) },
            pinnedMessages = mutable.value.pinnedMessages.map { mergeForward(it, snapshot) },
        )
    }

    private fun installHistoryPins(history: ChatHistory) {
        val listed = history.pinnedMessages.associateBy { it.id }
        val cursor = history.cursor.toBigIntegerOrNull()
        pinSnapshotCursor = history.cursor
        if (cursor != null) (mutable.value.messages + pinSnapshots.values.toList()).forEach { message ->
            val current = pinSnapshots[message.id]?.let { mergePin(message, it) } ?: message
            if (current.id !in listed && (current.pinSeq?.toBigIntegerOrNull() ?: java.math.BigInteger.valueOf(-1)) <= cursor) {
                // Retain a tombstone: a delayed acknowledgement/page must not
                // restore a pin removed while this client was disconnected.
                pinSnapshots[current.id] = current.copy(pin = null, pinSeq = history.cursor)
            }
        }
        listed.forEach { (id, message) ->
            val candidate = overlayReactions(overlayEdit(message))
            pinSnapshots[id] = pinSnapshots[id]?.let { mergeReaction(mergeEdit(mergePin(it, candidate), candidate), candidate) } ?: candidate
        }
        mutable.value = mutable.value.copy(pinnedMessages = pinSnapshots.values.filter { it.pin != null }.sortedByDescending { it.pinSeq?.toBigIntegerOrNull() })
    }

    /** [byId], when given, is the loaded timeline by ID (first match wins, as the scan would find it). */
    private fun overlayReactions(message: ChatMessage, byId: Map<String, ChatMessage>? = null): ChatMessage {
        var current = message
        val loaded = authoritativeReactionMessages[message.id]
            ?: if (byId != null) byId[message.id] else mutable.value.messages.find { it.id == message.id }
        for (snapshot in listOfNotNull(loaded, pinSnapshots[message.id])) current = mergeReaction(current, snapshot)
        return unloadedReactions[message.id]?.let { mergeReaction(current, it) } ?: current
    }

    private fun overlayEdit(message: ChatMessage, byId: Map<String, ChatMessage>? = null): ChatMessage {
        val loaded = if (byId != null) byId[message.id] else mutable.value.messages.find { it.id == message.id }
        val current = loaded?.let { mergeEdit(message, it) } ?: message
        return editSnapshots[message.id]?.let { mergeEdit(current, it) } ?: current
    }

    private fun mergeTimelinePins(messages: List<ChatMessage>): List<ChatMessage> {
        // One lookup per merge instead of a timeline scan per message per overlay.
        val byId = HashMap<String, ChatMessage>()
        mutable.value.messages.forEach { byId.putIfAbsent(it.id, it) }
        return messages.map { message ->
            val pinned = overlayReactions(overlayEdit(overlayPin(message, pinSnapshots[message.id], pinSnapshotCursor), byId), byId)
            forwardSnapshots[message.id]?.let { mergeForward(pinned, it) } ?: pinned
        }
    }

    private fun confirmPending(message: ChatMessage) {
        pendingSends.confirm(message)?.let {
            mutable.value = mutable.value.copy(pendingMessage = null, focusedMessageId = null)
            pendingDrafts.forEach { draft -> discardDraftFiles(draft.key) }
            pendingDrafts = emptyList()
            pendingNeedsUpload = false
            it.confirmed.invoke()
            sendRetry?.cancel()
            sendNextQueued()
            // HTTP and gateway confirmations both answer the report immediately.
            if (mutable.value.visit != null) {
                refreshFeedback()
                refreshUnreadSpaces()
            }
            if (!refreshingHistory) {
                if (message.threadRootId != null && mutable.value.thread?.rootId == message.threadRootId && mutable.value.thread?.hasNewer == true) loadThread()
                else if (message.threadRootId == null && mutable.value.hasNewerMessages) resyncChannel(message.channelId)
            }
        }
    }

    private fun resyncChannel(channelId: String) {
        val channel = mutable.value.selectedChannel?.takeIf { it.id == channelId } ?: return
        val previousCursor = durableReplayCursor ?: return
        val request = ++generation
        unloadedReactions.clear()
        emptiedThreads.clear()
        unloadedAttachments.clear()
        unloadedEmbeds.clear()
        val previous = mutable.value.copy(messages = authoritativeMessages())
        closeChannel(clearPending = false)
        // closeChannel normally discards channel replay state; a failed refresh must remain retryable.
        durableReplayCursor = previousCursor
        refreshingHistory = true
        // Keep the conversation readable while it reloads, as the web does.
        mutable.value = mutable.value.copy(
            selectedChannel = channel, selectedDirectId = previous.selectedDirectId, visit = previous.visit,
            channelVisitUnread = previous.channelVisitUnread,
            messages = previous.messages, hasMoreMessages = previous.hasMoreMessages,
            thread = previous.thread, threadOnlyRows = previous.threadOnlyRows,
            replyTargets = previous.replyTargets,
            contextStart = previous.contextStart, contextEnd = previous.contextEnd,
            hasNewerMessages = previous.hasNewerMessages,
            gateway = GatewayStatus.CONNECTING, busy = true, error = null,
        )
        viewModelScope.launch {
            try {
                val history = api.history(accountToken, channel.id)
                if (generation != request || mutable.value.selectedChannel?.id != channel.id) return@launch
                history.messages.forEach(::confirmPending)
                val recovered = recoverHistory(if (previous.hasNewerMessages) emptyList() else authoritativeMessages().filter { (it.threadRootId == null || it.broadcast) && it.id !in previous.threadOnlyRows }, previous.hasMoreMessages, previousCursor, history)
                installHistoryPins(history)
                mutable.value = mutable.value.copy(
                    messages = projectMessages(mergeTimelinePins(recovered.messages)), hasMoreMessages = recovered.hasMore, busy = false,
                    threadOnlyRows = emptySet(),
                    contextStart = null, contextEnd = null, hasNewerMessages = false,
                )
                openGateway(channel.id, history.cursor, request, channel.joined)
                if (mutable.value.thread != null) loadThread()
            } catch (error: Throwable) {
                if (generation == request) {
                    if (error is ApiException && error.status in listOf(401, 403, 404)) revokeChannel()
                    else mutable.value = mutable.value.copy(busy = false, refreshError = message(error))
                }
            } finally {
                if (generation == request) refreshingHistory = false
            }
        }
    }

    fun createSpace(name: String, done: () -> Unit = {}) = launchAction { request ->
        val space = api.createSpace(requireAccountToken(), name)
        if (request != accountGeneration) return@launchAction
        mutable.value = mutable.value.copy(spaces = mutable.value.spaces + space)
        done(); selectSpace(space.id)
    }
    fun renameSpace(name: String, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val space = api.updateSpace(requireAccountToken(), detail.space.id, name)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        replaceDetail(detail.copy(space = space)); done()
    }

    // --- Profile pictures and space icons -------------------------------------------------------

    /** Copies a picture for local editing; this never reserves, uploads or applies an asset. */
    internal suspend fun copyPictureForEditor(uri: Uri, directory: File): File {
        if (uri.scheme != "https" && uri.scheme != "http") return preparer.copy(uri, directory).source
        // Picture URLs are signed delivery URLs, just like attachment downloads. Never send the
        // account bearer to storage, and never follow redirects to another origin.
        return withContext(Dispatchers.IO) {
            directory.mkdirs()
            val file = File(directory, "source")
            api.client.newBuilder().followRedirects(false).followSslRedirects(false).build()
                .newCall(okhttp3.Request.Builder().url(uri.toString()).build()).awaitDecoded { response ->
                    if (!response.isSuccessful) throw IOException("Couldn’t download the current picture.")
                    response.body.byteStream().use { input -> file.outputStream().use { output ->
                        val buffer = ByteArray(64 * 1024)
                        var total = 0L
                        while (true) {
                            val count = input.read(buffer)
                            if (count < 0) break
                            total += count
                            if (total > 64L * 1024 * 1024) throw IOException("That picture is too large.")
                            output.write(buffer, 0, count)
                        }
                    } }
                }
            file
        }
    }

    fun changePicture(uri: Uri, spaceId: String, epoch: Long = accountGeneration, edit: AttachmentEdit? = null, editorDirectory: File? = null) {
        if (epoch != accountGeneration || accountToken == null || mutable.value.pictureSaves[spaceId]?.busy == true) {
            editorDirectory?.deleteRecursively()
            return
        }
        val key = spaceId
        if (mutable.value.pictureSaves[key]?.busy == true) return
        val token = accountToken ?: return
        val request = accountGeneration
        val target = PictureTarget.SpaceIcon(spaceId)
        setPictureSave(key, PictureSaveUi(uploading = true))
        pictureJobs[key] = viewModelScope.launch {
            val directory = File(uploadSession, "picture-${UUID.randomUUID()}")
            try {
                val picked = preparer.copy(uri, directory)
                val picture = PicturePreparer.prepare(picked.source, edit, EditPainter.typeface(getApplication()))
                val result = pictureUploader.upload(token, target, picture)
                if (request != accountGeneration) return@launch
                result.space?.let(::applySpace)
                setPictureSave(key, null)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (request == accountGeneration) setPictureSave(key, PictureSaveUi(error = pictureError(error, target)))
            } finally {
                withContext(NonCancellable + Dispatchers.IO) {
                    directory.deleteRecursively()
                    editorDirectory?.deleteRecursively()
                }
            }
        }
    }

    /** Space icons still save immediately; profile pictures go through the private profile draft. */
    fun removePicture(spaceId: String) {
        val key = spaceId
        if (mutable.value.pictureSaves[key]?.busy == true) return
        val token = accountToken ?: return
        val request = accountGeneration
        val target = PictureTarget.SpaceIcon(spaceId)
        setPictureSave(key, PictureSaveUi(removing = true))
        pictureJobs[key] = viewModelScope.launch {
            try {
                val space = api.removeSpaceIcon(token, spaceId)
                if (request != accountGeneration) return@launch
                applySpace(space)
                setPictureSave(key, null)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (request == accountGeneration) setPictureSave(key, PictureSaveUi(error =
                    pictureError(error, target)))
            }
        }
    }

    // --- Custom emoji ----------------------------------------------------------------------------

    /**
     * Refreshes your spaces' custom emoji, each time a reaction picker opens. Pickers show the
     * last list meanwhile; a failure keeps it (none before the first load).
     */
    fun loadEmojiSpaces() {
        val token = accountToken ?: return
        val request = accountGeneration
        if (emojiCatalogJob?.isActive == true && emojiCatalogGeneration == request) return
        emojiCatalogJob?.cancel()
        emojiCatalogGeneration = request
        emojiCatalogJob = viewModelScope.launch {
            try {
                val spaces = api.emojiCatalog(token)
                if (request == accountGeneration) mutable.value = mutable.value.copy(emojiSpaces = spaces)
            } catch (error: CancellationException) { throw error } catch (_: Throwable) {}
        }
    }

    /** Semantic + shortcode search across your spaces' custom emojis. */
    suspend fun searchCustomEmojis(query: String, spaceId: String? = null): List<String> {
        val token = accountToken ?: return emptyList()
        return try {
            api.searchCustomEmojis(token, query, spaceId).map { it.id }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            emptyList()
        }
    }

    /** Copies and prepares a picked picture as an emoji, with a name suggested from its file name. */
    internal suspend fun prepareEmoji(uri: Uri): Pair<PreparedPicture, String> {
        val directory = File(uploadSession, "emoji-${UUID.randomUUID()}")
        try {
            val picked = preparer.copy(uri, directory)
            return PicturePreparer.prepareEmoji(picked.source) to suggestedEmojiName(picked.name)
        } finally {
            withContext(NonCancellable + Dispatchers.IO) { directory.deleteRecursively() }
        }
    }

    /** Uploads a prepared emoji picture for [spaceId]; returns the upload's asset ID, which [nameEmoji] adds. */
    internal suspend fun uploadEmoji(epoch: Long, spaceId: String, picture: PreparedPicture): String {
        check(epoch == accountGeneration) { "Account changed." }
        return pictureUploader.upload(requireAccountToken(), PictureTarget.Emoji(spaceId), picture).id
    }

    /** Names an uploaded emoji, adding it to the space and, at once, to the pickers. */
    internal suspend fun nameEmoji(epoch: Long, spaceId: String, asset: String, name: String): CustomEmoji {
        check(epoch == accountGeneration) { "Account changed." }
        val emoji = api.addEmoji(requireAccountToken(), spaceId, asset, name)
        if (epoch == accountGeneration) {
            mutable.value = mutable.value.copy(emojiSpaces = mutable.value.emojiSpaces?.map { space ->
                if (space.id == spaceId && space.emojis.none { it.id == emoji.id }) space.copy(emojis = space.emojis + emoji) else space
            })
            loadEmojiSpaces()
        }
        return emoji
    }

    internal suspend fun spaceEmojis(epoch: Long, spaceId: String): SpaceEmojiList {
        check(epoch == accountGeneration) { "Account changed." }
        return api.spaceEmojis(requireAccountToken(), spaceId)
    }

    internal suspend fun renameEmoji(epoch: Long, spaceId: String, id: String, name: String) {
        check(epoch == accountGeneration) { "Account changed." }
        api.renameEmoji(requireAccountToken(), spaceId, id, name)
        if (epoch == accountGeneration) loadEmojiSpaces()
    }

    internal suspend fun removeEmoji(epoch: Long, spaceId: String, id: String) {
        check(epoch == accountGeneration) { "Account changed." }
        api.removeEmoji(requireAccountToken(), spaceId, id)
        if (epoch == accountGeneration) loadEmojiSpaces()
    }

    internal suspend fun setEmojiSharing(epoch: Long, spaceId: String, emojiSharing: Boolean): Boolean {
        check(epoch == accountGeneration) { "Account changed." }
        val saved = api.setEmojiSharing(requireAccountToken(), spaceId, emojiSharing)
        if (epoch == accountGeneration) {
            mutable.value = mutable.value.copy(emojiSpaces = mutable.value.emojiSpaces?.map { space ->
                if (space.id == spaceId) space.copy(emojiSharing = saved) else space
            })
            loadEmojiSpaces()
        }
        return saved
    }

    suspend fun avatarHistory(epoch: Long, cursor: String?) : chat.caper.android.model.AvatarHistory {
        check(epoch == accountGeneration)
        val result = api.avatarHistory(accountToken ?: error("Signed out"), cursor)
        check(epoch == accountGeneration)
        return result
    }

    /** Clears a finished space-icon change's error; one in flight stays. */
    fun dismissPictureError(key: String) {
        if (mutable.value.pictureSaves[key]?.busy == false) setPictureSave(key, null)
    }

    private fun setPictureSave(key: String, value: PictureSaveUi?) {
        val saves = mutable.value.pictureSaves
        mutable.value = mutable.value.copy(pictureSaves = if (value == null) saves - key else saves + (key to value))
    }

    /**
     * The server's account after a picture change. [state] resolves it into every retained
     * snapshot of you (members, authors, DMs, pins, threads, replies) through the same own-profile
     * refresh as a profile save, so the picture changes everywhere without a reload.
     */
    private fun applyOwnAccount(saved: Account) {
        val current = mutable.value.account ?: return
        if (saved.id != current.id) return
        // Only `GET /api/account/me` reports the feedback team and review account; a picture change keeps them.
        mutable.value = mutable.value.copy(account = saved.copy(
            feedbackTeam = saved.feedbackTeam || current.feedbackTeam,
            reviewAccount = saved.reviewAccount || current.reviewAccount,
        ))
    }

    /** A space whose icon changed: its rail tile and, when it is open, the open space (Manage space, header). */
    private fun applySpace(changed: Space) {
        // A background reconcile that started before this change must not put the old icon back.
        membershipRevision++
        mutable.value = mutable.value.withSpace(changed)
    }

    /** [person]'s name and picture in every retained copy: the state and this view model's caches. */
    private fun applyPerson(person: ProfilePerson, keepSignedUrls: Boolean = false) {
        val current = mutable.value.withPerson(person, keepSignedUrls)
        mutable.value = current.copy(profileRevision = current.profileRevision + 1)
        conversationHistories.replaceAll { _, history -> history.withPerson(person, keepSignedUrls) }
        reactorCache.update { it.withPerson(person) }
        typers.replaceAll { _, typing -> typing.copy(author = typing.author.withPerson(person, keepSignedUrls)) }
        val nextTyping = mutableTypingAuthors.value.mapRetaining { it.withPerson(person, keepSignedUrls) }
        if (nextTyping !== mutableTypingAuthors.value) mutableTypingAuthors.value = nextTyping
        listOf(authoritativeReactionMessages, pinSnapshots, forwardSnapshots, editSnapshots).forEach { snapshots ->
            snapshots.replaceAll { _, message -> message.withPerson(person, keepSignedUrls) }
        }
        chatAuthor = chatAuthor?.withPerson(person, keepSignedUrls)
    }

    /**
     * [fetched]: current profiles from a server list requested after [since] `profile.updated`
     * events, already installed. The `profiles` feed has no replay, so a copy still showing an
     * older name or picture (a loaded or cached message, another list) takes the fetched one, as
     * on web and Apple. Someone whose event arrived while the request was in flight keeps that
     * event, also where the list just put the older profile back.
     */
    private fun repairProfiles(fetched: List<ProfilePerson>, since: Long) {
        val newer = fetched.mapNotNull { person -> profileEvents[person.id]?.takeIf { it.first > since }?.second }
        val newerIds = newer.mapTo(HashSet()) { it.id }
        val stale = mutable.value.staleProfiles(fetched.filter { it.id !in newerIds }, conversationHistories.values)
        (newer + stale).forEach { applyPerson(it, keepSignedUrls = true) }
    }

    /**
     * A live `profiles` event. A person's new name or picture reaches every retained copy by
     * account ID, including this view model's caches (cached conversations, who reacted, typing,
     * message snapshots kept for reverts); your own account changed on another device runs the
     * own-profile refresh. A space you're in takes its new name and icon; others are ignored.
     */
    private fun receiveProfile(event: ProfileEvent) {
        when (event) {
            is ProfileEvent.Person -> {
                val person = event.person
                val before = mutable.value.account
                profileEvents[person.id] = ++profileEventCount to person
                applyPerson(person)
                // Renamed on another device: like a profile save here, the chat session takes the new name.
                if (before != null && person.id == before.id && person.displayName != null && person.displayName != before.displayName) {
                    chatToken = null
                    chatAuthor = null
                    mutable.value = mutable.value.copy(chatAuthorId = null)
                    viewModelScope.launch { createChatSession(accountGeneration) }
                }
            }
            is ProfileEvent.SpaceChanged -> {
                val current = mutable.value
                val id = event.space.id
                if (current.spaces.none { it.id == id } && current.invitations.none { it.id == id } && current.selectedSpace?.space?.id != id) return
                applySpace(event.space)
            }
            // Saved here or on another device: the account-level fields change, overrides stay.
            // Settings still saving keep the value being saved (NotificationEdits.loaded).
            // Roles, member roles, overwrites or grants changed: reload the space and the spaces list for fresh bits.
            is ProfileEvent.SpacePermissions -> {
                val current = mutable.value
                if (current.spaces.none { it.id == event.spaceId } && current.selectedSpace?.space?.id != event.spaceId) return
                membershipRefresh?.cancel()
                refreshMembership()
            }
            is ProfileEvent.DirectUpdated -> refreshDirectConversations()
            is ProfileEvent.ReadUpdated -> {
                if (event.spaceId == null && event.threadRootId == null) refreshDirectConversations()
                refreshUnreadSpaces()
            }
            is ProfileEvent.NotificationsChanged -> {
                val edits = notificationEdits ?: return refreshNotificationSettings()
                val next = event.settings
                edits.loaded(edits.confirmed.copy(level = next.level, mobile = next.mobile, voiceStarted = next.voiceStarted, pausedUntil = next.pausedUntil, presence = next.presence))
                mutable.value = mutable.value.copy(notificationSettings = edits.shown, notificationSettingsError = null)
            }
            // Saved on another device (this device's own echo changes nothing): a composer showing it takes the text.
            is ProfileEvent.DraftUpdated -> drafts.apply(event.draft)?.let(::showServerDraft) ?: refreshSyncedUrls(event.draft)
            is ProfileEvent.ScheduledUpdated -> applyScheduled(event.scheduled)
        }
    }
    /** A roles or permissions change in the open space: [block] runs, then the space reloads for fresh roles and bits. */
    private fun permissionRequest(failed: (String) -> Unit, reload: Boolean = true, block: suspend (token: String, spaceId: String) -> Unit) = accountRequest(failed) { token, request ->
        val spaceId = mutable.value.selectedSpace?.space?.id ?: return@accountRequest
        block(token, spaceId)
        if (reload) reloadOpenSpace(token, spaceId, request)
    }
    private suspend fun reloadOpenSpace(token: String, spaceId: String, request: Long) {
        val detail = api.space(token, spaceId)
        if (request != accountGeneration || mutable.value.selectedSpace?.space?.id != spaceId) return
        replaceDetail(detail)
    }
    fun createRole(name: String, color: Int?, permissions: Long?, template: String?, done: (SpaceRole) -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space -> done(api.createRole(token, space, name, color, permissions, template)) }
    fun updateRole(role: SpaceRole, name: String?, color: Int?, permissions: Long?, done: () -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space -> api.updateRole(token, space, role.id, name, color, setColor = true, permissions = permissions); done() }
    fun deleteRole(role: SpaceRole, done: () -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space -> api.deleteRole(token, space, role.id); done() }
    /** [roleIds]: every role except `@everyone`, highest first. */
    fun orderRoles(roleIds: List<String>, done: () -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space -> api.orderRoles(token, space, roleIds); done() }
    fun setMemberRoles(member: Member, roleIds: List<String>, done: (List<String>) -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space -> done(api.setMemberRoles(token, space, member.id, roleIds).roleIds) }
    fun loadOverwrites(channel: Channel, done: (List<ChannelOverwrite>) -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed, reload = false) { token, space -> done(api.channelOverwrites(token, space, channel.id).overwrites) }
    /** Both zero removes the overwrite. */
    fun saveOverwrite(channel: Channel, type: String, id: String, allow: Long, deny: Long, done: () -> Unit, failed: (String) -> Unit) =
        permissionRequest(failed) { token, space ->
            if (allow == 0L && deny == 0L) api.deleteChannelOverwrite(token, space, channel.id, type, id)
            else api.setChannelOverwrite(token, space, channel.id, type, id, allow, deny)
            done()
        }
    fun loadAuditLog(
        before: String?,
        action: String? = null,
        channelId: String? = null,
        done: (AuditLogPage) -> Unit,
        failed: (String) -> Unit,
    ) = permissionRequest(failed, reload = false) { token, space ->
        done(api.auditLog(token, space, before, action, channelId))
    }
    fun deleteCurrentSpace(done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        api.deleteSpace(requireAccountToken(), detail.space.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        conversationHistories.entries.removeAll { it.value.space?.id == detail.space.id }
        VoiceCallService.stopIfSpace(getApplication(), detail.space.id)
        val remaining = mutable.value.spaces.filter { it.id != detail.space.id }
        mutable.value = mutable.value.copy(spaces = remaining)
        done(); remaining.firstOrNull()?.let { selectSpace(it.id) }
    }
    fun leaveCurrentSpace(done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val account = requireNotNull(mutable.value.account)
        api.removeSpaceMember(requireAccountToken(), detail.space.id, account.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        conversationHistories.entries.removeAll { it.value.space?.id == detail.space.id }
        VoiceCallService.stopIfSpace(getApplication(), detail.space.id)
        val remaining = mutable.value.spaces.filter { it.id != detail.space.id }
        mutable.value = mutable.value.copy(spaces = remaining)
        done(); remaining.firstOrNull()?.let { selectSpace(it.id) }
    }
    /** [category]: create it listed under that category. */
    fun createChannel(name: String, privateChannel: Boolean, category: String? = null, done: (Channel) -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val channel = api.createChannel(requireAccountToken(), detail.space.id, name, privateChannel, category)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        replaceDetail(detail.copy(channels = detail.channels + channel)); selectChannel(channel); done(channel)
    }
    /** Web: a changed [category] moves the channel first (its own route), then a changed name or privacy is saved. */
    fun updateChannel(channel: Channel, name: String, privateChannel: Boolean, category: String? = channel.categoryId, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        val token = requireAccountToken()
        val liveCategory = detail.categoryOf(channel)?.id
        if (category != liveCategory) api.setChannelCategory(token, detail.space.id, channel.id, category)
        val updated = (if (name != channel.name || privateChannel != channel.private) api.updateChannel(token, detail.space.id, channel.id, name, privateChannel) else channel)
            .copy(categoryId = category)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        val current = mutable.value.selectedSpace ?: detail
        replaceDetail(current.copy(channels = current.channels.map { if (it.id == channel.id) updated else it }))
        mutable.value = mutable.value.copy(selectedChannel = if (mutable.value.selectedChannel?.id == channel.id) updated else mutable.value.selectedChannel)
        done()
    }
    /** Creates a category, or with [category] renames it and sets its emoji. */
    fun saveCategory(category: ChannelCategory?, name: String, emoji: String?, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val token = requireAccountToken()
        val saved = if (category == null) api.createCategory(token, detail.space.id, name, emoji)
            else api.updateCategory(token, detail.space.id, category.id, name, emoji)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        val current = mutable.value.selectedSpace ?: detail
        val categories = if (current.categories.any { it.id == saved.id }) current.categories.map { if (it.id == saved.id) saved else it }
            else current.categories + saved
        replaceDetail(current.copy(categories = categories)); done()
    }
    /** Its channels stay, listed without a category. */
    fun deleteCategory(category: ChannelCategory, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        api.deleteCategory(requireAccountToken(), detail.space.id, category.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        val current = mutable.value.selectedSpace ?: detail
        replaceDetail(current.copy(
            categories = current.categories.filter { it.id != category.id },
            channels = current.channels.map { if (it.categoryId == category.id) it.copy(categoryId = null) else it },
        ))
        val selected = mutable.value.selectedChannel
        if (selected?.categoryId == category.id) mutable.value = mutable.value.copy(selectedChannel = selected.copy(categoryId = null))
        done()
    }
    fun deleteChannel(channel: Channel, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        api.deleteChannel(requireAccountToken(), detail.space.id, channel.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        VoiceCallService.stopIfChannel(getApplication(), channel.id)
        val channels = detail.channels.filter { it.id != channel.id }
        replaceDetail(detail.copy(channels = channels)); done()
        channels.firstOrNull { it.joined }?.let(::selectChannel) ?: closeChannel(clearPending = true)
    }
    fun addSpaceMember(username: String, done: () -> Unit = {}, failed: (String) -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val member = memberRequest(request, failed) { api.addSpaceMember(requireAccountToken(), detail.space.id, username) } ?: return@launchAction
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        mutable.value = mutable.value.copy(pendingSpaceInvitations = mutable.value.pendingSpaceInvitations.filter { it.id != member.id } + member)
        done()
    }
    /**
     * A profile invitation targets an owned space without changing the open conversation.
     * [already] gets "Member" or "Invited" when the server says it is redundant, before [failed].
     */
    fun inviteToSpace(spaceId: String, username: String, done: () -> Unit, already: (String) -> Unit, failed: (String) -> Unit) = accountRequest(failed) { token, request ->
        val current = mutable.value
        check(current.spaces.any { it.id == spaceId && it.bits(current.account?.id).holds(Permission.CREATE_INVITES) && !it.demo }) { "You can't invite people to this space." }
        val member = try { api.addSpaceMember(token, spaceId, username) }
        catch (error: ApiException) {
            redundantInvitations[error.message]?.let { if (request == accountGeneration) already(it) }
            throw error
        }
        if (request != accountGeneration) return@accountRequest
        if (mutable.value.selectedSpace?.space?.id == spaceId)
            mutable.value = mutable.value.copy(pendingSpaceInvitations = mutable.value.pendingSpaceInvitations.filter { it.id != member.id } + member)
        done()
    }
    fun loadSpaceInvitations() = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val invitations = api.spaceInvitations(requireAccountToken(), detail.space.id).members
        if (context.isCurrent(accountGeneration, mutable.value.selectedSpace))
            mutable.value = mutable.value.copy(pendingSpaceInvitations = invitations)
    }
    fun cancelSpaceInvitation(member: Member) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        api.cancelSpaceInvitation(requireAccountToken(), detail.space.id, member.id)
        if (context.isCurrent(accountGeneration, mutable.value.selectedSpace))
            mutable.value = mutable.value.copy(pendingSpaceInvitations = mutable.value.pendingSpaceInvitations.filter { it.id != member.id })
    }
    private var inviteLinksRevision = 0L

    /** The open space's live invite links, for its owner; a failed load is [failed]'s, beside the links. */
    fun loadInviteLinks(loaded: () -> Unit, failed: (String) -> Unit) {
        val detail = mutable.value.selectedSpace ?: return
        val context = AdminMutationContext(accountGeneration, detail.space.id)
        val revision = inviteLinksRevision
        viewModelScope.launch {
            try {
                val links = api.inviteLinks(requireAccountToken(), detail.space.id).links
                if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) {
                    if (revision == inviteLinksRevision) {
                        mutable.value = mutable.value.copy(inviteLinks = links)
                        loaded()
                    } else loadInviteLinks(loaded, failed)
                }
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) {
                    if (revision == inviteLinksRevision) failed(message(error)) else loadInviteLinks(loaded, failed)
                }
            }
        }
    }
    /** Reuses or prepares this channel's link without changing previously shared links. */
    fun ensureDefaultInviteLink(channelId: String? = null, done: (InviteLink) -> Unit, failed: (String) -> Unit) = if (mutable.value.busy) null else launchAction { request ->
        val detail = mutable.value.selectedSpace ?: return@launchAction
        val context = AdminMutationContext(request, detail.space.id)
        val link = try { api.ensureDefaultInviteLink(requireAccountToken(), detail.space.id, channelId) }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) {
            if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) failed(message(error))
            return@launchAction
        }
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        inviteLinksRevision++
        mutable.value = mutable.value.copy(inviteLinks = listOf(link) + mutable.value.inviteLinks.filter { it.code != link.code })
        done(link)
    }
    /** Atomically replaces only this link; failures leave the displayed link intact. */
    fun regenerateInviteLink(link: InviteLink, done: (InviteLink) -> Unit, failed: (String) -> Unit) = if (mutable.value.busy) null else launchAction { request ->
        val detail = mutable.value.selectedSpace ?: return@launchAction
        val context = AdminMutationContext(request, detail.space.id)
        val replacement = try { api.regenerateInviteLink(requireAccountToken(), detail.space.id, link.code) }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) {
            if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) failed(message(error))
            return@launchAction
        }
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        inviteLinksRevision++
        mutable.value = mutable.value.copy(inviteLinks = listOf(replacement) + mutable.value.inviteLinks.filter { it.code != link.code && it.code != replacement.code })
        done(replacement)
    }
    /** Creates a link for the open space; [done] gets it (now first in the list). */
    fun createInviteLink(channelId: String?, maxAge: Int?, maxUses: Int?, done: (InviteLink) -> Unit, failed: (String) -> Unit) = if (mutable.value.busy) null else launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        val link = formRequest(request, failed) { api.createInviteLink(requireAccountToken(), detail.space.id, channelId, maxAge, maxUses) } ?: return@launchAction
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        inviteLinksRevision++
        mutable.value = mutable.value.copy(inviteLinks = listOf(link) + mutable.value.inviteLinks.filter { it.code != link.code })
        done(link)
    }
    /** The open space's vanity link name (null without one), for its owner. */
    fun loadVanityLink(done: (String?) -> Unit, failed: (String) -> Unit) {
        val detail = mutable.value.selectedSpace ?: return
        val context = AdminMutationContext(accountGeneration, detail.space.id)
        viewModelScope.launch {
            val result = try { api.vanityLink(requireAccountToken(), detail.space.id).code }
            catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) failed(message(error))
                return@launch
            }
            if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) done(result)
        }
    }
    /** Claims [code] as the vanity link, or turns it off when null; [done] gets the name now in effect. */
    fun changeVanityLink(code: String?, done: (String?) -> Unit, failed: (String) -> Unit) = if (mutable.value.busy) null else launchAction { request ->
        val detail = mutable.value.selectedSpace ?: return@launchAction
        val context = AdminMutationContext(request, detail.space.id)
        val result = formRequest(request, failed) {
            val token = requireAccountToken()
            if (code == null) { api.removeVanityLink(token, detail.space.id); VanityLink(null) }
            else api.setVanityLink(token, detail.space.id, code)
        } ?: return@launchAction
        if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) done(result.code)
    }
    /** A link that is already gone (404: revoked elsewhere, expired or used up) leaves the list too. */
    fun revokeInviteLink(link: InviteLink, failed: (String) -> Unit) = if (mutable.value.busy) null else launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        formRequest(request, failed) {
            try { api.revokeInviteLink(requireAccountToken(), detail.space.id, link.code) }
            catch (error: ApiException) { if (error.status != 404) throw error }
            Unit
        } ?: return@launchAction
        if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) {
            inviteLinksRevision++
            mutable.value = mutable.value.copy(inviteLinks = mutable.value.inviteLinks.filter { it.code != link.code })
        }
    }
    fun inviteUrl(code: String): String = api.inviteUrl(code)
    /** What a live invite link shares before joining; an invalid or expired one fails with [INVALID_INVITE_LINK]. */
    fun previewInvite(code: String, done: (InvitePreview) -> Unit, failed: (String) -> Unit) {
        val request = accountGeneration
        viewModelScope.launch {
            try {
                val preview = api.invitePreview(code, accountToken)
                if (request == accountGeneration) done(preview)
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) { if (request == accountGeneration) failed(inviteError(error)) }
        }
    }
    /**
     * Joins with an invite link (or, already a member, just opens the space), refreshes the spaces
     * list and opens the space at the link's channel, else its default.
     */
    fun joinInvite(code: String, done: () -> Unit, failed: (String) -> Unit) = launchAction { request ->
        val token = requireAccountToken()
        val result = try { api.joinInvite(token, code) }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(inviteError(error)); return@launchAction }
        if (request != accountGeneration) return@launchAction
        val list = try { api.spaces(token) } catch (error: CancellationException) { throw error } catch (_: Throwable) { null }
        if (request != accountGeneration) return@launchAction
        val current = mutable.value
        mutable.value = current.copy(
            spaces = list?.spaces?.takeIf { spaces -> spaces.any { it.id == result.space.id } }
                ?: (current.spaces.filter { it.id != result.space.id } + result.space),
            invitations = (list?.invitations ?: current.invitations).filter { it.id != result.space.id },
            limits = list?.limits ?: current.limits,
        )
        done(); selectSpace(result.space.id, result.channelId)
    }
    private fun inviteError(error: Throwable): String =
        if (error is ApiException && error.status == 404) INVALID_INVITE_LINK else message(error)
    /** Best effort, after the spaces list loads: a failure just waits for the next launch. */
    private fun checkOfficialSpace(request: Long) {
        val token = accountToken ?: return
        viewModelScope.launch {
            val official = try { api.officialSpace(token) } catch (error: CancellationException) { throw error } catch (_: Throwable) { return@launch }
            if (request == accountGeneration && official.offer && official.space != null) mutable.value = mutable.value.copy(officialOffer = official)
        }
    }
    /** Closed without answering: the server asks again next launch. */
    fun closeOfficialOffer() { mutable.value = mutable.value.copy(officialOffer = null) }
    /**
     * Join space or Not now, which answers the offer on every device. Joining adds the space to the rail;
     * an account without spaces opens it at its landing channel, anyone else stays where they are.
     */
    fun answerOfficialOffer(join: Boolean, failed: (String) -> Unit) {
        val token = accountToken ?: return
        val account = accountGeneration
        viewModelScope.launch {
            membershipChanges++
            try {
                if (!join) {
                    api.dismissOfficialSpace(token)
                    if (account == accountGeneration) closeOfficialOffer()
                    return@launch
                }
                val result = api.joinOfficialSpace(token)
                if (account != accountGeneration) return@launch
                val current = mutable.value
                val first = current.spaces.none { !it.demo }
                mutable.value = current.copy(officialOffer = null, spaces = current.spaces.filter { it.id != result.space.id } + result.space)
                if (first) selectSpace(result.space.id, result.channelId)
                else mutable.value = mutable.value.copy(error = "You joined ${result.space.name}. Find it in your spaces.")
            } catch (error: CancellationException) { throw error }
            catch (error: Throwable) { if (account == accountGeneration) failed(message(error)) }
            finally { membershipChanges--; membershipRevision++ }
        }
    }
    /** The owner's "Join messages" choice: a public channel, or null for Off; [done] gets the channel now in effect. */
    fun changeJoinChannel(channelId: String?, done: (String?) -> Unit, failed: (String) -> Unit) {
        val detail = mutable.value.selectedSpace ?: return
        val context = AdminMutationContext(accountGeneration, detail.space.id)
        viewModelScope.launch {
            val result = try { api.setJoinChannel(requireAccountToken(), detail.space.id, channelId).channelId }
            catch (error: CancellationException) { throw error }
            catch (error: Throwable) {
                if (context.isCurrent(accountGeneration, mutable.value.selectedSpace)) failed(message(error))
                return@launch
            }
            val selected = mutable.value.selectedSpace ?: return@launch
            if (!context.isCurrent(accountGeneration, selected)) return@launch
            mutable.value = mutable.value.copy(selectedSpace = selected.copy(joinChannelId = result))
            done(result)
        }
    }
    /**
     * Moves the spaces rail to [spaceIds] (top to bottom) at once, then saves it for this account. The revision
     * bump keeps a membership refresh fetched before the move from restoring the old order; one runs again after.
     */
    fun orderSpaces(spaceIds: List<String>) {
        val token = accountToken ?: return
        val current = mutable.value.spaces
        val byId = current.associateBy { it.id }
        val ordered = spaceIds.distinct().mapNotNull(byId::get).let { moved -> moved + current.filter { it !in moved } }
        if (ordered == current) return
        val account = accountGeneration
        membershipRevision++
        mutable.value = mutable.value.copy(spaces = ordered)
        viewModelScope.launch {
            membershipChanges++
            try { api.orderSpaces(token, ordered.map { it.id }) }
            catch (error: CancellationException) { throw error }
            catch (_: Throwable) {
                if (account == accountGeneration) mutable.value = mutable.value.copy(error = "Couldn't save the new order of your spaces.")
            }
            finally { membershipChanges--; membershipRevision++ }
        }
    }
    fun acceptInvitation(invitation: Space, done: () -> Unit = {}) = launchAction { request ->
        val accepted = api.acceptSpaceInvitation(requireAccountToken(), invitation.id)
        if (request != accountGeneration || mutable.value.invitations.none { it.id == invitation.id }) return@launchAction
        mutable.value = mutable.value.copy(
            invitations = mutable.value.invitations.filter { it.id != invitation.id },
            spaces = mutable.value.spaces.filter { it.id != accepted.id } + accepted,
        )
        done(); selectSpace(accepted.id)
    }
    fun declineInvitation(invitation: Space, done: () -> Unit = {}) = launchAction { request ->
        api.declineSpaceInvitation(requireAccountToken(), invitation.id)
        if (request != accountGeneration || mutable.value.invitations.none { it.id == invitation.id }) return@launchAction
        mutable.value = mutable.value.copy(invitations = mutable.value.invitations.filter { it.id != invitation.id })
        done()
    }
    /** [done] runs only after the removal succeeds, so a failed one keeps its confirmation open. */
    fun removeSpaceMember(member: Member, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id)
        api.removeSpaceMember(requireAccountToken(), detail.space.id, member.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        replaceDetail(detail.copy(members = detail.members.filter { it.id != member.id }))
        done()
    }
    /** Starts empty for [channel]: another channel's grants never show, and their late reply is dropped. */
    fun loadChannelGrants(channel: Channel) = launchAction { request ->
        mutable.value = mutable.value.copy(channelGrantsChannelId = channel.id, channelGrants = emptyList(), pendingChannelInvitations = emptyList())
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        val response = if (channel.private) api.channelMembers(requireAccountToken(), detail.space.id, channel.id) else MemberList(emptyList())
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        mutable.value = mutable.value.withChannelGrants(channel.id) { _, _ -> response.members to response.invitations }
    }
    fun addChannelGrant(channel: Channel, username: String, done: () -> Unit = {}, failed: (String) -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        val member = memberRequest(request, failed) { api.addChannelMember(requireAccountToken(), detail.space.id, channel.id, username) } ?: return@launchAction
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        mutable.value = mutable.value.withChannelGrants(channel.id) { members, invitations -> members to invitations.filter { it.id != member.id } + member }
        done()
    }

    /** Web's MemberManager: an add's failure belongs to its form, which keeps the username, not to the screen. */
    private suspend fun <T> memberRequest(request: Long, failed: (String) -> Unit, block: suspend () -> T): T? = try { block() }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(error.message ?: "That request did not work."); null }

    /** Like [memberRequest], with the readable error text: invite-link forms keep their choices on failure. */
    private suspend fun <T> formRequest(request: Long, failed: (String) -> Unit, block: suspend () -> T): T? = try { block() }
        catch (error: CancellationException) { throw error }
        catch (error: Throwable) { if (request == accountGeneration) failed(message(error)); null }

    /** [done] runs only after the removal succeeds, so a failed one keeps its confirmation open. */
    fun removeChannelGrant(channel: Channel, member: Member, done: () -> Unit = {}) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        api.removeChannelMember(requireAccountToken(), detail.space.id, channel.id, member.id)
        if (!context.isCurrent(accountGeneration, mutable.value.selectedSpace)) return@launchAction
        mutable.value = mutable.value.withChannelGrants(channel.id) { members, invitations -> members.filter { it.id != member.id } to invitations }
        done()
    }

    fun cancelChannelInvitation(channel: Channel, member: Member) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        val context = AdminMutationContext(request, detail.space.id, channel.id)
        api.removeChannelMember(requireAccountToken(), detail.space.id, channel.id, member.id)
        if (context.isCurrent(accountGeneration, mutable.value.selectedSpace))
            mutable.value = mutable.value.withChannelGrants(channel.id) { members, invitations -> members to invitations.filter { it.id != member.id } }
    }

    fun joinChannel(channel: Channel) = mutateChannelMembership(channel) {
        api.joinChannel(requireAccountToken(), it.space.id, channel.id)
    }

    fun acceptChannelInvitation(invitation: ChannelInvitation) = mutateChannelMembership(invitation.channel) {
        api.acceptChannelInvitation(requireAccountToken(), it.space.id, invitation.channel.id)
    }

    fun declineChannelInvitation(invitation: ChannelInvitation) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        api.declineChannelInvitation(requireAccountToken(), detail.space.id, invitation.channel.id)
        if (request == accountGeneration && mutable.value.selectedSpace?.space?.id == detail.space.id) refreshSpace(detail.space.id, null)
    }

    fun leaveChannel(channel: Channel) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        api.leaveChannel(requireAccountToken(), detail.space.id, channel.id)
        if (request != accountGeneration || mutable.value.selectedSpace?.space?.id != detail.space.id) return@launchAction
        VoiceCallService.stopIfChannel(getApplication(), channel.id)
        val current = requireNotNull(mutable.value.selectedSpace)
        // Administrators (the owner included) see every private channel, so they keep it.
        val privateLoss = channel.private && !current.space.bits(mutable.value.account?.id).holds(Permission.ADMINISTRATOR)
        val selected = mutable.value.selectedChannel?.id
        replaceDetail(current.copy(channels = current.channels.mapNotNull {
            if (it.id != channel.id) it else if (privateLoss) null else it.copy(joined = false)
        }))
        // Leaving a channel gives up its staged files: they could no longer be sent there.
        dropChannelDrafts(channel.id)
        if (selected == channel.id) { ++generation; closeChannel(clearPending = true) }
        refreshSpace(detail.space.id, if (selected == channel.id && privateLoss) null else selected)
    }

    private fun mutateChannelMembership(channel: Channel, mutation: suspend (SpaceDetail) -> Channel) = launchAction { request ->
        val detail = requireNotNull(mutable.value.selectedSpace)
        mutation(detail)
        if (request == accountGeneration && mutable.value.selectedSpace?.space?.id == detail.space.id) refreshSpace(detail.space.id, channel.id)
    }

    private suspend fun refreshSpace(spaceId: String, preferredChannelId: String?) {
        val account = accountGeneration
        val navigation = generation
        val since = profileEventCount
        val detail = api.space(requireAccountToken(), spaceId)
        if (accountGeneration != account || generation != navigation || mutable.value.selectedSpace?.space?.id != spaceId) return
        ++spaceAccessGeneration
        val preferred = detail.channels.firstOrNull { it.id == preferredChannelId }
        val fallback = detail.channels.firstOrNull { it.joined }
        replaceDetail(detail)
        repairProfiles(detail.members.map { it.profile() }, since)
        (preferred ?: fallback)?.let(::selectChannel) ?: closeChannel(clearPending = true)
    }

    private fun replaceDetail(fresh: SpaceDetail) {
        // A changed channel or space can arrive without bits (older servers, PATCH answers): keep the ones we had.
        val detail = fresh.keepingPermissions(mutable.value.selectedSpace)
        conversationHistories.entries.removeAll { entry ->
            entry.value.space?.id == detail.space.id && detail.channels.none { it.id == entry.key }
        }
        if (openingConversationId != null && mutable.value.selectedSpace?.space?.id == detail.space.id &&
            detail.channels.none { it.id == openingConversationId } && mutable.value.directConversations.none { it.id == openingConversationId }) cancelConversationOpening()
        mutable.value = mutable.value.copy(
            selectedSpace = detail,
            spaces = mutable.value.spaces.map { if (it.id == detail.space.id) detail.space else it },
            voiceRosters = mutable.value.voiceRosters.filterKeys { id -> id.isEmpty() && detail.space.demo || detail.channels.any { it.id == id } || id == mutable.value.selectedDirectId },
            voiceSessionStartedAt = mutable.value.voiceSessionStartedAt.filterKeys { id -> id.isEmpty() && detail.space.demo || detail.channels.any { it.id == id } || id == mutable.value.selectedDirectId },
            deniedVoiceChannels = mutable.value.deniedVoiceChannels.filterTo(mutableSetOf()) { id -> detail.channels.any { it.id == id } },
        )
        val selected = mutable.value.selectedChannel
        if (selected != null && !selected.direct && selected.spaceId == detail.space.id && mutable.value.visit == null &&
            detail.channels.none { it.id == selected.id }) revokeChannel()
        gateway?.watchMedia(mediaChannels(detail), mediaDemo(detail))
        watchVisiblePresence()
    }

    /** Whether a chat request lost access to the open channel. A DM privacy or block refusal
     * keeps the conversation with an inline error instead. Only a 401 means the chat session
     * itself is invalid, so only it retires the session for the next action to replace. */
    private fun lostChannel(error: Throwable): Boolean {
        if (error !is ApiException || directMessageError(error.code) != null) return false
        if (error.status == 401) chatToken = null
        return error.status == 401 || (error.status == 404 && error.message == "channel not found")
    }

    /** Shows Home: its first conversation is ready, failed, or took longer than the cap. */
    private fun finishRestoring() {
        if (mutable.value.restoring) mutable.value = mutable.value.copy(restoring = false)
    }

    private fun revokeChannel() {
        mutable.value.selectedChannel?.id?.let { conversationHistories.remove(it) }
        mutable.value.selectedChannel?.id?.let { VoiceCallService.stopIfChannel(getApplication(), it) }
        // A visit that lost access returns to the Feedback inbox.
        val visiting = mutable.value.visit != null && mutable.value.account?.feedbackTeam == true
        ++generation
        mutable.value.selectedChannel?.id?.let { dropChannelDrafts(it) }
        closeChannel(clearPending = true)
        mutable.value = mutable.value.copy(error = "You no longer have access to this channel.", feedbackShown = visiting)
    }

    private fun closeChannel(
        clearPending: Boolean,
        nextChannel: Channel? = null,
        nextDirectId: String? = null,
        nextVisitUnread: UnreadChannel? = null,
        keepGateway: Boolean = false,
    ) {
        if (clearPending) {
            sendRetry?.cancel()
            restoreQueued(queuedSends)
        }
        cancelConversationOpening()
        ++historyAnchorRequest
        if (!keepGateway) {
            gateway?.close(); gateway = null
            gatewayKey = null
            gatewayStatus?.cancel(); gatewayStatus = null
        }
        gatewayTarget = null
        gatewayPaused = null
        uploadSend?.cancel()
        ++threadRequest
        threadPrefetches.values.forEach { it.cancel() }
        threadPrefetches.clear()
        threadPages.clear()
        threadSubscriptions.clear()
        threadSubscriptionPrefetches.clear()
        ++threadUnreadRevision
        threadUnreadJob?.cancel(); threadUnreadJob = null
        mutable.value = mutable.value.copy(unreadThreads = emptyMap(), markedUnread = null)
        durableReplayCursor = null
        refreshingHistory = false
        typingExpiry?.cancel(); typingExpiry = null; typers.clear()
        // A new conversation starts quiet; the old stream's typing expires on its own.
        typingIdle?.cancel(); typingIdle = null; typingActive = false; typingSent = false
        unloadedReactions.clear()
        emptiedThreads.clear()
        unloadedAttachments.clear()
        unloadedEmbeds.clear()
        if (clearPending) {
            pendingSends.clear()
            // Regular and thread files retain their original destination while uploads carry on.
            // An uncertain send may still commit; do not cancel its files.
            pendingDrafts.forEach { discardDraftFiles(it.key) }
            pendingDrafts = emptyList()
            urlBatch?.cancel(); urlBatch = null; urlQueue.clear(); urlRefresh.reset()
            mutable.value = mutable.value.copy(
                freshAttachmentUrls = emptyMap(), localAttachmentPreviews = emptyMap(),
            )
        }
        cancelEditing()
        reactionWorkers.values.forEach { it.cancel() }
        reactionWorkers.clear(); reactionIntents.clear(); authoritativeReactionMessages.clear()
        reactorCache.clear()
        pinWorkers.values.forEach { it.cancel() }; pinWorkers.clear(); pinSnapshots.clear()
        forwardSnapshots.clear()
        editSnapshots.clear()
        pinSnapshotCursor = null
        presenceTimeout?.cancel(); presenceTimeout = null
        if (!keepGateway) mutablePresence.value = emptyMap()
        mutableTypingAuthors.value = emptyList()
        liveComposerEditText = null
        mutable.value = mutable.value.copy(
            selectedChannel = nextChannel, selectedDirectId = nextDirectId, messages = emptyList(), typingAuthors = emptyList(),
            presenceLoading = if (keepGateway) mutable.value.presenceLoading else false,
            presenceLive = if (keepGateway) mutable.value.presenceLive else false,
            channelVisitUnread = nextVisitUnread,
            visit = null, feedbackShown = false,
            thread = null, threadOnlyRows = emptySet(), replyTargets = emptyMap(), composerEdit = null, composerFocusRequest = null,
            contextStart = null, contextEnd = null, hasMoreMessages = false, hasNewerMessages = false, loadingNewer = false,
            focusedMessageId = null, loadingMessageContext = false, messageContextError = null,
            loadingOlder = false, olderError = null, newerError = null, messagesLoading = false, messagesError = null, refreshError = null,
            voiceRosters = if (keepGateway) mutable.value.voiceRosters else emptyMap(),
            voiceSessionStartedAt = if (keepGateway) mutable.value.voiceSessionStartedAt else emptyMap(),
            gateway = if (keepGateway) GatewayStatus.CONNECTING else GatewayStatus.DISCONNECTED, pendingMessage = if (clearPending) null else mutable.value.pendingMessage,
            reactionSaves = emptyMap(), attachmentProgress = emptyMap(),
            pinnedMessages = emptyList(), pinSaves = emptyMap(),
            pinIntents = emptyMap(), editIntents = emptyMap(),
        )
    }

    private fun invalidate() { ++generation; closeChannel(clearPending = true) }
    private fun requireAccountToken() = checkNotNull(accountToken) { "Sign in required." }
    private fun fail(error: Throwable) { mutable.value = mutable.value.copy(busy = false, error = message(error)) }
    // Display text only: logic compares ApiException's status, code and message, never this.
    private fun message(error: Throwable) = (error as? ApiException)?.code?.let(::directMessageError) ?: friendlyError(error)
    fun clearError() { mutable.value = mutable.value.copy(error = null) }
    /** The empty stage's Message button, when a space has no channels to browse. */
    fun messageSpaceOwner(owner: Member) =
        messageMentioned(owner.id, owner.username, {}) { mutable.value = mutable.value.copy(error = it) }

    private fun launchAccountAction(keepError: Boolean = false, block: suspend (Long) -> Unit) = viewModelScope.launch {
        val request = accountGeneration
        mutable.value = mutable.value.copy(busy = true, error = if (keepError) mutable.value.error else null)
        try { block(request) } catch (error: Throwable) {
            if (request == accountGeneration) mutable.value = mutable.value.copy(busy = false, error = accountMessage(error))
        }
        finally { if (request == accountGeneration) mutable.value = mutable.value.copy(busy = false) }
    }
    private fun launchAction(block: suspend (Long) -> Unit) = viewModelScope.launch {
        val request = accountGeneration
        mutable.value = mutable.value.copy(busy = true, error = null)
        membershipChanges++
        try { block(request) } catch (error: Throwable) { if (request == accountGeneration) fail(error) }
        finally {
            membershipChanges--; membershipRevision++
            if (request == accountGeneration) mutable.value = mutable.value.copy(busy = false)
        }
    }

    override fun onCleared() {
        runCatching { getApplication<Application>().unregisterReceiver(timeZoneChanges) }
        stopIncomingRingAudio()
        gateway?.close()
        profileFeed?.close()
        drafts.flush()
        draftWriter.shutdown()
        ForegroundConversation.id = null
        super.onCleared()
    }

    /** Web's profile save copy (`account/ProfileForm.tsx`). */
    private suspend fun <T> profileRequest(block: suspend () -> T): T = try { block() } catch (error: ApiException) {
        throw ProfileSaveException(when {
            error.code == "profile_changed" -> "Your profile picture changed elsewhere. Discard and reopen to refresh before saving."
            error.status == 409 -> "That username is already taken."
            error.status == 400 -> "Check the username and display name requirements."
            else -> "Your profile could not be saved. Please try again."
        })
    }

    private fun accountMessage(error: Throwable): String = if (error is ProfileSaveException) error.message else when ((error as? ApiException)?.status) {
        400 -> "Enter a valid email address."
        401 -> if ((error as ApiException).attemptsRemaining == 0) "That code can no longer be used. Request a new one."
            else "That code is incorrect or expired. Request a new one if needed."
        429 -> tooManyCodesMessage((error as ApiException).retryAfterSeconds)
        503 -> "Sign-in is temporarily unavailable. Please try again later."
        else -> "Something went wrong. Please try again."
    }

    private companion object {
        const val TYPING_INTERVAL_MS = 500L
        /** Others show typing for 6 s after each start, so a start every 2 s keeps it up. */
        const val TYPING_PULSE_MS = 2_000L
        /** A busy open channel acknowledges its read position at most this often. */
        const val CHANNEL_READ_SPACING_MS = 1_000L
        /** An edited draft saves this long after typing stops (docs/media.md "Draft sync"). */
        const val DRAFT_SAVE_DELAY_MS = 1_000L
        /** The drafts file is written this long after the last change ([scheduleDraftWrite]). */
        const val DRAFT_WRITE_DELAY_MS = 750L
        private const val PENDING_INVITE_URL_KEY = "pending_invite_url"
        private const val PENDING_INVITE_AT_KEY = "pending_invite_at"
        private const val PENDING_INVITE_TTL_MS = 1_800_000L
    }
}

/** A jump (a reply quote, Pins) whose message was deleted before its context loaded. */
internal const val JUMP_DELETED = "That message was deleted."

/** The longest launch keeps the loading screen up while restoring the last conversation. */
internal const val RESTORE_LIMIT_MS = 5_000L

/** The server's redundant-invitation errors -> the profile card's label for that space. */
private val redundantInvitations = mapOf("user already in space" to "Member", "user already invited" to "Invited")

/** Web/Apple: [preferred] when the space has it, else the channel last opened there while still joined, else the first joined channel. */
internal fun spaceLandingChannel(channels: List<Channel>, preferred: String?, remembered: String?): Channel? =
    channels.firstOrNull { it.id == preferred } ?: channels.firstOrNull { it.id == remembered && it.joined } ?: channels.firstOrNull { it.joined }

/** The space's own channel is open (not a DM): choosing the space again changes nothing. */
internal fun showsSpace(state: AppUiState, id: String): Boolean =
    state.selectedDirectId == null && state.visit == null && !state.feedbackShown &&
        state.selectedSpace?.space?.id == id && state.selectedChannel?.spaceId == id

/** [channel] is already open the same way (joined or preview), and not waiting on Try again. */
internal fun showsChannel(state: AppUiState, channel: Channel): Boolean =
    state.selectedDirectId == null && state.visit == null && state.selectedChannel?.id == channel.id && state.selectedChannel.joined == channel.joined && state.messagesError == null && !state.messagesLoading

internal fun mergeDirects(current: List<DirectConversation>, incoming: List<DirectConversation>): List<DirectConversation> =
    (incoming + current).distinctBy { it.id }

private fun maxSeq(first: String, second: String): String =
    runCatching { maxOf(first.toBigInteger(), second.toBigInteger()).toString() }.getOrDefault(second)

/** An opened invite link: [url] as opened, its [code], and [id] to tell repeat openings apart. */
data class InviteLinkRequest(val url: String, val code: String, val id: Long)

/** Home (or Browse) shows for an account with a finished profile, past the launch loading screen. */
internal fun opensInviteLinks(state: AppUiState): Boolean {
    val account = state.account ?: return false
    return account.username != null && account.displayName != null && !state.restoring &&
        (state.screen == SessionScreen.Home || state.screen is SessionScreen.Spaces)
}

internal class ProfileSaveException(override val message: String) : Exception(message)

internal data class AdminMutationContext(val accountGeneration: Long, val spaceId: String? = null, val channelId: String? = null) {
    fun isCurrent(currentAccountGeneration: Long, selected: SpaceDetail?): Boolean =
        accountGeneration == currentAccountGeneration &&
            (spaceId == null || selected?.space?.id == spaceId) &&
            (channelId == null || selected?.channels?.any { it.id == channelId } == true)
}

internal data class VoiceNavigationContext(val generation: Long, val accountEpoch: Long, val callEpoch: Long, val spaceId: String, val channelId: String) {
    fun isCurrent(currentGeneration: Long, currentAccountEpoch: Long, currentCallEpoch: Long, voice: VoiceState): Boolean =
        generation == currentGeneration && accountEpoch == currentAccountEpoch && callEpoch == currentCallEpoch &&
            voice.spaceId == spaceId && voice.channelId == channelId &&
            voice.phase != VoiceState.Phase.IDLE && voice.phase != VoiceState.Phase.FAILED
}

internal data class VoiceDestination(val detail: SpaceDetail, val channel: Channel, val history: ChatHistory)

internal suspend fun readVoiceDestination(api: CaperApi, token: String?, spaces: List<Space>, spaceId: String, channelId: String): VoiceDestination? {
    val space = spaces.firstOrNull { it.id == spaceId } ?: return null
    val detail = api.space(checkNotNull(token), spaceId)
    if (detail.space.id != spaceId) return null
    val channel = detail.channels.firstOrNull { it.id == channelId && it.joined } ?: return null
    val history = api.history(token, channelId)
    return VoiceDestination(detail, channel, history)
}
