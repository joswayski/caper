package chat.caper.android.model

import android.content.Context
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * Space permission bits (docs/media.md "Space permissions"). The API sends them as decimal strings;
 * every bit stays below 2^53, so a Long holds them exactly. `PermissionsTest` checks these numbers
 * against shared/permissions/permissions.json, which the app also bundles for the labels and templates.
 * Clients never resolve permissions themselves: they show controls from the bits the API sends.
 */
object Permission {
    const val VIEW_CHANNEL = 1L shl 0
    const val SEND_MESSAGES = 1L shl 1
    const val ATTACH_FILES = 1L shl 2
    const val ADD_REACTIONS = 1L shl 3
    const val MENTION_EVERYONE = 1L shl 4
    const val PIN_MESSAGES = 1L shl 5
    const val MANAGE_MESSAGES = 1L shl 6
    const val CONNECT = 1L shl 7
    const val SPEAK = 1L shl 8
    const val STREAM = 1L shl 9
    const val ADMINISTRATOR = 1L shl 16
    const val MANAGE_SPACE = 1L shl 17
    const val MANAGE_ROLES = 1L shl 18
    const val MANAGE_CHANNELS = 1L shl 19
    const val VIEW_SETTINGS = 1L shl 20
    const val VIEW_AUDIT_LOG = 1L shl 21
    const val CREATE_INVITES = 1L shl 22
    const val MANAGE_INVITES = 1L shl 23
    const val REMOVE_MEMBERS = 1L shl 24
    const val CREATE_EXPRESSIONS = 1L shl 25
    const val MANAGE_EXPRESSIONS = 1L shl 26

    /** The owner's bits: every bit below 2^53. */
    const val ALL = (1L shl 53) - 1
    /** What a new space's `@everyone` role holds; the fallback before the server sends bits. */
    const val EVERYONE_DEFAULT = 33555391L
    /** The bits a channel overwrite can allow or deny. */
    const val CHANNEL_MASK = 1023L
    /** Any of these opens Space settings. */
    const val SETTINGS_ACCESS = MANAGE_SPACE or MANAGE_ROLES or MANAGE_CHANNELS or VIEW_SETTINGS or VIEW_AUDIT_LOG or
        CREATE_INVITES or MANAGE_INVITES or REMOVE_MEMBERS
}

/** Whether these bits hold every bit of [bit]. */
fun Long.holds(bit: Long): Boolean = this and bit == bit

/** A decimal bit string from the API, or null when absent or malformed. */
fun parsePermissions(value: String?): Long? = value?.takeIf { it.isNotEmpty() && it.length <= 16 && it.all(Char::isDigit) }?.toLongOrNull()

/** Your bits in [this] space: the server's, or (an older server) all for the owner and `@everyone`'s default otherwise. */
fun Space.bits(accountId: String?): Long = parsePermissions(permissions)
    ?: if (accountId != null && ownerId == accountId) Permission.ALL else Permission.EVERYONE_DEFAULT

/** Your bits in [this] channel of [space]: the server's, or your space bits without channel bits from an older server. */
fun Channel.bits(space: Space?, accountId: String?): Long = parsePermissions(permissions)
    ?: space?.bits(accountId) ?: Permission.EVERYONE_DEFAULT

/** [this] space, keeping [previous]'s bits when it arrives without any (`space.updated`, older servers). */
fun Space.keepingPermissions(previous: Space?): Space =
    if (permissions != null || previous?.permissions == null || previous.id != id) this else copy(permissions = previous.permissions)

fun Channel.keepingPermissions(previous: Channel?): Channel =
    if (permissions != null || previous?.permissions == null || previous.id != id) this else copy(permissions = previous.permissions)

fun List<Space>.keepingPermissions(previous: List<Space>): List<Space> {
    val byId = previous.associateBy { it.id }
    return map { it.keepingPermissions(byId[it.id]) }
}

/** [this] detail with [previous]'s bits wherever it has none. */
fun SpaceDetail.keepingPermissions(previous: SpaceDetail?): SpaceDetail {
    if (previous == null || previous.space.id != space.id) return this
    val channelsById = previous.channels.associateBy { it.id }
    return copy(
        space = space.keepingPermissions(previous.space),
        channels = channels.map { it.keepingPermissions(channelsById[it.id]) },
    )
}

/** One permission's label and description, from shared/permissions/permissions.json. */
@Serializable data class PermissionInfo(val key: String, val bit: Int, val scope: String, val label: String, val description: String) {
    val value: Long get() = 1L shl bit
}
@Serializable data class RoleTemplate(val key: String, val name: String, val description: String, val permissions: String)
@Serializable data class PermissionCatalog(
    val permissions: List<PermissionInfo>,
    val templates: List<RoleTemplate>,
    val everyoneDefault: String,
    val channelMask: String,
) {
    val spacePermissions: List<PermissionInfo> get() = permissions.filter { it.scope == "space" }
    val channelPermissions: List<PermissionInfo> get() = permissions.filter { it.scope == "channel" }
    fun label(bit: Long): String = permissions.firstOrNull { it.value == bit }?.label ?: "Permission"

    companion object {
        private val json = Json { ignoreUnknownKeys = true }
        @Volatile private var loaded: PermissionCatalog? = null
        fun parse(text: String): PermissionCatalog = json.decodeFromString(serializer(), text)
        /** The bundled copy of shared/permissions/permissions.json. */
        fun load(context: Context): PermissionCatalog =
            loaded ?: parse(context.assets.open("permissions.json").bufferedReader().use { it.readText() }).also { loaded = it }
    }
}

/** Your bits in [channelId] of this space, as the API sent them (see [Channel.bits]). */
fun SpaceDetail.channelBits(channelId: String, accountId: String?): Long =
    channels.firstOrNull { it.id == channelId }?.bits(space, accountId) ?: space.bits(accountId)

/** Whether [accountId] holds any of [bits] in [this] space. */
fun Space.allowsAny(bits: Long, accountId: String?): Boolean = this.bits(accountId) and bits != 0L

/** Role colors offered in the role editor (RGB), after "No color". */
val ROLE_COLORS = listOf(0x638E46, 0x4CC970, 0x3FA7D6, 0x6E7CF2, 0xA66CF0, 0xE0609E, 0xE5534B, 0xE8893C, 0xE2C36B, 0x8F919C)

/** Category filters offered in audit log views, matching the API's `action` shortcuts. */
val AUDIT_CATEGORIES: List<Pair<String, String>> = listOf(
    "" to "All events",
    "members" to "Members",
    "channels" to "Channels",
    "roles" to "Roles",
    "invites" to "Invites",
    "emoji" to "Emoji",
    "messages" to "Messages",
    "space" to "Space",
)

private fun hashName(target: String): String = if (target.startsWith("#")) target else "#$target"

private fun auditOnOff(value: kotlinx.serialization.json.JsonElement?): String {
    val content = (value as? kotlinx.serialization.json.JsonPrimitive)?.content
    return if (content == "true" || content == "on") "On" else "Off"
}

/** The audit log's line: "Alice updated role Moderator". */
fun auditSentence(entry: AuditEntry): String {
    val who = entry.actor.displayName.ifEmpty { entry.actor.username.ifEmpty { "Someone" } }
    val target = entry.targetName?.takeIf { it.isNotEmpty() }
    val channel = target?.let(::hashName) ?: "a channel"
    val what = when (entry.action) {
        "role.create" -> "created role ${target ?: "a role"}"
        "role.update" -> "updated role ${target ?: "a role"}"
        "role.delete" -> "deleted role ${target ?: "a role"}"
        "role.order" -> "reordered roles"
        "member.join" -> when ((entry.changes.firstOrNull { it.key == "via" }?.new as? kotlinx.serialization.json.JsonPrimitive)?.content) {
            "vanity" -> "joined the space via vanity link"
            "invite" -> "joined the space via invite link"
            else -> "joined the space"
        }
        "member.leave" -> "left the space"
        "member.invite" -> "invited ${target ?: "a user"}"
        "member.invite.cancel" -> "cancelled invitation for ${target ?: "a user"}"
        "member.roles" -> "changed roles for ${target ?: "a member"}"
        "member.remove" -> "removed ${target ?: "a member"}"
        "channel.overwrite" -> "changed permissions in $channel"
        "channel.create" -> "created channel $channel"
        "channel.update" -> "updated channel $channel"
        "channel.delete" -> "deleted channel $channel"
        "channel.category" -> "moved channel $channel"
        "channel.member.invite" -> "invited to $channel"
        "channel.member.remove" -> "removed from $channel"
        "channel.message.delete" -> {
            val ch = entry.channelName?.takeIf { it.isNotEmpty() }?.let(::hashName)
            if (ch != null) "deleted a message by ${target ?: "a member"} in $ch"
            else "deleted a message by ${target ?: "a member"}"
        }
        "channel.message.pin" -> "pinned a message in $channel"
        "channel.message.unpin" -> "unpinned a message in $channel"
        "category.create" -> "created category ${target ?: "a category"}"
        "category.update" -> "updated category ${target ?: "a category"}"
        "category.delete" -> "deleted category ${target ?: "a category"}"
        "invite.create" -> "created invite link ${target ?: ""}".trimEnd()
        "invite.revoke" -> "revoked invite link ${target ?: ""}".trimEnd()
        "invite.regenerate" -> "regenerated invite link ${target ?: ""}".trimEnd()
        "vanity.set" -> "set vanity link to /invite/${target ?: ""}"
        "vanity.remove" -> "removed vanity link /invite/${target ?: ""}"
        "emoji.create" -> "added emoji :${target ?: "emoji"}:"
        "emoji.rename" -> "renamed emoji to :${target ?: "emoji"}:"
        "emoji.delete" -> "removed emoji :${target ?: "emoji"}:"
        "space.join_channel" -> if (target == null || target == "None") "turned off join messages" else "set join messages to ${hashName(target)}"
        "space.icon.update" -> "updated the space icon"
        "space.icon.remove" -> "removed the space icon"
        "space.update" -> if (entry.changes.size == 1 && entry.changes[0].key == "emojiSharing") {
            "changed Emoji sharing from ${auditOnOff(entry.changes[0].old)} to ${auditOnOff(entry.changes[0].new)}"
        } else {
            "updated the space"
        }
        else -> if (target != null) "${entry.action} $target" else entry.action
    }
    return "$who $what".trim()
}

private val AUDIT_CHANGE_LABELS: Map<String, String> = mapOf(
    "permissions" to "Permissions",
    "allow" to "Allowed",
    "deny" to "Denied",
    "name" to "Name",
    "color" to "Color",
    "position" to "Position",
    "roleIds" to "Roles",
    "roles" to "Roles",
    "emojiSharing" to "Emoji sharing",
    "private" to "Private",
    "channelId" to "Channel",
    "category" to "Category",
    "via" to "Joined via",
    "code" to "Invite code",
    "vanity" to "Vanity link",
    "maxUses" to "Max uses",
    "expiresAt" to "Expires",
    "messageId" to "Message",
    "member" to "Member",
    "icon" to "Icon",
    "emoji" to "Emoji",
)

private fun auditBits(value: kotlinx.serialization.json.JsonElement?): Long? = when (value) {
    null, kotlinx.serialization.json.JsonNull -> 0L
    is kotlinx.serialization.json.JsonPrimitive -> parsePermissions(value.content)
    else -> null
}

/** A changed value as text: strings and numbers as they are, arrays comma-joined, nothing as "none". */
fun auditValue(value: kotlinx.serialization.json.JsonElement?): String = when (value) {
    null, kotlinx.serialization.json.JsonNull -> "none"
    is kotlinx.serialization.json.JsonPrimitive -> value.content.ifEmpty { "none" }
    is kotlinx.serialization.json.JsonArray -> if (value.isEmpty()) "none" else value.joinToString(", ") { auditValue(it) }
    else -> value.toString()
}

/** One expanded change line, decoding permission bitmasks, colors, and booleans. */
fun auditChange(change: AuditChange, catalog: PermissionCatalog? = null): String {
    val label = AUDIT_CHANGE_LABELS[change.key] ?: change.key.replaceFirstChar { it.uppercaseChar() }
    if (catalog != null && (change.key == "permissions" || change.key == "allow" || change.key == "deny")) {
        val before = auditBits(change.old)
        val after = auditBits(change.new)
        if (before != null && after != null) {
            fun named(bits: Long) = catalog.permissions.filter { bits and it.value != 0L }.map { it.label }
            val added = named(after and before.inv())
            val removed = named(before and after.inv())
            val parts = buildList {
                if (added.isNotEmpty()) add("added ${added.joinToString(", ")}")
                if (removed.isNotEmpty()) add("removed ${removed.joinToString(", ")}")
            }
            return "$label: ${if (parts.isEmpty()) "no change" else parts.joinToString("; ")}"
        }
    }
    if (change.key == "emojiSharing") {
        return "$label: ${auditOnOff(change.old)} → ${auditOnOff(change.new)}"
    }
    if (change.key == "private") {
        fun yn(v: kotlinx.serialization.json.JsonElement?): String {
            val c = (v as? kotlinx.serialization.json.JsonPrimitive)?.content
            return when (c) {
                "true" -> "Yes"
                "false" -> "No"
                else -> auditValue(v)
            }
        }
        return "$label: ${yn(change.old)} → ${yn(change.new)}"
    }
    if (change.key == "color") {
        fun hex(v: kotlinx.serialization.json.JsonElement?): String {
            val prim = v as? kotlinx.serialization.json.JsonPrimitive ?: return auditValue(v)
            val rgb = prim.content.toIntOrNull() ?: return auditValue(v)
            return "#%06X".format(rgb and 0xFFFFFF)
        }
        return "$label: ${hex(change.old)} → ${hex(change.new)}"
    }
    return "$label: ${auditValue(change.old)} → ${auditValue(change.new)}"
}

/**
 * Whether [bit] is held in [channelId] of space [spaceId] (a call's channel): true for DMs (null [spaceId]),
 * null when that space isn't the open one and its channel bits aren't known here.
 */
fun AppUiState.channelAllowsIn(spaceId: String?, channelId: String, bit: Long): Boolean? {
    if (spaceId == null) return true
    val detail = selectedSpace?.takeIf { it.space.id == spaceId } ?: return null
    return detail.channelBits(channelId, account?.id).holds(bit)
}
