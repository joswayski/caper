package chat.caper.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import chat.caper.android.model.Participant
import chat.caper.android.model.AudioRoute
import android.os.Build
import chat.caper.android.ui.CaperTheme
import chat.caper.android.voice.VoiceState
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Phones' strip under the chat header (your call card's faces, no speaker), and the channel rows' voice ends (the header itself carries no voice). */
@RunWith(AndroidJUnit4::class)
class VoiceStripUiTest {
    @get:Rule val compose = createComposeRule()

    private fun person(id: String, name: String) = Participant(id, name, muted = false, deafened = false, tracks = emptyList())

    @Test fun outputOptionsKeepVolumeAndSelectedDeviceButMoveChoicesToDialog() {
        compose.setContent { CaperTheme {
            AudioOptionsMenu(false, VoiceState(routes = listOf(AudioRoute(1, "Phone speaker"), AudioRoute(2, "Headset")), selectedRouteId = 1))
        } }
        compose.onNodeWithContentDescription("Output Options").performClick()
        compose.onNodeWithContentDescription("Output volume").assertExists()
        compose.onNodeWithText("Phone speaker").assertExists()
        compose.onNodeWithText("Headset").assertDoesNotExist()
        compose.onNodeWithText("Audio output").performClick()
        compose.onNodeWithText("Audio device").assertExists()
        if (Build.VERSION.SDK_INT >= 31) compose.onNodeWithText("Headset").assertExists()
        compose.onNodeWithContentDescription("Close Audio device").performClick()
        compose.onNodeWithText("Audio device").assertDoesNotExist()
    }

    @Test fun audioDeviceSummaryOpensBoundedSharedRoutePickerAndDismissesAfterChoice() {
        org.junit.Assume.assumeTrue(Build.VERSION.SDK_INT >= 31)
        val longName = "Bluetooth headset with a very long device name that must wrap without hiding its radio button"
        val voice = mutableStateOf(VoiceState(routes = listOf(AudioRoute(1, "Phone speaker")) +
            (2..40).map { AudioRoute(it, if (it == 40) longName else "Device $it") }, selectedRouteId = 1))
        var chosen: Int? = null
        compose.setContent { CaperTheme {
            AudioDeviceSelector(true, voice.value) { chosen = it; voice.value = voice.value.copy(selectedRouteId = it) }
        } }
        compose.onNodeWithText("Device 2").assertDoesNotExist()
        compose.onNodeWithText("Microphone").performClick()
        compose.onNodeWithText("Calls use one device", substring = true).assertExists()
        compose.onNode(hasText("Phone speaker") and hasAnyAncestor(isDialog())).assertIsSelected()
        compose.onNode(hasText(longName) and hasAnyAncestor(isDialog())).performScrollTo().performClick()
        compose.runOnIdle { assertEquals(40, chosen) }
        compose.onNodeWithText("Audio device").assertDoesNotExist()
        compose.onNodeWithText("Microphone").performClick()
        compose.onNode(hasText(longName) and hasAnyAncestor(isDialog())).performScrollTo().assertIsSelected()
        compose.onNodeWithContentDescription("Close Audio device").performClick()
        compose.onNodeWithText("Audio device").assertDoesNotExist()
    }

    @Test fun unavailableAudioRoutesExplainSystemControlWithoutFakeChoices() {
        compose.setContent { CaperTheme { AudioDeviceSelector(false, VoiceState()) } }
        compose.onNodeWithText("System default").performClick()
        val message = if (Build.VERSION.SDK_INT >= 31) "No audio devices to choose from." else "Choose audio devices in system settings"
        compose.onNodeWithText(message, substring = true).assertExists()
        compose.onNodeWithContentDescription("Close Audio device").performClick()
        compose.onNodeWithText("System default").assertExists()
    }

    @Test fun callStripMutesInPlaceAndOtherwiseOpensBrowse() {
        // Maya is speaking: only her face's ring shows it.
        val voice = mutableStateOf(VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
            participants = listOf(person("remote", "Maya"), person("self", "Fixture Owner")), speakingParticipants = setOf("remote"),
        ))
        var opened = 0
        var toggled = 0
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(390.dp)) {
                    VoiceCallStrip(voice.value, null, sessionStartedAt = null, openBrowse = { opened++ }, toggleMute = {
                        toggled++
                        voice.value = voice.value.copy(muted = !voice.value.muted)
                    })
                }
            }
        }

        // The channel and how many are there read as one summary of the strip; nothing names who is speaking.
        compose.onNodeWithContentDescription("In voice in #design, 2 people").assertExists()
        compose.onNodeWithContentDescription("speaking", substring = true, ignoreCase = true).assertDoesNotExist()
        compose.onNodeWithText("Maya", substring = true).assertDoesNotExist()
        // Mute is its own control: it toggles without opening Browse. 42dp like the call drawer's
        // controls; Compose still extends the touch target to 48dp.
        compose.onNodeWithContentDescription("Mute microphone").assertIsEnabled().assertWidthIsAtLeast(42.dp).assertHeightIsAtLeast(42.dp).performClick()
        compose.runOnIdle { assertEquals(1, toggled); assertEquals(0, opened) }
        compose.onNodeWithContentDescription("Unmute microphone").assertIsEnabled()
        // Anything else opens Browse, where the call card is.
        compose.onNodeWithContentDescription("In voice in #design", substring = true).performClick()
        compose.runOnIdle { assertEquals(1, toggled); assertEquals(1, opened) }
        // Like the call drawer, the strip also carries Deafen and End call as their own controls.
        compose.onNodeWithContentDescription("Deafen audio").assertIsEnabled()
        compose.onNodeWithContentDescription("Disconnect").assertIsEnabled()

        // Like the account bar's, Mute waits while the Audio test holds the microphone.
        compose.runOnIdle { voice.value = voice.value.copy(monitoring = true) }
        compose.onNodeWithContentDescription("Unmute microphone").assertIsNotEnabled()

        // Until connected the strip says how far the connection is, in place of nothing.
        compose.runOnIdle { voice.value = voice.value.copy(phase = VoiceState.Phase.CONNECTING) }
        compose.onNodeWithContentDescription("In voice in #design, 2 people. Connecting…").assertExists()
        compose.onNodeWithContentDescription("speaking", substring = true, ignoreCase = true).assertDoesNotExist()
    }

    @Test fun stripFacesShowYouFirstThenJoinOrderUpToFiveThenFourAndPlusN() {
        val people = mutableStateOf((1..5).map { person("p$it", "Person $it") })
        compose.setContent {
            CaperTheme {
                // Speaking never reorders: Person 3 is speaking, you are still first.
                val voice = VoiceState(phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "p2",
                    participants = people.value, speakingParticipants = setOf("p3"))
                Row(Modifier.testTag("strip")) { VoiceStripFaces(voice, null) }
            }
        }
        fun faces(names: List<String>) = names.map { name ->
            compose.onNode(hasContentDescription(name) and hasAnyAncestor(hasTestTag("strip"))).assertExists().getUnclippedBoundsInRoot().left
        }
        val order = listOf("Person 2 (you)", "Person 1", "Person 3", "Person 4", "Person 5")
        val lefts = faces(order)
        assertEquals(lefts.sorted(), lefts)

        compose.runOnIdle { people.value = (1..7).map { person("p$it", "Person $it") } }
        // Beyond five the strip shows the first four and "+3".
        val strip = faces(order.take(4))
        assertEquals(strip.sorted(), strip)
        compose.onNode(hasContentDescription("Person 5") and hasAnyAncestor(hasTestTag("strip"))).assertDoesNotExist()
        compose.onNode(hasText("+3") and hasAnyAncestor(hasTestTag("strip"))).assertExists()
    }

    @Test fun joinStripCountsWhoIsTalkingAndJoinsThisChannel() {
        val action = mutableStateOf(VoiceJoinAction(switch = false, joining = false, enabled = true, unavailableLabel = null))
        var joined = 0
        var prepared = 0
        val people = listOf(person("a", "Maya"), person("b", "Alex"), person("c", "Sam"), person("d", "Jo"))
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(390.dp)) {
                    VoiceJoinStrip("design", people, action.value, join = { joined++ }, prepare = { prepared++ },
                        sessionStartedAt = System.currentTimeMillis() - 90_000)
                }
            }
        }

        compose.onNodeWithText("4 talking").assertExists()
        // The room's timer, as on its channel card.
        compose.onNodeWithContentDescription("Call duration", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Join").assertExists()
        compose.onNodeWithContentDescription("Join voice in #design").assertIsEnabled().assertHeightIsAtLeast(40.dp).performClick()
        compose.runOnIdle { assertEquals(1, joined); assertEquals(1, prepared) }

        compose.runOnIdle { action.value = action.value.copy(joining = true, enabled = false) }
        compose.onNodeWithText("Joining…").assertExists()
        compose.onNodeWithContentDescription("Joining voice in #design").assertIsNotEnabled()

        compose.runOnIdle { action.value = VoiceJoinAction(switch = false, joining = false, enabled = false, unavailableLabel = "Checking voice availability…") }
        compose.onNodeWithContentDescription("Checking voice availability…").assertIsNotEnabled()
        compose.runOnIdle { assertEquals(1, joined) }
    }

    @Test fun quietRowsKeepAOneTapJoin() {
        val action = mutableStateOf(VoiceJoinAction(switch = false, joining = false, enabled = true, unavailableLabel = null))
        var joined = 0
        compose.setContent {
            CaperTheme {
                Row {
                    RowVoiceJoin("general", action.value, join = { joined++ }, prepare = {})
                }
            }
        }

        compose.onNodeWithContentDescription("Join voice in #general").assertIsEnabled()
            .assertWidthIsAtLeast(44.dp).assertHeightIsAtLeast(44.dp).performClick()
        compose.runOnIdle { assertEquals(1, joined) }

        compose.runOnIdle { action.value = action.value.copy(switch = true) }
        compose.onNodeWithContentDescription("Switch voice to #general").assertIsEnabled().performClick()
        compose.runOnIdle { assertEquals(2, joined) }

        compose.runOnIdle { action.value = action.value.copy(switch = false, joining = true, enabled = false) }
        compose.onNodeWithContentDescription("Joining voice in #general").assertIsNotEnabled()
    }
}
