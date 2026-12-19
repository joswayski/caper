package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import chat.caper.android.model.DirectConversation
import chat.caper.android.model.UnreadChannel
import java.math.BigInteger

/** The main "Direct messages" list: accepted and outgoing conversations, never incoming requests. */
internal fun mainDirects(conversations: List<DirectConversation>): List<DirectConversation> = conversations.filter { !it.incoming }

/** Incoming message requests, in server order. */
internal fun messageRequests(conversations: List<DirectConversation>): List<DirectConversation> = conversations.filter { it.incoming && it.peer != null }

/** Counts come from messages, not event sequence gaps; the cursor also gates local reads. */
internal fun directUnread(conversation: DirectConversation): Boolean = !conversation.incoming && !conversation.blocked &&
    (conversation.unreadCount == null || conversation.unreadCount > 0) &&
    runCatching { BigInteger(conversation.lastSeq) > BigInteger(conversation.readSeq) }.getOrDefault(false)

/** Account ids whose messages collapse for you: never yourself or a guest. */
internal fun collapsesFor(message: ChatMessage, blocked: Set<String>, selfId: String?): Boolean =
    !message.author.isGuest && message.author.id != selfId && message.author.id in blocked

/**
 * Do not invent a boundary at a truncated latest page. Older paging can reveal it later.
 * A "joined the space" line is never the boundary: it never counts as unread.
 */
internal fun channelNewMessagesId(messages: List<ChatMessage>, entry: UnreadChannel?, hasOlder: Boolean, blocked: Set<String>, selfId: String?): String? {
    val read = entry?.readSeq?.toBigIntegerOrNull() ?: return null
    val last = entry.lastSeq.toBigIntegerOrNull() ?: return null
    val first = messages.firstOrNull()?.seq?.toBigIntegerOrNull() ?: return null
    if (hasOlder && first > read + BigInteger.ONE) return null
    return messages.firstOrNull {
        val seq = it.seq.toBigIntegerOrNull() ?: read
        seq > read && seq <= last && it.deletedAt == null && !isJoin(it) && it.author.id != selfId && !collapsesFor(it, blocked, selfId)
    }?.id
}

/** One timeline row: a visible message, or a run of consecutive blocked messages. */
internal sealed interface TimelineEntry {
    val first: ChatMessage
    val last: ChatMessage
    data class Shown(val message: ChatMessage) : TimelineEntry {
        override val first get() = message
        override val last get() = message
    }
    /** [key] is the run's first message id; [revealed] runs list their messages under a Hide row. */
    data class BlockedRun(val key: String, val messages: List<ChatMessage>, val revealed: Boolean) : TimelineEntry {
        override val first get() = messages.first()
        override val last get() = messages.last()
    }
}

/** Collapses each run of consecutive blocked-author messages into one row. */
internal fun groupBlocked(messages: List<ChatMessage>, blocked: Set<String>, selfId: String?, revealed: Set<String>): List<TimelineEntry> {
    if (blocked.isEmpty()) return messages.map { TimelineEntry.Shown(it) }
    val entries = mutableListOf<TimelineEntry>()
    var run = mutableListOf<ChatMessage>()
    fun flush() {
        if (run.isEmpty()) return
        val key = run.first().id
        entries += TimelineEntry.BlockedRun(key, run, key in revealed)
        run = mutableListOf()
    }
    messages.forEach { message ->
        if (collapsesFor(message, blocked, selfId)) run += message
        else { flush(); entries += TimelineEntry.Shown(message) }
    }
    flush()
    return entries
}

internal fun blockedRunLabel(count: Int): String = if (count == 1) "1 blocked message" else "$count blocked messages"

internal const val DM_NOT_ACCEPTED = "dm_not_accepted"
internal const val DM_BLOCKED = "dm_blocked"
internal const val DM_REVIEW_ACCOUNT = "dm_review_account"

/** Copy for the DM privacy and block errors; null for anything else. */
internal fun directMessageError(code: String?): String? = when (code) {
    DM_NOT_ACCEPTED -> "This person isn't accepting direct messages."
    DM_BLOCKED -> "You blocked this person. Unblock them to message them."
    DM_REVIEW_ACCOUNT -> "We got complaints from a few people, so this review account can only message the Caper team. Please message @grok."
    else -> null
}

/** The DM privacy choices, in display order: value, label, optional explanation. */
internal val directPrivacyOptions = listOf(
    Triple("anyone", "Anyone", "New conversations start as message requests."),
    Triple("spaces", "People in my spaces", null),
    Triple("nobody", "No one new", "Existing conversations stay open."),
)

/** How to request account deletion, linked from Privacy settings (Google Play requires an in-app path). */
internal const val DELETE_ACCOUNT_URL = "https://caper.chat/privacy#delete-account"

/** Public legal pages, linked from Settings → About. */
internal const val PRIVACY_URL = "https://caper.chat/privacy"
internal const val TERMS_URL = "https://caper.chat/terms"
