package chat.caper.android

import chat.caper.android.data.profileEvent
import chat.caper.android.model.*
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Kotlin bits match shared/permissions/permissions.json, which the app bundles for labels and templates. */
class PermissionsTest {
    private val catalog = PermissionCatalog.parse(
        generateSequence(File("").absoluteFile) { it.parentFile }
            .map { File(it, "shared/permissions/permissions.json") }.first { it.isFile }.readText(),
    )

    @Test fun `constants match the shared permissions file`() {
        val constants = mapOf(
            "VIEW_CHANNEL" to Permission.VIEW_CHANNEL, "SEND_MESSAGES" to Permission.SEND_MESSAGES,
            "ATTACH_FILES" to Permission.ATTACH_FILES, "ADD_REACTIONS" to Permission.ADD_REACTIONS,
            "MENTION_EVERYONE" to Permission.MENTION_EVERYONE, "PIN_MESSAGES" to Permission.PIN_MESSAGES,
            "MANAGE_MESSAGES" to Permission.MANAGE_MESSAGES, "CONNECT" to Permission.CONNECT, "SPEAK" to Permission.SPEAK,
            "STREAM" to Permission.STREAM, "ADMINISTRATOR" to Permission.ADMINISTRATOR, "MANAGE_SPACE" to Permission.MANAGE_SPACE,
            "MANAGE_ROLES" to Permission.MANAGE_ROLES, "MANAGE_CHANNELS" to Permission.MANAGE_CHANNELS,
            "VIEW_SETTINGS" to Permission.VIEW_SETTINGS, "VIEW_AUDIT_LOG" to Permission.VIEW_AUDIT_LOG,
            "CREATE_INVITES" to Permission.CREATE_INVITES, "MANAGE_INVITES" to Permission.MANAGE_INVITES,
            "REMOVE_MEMBERS" to Permission.REMOVE_MEMBERS, "CREATE_EXPRESSIONS" to Permission.CREATE_EXPRESSIONS,
            "MANAGE_EXPRESSIONS" to Permission.MANAGE_EXPRESSIONS,
        )
        assertEquals(constants.keys, catalog.permissions.map { it.key }.toSet())
        catalog.permissions.forEach { assertEquals(it.key, constants.getValue(it.key), it.value) }
        assertEquals(parsePermissions(catalog.everyoneDefault), Permission.EVERYONE_DEFAULT)
        assertEquals(parsePermissions(catalog.channelMask), Permission.CHANNEL_MASK)
        assertEquals(catalog.channelPermissions.fold(0L) { bits, it -> bits or it.value }, Permission.CHANNEL_MASK)
        assertEquals(listOf("admin", "moderator", "readOnlyAdmin"), catalog.templates.map { it.key })
        catalog.templates.forEach { assertTrue(it.key, parsePermissions(it.permissions) != null) }
    }

    @Test fun `bits parse from decimal strings and fall back for older servers`() {
        assertEquals(9007199254740991L, parsePermissions("9007199254740991"))
        assertEquals(Permission.ALL, parsePermissions("9007199254740991"))
        assertNull(parsePermissions("-1")); assertNull(parsePermissions("1e3")); assertNull(parsePermissions(""))
        val owned = Space("space0000001", "Home", ownerId = "owner0000001")
        assertEquals(Permission.ALL, owned.bits("owner0000001"))
        assertEquals(Permission.EVERYONE_DEFAULT, owned.bits("member000001"))
        // A space.updated summary without bits keeps the ones the space had.
        val withBits = owned.copy(permissions = Permission.VIEW_SETTINGS.toString())
        assertEquals(withBits.permissions, owned.keepingPermissions(withBits).permissions)
        assertFalse(withBits.bits("owner0000001").holds(Permission.MANAGE_SPACE))
    }

    @Test fun `space detail decodes roles, member roles and channel bits`() {
        val detail = Json { ignoreUnknownKeys = true }.decodeFromString<SpaceDetail>("""{
            "space":{"id":"space0000001","name":"Home","ownerId":"owner0000001","permissions":"262144"},
            "channels":[{"id":"chan00000001","spaceId":"space0000001","name":"news","private":false,"permissions":"1"}],
            "members":[{"id":"member000001","username":"ada","displayName":"Ada","owner":false,"roleIds":["role00000002","role00000001"]}],
            "roles":[{"id":"role00000001","name":"Mods","color":16711680,"position":2,"permissions":"64","everyone":false},
                     {"id":"role00000002","name":"Plain","color":null,"position":1,"permissions":"0","everyone":false},
                     {"id":"role00000000","name":"@everyone","color":null,"position":0,"permissions":"33555391","everyone":true}]
        }""")
        assertTrue(detail.space.bits("member000001").holds(Permission.MANAGE_ROLES))
        assertFalse(detail.channelBits("chan00000001", "member000001").holds(Permission.SEND_MESSAGES))
        val member = detail.members.single()
        assertEquals(0xFF0000, detail.nameColor(member))
        assertEquals(2, detail.rankOf("member000001"))
        assertEquals(Int.MAX_VALUE, detail.rankOf("owner0000001"))
    }

    @Test fun `space permissions events name the space to reload`() {
        val event = Json.parseToJsonElement("""{"type":"space.permissions","spaceId":"space0000001"}""").jsonObject
        assertEquals(ProfileEvent.SpacePermissions("space0000001"), profileEvent(event))
    }

    @Test fun `direct and read update events parse from the profiles feed`() {
        val direct = Json.parseToJsonElement("""{"type":"direct.updated","conversationId":"dm0000000001"}""").jsonObject
        assertEquals(ProfileEvent.DirectUpdated("dm0000000001"), profileEvent(direct))
        val read = Json.parseToJsonElement("""{"type":"read.updated","spaceId":"space0000001","channelId":"chan00000002","threadRootId":"msg0000000001"}""").jsonObject
        assertEquals(ProfileEvent.ReadUpdated("space0000001", "chan00000002", "msg0000000001"), profileEvent(read))
    }
}
