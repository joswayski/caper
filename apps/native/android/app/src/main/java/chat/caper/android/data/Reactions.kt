package chat.caper.android.data

import chat.caper.android.model.AttachmentsUpdate
import chat.caper.android.model.ChatMessage
import chat.caper.android.model.MessageReaction
import chat.caper.android.model.ReactionSaveUi
import chat.caper.android.model.ReactionUpdate
import chat.caper.android.model.ThreadSummary
import java.math.BigInteger

/** Projects local desired membership without changing the authoritative revision. */
internal fun projectReactionIntents(
    message: ChatMessage, authorId: String, intents: Collection<ReactionSaveUi>,
): ChatMessage {
    if (intents.isEmpty()) return message
    val reactions = message.reactions.associateByTo(linkedMapOf()) { it.emoji }
    intents.forEach { intent ->
        if (intent.error != null) return@forEach
        val authors = reactions[intent.emoji]?.authorIds.orEmpty().toMutableList()
        if (intent.active) {
            if (authorId !in authors) authors += authorId
        } else authors.removeAll { it == authorId }
        if (authors.isEmpty()) reactions.remove(intent.emoji)
        // A new group draws with the custom emoji's details from the catalog until the server answers.
        else reactions[intent.emoji] = MessageReaction(intent.emoji, authors, reactions[intent.emoji]?.custom ?: intent.custom)
    }
    return message.copy(reactions = reactions.values.toList())
}

/** HTTP acknowledgements are snapshots, not proof that preceding stream events were applied. */
internal fun replayCursorAfterReaction(current: String?, update: ReactionUpdate, sequenced: Boolean): String? =
    if (sequenced) update.seq else current

internal fun ReactionUpdate.validated(expectedChannel: String, expectedMessage: String? = null): ReactionUpdate {
    require(type == "message.reactions" && schemaVersion == 1) { "Invalid reaction update type or schema." }
    require(channelId == expectedChannel && channelId.isNotEmpty()) { "Reaction channel mismatch." }
    require(messageId.isNotEmpty() && (expectedMessage == null || messageId == expectedMessage)) { "Reaction message mismatch." }
    val number = seq.toBigIntegerOrNull()
    require(number != null && number.signum() >= 0 && number.toString() == seq) { "Invalid reaction sequence." }
    require(reactions.all { reaction ->
        reaction.emoji.isNotEmpty() && reaction.authorIds.isNotEmpty() &&
            reaction.authorIds.all(String::isNotEmpty) && reaction.authorIds.size == reaction.authorIds.toSet().size
    }) { "Invalid reactions." }
    return this
}

/** Applies only strictly newer per-message snapshots; stream cursor ordering is handled separately. */
internal fun mergeReaction(message: ChatMessage, update: ReactionUpdate): ChatMessage {
    if (message.id != update.messageId || message.channelId != update.channelId) return message
    val next = update.seq.toBigIntegerOrNull() ?: return message
    val current = message.reactionSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
    if (next <= current) return message
    return message.copy(reactions = update.reactions, reactionSeq = update.seq)
}

/** A pin/history payload can carry reactions without sharing the pin's revision. */
internal fun mergeReaction(message: ChatMessage, snapshot: ChatMessage): ChatMessage {
    val seq = snapshot.reactionSeq ?: return message
    return mergeReaction(message, ReactionUpdate("message.reactions", 1, snapshot.channelId, seq, snapshot.id, snapshot.reactions))
}

/**
 * The newest summary of each thread among [rows], by parent. A deleted reply carries its
 * thread's summary without it; the last one carries none, which takes the summary off the
 * parent. [emptied] keeps that deletion's sequence per parent, so an older copy of a reply
 * cannot bring the summary back.
 */
internal fun threadSummaries(rows: List<ChatMessage>, emptied: MutableMap<String, BigInteger>): Map<String, ThreadSummary> {
    for (row in rows) {
        val root = row.threadRootId ?: continue
        if (row.deletedAt == null || row.thread != null) continue
        val seq = row.editSeq?.toBigIntegerOrNull() ?: continue
        if (seq > (emptied[root] ?: BigInteger.ZERO)) emptied[root] = seq
    }
    return rows.filter { it.thread != null }.groupBy { it.threadRootId ?: it.id }
        .mapValues { (_, group) -> group.mapNotNull { it.thread }.maxBy { BigInteger(it.seq) } }
        .filter { (root, summary) -> emptied[root]?.let { BigInteger(summary.seq) > it } ?: true }
}

/** Monotonically merges messages and consumes cached updates once their message appears. */
internal fun mergeMessages(
    loaded: List<ChatMessage>, incoming: List<ChatMessage>, unseen: MutableMap<String, ReactionUpdate>,
    unseenAttachments: MutableMap<String, AttachmentsUpdate> = mutableMapOf(),
    unseenEmbeds: MutableMap<String, EmbedsUpdate> = mutableMapOf(),
    emptiedThreads: MutableMap<String, BigInteger> = mutableMapOf(),
): List<ChatMessage> {
    val merged = linkedMapOf<String, ChatMessage>()
    (loaded + incoming).forEach { candidate ->
        val current = merged[candidate.id]
        merged[candidate.id] = if (current == null) candidate else {
            val candidateReaction = candidate.reactionSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
            val currentReaction = current.reactionSeq?.toBigIntegerOrNull() ?: BigInteger.valueOf(-1)
            val summary = listOfNotNull(current.thread, candidate.thread).maxByOrNull { BigInteger(it.seq) }
            val reaction = (if (candidateReaction > currentReaction) candidate else current).copy(thread = summary)
            val forward = mergeForward(reaction, mergeForward(current, candidate))
            // Reactions, edits, forwards and files advance independently: each keeps its newer snapshot.
            val merged = newerAttachments(newerAttachments(mergeEdit(mergeEdit(forward, current), candidate), current), candidate)
            // Link cards follow the revision: keep the ones a same-revision copy lacks, and take a refetch's.
            val embedded = sameRevisionEmbeds(sameRevisionEmbeds(merged, current), candidate)
            // A call record's ended state wins over an open copy, whichever arrived first.
            newerCall(newerCall(embedded, current), candidate)
        }
    }
    val summaries = threadSummaries(loaded + incoming, emptiedThreads)
    return merged.values.map { message ->
        val reacted = unseen.remove(message.id)?.let { mergeReaction(message, it) } ?: message
        val attached = unseenAttachments.remove(message.id)?.let { mergeAttachments(reacted, it) } ?: reacted
        val updated = unseenEmbeds.remove(message.id)?.let { withEmbeds(attached, it) } ?: attached
        val root = message.threadRootId ?: message.id
        val thread = summaries[root] ?: updated.thread.takeIf { root !in emptiedThreads }
        // An unchanged message keeps its instance, so its timeline row skips recomposition.
        if (thread == updated.thread) updated else updated.copy(thread = thread)
    }.sortedBySeq()
}

private fun isCanonicalUnsignedSeq(value: String): Boolean {
    if (value.isEmpty()) return false
    if (value.length == 1) return value[0] in '0'..'9'
    if (value[0] !in '1'..'9') return false
    for (i in 1 until value.length) if (value[i] !in '0'..'9') return false
    return true
}

/** Zero-allocation comparison for canonical decimal sequence strings, with [BigInteger] fallback. */
internal fun compareSeqStrings(a: String, b: String): Int {
    if (a == b) return 0
    if (isCanonicalUnsignedSeq(a) && isCanonicalUnsignedSeq(b)) {
        val len = a.length.compareTo(b.length)
        return if (len != 0) len else a.compareTo(b)
    }
    return BigInteger(a).compareTo(BigInteger(b))
}

/** Sorted by sequence without allocating per-element [BigInteger]s (stable, like `sortedBy`). */
internal fun Iterable<ChatMessage>.sortedBySeq(): List<ChatMessage> =
    sortedWith { a, b -> compareSeqStrings(a.seq, b.seq) }

/** Returns false when a new unseen message would exceed the bound and needs a resync. */
internal fun cacheUnseenReaction(
    unseen: MutableMap<String, ReactionUpdate>, update: ReactionUpdate, limit: Int = 256,
): Boolean {
    val old = unseen[update.messageId]
    if (old == null && unseen.size >= limit) return false
    val next = update.seq.toBigIntegerOrNull() ?: return true
    if (old == null || next > (old.seq.toBigIntegerOrNull() ?: BigInteger.valueOf(-1))) unseen[update.messageId] = update
    return true
}
