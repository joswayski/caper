package chat.caper.android.data

import chat.caper.android.model.CustomEmoji
import chat.caper.android.model.TolerantCustomEmojiSerializer
import kotlinx.serialization.Serializable

@Serializable data class ActivityItem(
    val id: String, val kind: String, val actorId: String, val actorName: String,
    val avatarId: Int? = null, val body: String, val createdAt: String, val unread: Boolean,
    val spaceId: String? = null, val spaceName: String? = null,
    val channelId: String? = null, val channelName: String? = null,
    val conversationId: String? = null, val messageId: String? = null,
    val threadRootId: String? = null, val emoji: String? = null,
    /** A reaction's custom emoji (`emoji` is `custom:{id}`); null for standard emoji, older servers and malformed ones. */
    @Serializable(with = TolerantCustomEmojiSerializer::class) val customEmoji: CustomEmoji? = null,
) {
    /** A reaction's emoji as text: the glyph, or `:name:` for a custom emoji. */
    val reactionText: String get() = emoji?.takeIf { it.isNotEmpty() }?.let { reactionLabel(it, customEmoji) }.orEmpty()
    val canReply: Boolean get() = kind in setOf("message", "mention", "reply", "reaction") &&
        !messageId.isNullOrEmpty() && !(conversationId ?: channelId).isNullOrEmpty()
    val draftKey: String get() = "inbox:" + listOf(id, conversationId ?: channelId.orEmpty(), messageId.orEmpty(), threadRootId.orEmpty())
        .joinToString("") { "${it.length}:$it" }
    val replyLabel: String get() = if (threadRootId != null) "Reply in thread" else if (conversationId != null) "Reply in DM" else "Reply in #${channelName ?: "channel"}"
}
@Serializable data class ActivityPage(val items: List<ActivityItem>, val nextCursor: String? = null, val unreadCount: Int)
@Serializable data class ActivityRead(val unreadCount: Int)
/** A notification's Reply or Mark as read: the account's new badge count, and the reply's ID. */
@Serializable data class NotificationActionResult(val badgeCount: Int, val messageId: String? = null)

internal enum class ActivityFilter(val wire: String, val label: String) {
    All("all", "All"), Dms("dms", "DMs"), Mentions("mentions", "Mentions"),
    Threads("threads", "Threads"), Reactions("reactions", "Reactions"), Invitations("invitations", "Invitations")
}
internal data class ActivityInboxState(
    val items: List<ActivityItem> = emptyList(), val cursor: String? = null, val unreadCount: Int = 0,
    val filter: ActivityFilter = ActivityFilter.All, val unreadOnly: Boolean = true,
    val loading: Boolean = false, val error: String? = null,
    /**
     * The current filter and unread choice has answered at least once (a page or an error). Background polls keep
     * it, so the sheet shows its loading bar only before the first answer and its empty state only after it.
     */
    val loaded: Boolean = false,
    val expanded: Map<String, ActivityItem> = emptyMap(),
    /** The row whose open is in flight; a second open waits for it. */
    val opening: String? = null,
    /** Mark-reads and opens in flight; automatic polling waits for them. */
    val busy: Int = 0,
    /** The previous filter's rows, kept in place (dimmed and inert) until the new page arrives. */
    val stale: Boolean = false,
    /** Reactions on an item's message after you reacted from the inbox, by item ID. */
    val reactions: Map<String, List<chat.caper.android.model.MessageReaction>> = emptyMap(),
    /** Items whose reaction save is in flight. */
    val reacting: Set<String> = emptySet(),
    /** "Reply sent", "Reaction added" and similar confirmations, by item ID. */
    val statuses: Map<String, String> = emptyMap(),
) {
    val visibleItems: List<ActivityItem> get() = (items + expanded.values.filter { pinned -> items.none { it.id == pinned.id } }).sortedByDescending { it.createdAt }
}

/** The server's limit for one read request, and so the largest group. */
internal const val ACTIVITY_GROUP_MAX = 100

/** A run of neighbouring inbox items shown as one row (newest first); see [groupActivity]. */
internal data class ActivityGroup(val items: List<ActivityItem>) {
    init { require(items.isNotEmpty()) }
    val newest: ActivityItem get() = items.first()
    /** Opening the row lands here, where the run starts. */
    val oldest: ActivityItem get() = items.last()
    /** Stable identity (list key, expanded state): the newest item's ID. */
    val id: String get() = newest.id
    val ids: List<String> get() = items.map { it.id }
    val unread: Boolean get() = items.any { it.unread }
    /** "A", "A and B", or "A and N others", by distinct actor name, newest actor first. */
    val nameLine: String get() {
        val names = items.map { it.actorName }.distinct()
        return when (names.size) {
            1 -> names[0]
            2 -> "${names[0]} and ${names[1]}"
            else -> "${names[0]} and ${names.size - 1} others"
        }
    }
    /** A reaction row's distinct emoji, newest first, with each custom emoji's details. */
    val reactions: List<Pair<String, CustomEmoji?>> get() = items.filter { it.kind == "reaction" && !it.emoji.isNullOrEmpty() }
        .distinctBy { it.emoji }.map { it.emoji.orEmpty() to it.customEmoji }
    /** The line in place of the description; a single item keeps today's description (none for messages). */
    val summary: String? get() = if (items.size == 1) when (newest.kind) {
        "reaction" -> "Reacted ${newest.reactionText} to your message"
        "direct.request" -> "Wants to send you messages"
        "space.invitation" -> "Invited you to a space"
        "channel.invitation" -> "Invited you to a private channel"
        else -> null
    } else when (newest.kind) {
        "message" -> "${items.size} messages"
        "reply" -> "${items.size} replies"
        "mention" -> "Mentioned you ${items.size} times"
        "reaction" -> "Reacted ${reactions.joinToString(" ") { reactionLabel(it.first, it.second) }} to your message"
        else -> null
    }
}

/** Items with the same key may share a row; null never groups. */
internal fun activityGroupKey(item: ActivityItem): String? = when (item.kind) {
    "message", "reply", "mention" -> listOf(item.kind, item.conversationId ?: item.channelId.orEmpty(), item.threadRootId.orEmpty(), item.unread.toString())
    "reaction" -> listOf("reaction", item.messageId.orEmpty(), item.unread.toString())
    else -> null
}?.joinToString("") { "${it.length}:$it" }

/** Merges each item into the group right before it when keys match and that group has room; the order never changes. */
internal fun groupActivity(items: List<ActivityItem>): List<ActivityGroup> {
    val groups = mutableListOf<MutableList<ActivityItem>>()
    var previous: String? = null
    for (item in items) {
        val key = activityGroupKey(item)
        val last = groups.lastOrNull()
        if (key != null && key == previous && last != null && last.size < ACTIVITY_GROUP_MAX) last += item
        else groups += mutableListOf(item)
        previous = key
    }
    return groups.map { ActivityGroup(it) }
}
