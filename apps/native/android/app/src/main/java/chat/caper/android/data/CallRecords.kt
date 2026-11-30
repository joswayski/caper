package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import chat.caper.android.model.MessageCall
import chat.caper.android.model.MessageCallUpdate
import java.time.Duration
import java.time.Instant
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/** Validates a `message.call` event exactly like a `message.attachments` one. */
internal fun MessageCallUpdate.validated(expectedChannel: String): MessageCallUpdate {
    require(type == "message.call" && schemaVersion == 1) { "Invalid call update type or schema." }
    require(channelId == expectedChannel && channelId.isNotEmpty()) { "Call channel mismatch." }
    require(messageId.isNotEmpty()) { "Call message mismatch." }
    val number = seq.toBigIntegerOrNull()
    require(number != null && number.signum() >= 0 && number.toString() == seq) { "Invalid call sequence." }
    call.endedAt?.let { require(runCatching { Instant.parse(it) }.isSuccess) { "Invalid call end time." } }
    return this
}

private val updateJson = Json { ignoreUnknownKeys = true }

internal fun callSequence(event: JsonObject, channelId: String): String =
    updateJson.decodeFromJsonElement(MessageCallUpdate.serializer(), event).validated(channelId).seq

/** Replaces only the record's `call`; reactions, pins and the rest stay. An ended call never reopens. */
internal fun mergeCall(message: ChatMessage, update: MessageCallUpdate): ChatMessage {
    if (message.id != update.messageId || message.channelId != update.channelId || message.call == update.call) return message
    if (message.call?.endedAt != null && update.call.endedAt == null) return message
    return message.copy(call = update.call)
}

/** Merging two copies of a message: an ended [candidate] call wins over an open (or missing) one in [current]. */
internal fun newerCall(current: ChatMessage, candidate: ChatMessage): ChatMessage {
    val ended = candidate.call?.takeIf { it.endedAt != null } ?: return current
    return if (current.call?.endedAt == null && current.id == candidate.id) current.copy(call = ended) else current
}

internal enum class CallRecordTone { LIVE, ENDED, MISSED }

/** One call record line: [before] and [after] are muted, [name] is emphasized. */
internal data class CallRecordLine(val before: String, val name: String, val after: String, val tone: CallRecordTone) {
    val sentence: String get() = before + name + after
}

/** The call record's sentence for [viewerId], with the author's display name [name]. */
internal fun callRecordLine(call: MessageCall, name: String, authorId: String, viewerId: String?, createdAt: String): CallRecordLine {
    val endedAt = call.endedAt ?: return CallRecordLine("", name, " started a call.", CallRecordTone.LIVE)
    if (call.answered) {
        val seconds = runCatching { Duration.between(Instant.parse(createdAt), Instant.parse(endedAt)).toMillis() / 1000 }.getOrDefault(0L)
        return CallRecordLine("", name, " started a call that lasted ${callDurationLabel(seconds)}.", CallRecordTone.ENDED)
    }
    return if (viewerId == authorId) CallRecordLine("", name, " started a call. No answer.", CallRecordTone.ENDED)
    else CallRecordLine("You missed a call from ", name, ".", CallRecordTone.MISSED)
}

/** `a few seconds`, `1 minute`, `12 minutes`, `1 hour 5 minutes`, `2 hours`. */
internal fun callDurationLabel(seconds: Long): String {
    val s = seconds.coerceAtLeast(0)
    if (s < 60) return "a few seconds"
    val m = s / 60
    fun minutes(value: Long) = if (value == 1L) "1 minute" else "$value minutes"
    if (m < 60) return minutes(m)
    val h = m / 60
    val r = m % 60
    val hours = if (h == 1L) "1 hour" else "$h hours"
    return if (r > 0) "$hours ${minutes(r)}" else hours
}
