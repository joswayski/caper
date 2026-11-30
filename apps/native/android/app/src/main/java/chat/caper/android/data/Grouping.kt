package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import java.time.Duration
import java.time.Instant
import java.time.ZoneId

/** A message stays in its author's run while it is at most this long after the row above. */
internal val GROUP_WINDOW: Duration = Duration.ofMinutes(5)

/**
 * Whether a message row is grouped (compact: no avatar, no name/time header) under [previous],
 * the message row directly above it in the same list (a timeline, or a thread's root and replies).
 *
 * [previous] is null when nothing is above it, or the row above is not a message: a blocked-messages
 * placeholder, for example. A pending send passes its author's id. Grouping is presentation only.
 *
 * - The same author, at most five minutes apart and on the same local day (no date divider between).
 * - [threadContext]: a "Replied to a thread" broadcast keeps its full header with its context line.
 * - A thread's root never starts a group: its first reply ([threadRootId] is the row above) keeps its header.
 * - The jump target ([jumpTarget], the highlighted message) keeps the row below it separate.
 * - A "joined the space" line ([isJoin]) never groups with the messages around it.
 * - A call record ([ChatMessage.call]) is a system row: it never groups, and the row below it starts a new group.
 */
internal fun groupsWithPrevious(
    previous: ChatMessage?,
    authorId: String?,
    createdAt: String,
    threadRootId: String? = null,
    threadContext: Boolean = false,
    jumpTarget: String? = null,
    zoneId: ZoneId = ZoneId.systemDefault(),
): Boolean {
    if (previous == null || authorId == null || previous.author.id != authorId || isJoin(previous) || previous.call != null) return false
    if (threadContext || previous.id == threadRootId || previous.id == jumpTarget) return false
    val before = instant(previous.createdAt) ?: return false
    val after = instant(createdAt) ?: return false
    if (Duration.between(before, after).abs() > GROUP_WINDOW) return false
    return before.atZone(zoneId).toLocalDate() == after.atZone(zoneId).toLocalDate()
}

/** [current]'s row under [previous]; in the channel timeline a reply is a broadcast with a context line. */
internal fun groupsWithPrevious(
    previous: ChatMessage?,
    current: ChatMessage,
    inThread: Boolean,
    jumpTarget: String? = null,
    zoneId: ZoneId = ZoneId.systemDefault(),
): Boolean = !isJoin(current) && current.call == null && groupsWithPrevious(
    previous, current.author.id, current.createdAt, current.threadRootId,
    threadContext = current.replyTo != null || !inThread && current.threadRootId != null, jumpTarget, zoneId,
)

/** A "joined the space" message, which the server posts as the newcomer. */
internal fun isJoin(message: ChatMessage): Boolean = message.content.event == "joined"

/** A join message stays in the run above it while it is at most this long after the previous join. */
internal val JOIN_RUN_WINDOW: Duration = Duration.ofMinutes(10)

/**
 * Consecutive join messages shown as one line at [first] (a message id). With one to three [people]
 * it names them all; past three, the first two and "and N others".
 */
internal data class JoinRun(val first: String, val people: List<ChatMessage>) {
    val shown: List<ChatMessage> get() = if (people.size > 3) people.take(2) else people
    val others: Int get() = people.size - shown.size
    /** "Ana, Ben and 3 others joined the space.": the line as plain text; the timeline builds the same words with tappable names. */
    val sentence: String get() = buildString {
        shown.forEachIndexed { index, person ->
            if (index > 0) append(if (index == shown.lastIndex && others == 0) " and " else ", ")
            append(person.author.name)
        }
        if (others > 0) append(" and $others others")
        append(" joined the space.")
    }
}

/**
 * Web's joinRuns: consecutive join messages, each within ten minutes of the join before it and on the
 * same local day, show as one line. Maps each join's id to its run; the run's first message shows it and
 * the rest stay in the list as empty rows, so row keys, paging and jumps are unchanged. Any other
 * message ends the run, as does a [hidden] one (a collapsed blocked author's), which joins no run.
 */
internal fun joinRuns(
    messages: List<ChatMessage>, zoneId: ZoneId = ZoneId.systemDefault(), hidden: (ChatMessage) -> Boolean = { false },
): Map<String, JoinRun> {
    val runs = HashMap<String, JoinRun>()
    val run = mutableListOf<ChatMessage>()
    fun close() {
        if (run.isEmpty()) return
        val shown = JoinRun(run.first().id, run.toList())
        run.forEach { runs[it.id] = shown }
        run.clear()
    }
    messages.forEach { message ->
        if (!isJoin(message) || hidden(message)) return@forEach close()
        val before = run.lastOrNull()?.let { instant(it.createdAt) }
        val after = instant(message.createdAt)
        val continues = before != null && after != null &&
            Duration.between(before, after).let { !it.isNegative && it <= JOIN_RUN_WINDOW } &&
            before.atZone(zoneId).toLocalDate() == after.atZone(zoneId).toLocalDate()
        if (!continues) close()
        run += message
    }
    close()
    return runs
}

private fun instant(value: String): Instant? = runCatching { Instant.parse(value) }.getOrNull()
