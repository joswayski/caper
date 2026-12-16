package chat.caper.android.model

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * A space's custom emoji: a reaction's `custom:{id}` carries it so any reader can draw it.
 * [emojiAsset] is the stable cache key; [emojiUrl] is its signed CDN URL, re-signed daily.
 */
@Serializable data class CustomEmoji(val id: String, val name: String, val emojiAsset: String, val emojiUrl: String? = null)

/** One of your spaces in a reaction picker (`GET /api/emojis`): its emoji, sharing setting, and whether you may add more. */
data class EmojiSpace(
    val id: String, val name: String, val iconAsset: String?, val iconUrl: String?, val canCreate: Boolean,
    val emojis: List<CustomEmoji>, val emojiSharing: Boolean = false,
)

/** A space's emoji in its settings, with who added it (`creator*` are null once that account is gone). */
data class SpaceEmoji(
    val emoji: CustomEmoji, val creatorId: String?, val creatorUsername: String?, val creatorDisplayName: String?,
) {
    val addedBy: String get() = "Added by " + (creatorDisplayName?.takeIf { it.isNotBlank() }
        ?: creatorUsername?.takeIf { it.isNotBlank() } ?: "a former member")
}

/** `GET /api/spaces/{space}/emojis`. */
data class SpaceEmojiList(
    val emojis: List<SpaceEmoji>,
    val canCreate: Boolean,
    val canManage: Boolean,
    val emojiSharing: Boolean = false,
)

private fun JsonObject.string(key: String): String? = (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content
private fun JsonObject.flag(key: String): Boolean = (get(key) as? JsonPrimitive)?.takeIf { !it.isString }?.content == "true"

/** A well-formed custom emoji, or null: a missing or malformed one shows as `:custom emoji:`, never fails the message. */
fun customEmojiOf(element: JsonElement?): CustomEmoji? {
    val value = element as? JsonObject ?: return null
    val id = value.string("id")?.takeIf { it.isNotEmpty() } ?: return null
    val name = value.string("name") ?: return null
    val asset = value.string("emojiAsset")?.takeIf { it.isNotEmpty() } ?: return null
    return CustomEmoji(id, name, asset, value.string("emojiUrl"))
}

/** Your spaces in rail order, each with its emoji; malformed spaces and emoji are dropped. */
fun emojiCatalogOf(element: JsonElement): List<EmojiSpace> {
    val spaces = (element as? JsonObject)?.get("spaces") as? JsonArray ?: throw IllegalArgumentException("Custom emoji are unavailable.")
    return spaces.mapNotNull { item ->
        val space = item as? JsonObject ?: return@mapNotNull null
        val id = space.string("id")?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null
        val name = space.string("name") ?: return@mapNotNull null
        val emojis = space["emojis"] as? JsonArray ?: return@mapNotNull null
        EmojiSpace(
            id, name, space.string("iconAsset"), space.string("iconUrl"),
            space.flag("canCreate"), emojis.mapNotNull(::customEmojiOf), space.flag("emojiSharing"),
        )
    }
}

fun spaceEmojiListOf(element: JsonElement): SpaceEmojiList {
    val body = element as? JsonObject
    val emojis = body?.get("emojis") as? JsonArray ?: throw IllegalArgumentException("Emoji are unavailable.")
    return SpaceEmojiList(
        emojis.mapNotNull { item ->
            val emoji = customEmojiOf(item) ?: return@mapNotNull null
            val creator = (item as JsonObject)["creator"] as? JsonObject
            SpaceEmoji(emoji, creator?.string("id"), creator?.string("username"), creator?.string("displayName"))
        },
        canCreate = body.flag("canCreate"),
        canManage = body.flag("canManage"),
        emojiSharing = body.flag("emojiSharing"),
    )
}

/** A reaction's `custom`: null when absent, null or malformed, so one bad group never drops the message. */
object TolerantCustomEmojiSerializer : KSerializer<CustomEmoji?> {
    private val delegate = CustomEmoji.serializer().nullable
    override val descriptor: SerialDescriptor = delegate.descriptor
    override fun serialize(encoder: Encoder, value: CustomEmoji?) = delegate.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): CustomEmoji? {
        val input = decoder as? JsonDecoder ?: return delegate.deserialize(decoder)
        return customEmojiOf(input.decodeJsonElement())
    }
}
