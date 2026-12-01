package chat.caper.android

import chat.caper.android.model.ChatAuthor

/** Settings → Typing status limits, as the API's: up to 3 emoji and a word of up to 24 characters. */
internal const val TYPING_STATUS_EMOJI_MAX = 3
internal const val TYPING_STATUS_VERB_MAX = 24

/** What the row above the composer says while people type, and the emoji that take the dots' place (none: the dots). */
internal data class TypingIndicator(val label: String, val emojis: List<String>)

/**
 * Web's `typingIndicator` (`apps/web/src/chat/typing.ts`): one person shows their own typing
 * status ("Rose is yapping…" beside their emoji); two or more keep the plain wording so nobody's
 * status speaks for the group. A blank verb reads "typing".
 */
internal fun typingIndicator(authors: List<ChatAuthor>): TypingIndicator = when {
    authors.size > 2 -> TypingIndicator("Several people are typing…", emptyList())
    authors.size == 2 -> TypingIndicator("${authors[0].name} and ${authors[1].name} are typing…", emptyList())
    authors.isEmpty() -> TypingIndicator("", emptyList())
    else -> {
        val status = authors[0].typingStatus
        val verb = status?.verb?.trim()?.takeIf { it.isNotEmpty() } ?: "typing"
        TypingIndicator("${authors[0].name} is $verb…", status?.emojis.orEmpty().take(TYPING_STATUS_EMOJI_MAX))
    }
}
