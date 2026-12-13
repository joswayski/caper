package chat.caper.android.data

import chat.caper.android.model.CustomEmoji
import chat.caper.android.model.EmojiSpace
import java.util.Locale
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Custom emoji: pictures a space's members uploaded and named, used only as reactions. A
 * reaction stores `custom:{id}`; message text, the composer and channel categories stay standard.
 */
object EmojiPolicy {
    const val PREFIX = "custom:"
    /** The API refuses more; uploads are prepared on the device to fit. */
    const val MAX_BYTES = 256L * 1024
    const val MAX_EDGE = 256
    /** Stills fit whole within this square, then [SMALLER_EDGES] while the file is still too big. */
    const val EDGE = 128
    val SMALLER_EDGES = listOf(96, 64)

    const val NAME_RULE = "Use 2–32 letters, numbers or underscores."
    const val ANIMATION_LIMIT = "Animated WebP and PNG emoji can be up to 256 KB and 256 × 256. Try a GIF or a still picture."
    const val GIF_TOO_LARGE = "That GIF couldn’t be made small enough for an emoji. Try a shorter one."
    const val TOO_LARGE = "That picture is too large. Try a smaller one."
    const val NOT_ALLOWED = "You can’t add emoji to that space."
    const val RATE_LIMITED = "You’ve added a lot of emoji today. Try again tomorrow."
    const val NAME_TAKEN = "This space already has an emoji with that name."
}

internal fun customEmojiKey(id: String): String = EmojiPolicy.PREFIX + id
internal fun isCustomEmojiKey(emoji: String): Boolean = emoji.startsWith(EmojiPolicy.PREFIX)

/** What a reaction's custom emoji is called: `:party_parrot:`, or `:custom emoji:` when its details are unknown. */
internal fun customEmojiLabel(custom: CustomEmoji?): String = ":${custom?.name?.takeIf { it.isNotBlank() } ?: "custom emoji"}:"

/** What a picker, label or screen reader calls a reaction: the glyph, or `:name:` for a custom emoji. */
internal fun reactionLabel(emoji: String, custom: CustomEmoji?): String = if (isCustomEmojiKey(emoji)) customEmojiLabel(custom) else emoji

private val EmojiExtensionRegex = Regex("\\.[^.]*$")
private val EmojiInvalidCharsRegex = Regex("[^a-z0-9_]+")
private val ValidEmojiNameRegex = Regex("^[a-z0-9_]{2,32}$")

/** `party_parrot` from `Party Parrot!.gif`; empty when nothing usable is left. */
internal fun suggestedEmojiName(filename: String): String = filename
    .replace(EmojiExtensionRegex, "")
    .lowercase(Locale.ROOT)
    .replace(EmojiInvalidCharsRegex, "_")
    .trim('_')
    .take(32)

/**
 * Web's typedEmojiName, a name as typed (like channel names): lowercased, each run of white space or dashes
 * one underscore, then only letters, digits and single underscores, without a leading underscore (a trailing
 * one stays while typing), at most 32.
 */
internal fun typedEmojiName(value: String): String = buildString {
    for (typed in value.lowercase(Locale.ROOT)) {
        val c = if (typed == '-' || typed.isWhitespace()) '_' else typed
        if (c in 'a'..'z' || c in '0'..'9' || (c == '_' && isNotEmpty() && last() != '_')) append(c)
    }
}.take(32)

/** The name to send: trimmed, without the colons or underscores around it, lowercased. */
internal fun normalizedEmojiName(value: String): String = value.trim().trim(':', '_').lowercase(Locale.ROOT)
internal fun validEmojiName(name: String): Boolean = ValidEmojiNameRegex.matches(name)

/** Picker search: a custom emoji's name, also with its underscores read as spaces. */
internal fun customEmojiMatches(name: String, term: String): Boolean {
    val needle = term.trim().lowercase(Locale.ROOT)
    return needle.isEmpty() || name.contains(needle) || name.replace('_', ' ').contains(needle)
}

/** The emoji to draw a new reaction with, from your spaces' catalog. */
internal fun catalogEmoji(spaces: List<EmojiSpace>?, emoji: String): CustomEmoji? {
    if (!isCustomEmojiKey(emoji)) return null
    val id = emoji.removePrefix(EmojiPolicy.PREFIX)
    return spaces?.firstNotNullOfOrNull { space -> space.emojis.firstOrNull { it.id == id } }
}

/** Whether an animation (or GIF) can upload byte for byte as an emoji. */
internal fun emojiFitsUnchanged(byteSize: Long, width: Int, height: Int): Boolean =
    byteSize in 1..EmojiPolicy.MAX_BYTES && width in 1..EmojiPolicy.MAX_EDGE && height in 1..EmojiPolicy.MAX_EDGE

/** Where a still sits, whole and centered, on a transparent square of [side] pixels. */
internal data class EmojiFit(val side: Int, val x: Int, val y: Int, val width: Int, val height: Int)

/** A [width] × [height] picture fitted whole (never cropped or enlarged) within an [edge] square. */
internal fun emojiFit(width: Int, height: Int, edge: Int = EmojiPolicy.EDGE): EmojiFit {
    val scale = min(1.0, edge.toDouble() / max(width, height))
    val w = max(1, (width * scale).roundToInt())
    val h = max(1, (height * scale).roundToInt())
    val side = max(w, h)
    return EmojiFit(side, (side - w) / 2, (side - h) / 2, w, h)
}

/** Readable text for a failed emoji upload, add, rename or removal in [spaceId]. */
internal fun emojiError(error: Throwable, spaceId: String): String = when {
    error is ApiException && error.code == "emoji_name_taken" -> EmojiPolicy.NAME_TAKEN
    error is ApiException && error.code == "emoji_name_invalid" -> EmojiPolicy.NAME_RULE
    else -> pictureError(error, PictureTarget.Emoji(spaceId))
}
