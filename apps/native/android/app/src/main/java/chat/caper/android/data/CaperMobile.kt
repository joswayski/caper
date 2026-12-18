package chat.caper.android.data

/**
 * Caper's shared Rust logic (apps/native/mobile), the same sources the desktop
 * clients compile. Results are flat arrays of UTF-16 offsets into the string
 * passed in; apps/native/mobile/src/lib.rs documents each layout.
 */
internal object CaperMobile {
    init {
        System.loadLibrary("caper_mobile")
    }

    /** New destination file; 0 success, 1 unsupported, 2 malformed, 3 I/O failure. */
    @JvmStatic external fun cleanMetadata(source: String, destination: String, contentType: String): Int

    /**
     * `[start, end, style]` per visible span of formatted text; style bits ([FormatStyle]) are 1 bold,
     * 2 italic, 4 underline, 8 strikethrough, 16 spoiler and 32 quote.
     */
    @JvmStatic external fun formatSpans(text: String): IntArray

    /** `[start, end, scheme]` per link: scheme 8 is `https://`, 7 `http://`, 0 `www.`. */
    @JvmStatic external fun linkSpans(text: String): IntArray

    /** `[start, end]` per `@mention` token (shared/messages/mentions.rs), covering the `@` and its name. */
    @JvmStatic external fun mentionSpans(text: String): IntArray

    /**
     * What an edit-history comparison highlights: the number of `before` spans, then `[start, end]`
     * per highlighted span, `before` spans first.
     */
    @JvmStatic external fun historyDiffSpans(before: String, after: String): IntArray

    /**
     * One composer edit (shared/messages/composer.rs): `[start, end, pending]` and then the edited
     * text's UTF-16 units. [start] and [end] are offsets into [next].
     */
    @JvmStatic external fun composerEdit(previous: String, next: String, start: Int, end: Int, continuing: Int): IntArray

    /**
     * A toolbar toggle of [style] (one [FormatStyle] bit) for the selection [start]..[end] of [text]
     * (shared/messages/composer.rs): `[start, end]` and then the new text's UTF-16 units, or empty
     * when the selection cannot take that change.
     */
    @JvmStatic external fun composerToggle(text: String, start: Int, end: Int, style: Int): IntArray

    /** The [FormatStyle] bits any visible character of the selection [start]..[end] of [text] has. */
    @JvmStatic external fun selectionStyles(text: String, start: Int, end: Int): Int

    /**
     * Packed formatting toolbar masks for the selection [start]..[end] of [text]: active
     * [FormatStyle] bits in bits 0..7 and allowed toggle [FormatStyle] bits in bits 8..15.
     */
    @JvmStatic external fun selectionToolbarMasks(text: String, start: Int, end: Int): Int

    /** Loads the catalog.json asset's bytes for [emojiSuggestions]; false when they are not a catalog. */
    @JvmStatic external fun emojiCatalog(json: ByteArray): Boolean

    /**
     * The `:` token with the caret at [caret] (shared/messages/emoji.rs): `[start, end]` in [text],
     * then the query's characters, or empty when none is open.
     */
    @JvmStatic external fun emojiToken(text: String, caret: Int): IntArray

    /** Positions in the loaded catalog web offers for [query], best first. */
    @JvmStatic external fun emojiSuggestions(query: String): IntArray

    /** Whether a display or space name holds a character names may not (shared/names/cases.json). */
    @JvmStatic external fun nameHasHidden(text: String): Boolean

    /** Web's normalizeChannelName, one ASCII character per value. */
    @JvmStatic external fun channelName(text: String): IntArray

    /** Web's channelNameError ([channel]) or spaceNameError: the message's ASCII characters, or empty when valid. */
    @JvmStatic external fun nameError(text: String, channel: Boolean): IntArray

    /** `[start, end]` of the space name web sends (`name.trim()`). */
    @JvmStatic external fun spaceName(text: String): IntArray

    /** Web's inviteCode: the code (generated or vanity), one ASCII character per value, or empty. */
    @JvmStatic external fun inviteCode(text: String): IntArray
    /** A message link's `<channel>/<message>`, one ASCII character per value, or empty. */
    @JvmStatic external fun messageLink(text: String): IntArray

    /**
     * Top-level prose and fenced code blocks (shared/messages/code.rs): `[kind, start, end, flags]`
     * per block, where kind 0 is prose and kind 1 is a code block with `flags & 255` language id
     * and `(flags and 256) != 0` when auto-detected.
     */
    @JvmStatic external fun codeBlocks(text: String): IntArray

    /** Syntax highlight spans for [code] in [language]: `[start, end, tokenKind]` per token. */
    @JvmStatic external fun highlightCode(code: String, language: Int): IntArray
}
