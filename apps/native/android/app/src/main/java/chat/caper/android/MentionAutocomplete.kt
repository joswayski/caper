package chat.caper.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import chat.caper.android.model.AppUiState
import chat.caper.android.model.ChatAuthor
import chat.caper.android.model.MessageMention
import chat.caper.android.data.linkRanges
import chat.caper.android.ui.LinkBlue
import chat.caper.android.ui.Terracotta
import java.util.Locale

// The @mentions contract shared with the API and every client: an `@` at the
// start of the text, after whitespace or after `(`, `[` or `{`, followed by a
// run of ASCII word characters. Runs longer than 32 characters are not mentions.

internal const val MENTION_NAME_LIMIT = 32

internal data class MentionToken(val start: Int, val end: Int, val query: String)

/** A person or special name the composer can suggest after `@` (people also fill username fields). */
internal data class MentionCandidate(
    val username: String,
    /** The display name for people; the muted description for `@everyone`/`@here`/team names. */
    val label: String,
    val special: Boolean = false,
    val avatarId: Int? = null,
    /** Already has a pending invitation to the space or channel being managed; the row says so. */
    val invited: Boolean = false,
    /** The person's custom picture, over the [avatarId] mascot. */
    val avatarAsset: String? = null,
    val avatarUrl: String? = null,
)

internal val mentionSpecials = listOf(
    MentionCandidate("everyone", "Everyone in this channel", special = true),
    MentionCandidate("here", "Everyone online in this channel", special = true),
)

/**
 * The names that ask the Caper team to look (all reserved usernames), in the server's order.
 * Any of them in a message with a `feedback` mention entry is a pill.
 */
internal val FEEDBACK_NAMES = listOf(
    "feedback", "caper", "capers", "caperchat", "caper_feedback", "caper_support", "support", "team", "staff",
    "admin", "admins", "administrator", "administrators", "mod", "mods", "moderator", "moderators",
)

/** The muted description of the team suggestion. */
internal const val FEEDBACK_SUGGESTION_LABEL = "Notify the Caper team"

/**
 * The one team suggestion for a non-empty [query]: the first team name that starts with it,
 * inserted as named (`@ad` → `@admin`, `@cap` → `@caper`, `@fe` → `@feedback`). Offered in
 * every conversation (channels, threads, DMs and your notes); a bare `@` lists `@feedback` first instead (see [mentionSuggestions]).
 */
internal fun feedbackSuggestion(query: String): MentionCandidate? {
    val needle = query.lowercase(Locale.ROOT)
    if (needle.isEmpty()) return null
    return FEEDBACK_NAMES.firstOrNull { it.startsWith(needle) }?.let { MentionCandidate(it, FEEDBACK_SUGGESTION_LABEL, special = true) }
}

/** The team suggestion, whose description gets its own line in the popup. */
internal val MentionCandidate.teamSuggestion: Boolean get() = special && label == FEEDBACK_SUGGESTION_LABEL && username in FEEDBACK_NAMES

internal fun Char.isMentionNameChar(): Boolean =
    this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9' || this == '_'

private fun Char.startsMention(): Boolean = isWhitespace() || this in "([{"

/** The `@name` token ending at a collapsed caret, outside IME composition. */
internal fun mentionToken(value: TextFieldValue): MentionToken? {
    if (!value.selection.collapsed || value.composition != null || '@' !in value.text) return null
    val projection = chat.caper.android.data.formattedMessage(value.text)
    val text = projection.text
    val caret = projection.displayed(value.selection.start)
    if (caret < text.length && (text[caret] == '@' || text[caret].isMentionNameChar())) return null
    var at = caret - 1
    while (at >= 0 && text[at].isMentionNameChar()) at--
    if (at < 0 || text[at] != '@' || caret - at - 1 > MENTION_NAME_LIMIT) return null
    if (at > 0 && !text[at - 1].startsMention()) return null
    return MentionToken(projection.sourceIndices[at], projection.sourceIndices[caret - 1] + 1, text.substring(at + 1, caret))
}

/**
 * Who the composer may suggest: the space's members (excluding you) plus the
 * specials in a space channel; in a DM, everyone from `GET /api/people`,
 * falling back to the other participant until that list loads. A visit has no
 * member list: the reporter and people the loaded messages name. [feedback]
 * offers the team suggestion (signed-in accounts, every conversation).
 */
internal data class MentionSource(val people: List<MentionCandidate>, val specials: Boolean, val feedback: Boolean = false)

internal fun mentionSource(state: AppUiState): MentionSource {
    val channel = state.selectedChannel ?: return MentionSource(emptyList(), false)
    val self = state.account?.id ?: state.chatAuthorId
    val feedback = state.account != null
    state.visit?.let { return MentionSource(visitMentionPeople(state, self), false, feedback) }
    if (channel.direct) {
        val direct = state.directConversations.firstOrNull { it.id == (state.selectedDirectId ?: channel.id) }
        // A group suggests its members, never you.
        direct?.group?.let { group ->
            return MentionSource(group.others(self).map {
                MentionCandidate(it.username, it.displayName, avatarId = it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl)
            }, false, feedback)
        }
        val people = state.people?.filter { it.id != self }?.map {
            MentionCandidate(it.username, it.displayName, avatarId = it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl)
        } ?: listOfNotNull(direct?.peer
                ?.takeIf { it.id != self }?.let { MentionCandidate(it.username, it.displayName, avatarId = it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl) })
        return MentionSource(people, false, feedback)
    }
    // Members not loaded yet (or another space's): only the specials.
    val members = state.selectedSpace?.takeIf { detail -> detail.space.id == channel.spaceId || detail.channels.any { it.id == channel.id } }?.members.orEmpty()
    return MentionSource(members.filter { it.id != self }.map {
        MentionCandidate(it.username, it.displayName, avatarId = it.avatarId, avatarAsset = it.avatarAsset, avatarUrl = it.avatarUrl)
    }, true, feedback)
}

/**
 * [mentionSource], recomputed only when a field it (or [visitMentionPeople]) reads changes, not on
 * every keystroke. Messages only matter during a visit. Keep these keys in step with both functions.
 */
@Composable internal fun rememberMentionSource(state: AppUiState): MentionSource = remember(
    state.selectedChannel, state.account, state.chatAuthorId, state.visit, state.selectedDirectId,
    state.directConversations, state.people, state.selectedSpace, state.messages.takeIf { state.visit != null },
) { mentionSource(state) }

/**
 * A visit's people, without a member list: the reporter, then accounts the loaded messages
 * @mention, then authors whose usernames you already know (`/api/people`, DM peers). Never you.
 */
internal fun visitMentionPeople(state: AppUiState, self: String?): List<MentionCandidate> {
    val authors = state.messages.map { it.author }.filter { !it.isGuest }.associateBy { it.id }
    val known = state.people.orEmpty().associateBy { it.id }
    val peers = state.directConversations.flatMap { it.people }.associateBy { it.id }
    val people = linkedMapOf<String, MentionCandidate>()
    fun add(id: String?, username: String?, name: String?, avatarId: Int?, avatarAsset: String? = null, avatarUrl: String? = null) {
        if (username.isNullOrEmpty() || id == self || username.lowercase(Locale.ROOT) in FEEDBACK_NAMES) return
        val key = id ?: "@${username.lowercase(Locale.ROOT)}"
        if (key !in people) people[key] = MentionCandidate(username, name ?: username, avatarId = avatarId, avatarAsset = avatarAsset, avatarUrl = avatarUrl)
    }
    state.visit?.reporter?.let { add(it.id, it.username, it.displayName, it.avatarId, it.avatarAsset, it.avatarUrl) }
    state.messages.flatMap { it.content.mentions }.filter { it.type == "user" }.forEach { mention ->
        val author = mention.id?.let(authors::get)
        add(mention.id, mention.username, author?.name, author?.avatarId, author?.avatarAsset, author?.avatarUrl)
    }
    authors.values.forEach { author ->
        val username = known[author.id]?.username ?: peers[author.id]?.username
        add(author.id, username, author.name, author.avatarId, author.avatarAsset, author.avatarUrl)
    }
    return people.values.toList()
}

/**
 * Members ranked by [rankPeople], followed by matching specials (`@everyone`, `@here`,
 * then one team name once something is typed, see [feedbackSuggestion]). A bare `@` puts
 * `@feedback` first instead, so the team is easy to find. Specials keep their slots within [limit].
 */
internal fun mentionSuggestions(source: MentionSource, query: String, limit: Int = 6): List<MentionCandidate> {
    val needle = query.lowercase(Locale.ROOT)
    val first = if (source.feedback && needle.isEmpty()) listOf(MentionCandidate(FEEDBACK_NAMES.first(), FEEDBACK_SUGGESTION_LABEL, special = true)) else emptyList()
    val specials = ((if (source.specials) mentionSpecials.filter { it.username.startsWith(needle) } else emptyList()) +
        listOfNotNull(if (source.feedback) feedbackSuggestion(needle) else null)).take((limit - first.size).coerceAtLeast(0))
    return first + rankPeople(source.people, needle).take((limit - first.size - specials.size).coerceAtLeast(0)) + specials
}

/**
 * People matching [query] case-insensitively, ranked exact username, username prefix,
 * display-name (or display-name word) prefix, then username substring, ties by username.
 * An empty query keeps everyone (a bare `@`); username fields never ask with one.
 */
internal fun rankPeople(people: List<MentionCandidate>, query: String): List<MentionCandidate> {
    val needle = query.lowercase(Locale.ROOT)
    return people.mapNotNull { person ->
        val username = person.username.lowercase(Locale.ROOT)
        val display = person.label.lowercase(Locale.ROOT)
        val rank = when {
            needle.isEmpty() -> 1
            username == needle -> 0
            username.startsWith(needle) -> 1
            display.startsWith(needle) || display.split(' ').any { it.startsWith(needle) } -> 2
            needle in username -> 3
            else -> return@mapNotNull null
        }
        Triple(rank, username, person)
    }.sortedWith(compareBy({ it.first }, { it.second })).map { it.third }
}

/** Replaces the token with `@username ` and leaves the caret after the space. */
internal fun insertMention(value: TextFieldValue, token: MentionToken, username: String, limit: Int = 4000): TextFieldValue? {
    val visible = chat.caper.android.data.formattedMessage(value.text).sourceIndices.toSet()
    var end = token.end
    while (end < value.text.length && end !in visible) end++
    // Put the completion's separator after closing styles, not inside them.
    val inserted = "@$username" + value.text.substring(token.end, end) + " "
    val text = value.text.substring(0, token.start) + inserted + value.text.substring(end)
    if (text.codePointCount(0, text.length) > limit) return null
    val caret = token.start + inserted.length
    val repaired = chat.caper.android.data.repairFormatEdit(value.text, chat.caper.android.data.FormatSelection(text, caret, caret))
    return TextFieldValue(repaired.text, TextRange(repaired.start))
}

/** A grammatical mention in message text; [name] is lowercase. */
internal data class MentionSpan(val start: Int, val end: Int, val name: String)

private val recentMentionSpans = chat.caper.android.data.RecentParses<List<MentionSpan>>(parse = { text ->
    val spans = chat.caper.android.data.CaperMobile.mentionSpans(text)
    if (spans.isEmpty()) emptyList() else buildList(spans.size / 2) {
        for (span in spans.indices step 2) {
            val start = spans[span]
            val end = spans[span + 1]
            add(MentionSpan(start, end, text.substring(start + 1, end).lowercase(Locale.ROOT)))
        }
    }
})

/** The tokens of shared/messages/mentions.rs, through Rust. */
internal fun mentionSpans(text: String): List<MentionSpan> {
    if ('@' !in text) return emptyList()
    return recentMentionSpans(text)
}

/** Complete locally known mentions; unresolved/partial names stay plain while typing. */
internal fun draftMentionSpans(
    text: String,
    source: MentionSource,
    knownUsernames: Set<String> = source.people.mapTo(HashSet(source.people.size * 2)) { it.username.lowercase(Locale.ROOT) },
): List<MentionSpan> {
    if ('@' !in text) return emptyList()
    return mentionSpans(text).filter { span ->
        when (span.name) {
            "everyone", "here" -> source.specials
            in FEEDBACK_NAMES -> source.feedback
            else -> span.name in knownUsernames
        }
    }
}

internal const val DraftLinkPill = "draft-link-pill"
// An em of visual space for the painted icon; the joiner keeps it with the URL.
// Neither character enters TextFieldValue, the clipboard, undo history or sent data.
internal const val DraftLinkPrefix = "\u2003\u2060"

/** Source UTF-16 → visible formatting → decorative spacing; never rewrite the editor value. */
internal class MentionVisualTransformation(private val source: MentionSource) : VisualTransformation {
    private val knownUsernames: Set<String> =
        source.people.mapTo(HashSet(source.people.size * 2)) { it.username.lowercase(Locale.ROOT) }
    private var lastInput: AnnotatedString? = null
    private var lastResult: TransformedText? = null

    override fun filter(text: AnnotatedString): TransformedText {
        val cached = lastResult
        if (cached != null && text == lastInput) return cached
        val raw = text.text
        if (text.spanStyles.isEmpty() && !chat.caper.android.data.hasMarkdownTrigger(raw) &&
            '@' !in raw && !raw.contains("://") && !raw.contains("www.", ignoreCase = true)
        ) {
            return TransformedText(text, OffsetMapping.Identity).also {
                lastInput = text
                lastResult = it
            }
        }
        val formatted = chat.caper.android.data.formattedMessage(raw)
        val projected = AnnotatedString.Builder(formatted.text)
        for (span in text.spanStyles) {
            projected.addStyle(span.item, formatted.displayed(span.start), formatted.displayed(span.end))
        }
        var offset = 0
        for (run in formatted.runs) {
            run.spanStyle()?.let { projected.addStyle(it, offset, offset + run.text.length) }
            offset += run.text.length
        }
        val visible = projected.toAnnotatedString()
        val quotes = formatted.ranges(chat.caper.android.data.FormatStyle.QUOTE)
        val codeRanges = formatted.ranges(chat.caper.android.data.FormatStyle.CODE) +
            formatted.ranges(chat.caper.android.data.FormatStyle.CODE_BLOCK)
        fun inCode(start: Int, end: Int) = codeRanges.any { start <= it.last && end > it.first }
        // Drawn text only: the newline at a quote's edge becomes a paragraph break of the same length.
        val shown = AnnotatedString(quoteBreaks(visible.text, quotes), visible.spanStyles)
        val mentions = draftMentionSpans(visible.text, source, knownUsernames).filterNot { inCode(it.start, it.end) }
        val links = linkRanges(visible.text, mentions.map { it.start until it.end } + codeRanges)
            .filterNot { inCode(it.start, it.end) }
        // This map is in projected coordinates, not source coordinates. Compose the
        // maps below so hidden delimiters keep the formatter's caret affinity.
        val linkMapping = object : OffsetMapping {
            override fun originalToTransformed(offset: Int) =
                offset + links.count { it.start <= offset } * DraftLinkPrefix.length

            override fun transformedToOriginal(offset: Int): Int {
                var removed = 0
                for (link in links) {
                    val start = link.start + removed
                    if (offset <= start) break
                    removed += (offset - start).coerceAtMost(DraftLinkPrefix.length)
                    if (offset < start + DraftLinkPrefix.length) break
                }
                return offset - removed
            }
        }
        val styled = AnnotatedString.Builder()
        var cursor = 0
        for (link in links) {
            styled.append(shown.subSequence(cursor, link.start))
            val start = styled.length
            styled.append(DraftLinkPrefix)
            styled.append(shown.subSequence(link.start, link.end))
            styled.addStringAnnotation(DraftLinkPill, link.href, start, styled.length)
            styled.addStyle(SpanStyle(color = LinkBlue), start, styled.length)
            cursor = link.end
        }
        styled.append(shown.subSequence(cursor, shown.length))
        for (span in mentions) {
            styled.addStyle(SpanStyle(background = Terracotta.copy(alpha = 0.24f)),
                linkMapping.originalToTransformed(span.start), linkMapping.originalToTransformed(span.end))
        }
        // Spoilers stay readable while typing, marked by a background; quotes get their bar (draftLinkPills draws both).
        // A range starting at a link keeps the link's icon space.
        fun styledStart(offset: Int) = offset + links.count { it.start < offset } * DraftLinkPrefix.length
        for (range in formatted.ranges(chat.caper.android.data.FormatStyle.SPOILER)) {
            styled.addStringAnnotation(SpoilerText, SPOILER_DRAFT, styledStart(range.first), linkMapping.originalToTransformed(range.last + 1))
        }
        val drawn = styled.toAnnotatedString().text
        for (range in quotes) {
            styled.addQuoteBlock(drawn, styledStart(range.first), linkMapping.originalToTransformed(range.last + 1))
        }
        val result = TransformedText(styled.toAnnotatedString(), object : OffsetMapping {
            override fun originalToTransformed(offset: Int) = linkMapping.originalToTransformed(formatted.displayed(offset))
            override fun transformedToOriginal(offset: Int) = formatted.original(linkMapping.transformedToOriginal(offset))
        })
        lastInput = text
        lastResult = result
        return result
    }
}

/**
 * Tokens the server resolved: specials with their entry (every team name in [FEEDBACK_NAMES]
 * with a `feedback` entry), users by username. Unknown types are ignored.
 */
internal fun highlightedMentions(text: String, mentions: List<MessageMention>): List<MentionSpan> {
    if (mentions.isEmpty()) return emptyList()
    val formatted = chat.caper.android.data.formattedMessage(text)
    val codeRanges = formatted.ranges(chat.caper.android.data.FormatStyle.CODE) +
        formatted.ranges(chat.caper.android.data.FormatStyle.CODE_BLOCK)
    val everyone = mentions.any { it.type == "everyone" }
    val here = mentions.any { it.type == "here" }
    val feedback = mentions.any { it.type == "feedback" }
    val users = mentions.filter { it.type == "user" }.mapNotNull { it.username?.lowercase(Locale.ROOT) }.toSet()
    val roles = mentions.filter { it.type == "role" }.mapNotNull { it.name?.lowercase(Locale.ROOT) }
        .flatMap { listOf(it, it.replace(' ', '_')) }.toSet()
    val channels = mentions.filter { it.type == "channel" }.mapNotNull { it.name?.lowercase(Locale.ROOT) }.toSet()
    val atSpans = mentionSpans(formatted.text).filter { span ->
        if (codeRanges.any { span.start <= it.last && span.end > it.first }) return@filter false
        when (span.name) {
            "everyone" -> everyone
            "here" -> here
            in FEEDBACK_NAMES -> feedback
            else -> span.name in users || span.name in roles
        }
    }
    val channelSpans = if (channels.isEmpty()) emptyList() else buildList {
        val visible = formatted.text
        var i = 0
        while (i < visible.length) {
            val atBoundary = i == 0 || visible[i - 1].startsMention()
            if (visible[i] == '#' && atBoundary) {
                var end = i + 1
                while (end < visible.length && (visible[end].isMentionNameChar() || visible[end] == '-')) end++
                val slug = visible.substring(i + 1, end).lowercase(Locale.ROOT)
                if (slug.isNotEmpty() && slug.length <= 64 && slug in channels &&
                    codeRanges.none { i <= it.last && end > it.first }
                ) {
                    add(MentionSpan(i, end, slug))
                }
                i = maxOf(end, i + 1)
            } else {
                i++
            }
        }
    }
    return (atSpans + channelSpans)
        .sortedBy { it.start }
        .map { span ->
            span.copy(start = formatted.sourceIndices[span.start], end = formatted.sourceIndices[span.end - 1] + 1)
        }
}

/** The `user` entry behind a highlighted pill; null for `@everyone`/`@here` and team names, which open nothing. */
internal fun mentionedUser(span: MentionSpan, mentions: List<MessageMention>): MessageMention? =
    if (span.name == "everyone" || span.name == "here" || span.name in FEEDBACK_NAMES) null
    else mentions.firstOrNull { it.type == "user" && it.username?.lowercase(Locale.ROOT) == span.name }

/** The mention card for a tagged person, from data already loaded (no network call). */
internal data class MentionCard(
    val id: String?,
    val username: String?,
    /** Null for someone you share nothing with: the title is then `@username`, without a second line. */
    val displayName: String?,
    val avatarId: Int? = null,
    val self: Boolean = false,
    /** The person's custom picture, over the [avatarId] mascot. */
    val avatarAsset: String? = null,
    val avatarUrl: String? = null,
    val admin: Boolean = false,
    val team: Boolean = false,
) {
    val canBlock: Boolean get() = !admin && !team
    val title: String get() = displayName ?: username?.let { "@$it" } ?: "Profile"
    val subtitle: String? get() = if (displayName != null) username?.let { "@$it" } else null
}

/** Matches by id: loaded space members, then `/api/people`, then DM peers (then your own account), else unknown. */
internal fun mentionCard(id: String?, username: String?, state: AppUiState): MentionCard {
    val selfId = state.account?.id ?: state.chatAuthorId
    val self = if (id != null) id == selfId else username != null && state.account?.username?.equals(username, ignoreCase = true) == true
    if (id != null) {
        val peer = state.directConversations.firstNotNullOfOrNull { conversation -> conversation.people.firstOrNull { it.id == id } }
        val admin = peer?.admin == true || state.people.orEmpty().any { it.id == id && it.admin } || state.selectedSpace?.members.orEmpty().any { it.id == id && it.admin }
        val team = peer?.team == true
        state.selectedSpace?.members?.firstOrNull { it.id == id }?.let { return MentionCard(id, it.username, it.displayName, it.avatarId, self, it.avatarAsset, it.avatarUrl, admin, team) }
        state.people?.firstOrNull { it.id == id }?.let { return MentionCard(id, it.username, it.displayName, it.avatarId, self, it.avatarAsset, it.avatarUrl, admin, team) }
        peer?.let { return MentionCard(id, it.username, it.displayName, it.avatarId, self, it.avatarAsset, it.avatarUrl, admin, team) }
    }
    val account = state.account
    if (self && account?.username != null && account.displayName != null) {
        return MentionCard(account.id, account.username, account.displayName, account.avatarId, true, account.avatarAsset, account.avatarUrl)
    }
    return MentionCard(id, username, null, null, self)
}

/**
 * An open card follows live profile changes (`profile.updated`) of someone this client knows by
 * ID: their current name, username and picture. Anyone else keeps the card as it opened.
 */
internal fun refreshedCard(card: MentionCard, state: AppUiState): MentionCard {
    val id = card.id ?: return card
    val known = mentionCard(id, card.username, state)
    return if (known.displayName == null) card else known.copy(self = card.self, admin = known.admin || card.admin, team = known.team || card.team)
}

/** A pinner has an account id and real name/avatar, but no username in pin metadata. */
internal fun authorCard(author: ChatAuthor, state: AppUiState): MentionCard {
    val known = mentionCard(author.id, null, state)
    val card = known.copy(admin = known.admin || author.admin)
    return if (card.username == null) card.copy(displayName = card.displayName ?: author.name, avatarId = author.avatarId, avatarAsset = author.avatarAsset, avatarUrl = author.avatarUrl)
    else card.copy(displayName = card.displayName ?: author.name)
}

/** You are mentioned by id, or by `@everyone`/`@here` in someone else's message. */
internal fun mentionsMe(mentions: List<MessageMention>, authorId: String, selfId: String?): Boolean {
    if (selfId == null) return false
    return mentions.any { it.type == "user" && it.id == selfId } ||
        authorId != selfId && mentions.any { it.type == "everyone" || it.type == "here" }
}
