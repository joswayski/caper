package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import chat.caper.android.model.EmbedBlock
import kotlinx.serialization.Serializable
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

enum class SearchScope(val wire: String) {
    SPACE("space"),
    DIRECT("direct"),
    ALL("all"),
    ;

    companion object {
        fun fromWire(raw: String): SearchScope = when (raw) {
            "space" -> SPACE
            "direct" -> DIRECT
            else -> ALL
        }
    }
}

enum class SearchSort(val wire: String) {
    RELEVANT("relevant"),
    NEWEST("newest"),
    OLDEST("oldest"),
    ;

    companion object {
        fun fromWire(raw: String): SearchSort? = when (raw) {
            "relevant" -> RELEVANT
            "newest" -> NEWEST
            "oldest" -> OLDEST
            else -> null
        }
    }
}

data class SearchHasOption(
    val value: String,
    val label: String,
    val detail: String,
)

val SEARCH_HAS_OPTIONS = listOf(
    SearchHasOption("image", "Image", "Photos and screenshots"),
    SearchHasOption("video", "Video", "Uploaded videos"),
    SearchHasOption("voice", "Voice note", "Recorded voice messages"),
    SearchHasOption("audio", "Audio", "Audio files"),
    SearchHasOption("file", "File / PDF", "Documents and attachments"),
    SearchHasOption("gif", "GIF", "GIFs and stickers"),
    SearchHasOption("link", "Link", "Messages with URLs"),
    SearchHasOption("embed", "Embed", "Link previews"),
    SearchHasOption("reaction", "Reaction", "Messages with reactions"),
    SearchHasOption("emoji", "Custom emoji", "Messages with custom emojis"),
    SearchHasOption("pin", "Pinned", "Pinned messages"),
)

@Serializable
data class SearchFilters(
    val from: List<String> = emptyList(),
    val inChannels: List<String> = emptyList(),
    val mentions: List<String> = emptyList(),
    val has: List<String> = emptyList(),
    val authorType: String = "",
    val pinned: String = "",
    val after: String = "",
    val before: String = "",
) {
    val activeCount: Int
        get() = from.size + inChannels.size + mentions.size + has.size +
            (if (authorType.isNotEmpty()) 1 else 0) +
            (if (pinned.isNotEmpty()) 1 else 0) +
            (if (after.isNotEmpty()) 1 else 0) +
            (if (before.isNotEmpty()) 1 else 0)

    val isEmpty: Boolean get() = activeCount == 0

    val pinnedBool: Boolean?
        get() = when (pinned) {
            "true" -> true
            "false" -> false
            else -> null
        }

    fun toggleHas(tag: String): SearchFilters =
        copy(has = if (tag in has) has - tag else has + tag)

    fun addFrom(raw: String): SearchFilters {
        val cleaned = raw.trim().trimStart('@', '#')
        return if (cleaned.isEmpty() || cleaned in from) this else copy(from = from + cleaned)
    }

    fun addIn(raw: String): SearchFilters {
        val cleaned = raw.trim().removePrefix("#")
        return if (cleaned.isEmpty() || cleaned in inChannels) this else copy(inChannels = inChannels + cleaned)
    }

    fun addMention(raw: String): SearchFilters {
        val cleaned = raw.trim().trimStart('@', '#')
        return if (cleaned.isEmpty() || cleaned in mentions) this else copy(mentions = mentions + cleaned)
    }

    fun describeTokens(): List<String> = buildList {
        from.forEach { add("from:@$it") }
        inChannels.forEach { add(formatInFilterToken(it)) }
        has.forEach { add("has:$it") }
        mentions.forEach { add("mentions:@$it") }
        if (after.isNotEmpty()) add("after:$after")
        if (before.isNotEmpty()) add("before:$before")
        if (authorType.isNotEmpty()) add("author:$authorType")
        if (pinned == "true") add("is:pinned") else if (pinned == "false") add("pinned:false")
    }
}

fun formatInFilterToken(value: String): String {
    val trimmed = value.trim()
    if (trimmed.isEmpty()) return ""
    val lower = trimmed.lowercase(Locale.ROOT)
    if (lower == "dm" || lower == "dms" || lower == "direct" || lower == "directs") return "in:dms"
    if (trimmed.startsWith("@")) return "in:$trimmed"
    if (trimmed.contains(" ")) return "in:\"$trimmed\""
    return "in:#${trimmed.removePrefix("#")}"
}

fun isoDateDaysAgo(days: Long): String =
    LocalDate.now(ZoneOffset.UTC).minusDays(days).format(DateTimeFormatter.ISO_LOCAL_DATE)

fun formatSearchHitDate(iso: String): String = runCatching {
    val instant = Instant.parse(iso)
    val local = instant.atZone(ZoneId.systemDefault()).toLocalDate()
    val now = LocalDate.now(ZoneId.systemDefault())
    val pattern = if (local.year == now.year) "MMM d" else "MMM d, yyyy"
    local.format(patternFormatter(pattern, Locale.getDefault()))
}.getOrDefault("")

data class SearchSuggestion(
    val label: String,
    val detail: String? = null,
    val insertText: String,
)

data class SearchSuggestionGroup(
    val tokenStart: Int,
    val tokenEnd: Int,
    val heading: String,
    val items: List<SearchSuggestion>,
)

fun getSearchSuggestions(
    query: String,
    members: List<Pair<String, String>>,
    channels: List<String>,
    directs: List<Triple<String, String, String?>>,
    currentChannelName: String? = null,
    currentDirectId: String? = null,
): SearchSuggestionGroup? {
    if (query.isEmpty()) return null
    val end = query.length
    var start = end
    while (start > 0 && !query[start - 1].isWhitespace()) start--
    val token = query.substring(start, end)
    if (token.isEmpty()) return null
    val lower = token.lowercase(Locale.ROOT)

    fun matchMembers(partial: String, prefix: String): List<SearchSuggestion> =
        members.filter { (u, d) ->
            partial.isEmpty() || u.lowercase(Locale.ROOT).contains(partial) || d.lowercase(Locale.ROOT).contains(partial)
        }.take(7).map { (u, d) -> SearchSuggestion(d, "@$u", "$prefix$u ") }

    fun matchChannels(partial: String): List<SearchSuggestion> {
        val cur = currentChannelName?.lowercase(Locale.ROOT)
        return channels.filter { partial.isEmpty() || it.lowercase(Locale.ROOT).contains(partial) }
            .sortedBy { if (it.lowercase(Locale.ROOT) == cur) 0 else 1 }
            .take(8)
            .map { SearchSuggestion("#$it", if (it.lowercase(Locale.ROOT) == cur) "Current channel" else null, "in:#$it ") }
    }

    if (token.startsWith("@") && !token.contains(":")) {
        val items = matchMembers(lower.drop(1), "from:@")
        return items.takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "From user", it) }
    }
    if (token.startsWith("#") && !token.contains(":")) {
        val items = matchChannels(lower.drop(1))
        return items.takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "In channel", it) }
    }
    val colon = token.indexOf(':')
    if (colon <= 0) return null
    val prefix = lower.substring(0, colon)
    val rawVal = token.substring(colon + 1)
    val value = rawVal.lowercase(Locale.ROOT)

    return when (prefix) {
        "from" -> matchMembers(value.removePrefix("@"), "from:@").takeIf { it.isNotEmpty() }
            ?.let { SearchSuggestionGroup(start, end, "From user", it) }
        "mentions", "mention" -> matchMembers(value.removePrefix("@"), "mentions:@").takeIf { it.isNotEmpty() }
            ?.let { SearchSuggestionGroup(start, end, "Mentions user", it) }
        "in", "channel" -> {
            val dmOnly = rawVal.startsWith("@")
            val partial = value.trimStart('#', '@')
            val out = mutableListOf<SearchSuggestion>()
            if (!dmOnly) out += matchChannels(partial)
            if (directs.isNotEmpty() && !dmOnly && (partial.isEmpty() || "dms".contains(partial) || "direct messages".contains(partial))) {
                out += SearchSuggestion("All DMs", "in:dms", "in:dms ")
            }
            directs.filter { (_, label, username) ->
                partial.isEmpty() || label.lowercase(Locale.ROOT).contains(partial) || (username?.lowercase(Locale.ROOT)?.contains(partial) == true)
            }.sortedBy { if (it.first == currentDirectId) 0 else 1 }.take(6).forEach { (id, label, username) ->
                val insert = username?.let { "in:@$it " } ?: if (label.contains(" ")) "in:\"$label\" " else "in:$label "
                val detail = if (id == currentDirectId) "Current DM" else username?.let { "@$it" } ?: "DM"
                out += SearchSuggestion(label, detail, insert)
            }
            out.take(10).takeIf { it.isNotEmpty() }?.let {
                SearchSuggestionGroup(start, end, if (directs.isEmpty()) "In channel" else "In channel or DM", it)
            }
        }
        "has" -> SEARCH_HAS_OPTIONS.filter {
            value.isEmpty() || it.value.contains(value) || it.label.lowercase(Locale.ROOT).contains(value)
        }.take(8).map { SearchSuggestion("has:${it.value}", it.detail, "has:${it.value} ") }
            .takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "Contains", it) }
        "is" -> listOf("pinned" to "Pinned messages", "thread" to "Messages in threads")
            .filter { value.isEmpty() || it.first.contains(value) }
            .map { SearchSuggestion("is:${it.first}", it.second, "is:${it.first} ") }
            .takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "Message state", it) }
        "author" -> if (rawVal.startsWith("@")) {
            matchMembers(value.removePrefix("@"), "from:@").takeIf { it.isNotEmpty() }
                ?.let { SearchSuggestionGroup(start, end, "From user", it) }
        } else {
            listOf(
                Triple("user", "Member", "Signed-in account"),
                Triple("guest", "Guest", "Guest sender"),
                Triple("bot", "Bot", "Automated sender"),
            ).filter { value.isEmpty() || it.first.contains(value) || it.second.lowercase(Locale.ROOT).contains(value) }
                .map { SearchSuggestion("author:${it.first}", it.third, "author:${it.first} ") }
                .takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "Author type", it) }
        }
        "after", "before", "during" -> listOf(
            isoDateDaysAgo(0) to "Today",
            isoDateDaysAgo(1) to "Yesterday",
            isoDateDaysAgo(7) to "7 days ago",
            isoDateDaysAgo(30) to "30 days ago",
        ).filter { value.isEmpty() || it.first.contains(value) || it.second.lowercase(Locale.ROOT).contains(value) }
            .map { SearchSuggestion("$prefix:${it.first}", it.second, "$prefix:${it.first} ") }
            .takeIf { it.isNotEmpty() }?.let { SearchSuggestionGroup(start, end, "Date", it) }
        else -> null
    }
}

data class SearchQuery(
    val q: String = "",
    val scope: SearchScope = SearchScope.ALL,
    val spaceId: String? = null,
    val preferSpaceId: String? = null,
    val preferChannelId: String? = null,
    val from: List<String> = emptyList(),
    val inChannels: List<String> = emptyList(),
    val mentions: List<String> = emptyList(),
    val has: List<String> = emptyList(),
    val authorType: String? = null,
    val pinned: Boolean? = null,
    val after: String? = null,
    val before: String? = null,
    val sort: SearchSort? = null,
    val limit: Int = 25,
    val offset: Int = 0,
) {
    fun requestPath(): String {
        val params = mutableListOf<Pair<String, String>>()
        val trimmed = q.trim()
        if (trimmed.isNotEmpty()) params += "q" to trimmed
        params += "scope" to scope.wire
        if (scope == SearchScope.SPACE && !spaceId.isNullOrBlank()) {
            params += "spaceId" to spaceId
        }
        if (!preferSpaceId.isNullOrBlank()) params += "preferSpaceId" to preferSpaceId
        if (!preferChannelId.isNullOrBlank()) params += "preferChannelId" to preferChannelId
        if (from.isNotEmpty()) params += "from" to from.joinToString(",")
        if (inChannels.isNotEmpty()) params += "in" to inChannels.joinToString(",")
        if (mentions.isNotEmpty()) params += "mentions" to mentions.joinToString(",")
        if (has.isNotEmpty()) params += "has" to has.joinToString(",")
        if (!authorType.isNullOrBlank()) params += "authorType" to authorType
        if (pinned != null) params += "pinned" to if (pinned) "true" else "false"
        if (!after.isNullOrBlank()) params += "after" to after
        if (!before.isNullOrBlank()) params += "before" to before
        if (sort != null) params += "sort" to sort.wire
        params += "limit" to limit.toString()
        if (offset > 0) params += "offset" to offset.toString()

        val encoded = params.joinToString("&") { (k, v) ->
            "${URLEncoder.encode(k, StandardCharsets.UTF_8.name())}=${URLEncoder.encode(v, StandardCharsets.UTF_8.name())}"
        }
        return "/api/search?$encoded"
    }
}

data class SearchThumbnail(
    val key: String,
    val url: String,
    val isEmoji: Boolean,
    val isMatched: Boolean,
)

@Serializable
data class SearchHit(
    val message: ChatMessage,
    val spaceId: String? = null,
    val spaceName: String? = null,
    val channelId: String,
    val channelName: String,
    val channelKind: String = "space",
    val matchKind: String = "message",
    val matchSource: String = "keyword",
    val matchedAssetId: String? = null,
    val matchedAssetUrl: String? = null,
    val matchedTimestampSeconds: Long? = null,
    val snippet: String? = null,
    val score: Double = 0.0,
) {
    val locationLabel: String
        get() = locationLabel(null)

    fun locationLabel(currentSpaceId: String?): String =
        if (!spaceName.isNullOrBlank()) {
            if (currentSpaceId != null && spaceId == currentSpaceId) "#$channelName"
            else "$spaceName / #$channelName"
        } else {
            "DM · $channelName"
        }

    /** Primary visual preview thumbnail for this hit, mirroring web's `SearchDialog`. */
    fun thumbnail(): SearchThumbnail? {
        if (matchKind == "emoji" && !matchedAssetUrl.isNullOrBlank()) {
            val key = matchedAssetId?.let { "search-emoji:$it" } ?: "search-emoji:${message.id}"
            return SearchThumbnail(key = key, url = matchedAssetUrl, isEmoji = true, isMatched = true)
        }
        val visuals = message.content.attachments.mapNotNull { att ->
            if (att.kind != "image" && att.kind != "video") return@mapNotNull null
            val url = att.previewUrl?.takeIf { it.isNotBlank() } ?: att.url?.takeIf { it.isNotBlank() } ?: return@mapNotNull null
            att to url
        }
        if (matchedAssetId != null) {
            visuals.firstOrNull { it.first.id == matchedAssetId }?.let { (att, url) ->
                return SearchThumbnail(key = "search-att:${att.id}", url = url, isEmoji = false, isMatched = true)
            }
        }
        visuals.firstOrNull()?.let { (att, url) ->
            val matched = matchKind == "image" || matchKind == "video" || matchedAssetId == att.id
            return SearchThumbnail(key = "search-att:${att.id}", url = url, isEmoji = false, isMatched = matched)
        }
        message.content.gif?.let { gif ->
            val url = listOfNotNull(gif.still, gif.webp, gif.gif).firstOrNull { it.isNotBlank() }
            if (url != null) {
                return SearchThumbnail(
                    key = "search-gif:${gif.slug}",
                    url = url,
                    isEmoji = false,
                    isMatched = matchKind == "image" || matchKind == "video" || matchKind == "embed_image",
                )
            }
        }
        for (embed in message.content.embeds) {
            var firstImage: String? = null
            var poster: String? = null
            for (block in embed.blocks) {
                when (block) {
                    is EmbedBlock.Images -> {
                        val firstUrl = block.items.firstOrNull()?.url?.takeIf { it.isNotBlank() }
                        if (firstUrl != null) {
                            if (block.thumbnail) {
                                return SearchThumbnail(
                                    key = "search-embed:${message.id}",
                                    url = firstUrl,
                                    isEmoji = false,
                                    isMatched = matchKind == "embed_image",
                                )
                            }
                            if (firstImage == null) firstImage = firstUrl
                        }
                    }
                    is EmbedBlock.Player -> if (poster == null && !block.poster.isNullOrBlank()) poster = block.poster
                    is EmbedBlock.Video -> if (poster == null && !block.poster.isNullOrBlank()) poster = block.poster
                    else -> {}
                }
            }
            val url = firstImage ?: poster
            if (url != null) {
                return SearchThumbnail(
                    key = "search-embed:${message.id}",
                    url = url,
                    isEmoji = false,
                    isMatched = matchKind == "embed_image",
                )
            }
        }
        if (!matchedAssetUrl.isNullOrBlank()) {
            val key = matchedAssetId?.let { "search-asset:$it" } ?: "search-asset:${message.id}"
            return SearchThumbnail(key = key, url = matchedAssetUrl, isEmoji = false, isMatched = true)
        }
        return null
    }

    /** Returns `(mainText, subtleFilename)` so filename-only photo hits stay clean. */
    fun displayText(): Pair<String, String?> {
        val raw = (snippet?.takeIf { it.isNotBlank() } ?: message.content.text).trim()
        val isFilenameOnly = message.content.text.isBlank() &&
            message.content.attachments.any {
                (it.kind == "image" || it.kind == "video") &&
                    it.name.trim().equals(raw, ignoreCase = true)
            }
        return if (isFilenameOnly && raw.isNotEmpty()) "" to raw else raw to null
    }

    val matchBadge: String?
        get() = when (matchKind) {
            "image" -> "Photo match"
            "video" -> {
                val secs = matchedTimestampSeconds
                if (secs != null && secs >= 0) {
                    val h = secs / 3600
                    val m = (secs % 3600) / 60
                    val s = secs % 60
                    val stamp = if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
                    "Video match · $stamp"
                } else {
                    "Video match"
                }
            }
            "transcript" -> {
                val att = matchedAssetId?.let { id -> message.content.attachments.firstOrNull { it.id == id } }
                when {
                    att?.kind == "video" -> "Video transcript"
                    att?.voice == true -> "Voice transcript"
                    else -> "Transcript"
                }
            }
            "document" -> "Document match"
            "embed_image" -> "Link image"
            "emoji" -> "Emoji match"
            else -> null
        }
}

@Serializable
data class SearchCorrection(
    val from: String = "",
    val to: String = "",
)

@Serializable
data class SearchDidYouMean(
    val query: String = "",
    val corrections: List<SearchCorrection> = emptyList(),
) {
    val displayLabel: String
        get() = if (corrections.size == 1) corrections[0].to else query
}

@Serializable
data class SearchPage(
    val results: List<SearchHit> = emptyList(),
    val hasMore: Boolean = false,
    val nextOffset: Int? = null,
    val engine: String = "",
    val sort: String = "relevant",
    val didYouMean: SearchDidYouMean? = null,
)

@Serializable
data class SearchHistoryItem(
    val id: String,
    val scope: String,
    val spaceId: String? = null,
    val query: String = "",
    val filters: SearchFilters = SearchFilters(),
    val sort: String = "relevant",
    val lastUsedAt: String = "",
)

@Serializable
data class SearchHistoryPage(
    val items: List<SearchHistoryItem> = emptyList(),
)

@Serializable
data class CustomEmojiSearchHit(
    val id: String,
    val spaceId: String = "",
    val name: String = "",
    val score: Double = 0.0,
    val matchSource: String = "",
)

@Serializable
data class CustomEmojiSearchPage(
    val items: List<CustomEmojiSearchHit> = emptyList(),
)
