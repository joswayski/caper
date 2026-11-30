package chat.caper.android

import chat.caper.android.model.Account
import chat.caper.android.model.AppUiState
import chat.caper.android.model.Channel
import chat.caper.android.model.BlockedAccount
import chat.caper.android.model.DirectConversation
import chat.caper.android.model.DirectGroup
import chat.caper.android.model.DirectPeer
import chat.caper.android.model.SessionScreen
import chat.caper.android.model.Space
import chat.caper.android.model.SpaceDetail
import chat.caper.android.data.CaperApi
import chat.caper.android.voice.VoiceCallService
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.runCurrent
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceJoinIntentTest {
    private val account = Account("account0001", "fixture", "Fixture Owner")
    private val space = Space("space000001", "Fixture Studio", "account0001")
    private val channel = Channel("channel0001", space.id, "general", false)
    private val intent = VoiceJoinIntent(
        channel.id, space.id, channel.name, space.name, account.displayName!!,
        account.id, accountEpoch = 7, demo = false, controlEpoch = 1,
    )

    @Test fun `permission result requires unchanged account epoch and context`() {
        val current = home()
        assertTrue(intent.isCurrent(current, 7))
        assertFalse("logout and login as same account must invalidate permission", intent.isCurrent(current, 8))
        assertTrue("text navigation does not cancel a voice target", intent.isCurrent(current.copy(selectedChannel = channel.copy(id = "channel0002")), 7))
        assertFalse(intent.isCurrent(current.copy(selectedSpace = SpaceDetail(space, emptyList(), emptyList())), 7))
        assertFalse(intent.isCurrent(current.copy(deniedVoiceChannels = setOf(channel.id)), 7))
        assertFalse(intent.isCurrent(current.copy(selectedSpace = SpaceDetail(space.copy(id = "space000002"), listOf(channel), emptyList())), 7))
        assertFalse("cached listing is insufficient after grant removal", intent.isCurrent(current, 7, emptySet()))
        assertFalse("fresh access does not override logout epoch", intent.isCurrent(current, 8, setOf(channel.id)))
        assertTrue("fresh target permission survives browsing another text channel",
            intent.isCurrent(current.copy(selectedChannel = channel.copy(id = "channel0002")), 7, setOf(channel.id)))
    }

    @Test fun `fresh space access filters revoked target before replacing another call`() = runTest {
        val server = MockWebServer()
        try {
            val currentSpace = Space("space0000001", "Fixture Studio", account.id)
            val currentTarget = Channel("channel00002", currentSpace.id, "design", true)
            val current = home().copy(selectedSpace = SpaceDetail(currentSpace, listOf(currentTarget), emptyList()),
                selectedChannel = Channel("channel00001", currentSpace.id, "general", false))
            val join = intent.copy(spaceId = currentSpace.id, channelId = currentTarget.id)
            server.enqueue(MockResponse().setBody("""{"space":{"id":"space0000001","name":"Fixture Studio","ownerId":"account0001"},"channels":[{"id":"channel00001","spaceId":"space0000001","name":"general","private":false}],"members":[]}"""))
            val fresh = CaperApi(baseUrl = server.url("/").toString()).space("account-secret", currentSpace.id)
            assertEquals("Bearer account-secret", server.takeRequest().headers["Authorization"])
            assertTrue("cached target still exists locally", join.isCurrent(current, 7))
            assertFalse("fresh grant removal must not replace the healthy general call",
                join.isCurrent(current, 7, fresh.channels.mapTo(mutableSetOf()) { it.id }))
            assertFalse(join.isCurrent(current, 8, setOf(currentTarget.id)))
        } finally { server.close() }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test fun `delayed permission or access response after stop cannot start voice`() = runTest {
        val permission = CompletableDeferred<Unit>()
        val first = VoiceCallService.beginJoinAuthorization()
        var starts = 0
        val waitingForPermission = launch {
            permission.await()
            if (VoiceCallService.joinAuthorizationCurrent(first)) starts++
        }
        runCurrent()
        VoiceCallService.invalidateJoinAuthorization() // notification Stop uses the same service gate
        permission.complete(Unit)
        waitingForPermission.join()
        assertEquals(0, starts)

        val access = CompletableDeferred<Set<String>>()
        val second = VoiceCallService.beginJoinAuthorization()
        val waitingForAccess = launch {
            val fresh = access.await()
            if (VoiceCallService.joinAuthorizationCurrent(second) &&
                intent.isCurrent(home(), 7, fresh)) starts++
        }
        runCurrent()
        VoiceCallService.invalidateJoinAuthorization()
        access.complete(setOf(channel.id))
        waitingForAccess.join()
        assertEquals(0, starts)
        assertTrue(VoiceCallService.joinAuthorizationCurrent(VoiceCallService.beginJoinAuthorization()))
    }

    @Test fun `a DM's call joins wherever you are, only in DMs the server lets you call`() {
        val maya = DirectPeer("account00002", "maya", "Maya")
        val dm = DirectConversation("direct000001", maya, lastSeq = "1", readSeq = "1", status = "accepted")
        val join = VoiceJoinIntent(dm.id, null, "Maya", "", account.displayName!!, account.id, accountEpoch = 7, demo = false, controlEpoch = 1)
        val current = home().copy(directConversations = listOf(dm))
        assertTrue("another space and channel open: Accept joins the DM's call", join.isCurrent(current, 7))
        assertTrue(join.isCurrent(current, 7, setOf(dm.id)))
        assertFalse("the server refused it", join.isCurrent(current, 7, emptySet()))
        assertFalse(join.isCurrent(current, 8))
        assertFalse("no longer listed", join.isCurrent(home(), 7))
        assertFalse(join.isCurrent(current.copy(deniedVoiceChannels = setOf(dm.id)), 7))
        assertFalse(join.copy(demo = true).isCurrent(current, 7))
        for (status in listOf("incoming", "outgoing")) assertFalse("a message request either way", join.isCurrent(home().copy(directConversations = listOf(dm.copy(status = status))), 7))
        assertFalse("you blocked them", join.isCurrent(home().copy(directConversations = listOf(dm.copy(blocked = true))), 7))
        assertFalse("blocked elsewhere", join.isCurrent(current.copy(blocks = listOf(BlockedAccount(maya.id, maya.username, maya.displayName))), 7))
        val notes = dm.copy(peer = DirectPeer(account.id, "fixture", "Fixture Owner"))
        assertFalse("your notes", join.isCurrent(home().copy(directConversations = listOf(notes)), 7))
        val group = DirectConversation("direct000001", lastSeq = "1", readSeq = "1", group = DirectGroup(title = "Design crew", members = listOf(maya)))
        assertTrue("a group you are in", join.isCurrent(home().copy(directConversations = listOf(group)), 7))
    }

    private fun home() = AppUiState(
        screen = SessionScreen.Home,
        account = account,
        selectedSpace = SpaceDetail(space, listOf(channel), emptyList()),
        selectedChannel = channel,
    )
}
