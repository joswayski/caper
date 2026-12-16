package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import chat.caper.android.model.EditUpdate
import chat.caper.android.model.MessageVersions
import java.time.Instant

internal fun EditUpdate.validated(expectedChannel: String): EditUpdate {
    require(type == "message.edited" && schemaVersion == 1) { "Invalid edit type or schema." }
    require(channelId == expectedChannel && message.channelId == channelId) { "Edit channel mismatch." }
    message.validated(channelId)
    require(message.revision > 1 && message.editSeq == seq) { "Invalid edit revision." }
    return this
}

/**
 * Content, pins, reactions, files and thread summaries have independent revisions. An edit
 * changes text only: files follow `attachmentsSeq`, so an edit snapshot never rolls a
 * "ready" file back to an older "processing" one.
 */
internal fun mergeEdit(current: ChatMessage, incoming: ChatMessage): ChatMessage {
    if (current.id != incoming.id || current.channelId != incoming.channelId || incoming.revision <= current.revision) return current
    val edited = current.copy(
        content = incoming.content.copy(attachments = current.content.attachments),
        revision = incoming.revision, editedAt = incoming.editedAt, editSeq = incoming.editSeq,
        // A deletion arrives as an edit; its newer `attachmentsSeq` drops the files below.
        deletedAt = incoming.deletedAt ?: current.deletedAt,
        forward = if (incoming.deletedAt != null) incoming.forward else current.forward,
        forwardSeq = if (incoming.deletedAt != null) incoming.forwardSeq else current.forwardSeq,
    )
    return newerAttachments(edited, incoming)
}

/** A loaded reply stops quoting [deletedId] once it is deleted, as a reload would show it. */
internal fun quoteDeleted(message: ChatMessage, deletedId: String): ChatMessage =
    message.replyTo?.takeIf { it.id == deletedId && !it.deleted }?.let {
        message.copy(replyTo = it.copy(text = "", fullText = null, hasAttachments = false, deleted = true, attachments = emptyList(), mentions = emptyList(), gif = null, embeds = emptyList(), event = null))
    } ?: message

/** Keep loaded overlays; bound only edits awaiting an unloaded page. */
internal fun cacheEditSnapshot(
    snapshots: MutableMap<String, ChatMessage>, incoming: ChatMessage, loadedIds: Set<String>,
): Boolean {
    if (incoming.id !in loadedIds && incoming.id !in snapshots && snapshots.keys.count { it !in loadedIds } >= 256) return false
    snapshots[incoming.id] = snapshots[incoming.id]?.let { mergeEdit(it, incoming) } ?: incoming
    return true
}

internal fun validEditText(text: String, attachmentCount: Int = 0) =
    (text.isNotBlank() || attachmentCount > 0) && text.codePointCount(0, text.length) <= 4000 &&
        text.none { it.isISOControl() && it != '\n' && it != '\t' }

internal fun MessageVersions.validated(messageId: String, before: Int?): MessageVersions {
    require(this.messageId == messageId && versions.size <= 50) { "Invalid message history." }
    versions.forEachIndexed { index, value ->
        require(value.revision > 0 && (before == null || value.revision < before) &&
            (index == 0 || value.revision < versions[index - 1].revision) &&
            value.content.version == 1 && value.content.type == "text" &&
            validEditText(value.content.text, value.content.attachments.size + if (value.content.gif != null) 1 else 0) &&
            runCatching { Instant.parse(value.createdAt) }.isSuccess) { "Invalid message version." }
    }
    return this
}

internal data class DiffToken(val text: String, val changed: Boolean)
/** Each version as runs, marked where web's history view highlights it (shared/messages/history_diff.rs). */
internal fun messageDiff(before: String, after: String): Pair<List<DiffToken>, List<DiffToken>> {
    val spans = CaperMobile.historyDiffSpans(before, after)
    val split = 1 + spans[0] * 2
    fun runs(text: String, from: Int, until: Int) = buildList {
        var end = 0
        for (index in from until until step 2) {
            if (spans[index] > end) add(DiffToken(text.substring(end, spans[index]), false))
            add(DiffToken(text.substring(spans[index], spans[index + 1]), true))
            end = spans[index + 1]
        }
        if (end < text.length) add(DiffToken(text.substring(end), false))
    }
    return runs(before, 1, split) to runs(after, split, spans.size)
}
