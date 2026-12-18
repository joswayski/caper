package chat.caper.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import chat.caper.android.model.AppUiState
import chat.caper.android.model.Channel
import chat.caper.android.model.Participant
import chat.caper.android.model.Space
import chat.caper.android.model.SpaceDetail
import chat.caper.android.model.VisitUi
import chat.caper.android.ui.CaperTheme
import chat.caper.android.voice.VoiceState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Voice in the sidebar: a live channel is one [ChannelVoiceCard] in its place in the list, your
 * call's Share and Leave live in [AttachedVoiceDrawer] inside [AccountBar], and
 * [LiveNowSection] above Channels only renders a visited feedback channel's live room.
 */
@RunWith(AndroidJUnit4::class)
class LiveNowUiTest {
    @get:Rule val compose = createComposeRule()

    private fun people(prefix: String, count: Int) = (1..count).map { Participant("$prefix$it", "$prefix $it", muted = false, deafened = false, tracks = emptyList()) }
    private fun channel(id: String) = Channel(id, "space", id, private = false)

    private val detail = SpaceDetail(Space("space", "Fixture Studio"), listOf("general", "design", "planning", "random", "lobby").map(::channel), members = emptyList())

    @Test fun listedVoiceAndActiveCallsLeaveNothingAboveTheChannels() {
        val state = AppUiState(
            selectedSpace = detail,
            voiceRosters = mapOf("design" to people("Maya", 4), "planning" to people("Alex", 2), "random" to people("Sam", 1)),
            voiceAvailability = detail.channels.associate { it.id to true },
        )
        val voice = mutableStateOf(VoiceState())
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(280.dp)) {
                    LiveNowSection(state, voice.value, null, joinVoice = {}, prepareVoice = {}, openChannel = {})
                }
            }
        }
        for (gone in listOf("Live now", "rooms", "more live", "Show less", "Maya 1", "Join")) compose.onNodeWithText(gone, substring = true).assertDoesNotExist()
        compose.onNodeWithContentDescription("Join voice in #design").assertDoesNotExist()

        // Even an active call in another space does not appear in LiveNowSection: it lives in AttachedVoiceDrawer.
        compose.runOnIdle {
            voice.value = VoiceState(phase = VoiceState.Phase.CONNECTED, channelId = "elsewhere", spaceId = "other", channelName = "standup",
                spaceName = "Other Space", selfId = "me1", participants = people("me", 1))
        }
        compose.onNodeWithText("standup").assertDoesNotExist()
        compose.onNodeWithText("Other Space").assertDoesNotExist()
        compose.onNodeWithContentDescription("Disconnect").assertDoesNotExist()
    }

    @Test fun aVisitedChannelsLiveRoomSitsAboveTheChannelsAndJoinsWithoutOpeningIt() {
        val visited = Channel("report", "other", "support", private = false)
        val state = AppUiState(
            selectedSpace = detail, selectedChannel = visited,
            visit = VisitUi(channelId = "report", spaceId = "other", spaceName = "Other", channelName = "support", direct = false),
            voiceRosters = mapOf("report" to people("Bea", 2)), voiceAvailability = mapOf("report" to true),
            voiceSessionStartedAt = mapOf("report" to System.currentTimeMillis() - 65_000),
        )
        val joined = mutableListOf<String>()
        val opened = mutableListOf<String>()
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(280.dp)) {
                    LiveNowSection(state, VoiceState(), null, joinVoice = { joined += it.id }, prepareVoice = {},
                        openChannel = { opened += it.id })
                }
            }
        }
        compose.onNodeWithText("support").assertExists()
        compose.onNodeWithContentDescription("Call duration").assertExists()
        compose.onNodeWithText("Bea 1 and Bea 2", useUnmergedTree = true).performClick()
        compose.runOnIdle { assertEquals(listOf("report"), opened) }
        compose.onNodeWithContentDescription("Join voice in #support").assertIsEnabled().performClick()
        compose.runOnIdle { assertEquals(listOf("report"), joined); assertEquals(listOf("report"), opened) }
    }

    @Test fun anotherRoomsCardShowsItsTimerNamesAndJoinWithoutOpeningChat() {
        val action = mutableStateOf(VoiceJoinAction(switch = false, joining = false, enabled = true, unavailableLabel = null))
        var opened = 0
        var joined = 0
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(280.dp)) {
                    ChannelVoiceCard(
                        channelName = "design",
                        people = people("Maya", 8),
                        isOwnCall = false,
                        sessionStartedAt = System.currentTimeMillis() - 1_701_000,
                        voice = null,
                        account = null,
                        joinAction = action.value,
                        open = { opened++ },
                        join = { joined++ },
                        prepare = {},
                    )
                }
            }
        }
        val title = compose.onNodeWithText("design", useUnmergedTree = true).getUnclippedBoundsInRoot()
        val timer = compose.onNodeWithContentDescription("Call duration", useUnmergedTree = true).getUnclippedBoundsInRoot()
        val names = compose.onNodeWithText("Maya 1, Maya 2 and 6 more", useUnmergedTree = true).getUnclippedBoundsInRoot()
        val join = compose.onNodeWithContentDescription("Join voice in #design").assertIsEnabled().getUnclippedBoundsInRoot()
        // The timer ends the title row; the names and Join share the row under it.
        assertTrue(title.right <= timer.left && timer.bottom <= names.top && names.right <= join.left)
        compose.onNodeWithText("Live", substring = true).assertDoesNotExist()

        compose.onNodeWithText("Maya 1, Maya 2 and 6 more", useUnmergedTree = true).performClick()
        compose.runOnIdle { assertEquals(1, opened); assertEquals(0, joined) }
        compose.onNodeWithText("design", useUnmergedTree = true).performClick()
        compose.runOnIdle { assertEquals(2, opened); assertEquals(0, joined) }
        compose.onNodeWithContentDescription("Join voice in #design").performClick()
        compose.runOnIdle { assertEquals(2, opened); assertEquals(1, joined) }

        // A Join that can't be pressed yet doesn't open the chat either.
        compose.runOnIdle { action.value = VoiceJoinAction(switch = false, joining = false, enabled = false, unavailableLabel = "Checking voice availability…") }
        compose.onNodeWithContentDescription("Checking voice availability…").performClick()
        compose.runOnIdle { assertEquals(2, opened); assertEquals(1, joined) }
    }

    @Test fun aNarrowCardKeepsTheNamesAndTheTimer() {
        val action = VoiceJoinAction(switch = false, joining = false, enabled = true, unavailableLabel = null)
        compose.setContent {
            CaperTheme {
                // Phones' Browse drawer leaves a card about this wide.
                Column(Modifier.width(200.dp)) {
                    ChannelVoiceCard(
                        channelName = "design", people = people("Maya", 4), isOwnCall = false,
                        sessionStartedAt = System.currentTimeMillis() - 2_164_000, voice = null, account = null,
                        joinAction = action, open = {}, join = {}, prepare = {},
                    )
                }
            }
        }
        val names = compose.onNodeWithText("Maya 1, Maya 2 and 2 more", useUnmergedTree = true).getUnclippedBoundsInRoot()
        assertTrue(names.right - names.left > 0.dp)
        compose.onNodeWithContentDescription("Call duration", useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Join voice in #design").assertIsEnabled()
    }

    @Test fun yourCallsCardShowsTheTimerAndListsEveryonesVolume() {
        val voice = mutableStateOf(VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "me1",
            participants = listOf(Participant("me1", "Jose", muted = false, deafened = false, tracks = emptyList())),
        ))
        var opened = 0
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(280.dp)) {
                    ChannelVoiceCard(
                        channelName = "design",
                        people = voice.value.participants,
                        isOwnCall = true,
                        sessionStartedAt = System.currentTimeMillis() - 8_000,
                        voice = voice.value,
                        account = null,
                        joinAction = null,
                        open = { opened++ },
                        join = {},
                        prepare = {},
                    )
                }
            }
        }
        compose.onNodeWithText("Just you", useUnmergedTree = true).assertExists()
        // Everyone sees the room's timer, on your own card too.
        compose.onNodeWithContentDescription("Call duration", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Join").assertDoesNotExist()
        // A tap on the people lists everyone inline instead of opening the chat; your row opens Input and Output.
        compose.onNodeWithText("Just you", useUnmergedTree = true).performClick()
        compose.onNodeWithContentDescription("Input volume").assertDoesNotExist()
        compose.onNodeWithText("You").performClick()
        compose.onNodeWithContentDescription("Input volume").assertExists()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "100%"))
        compose.onNodeWithContentDescription("Output volume").assertExists()
        compose.onNodeWithText("Hide").performClick()
        compose.onNodeWithContentDescription("Input volume").assertDoesNotExist()
        compose.onNodeWithText("Just you", useUnmergedTree = true).assertExists()
        compose.runOnIdle { assertEquals(0, opened) }

        compose.runOnIdle {
            voice.value = voice.value.copy(participants = voice.value.participants + Participant("mazu", "Mazu", muted = true, deafened = false, tracks = emptyList()))
        }
        compose.onNodeWithText("You and Mazu", useUnmergedTree = true).assertExists()

        // A tap on someone's face lists everyone with their Volume and Mute for me open.
        compose.onNodeWithContentDescription("Mazu volume").assertDoesNotExist()
        compose.onNodeWithContentDescription("Mazu").performClick()
        compose.onNodeWithContentDescription("Mazu volume").assertExists()
        compose.onNodeWithText("Mute for me").assertExists()
        compose.onNodeWithContentDescription("Muted", useUnmergedTree = true).assertExists()
        // One person open at a time: your own row closes theirs.
        compose.onNodeWithText("You").performClick()
        compose.onNodeWithContentDescription("Input volume").assertExists()
        compose.onNodeWithContentDescription("Mazu volume").assertDoesNotExist()
        compose.onNodeWithText("Hide").performClick()

        // A long press opens the volume sheet: Mazu is the only other person, so theirs open directly.
        compose.onNodeWithText("You and Mazu", useUnmergedTree = true).performTouchInput { longClick() }
        compose.onNodeWithText("In #design · 2 people").assertExists()
        compose.onNodeWithContentDescription("Mazu volume").assertExists()
        compose.onNodeWithText("Close").performClick()
        compose.onNodeWithText("In #design · 2 people").assertDoesNotExist()
        compose.runOnIdle { assertEquals(0, opened) }
    }
}
