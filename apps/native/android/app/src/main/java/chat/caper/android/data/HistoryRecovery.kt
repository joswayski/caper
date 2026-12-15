package chat.caper.android.data

import chat.caper.android.model.ChatHistory
import chat.caper.android.model.ChatMessage
import java.math.BigInteger

/** Retains paginated history only when refresh proves that no unapplied event was a reaction or file update. */
internal fun recoverHistory(
    retained: List<ChatMessage>,
    retainedHasMore: Boolean,
    appliedCursor: String,
    refreshed: ChatHistory,
): ChatHistory {
    val refreshedFirst = refreshed.messages.firstOrNull() ?: return refreshed
    val applied = BigInteger(appliedCursor)
    val refreshedCursor = BigInteger(refreshed.cursor)
    val canRetain = refreshedCursor == applied || accountsForMissingEvents(refreshed.messages, applied, refreshedCursor)

    val retainedOlderPrefix = canRetain && retained.firstOrNull()?.let {
        BigInteger(it.seq) < BigInteger(refreshedFirst.seq)
    } == true
    val retainedById = retained.associateBy { it.id }
    val byId = LinkedHashMap<String, ChatMessage>()
    if (canRetain) byId.putAll(retainedById)
    // Refreshed metadata wins, but never regress newer live edits, deletes, pins,
    // forwards, embeds, reactions, attachments, or ended calls already applied locally.
    refreshed.messages.forEach { fresh ->
        val old = retainedById[fresh.id]
        if (old == null) {
            byId[fresh.id] = fresh
            return@forEach
        }
        var merged = fresh
        val oldReaction = old.reactionSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        val freshReaction = fresh.reactionSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        if (oldReaction > freshReaction) {
            merged = merged.copy(reactions = old.reactions, reactionSeq = old.reactionSeq)
        }
        val oldPin = old.pinSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        val freshPin = merged.pinSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        if (oldPin > freshPin) {
            merged = merged.copy(pin = old.pin, pinSeq = old.pinSeq)
        }
        val oldForward = old.forwardSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        val freshForward = merged.forwardSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        if (oldForward > freshForward) {
            merged = merged.copy(forward = old.forward, forwardSeq = old.forwardSeq)
        }
        val oldEdit = old.editSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        val freshEdit = merged.editSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
        val oldDeletedNewer = old.deletedAt != null && merged.deletedAt == null
        if (oldDeletedNewer || old.revision > merged.revision || (old.revision == merged.revision && oldEdit > freshEdit)) {
            merged = merged.copy(
                content = old.content,
                revision = old.revision,
                editedAt = old.editedAt,
                editSeq = old.editSeq,
                deletedAt = old.deletedAt,
            )
        } else if (old.revision == merged.revision && merged.content.embeds.isEmpty() && old.content.embeds.isNotEmpty() && !merged.content.suppressEmbeds) {
            merged = merged.copy(content = merged.content.copy(embeds = old.content.embeds))
        }
        // Likewise for files: a newer `message.attachments` snapshot already applied stays.
        // And an ended call record never reopens from an older copy.
        byId[fresh.id] = newerCall(newerAttachments(merged, old), old)
    }
    return refreshed.copy(
        messages = byId.values.sortedBySeq(),
        hasMore = if (retainedOlderPrefix) retainedHasMore else refreshed.hasMore,
    )
}

private fun accountsForMissingEvents(messages: List<ChatMessage>, applied: BigInteger, cursor: BigInteger): Boolean {
    if (cursor < applied) return false
    var expected = applied + BigInteger.ONE
    messages.forEach { message ->
        val sequence = BigInteger(message.seq)
        if (sequence in expected..cursor) {
            if (sequence != expected) return false
            expected += BigInteger.ONE
        } else if (sequence > applied && sequence <= cursor) return false
    }
    return expected == cursor + BigInteger.ONE
}
