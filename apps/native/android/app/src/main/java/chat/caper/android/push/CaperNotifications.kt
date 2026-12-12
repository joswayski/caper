package chat.caper.android.push

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.compose.ui.graphics.toArgb
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.graphics.drawable.IconCompat
import androidx.core.graphics.drawable.toBitmap
import chat.caper.android.MainActivity
import chat.caper.android.R
import chat.caper.android.caperAvatarResources
import chat.caper.android.data.ApiException
import chat.caper.android.data.CaperApi
import chat.caper.android.data.TokenStore
import chat.caper.android.data.dndActive
import chat.caper.android.ui.Terracotta
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow

/** The DM or channel on screen while the app is in the foreground; its pushes show no notification. */
internal object ForegroundConversation {
    @Volatile var id: String? = null
}

/**
 * The account's Do Not Disturb `pausedUntil`, kept on disk so pushes that arrive while the app
 * isn't running are also held back. The server stops sending them while paused; this covers
 * pushes already in flight and the time before the next settings refresh.
 */
internal object DoNotDisturbGate {
    private const val PREFS = "do_not_disturb"
    private const val PAUSED_UNTIL = "pausedUntil"

    fun set(context: Context, pausedUntil: String?) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().apply {
            if (pausedUntil == null) remove(PAUSED_UNTIL) else putString(PAUSED_UNTIL, pausedUntil)
        }.apply()
    }

    fun active(context: Context, now: java.time.Instant = java.time.Instant.now()): Boolean =
        dndActive(context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(PAUSED_UNTIL, null), now)
}

/** Message pushes received while the app runs, shown or not: the open app refreshes unread state from them. */
internal object PushActivity {
    val received = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
}

/** Message notifications: one per DM or channel, tagged with its ID, in MessagingStyle. */
internal object CaperNotifications {
    const val EXTRA_CONVERSATION_ID = "conversationId"
    const val EXTRA_SPACE_ID = "spaceId"
    const val EXTRA_CHANNEL_ID = "channelId"
    const val EXTRA_KIND = "kind"
    const val EXTRA_MESSAGE_ID = "messageId"
    const val EXTRA_THREAD_ROOT_ID = "threadRootId"
    private const val NOTIFICATION_ID = 1
    private const val MESSAGE_IDS = "chat.caper.android.messageIds"
    /** On each MessagingStyle line: the message it shows, so a retraction removes exactly that line. */
    private const val LINE_MESSAGE_ID = "chat.caper.android.messageId"
    /** On each line: the thread it replies in, so Mark as read reads every thread it shows. */
    private const val LINE_THREAD_ROOT_ID = "chat.caper.android.threadRootId"
    const val ACTION_REPLY = "chat.caper.android.action.REPLY"
    const val ACTION_MARK_READ = "chat.caper.android.action.MARK_READ"
    const val KEY_REPLY = "chat.caper.android.reply"
    private const val MEDIA_FILES = "chat.caper.android.notificationMedia"
    private const val HAS_THREADS = "chat.caper.android.hasThreads"
    private const val MAX_MESSAGES = 25
    // Notification extras cross Binder: retain a bounded identity history, not
    // every unread message in a busy channel indefinitely. The badge caps here.
    private const val MAX_COUNTED_MESSAGES = 1_000
    // cancelAll (sign-out) invalidates every in-flight notification; cancel(tag) only its own conversation's.
    private var generation = 0L
    private val tagGenerations = HashMap<String, Long>()
    private val retractions = RecentRetractions()
    // notify() is asynchronous: a second push/retraction must see our last write,
    // not the system's previous snapshot. After a process restart extras restore it.
    private val pendingPosts = HashMap<String, Pair<Long, Notification>>()

    private fun prunePendingPosts(now: Long) {
        pendingPosts.entries.removeAll { now - it.value.first >= 5_000L }
    }

    private fun currentNotification(manager: NotificationManager, tag: String): Notification? {
        val now = android.os.SystemClock.elapsedRealtime()
        prunePendingPosts(now)
        pendingPosts[tag]?.let { (_, notification) -> return notification }
        return manager.activeNotifications.firstOrNull { it.tag == tag && it.id == NOTIFICATION_ID }?.notification
    }

    private fun post(manager: NotificationManager, tag: String, notification: Notification) {
        val now = android.os.SystemClock.elapsedRealtime()
        prunePendingPosts(now)
        manager.notify(tag, NOTIFICATION_ID, notification)
        pendingPosts[tag] = now to notification
    }

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val legacyCalls = manager.getNotificationChannel(LEGACY_CALLS_CHANNEL)
        manager.createNotificationChannels(pushChannels.map { (id, name) ->
            NotificationChannel(id, name, if (id == CHANNEL_MESSAGES_CHANNEL) NotificationManager.IMPORTANCE_DEFAULT else NotificationManager.IMPORTANCE_HIGH)
                .apply {
                    setShowBadge(true)
                    if (id == CALLS_CHANNEL) {
                        setSound(Settings.System.DEFAULT_RINGTONE_URI, AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                        // Calls someone turned off stay off on the ringing channel.
                        if (legacyCalls?.importance == NotificationManager.IMPORTANCE_NONE) importance = NotificationManager.IMPORTANCE_NONE
                    }
                }
        })
        if (legacyCalls != null) manager.deleteNotificationChannel(LEGACY_CALLS_CHANNEL)
    }

    fun show(context: Context, payload: PushPayload) {
        if (payload.messageId in retractions) return
        val epoch = synchronized(this) { generation to tagGenerations[payload.tag] }
        val session = TokenStore(context).read()
        val prepared = NotificationAttachment.load(context, payload.attachment)
        synchronized(this) {
            if (epoch != (generation to tagGenerations[payload.tag]) || session != TokenStore(context).read() || !PushRegistration.enabled(context) ||
                ForegroundConversation.id == payload.tag || payload.messageId in retractions) {
                prepared?.delete()
                return
            }
            val media = prepared?.let { file ->
                val directory = File(context.cacheDir, "notification-media").apply { mkdirs() }
                val published = File(directory, file.name)
                if (file.renameTo(published)) published else { file.delete(); null }
            }
            if (!present(context, payload, media)) media?.delete()
        }
    }

    private fun present(context: Context, payload: PushPayload, media: File?): Boolean {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return false
        val manager = context.getSystemService(NotificationManager::class.java)
        createChannels(context)
        val current = currentNotification(manager, payload.tag)
        val seen = current?.extras?.getStringArrayList(MESSAGE_IDS).orEmpty()
        // FCM can deliver a message twice.
        if (payload.messageId in seen) return false
        // New messages join the conversation's notification.
        val style = current?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it) }
            ?: NotificationCompat.MessagingStyle(Person.Builder().setName("You").build())
        val avatar = payload.senderAvatarId?.let { index ->
            ContextCompat.getDrawable(context, caperAvatarResources[index])?.toBitmap(128, 128)
        }
        val sender = Person.Builder().setName(payload.sender).setKey(payload.senderId)
            .setIcon(avatar?.let(IconCompat::createWithBitmap)).build()
        val message = NotificationCompat.MessagingStyle.Message(payload.body, System.currentTimeMillis(), sender)
        message.extras.putString(LINE_MESSAGE_ID, payload.messageId)
        payload.threadRootId?.let { message.extras.putString(LINE_THREAD_ROOT_ID, it) }
        if (media != null) message.setData("image/png", FileProvider.getUriForFile(context, "${context.packageName}.notification-media", media))
        style.setConversationTitle(payload.conversationTitle).setGroupConversation(payload.groupConversation).addMessage(message)
        // The data URI keeps each conversation's PendingIntent (and its extras) separate.
        val open = Intent(context, MainActivity::class.java).setData(Uri.fromParts("caper", payload.tag, null))
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (payload.conversationId != null) open.putExtra(EXTRA_CONVERSATION_ID, payload.conversationId)
        else open.putExtra(EXTRA_SPACE_ID, payload.spaceId).putExtra(EXTRA_CHANNEL_ID, payload.channelId)
        // A `feedback` tap opens the visit view at the message and its thread (the latest message wins).
        open.putExtra(EXTRA_KIND, payload.kind)
        if (payload.kind != "voice.started") open.putExtra(EXTRA_MESSAGE_ID, payload.messageId)
        payload.threadRootId?.let { open.putExtra(EXTRA_THREAD_ROOT_ID, it) }
        val pending = PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val dismiss = PendingIntent.getBroadcast(context, 0,
            Intent(context, NotificationDismissReceiver::class.java).setData(Uri.fromParts("caper-dismiss", payload.tag, null)),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val files = (current?.extras?.getStringArrayList(MEDIA_FILES).orEmpty() + listOfNotNull(media?.name)).takeLast(MAX_MESSAGES)
        val notification = NotificationCompat.Builder(context, payload.channel)
            .setSmallIcon(R.drawable.ic_caper_notification).setColor(Terracotta.toArgb())
            .setLargeIcon(avatar)
            .setStyle(if (payload.consent) NotificationCompat.BigTextStyle().bigText(payload.body) else style).setContentTitle(payload.title).setContentText(payload.body)
            .setCategory(if (payload.consent) NotificationCompat.CATEGORY_EVENT else NotificationCompat.CATEGORY_MESSAGE).setContentIntent(pending).setAutoCancel(true)
            .setDeleteIntent(dismiss).setTimeoutAfter(86_400_000)
            .setNumber((seen.size + 1).coerceAtMost(MAX_COUNTED_MESSAGES))
            .addExtras(Bundle().apply {
                // Keep identity/count independent of MessagingStyle's 25 visible lines.
                putStringArrayList(MESSAGE_IDS, ArrayList((seen + payload.messageId).takeLast(MAX_COUNTED_MESSAGES)))
                putStringArrayList(MEDIA_FILES, ArrayList(files))
                putBoolean(HAS_THREADS, payload.threadRootId != null || current?.extras?.getBoolean(HAS_THREADS) == true)
                if (!payload.consent && payload.kind != "feedback" && payload.spaceId != null) putString(EXTRA_CHANNEL_ID, payload.channelId)
            })
            .apply { if (payload.actionable) addActions(context, payload.tag) }
            .build()
        post(manager, payload.tag, notification)
        // notify() enqueues asynchronously; activeNotifications can still be the old list.
        cleanup(context, files)
        return true
    }

    /**
     * Reply (inline, with the system's text field) and Mark as read. Both act on the lines the
     * notification shows when tapped, never on extras captured when it was posted.
     */
    private fun NotificationCompat.Builder.addActions(context: Context, tag: String) {
        fun intent(action: String) = Intent(context, NotificationActionReceiver::class.java).setAction(action)
            .setData(Uri.fromParts("caper-action", tag, null))
        // RemoteInput fills the intent in, so this one must stay mutable.
        val reply = PendingIntent.getBroadcast(context, 0, intent(ACTION_REPLY),
            PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val read = PendingIntent.getBroadcast(context, 0, intent(ACTION_MARK_READ), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        addAction(NotificationCompat.Action.Builder(R.drawable.lucide_reply, "Reply", reply)
            .addRemoteInput(RemoteInput.Builder(KEY_REPLY).setLabel("Reply").build())
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY).setShowsUserInterface(false).build())
        addAction(NotificationCompat.Action.Builder(R.drawable.lucide_check, "Mark as read", read)
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ).setShowsUserInterface(false).build())
    }

    /** What a tap on an action answers or reads: the newest line, and the newest line of each thread shown. */
    private class Targets(val reply: String, val read: List<String>)

    @Synchronized
    private fun targets(context: Context, tag: String): Targets? {
        val current = currentNotification(context.getSystemService(NotificationManager::class.java), tag) ?: return null
        val lines = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(current)?.messages.orEmpty()
            .filter { it.extras.getString(LINE_MESSAGE_ID) != null }
        val reply = lines.lastOrNull()?.extras?.getString(LINE_MESSAGE_ID) ?: return null
        val read = lines.groupBy { it.extras.getString(LINE_THREAD_ROOT_ID) }.values.mapNotNull { it.last().extras.getString(LINE_MESSAGE_ID) }
        return Targets(reply, read)
    }

    /**
     * Runs a notification action with the saved session, while the app is closed too. Mark as
     * read clears the notification once the server has read it. A reply joins the conversation
     * as your own line, silently; one that could not be sent says so in its place.
     */
    suspend fun act(context: Context, tag: String, action: String?, text: String?) {
        val token = TokenStore(context).read() ?: return
        if (!PushRegistration.enabled(context)) return
        val targets = targets(context, tag) ?: return
        val api = CaperApi()
        when (action) {
            ACTION_MARK_READ -> {
                val read = runCatching { targets.read.forEach { retrying { api.readFromNotification(token, it) } } }
                if (read.isSuccess && TokenStore(context).read() == token) cancel(context, tag)
            }
            ACTION_REPLY -> {
                val reply = text?.trim().orEmpty()
                if (reply.isEmpty()) { repost(context, tag, null); return }
                // One ID for every attempt: a retry after a lost response never sends twice.
                val clientMessageId = UUID.randomUUID().toString()
                val sent = runCatching { retrying { api.replyFromNotification(token, targets.reply, clientMessageId, reply) } }.isSuccess
                if (TokenStore(context).read() == token) repost(context, tag, if (sent) reply else "Couldn’t send “$reply”. Open Caper to try again.")
            }
        }
        // A running app refreshes unread state and its badge.
        PushActivity.received.tryEmit(Unit)
    }

    /** One retry for a dropped connection, never for the server's answer (a block, lost access). */
    private suspend fun <T> retrying(block: suspend () -> T): T = try { block() } catch (error: IOException) {
        if (error is ApiException) throw error
        block()
    }

    /** Re-posts a conversation's notification without alerting, with your reply added; this also ends the reply spinner. */
    @Synchronized
    private fun repost(context: Context, tag: String, line: String?) {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val manager = context.getSystemService(NotificationManager::class.java)
        val current = currentNotification(manager, tag) ?: return
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(current) ?: return
        if (line != null) style.addMessage(NotificationCompat.MessagingStyle.Message(line, System.currentTimeMillis(), null as Person?))
        post(manager, tag, NotificationCompat.Builder(context, current).setStyle(style).setOnlyAlertOnce(true).build())
    }

    /**
     * Takes a deleted message's line back out of its conversation's notification and re-posts
     * the rest without sound, vibration or heads-up, or clears it when no line is left. The ID
     * is remembered either way, so an original that arrives late is never shown.
     */
    @Synchronized
    fun retract(context: Context, retraction: PushRetraction) {
        retractions.add(retraction.messageId)
        val manager = context.getSystemService(NotificationManager::class.java)
        val current = currentNotification(manager, retraction.tag) ?: return
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(current) ?: return
        val seen = current.extras.getStringArrayList(MESSAGE_IDS).orEmpty()
        if (retraction.messageId !in seen) return
        val line = retractedLine(style.messages.map { it.extras.getString(LINE_MESSAGE_ID) }, seen, retraction.messageId)
        if (line != null) style.messages.removeAt(line)
        val remaining = seen - retraction.messageId
        if (remaining.isEmpty()) {
            cancel(context, retraction.tag)
            return
        }
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val files = current.extras.getStringArrayList(MEDIA_FILES).orEmpty().filter { name -> style.messages.any { it.dataUri?.lastPathSegment == name } }
        // The recovered builder keeps the channel, title, intents and timeout; an update that only
        // alerts once is silent because the notification is already showing.
        val notification = NotificationCompat.Builder(context, current)
            .setStyle(style)
            .setContentText(style.messages.lastOrNull()?.text ?: "${remaining.size} unread messages").setOnlyAlertOnce(true)
            .setNumber(remaining.size)
            .addExtras(Bundle().apply {
                putStringArrayList(MESSAGE_IDS, ArrayList(seen - retraction.messageId))
                putStringArrayList(MEDIA_FILES, ArrayList(files))
            })
            .build()
        post(manager, retraction.tag, notification)
        cleanup(context, files)
    }

    /**
     * A badge sync ([PushBadgeSync]), while the app is closed too: reloads unread channels and DMs with
     * the saved session and clears notifications of conversations read elsewhere, as the foreground poll does.
     */
    suspend fun reconcileRead(context: Context) {
        val token = TokenStore(context).read() ?: return
        if (!PushRegistration.enabled(context)) return
        val api = CaperApi()
        val snapshotStartedAt = System.currentTimeMillis()
        val (unread, directs) = coroutineScope {
            val unread = async { runCatching { api.unreadSpaces(token) }.getOrNull() }
            val directs = async { runCatching { api.directConversations(token) }.getOrNull() }
            unread.await() to directs.await()
        }
        // Signed out or switched accounts meanwhile: the answers describe another session.
        if (TokenStore(context).read() != token || !PushRegistration.enabled(context)) return
        unread?.let { reconcileReadChannels(context, it.spaces.flatMap { space -> space.channels.map { channel -> channel.id } }.toSet(), snapshotStartedAt) }
        directs?.conversations?.filter { it.readSeq == it.lastSeq }?.forEach { reconcileReadDirect(context, it.id, snapshotStartedAt) }
    }

    /** Reconciles top-level channels from the foreground unread poll, without inventing alerts. */
    @Synchronized
    fun reconcileReadChannels(context: Context, unread: Set<String>, snapshotStartedAt: Long) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val tags = manager.activeNotifications.mapNotNull { it.tag }.toSet() + pendingPosts.keys
        tags.forEach { tag ->
            val notification = currentNotification(manager, tag) ?: return@forEach
            val channel = notification.extras.getString(EXTRA_CHANNEL_ID) ?: return@forEach
            if (channel !in unread && notification.`when` < snapshotStartedAt && !notification.extras.getBoolean(HAS_THREADS)) cancel(context, tag)
        }
    }

    /** Reconciles fully read DMs from the foreground account poll, without inventing alerts. */
    @Synchronized
    fun reconcileReadDirect(context: Context, tag: String, snapshotStartedAt: Long) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val notification = currentNotification(manager, tag) ?: return
        // A response cannot clear a push that arrived after its request started.
        // Top-level readSeq says nothing about replies' separate read markers.
        if (notification.`when` < snapshotStartedAt && !notification.extras.getBoolean(HAS_THREADS)) cancel(context, tag)
    }

    private val cleanupScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private fun scheduleCleanup(context: Context, pending: List<String> = emptyList()) {
        val app = context.applicationContext
        cleanupScope.launch { cleanup(app, pending) }
    }

    /** Clears a conversation's notification once it is on screen. */
    fun cancel(context: Context, tag: String) {
        synchronized(this) {
            tagGenerations[tag] = (tagGenerations[tag] ?: 0L) + 1
            pendingPosts.remove(tag)
        }
        context.getSystemService(NotificationManager::class.java).cancel(tag, NOTIFICATION_ID)
        scheduleCleanup(context)
    }

    /** Clears every message notification, never the voice call's. */
    fun cancelAll(context: Context) {
        val pendingTags = synchronized(this) {
            generation++
            tagGenerations.clear()
            pendingPosts.keys.toList().also { pendingPosts.clear() }
        }
        val manager = context.getSystemService(NotificationManager::class.java)
        pendingTags.forEach { manager.cancel(it, NOTIFICATION_ID) }
        val channels = pushChannels.map { it.first }.toSet()
        manager.activeNotifications.filter { it.notification.channelId in channels }.forEach { manager.cancel(it.tag, it.id) }
        scheduleCleanup(context)
    }

    @Synchronized
    fun cleanup(context: Context, pending: List<String> = emptyList()) {
        val retained = context.getSystemService(NotificationManager::class.java).activeNotifications
            .flatMap { it.notification.extras.getStringArrayList(MEDIA_FILES).orEmpty() }.toSet() + pending
        File(context.cacheDir, "notification-media").listFiles()?.filter {
            it.name !in retained || System.currentTimeMillis() - it.lastModified() > 86_400_000
        }?.forEach { it.delete() }
    }

    @Synchronized
    fun dismissed(context: Context, tag: String?) {
        if (tag != null) {
            pendingPosts.remove(tag)
            tagGenerations[tag] = (tagGenerations[tag] ?: 0L) + 1
        }
        cleanup(context)
    }
}

/** Reply and Mark as read from a message notification, without opening the app. */
class NotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val tag = intent.data?.schemeSpecificPart ?: return
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(CaperNotifications.KEY_REPLY)?.toString()
        val pending = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try { CaperNotifications.act(context.applicationContext, tag, intent.action, text) } finally { pending.finish() }
        }
    }
}

/** System dismissal/timeout releases the app-private thumbnail after the OS used it. */
class NotificationDismissReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val tag = intent.data?.schemeSpecificPart
        val pending = goAsync()
        val app = context.applicationContext
        CoroutineScope(Dispatchers.IO).launch {
            try { CaperNotifications.dismissed(app, tag) } finally { pending.finish() }
        }
    }
}
