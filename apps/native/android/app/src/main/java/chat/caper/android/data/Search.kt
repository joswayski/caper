package chat.caper.android.data

import chat.caper.android.model.ChatMessage
import kotlinx.serialization.Serializable
import java.net.URLEncoder
import java.nio.charset.StandardCharsets

enum class SearchScope(val wire: String) {
    SPACE("space"),
    DIRECT("direct"),
    ALL("all"),
}

enum class SearchSort(val wire: String) {
    RELEVANT("relevant"),
    NEWEST("newest"),
    OLDEST("oldest"),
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
        if (!preferSpaceId.isNullOrBlank()) {
            params += "preferSpaceId" to preferSpaceId
        }
        if (!preferChannelId.isNullOrBlank()) {
            params += "preferChannelId" to preferChannelId
        }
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

    fun locationLabel(currentSpaceId: String?): String = when {
        spaceName.isNullOrBlank() -> channelName
        currentSpaceId != null && spaceId == currentSpaceId -> "#$channelName"
        else -> "$spaceName / #$channelName"
    }

    val matchBadge: String?
        get() = when (matchKind) {
            "image" -> "Photo match"
            "video" -> {
                val secs = matchedTimestampSeconds?.takeIf { it >= 0 }
                if (secs != null) {
                    val hours = secs / 3600
                    val mins = (secs % 3600) / 60
                    val rem = secs % 60
                    val stamp = if (hours > 0) "%d:%02d:%02d".format(hours, mins, rem) else "%d:%02d".format(mins, rem)
                    "Video match · $stamp"
                } else {
                    "Video match"
                }
            }
            "transcript" -> "Transcript"
            "document" -> "Document match"
            "embed_image" -> "Link image"
            "emoji" -> "Emoji match"
            else -> null
        }
}

@Serializable
data class SearchPage(
    val results: List<SearchHit> = emptyList(),
    val hasMore: Boolean = false,
    val nextOffset: Int? = null,
    val engine: String = "",
    val sort: String = "relevant",
)

@Serializable
data class SearchHistoryItem(
    val id: String,
    val scope: String,
    val spaceId: String? = null,
    val query: String = "",
    val sort: String = "relevant",
    val lastUsedAt: String = "",
)

@Serializable
data class SearchHistoryPage(
    val items: List<SearchHistoryItem> = emptyList(),
)
