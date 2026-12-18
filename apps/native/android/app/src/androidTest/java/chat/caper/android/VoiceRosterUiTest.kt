package chat.caper.android

import android.graphics.Bitmap
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import chat.caper.android.model.Participant
import chat.caper.android.ui.Blackout
import chat.caper.android.ui.CaperTheme
import chat.caper.android.ui.SurfaceSidebar
import chat.caper.android.ui.Text as TextColor
import chat.caper.android.voice.VoiceState
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Attached voice drawer: excludes yourself (zero duplicate self-profile, slim 1-row drawer when
 * alone), shows an others-only strip with "Volume" when others are in the call that opens
 * [VoiceCallListSheet] with per-person Fill bars and local mute controls; when your call's card is
 * listed, only a slim row with Share and Leave.
 */
@RunWith(AndroidJUnit4::class)
class VoiceRosterUiTest {
    @get:Rule val compose = createComposeRule()

    private var opened = 0
    private var left = 0

    private fun person(id: String, name: String, muted: Boolean = false, deafened: Boolean = false) =
        Participant(id, name, muted = muted, deafened = deafened, tracks = emptyList())

    private fun showDrawer(narrow: Boolean = false, listed: Boolean = false, sessionStartedAt: Long? = null, voice: () -> VoiceState) {
        compose.setContent {
            CaperTheme {
                Scaffold(containerColor = Blackout) { padding ->
                    Column(Modifier.padding(padding).width(280.dp).background(SurfaceSidebar).testTag("live-call-card")) {
                        AttachedVoiceDrawer(
                            voice = voice(),
                            account = null,
                            otherSpaceName = null,
                            sessionStartedAt = sessionStartedAt,
                            narrow = narrow,
                            open = { opened++ },
                            leave = { left++ },
                            listed = listed,
                        )
                    }
                }
            }
        }
    }

    @Test fun othersStripExcludesSelfAndOpensVolumeSheet() {
        val voice = mutableStateOf(VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self", muted = true,
            participants = listOf(
                person("remote", "Remote Voice", muted = true, deafened = true),
                person("self", "Fixture Owner"),
            ),
            participantVolumes = mapOf("remote" to 170),
        ))
        showDrawer(narrow = false) { voice.value }

        // Self is never duplicated in the attached drawer; wide layout has zero duplicate Mute/Deafen.
        compose.onNodeWithText("#design", useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Fixture Owner (you)").assertDoesNotExist()
        compose.onNodeWithText("Fixture Owner").assertDoesNotExist()
        compose.onNodeWithText("Remote Voice", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Volume", useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Unmute microphone").assertDoesNotExist()
        compose.onNodeWithContentDescription("Deafen audio").assertDoesNotExist()
        compose.onNodeWithContentDescription("Disconnect").assertExists()
        compose.onNodeWithText("User volume").assertDoesNotExist()
        capture("voice-roster-connected-card.png", compose.onNodeWithTag("live-call-card"))

        // Tapping the channel name opens chat; tapping the others strip opens VoiceCallListSheet.
        compose.onNodeWithText("#design", useUnmergedTree = true).performClick()
        compose.runOnIdle { assertEquals(1, opened) }

        compose.onNodeWithContentDescription("Others in #design: Remote Voice. Open volume controls").performClick()
        compose.onNodeWithText("In #design · 2 people").assertExists()
        compose.onNodeWithText("Fixture Owner (you)").assertExists()
        compose.onNodeWithText("Deafened").assertExists()
        compose.onNodeWithContentDescription("Your audio controls").assertExists()
        compose.onNodeWithContentDescription("Audio controls for Remote Voice").assertExists()

        compose.runOnIdle { voice.value = voice.value.copy(locallyMutedParticipants = setOf("self", "remote")) }
        compose.onNodeWithText("You muted Remote Voice").assertExists()
        compose.onNodeWithText("You muted Fixture Owner").assertDoesNotExist()
        compose.runOnIdle { voice.value = voice.value.copy(locallyMutedParticipants = emptySet()) }
        compose.onNodeWithText("You muted Remote Voice").assertDoesNotExist()

        // Expand Remote Voice's local audio controls inside the sheet.
        compose.onNodeWithContentDescription("Audio controls for Remote Voice").performClick()
        // One Fill bar carries the label and the percentage; there is no separate heading row.
        compose.onNodeWithText("User volume").assertDoesNotExist()
        compose.onNodeWithContentDescription("Remote Voice volume").assertExists()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "170%"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ProgressBarRangeInfo, ProgressBarRangeInfo(170f, 0f..200f, steps = 39)))
        compose.onNodeWithText("Mute for me").assertExists()
        compose.onNodeWithText("Only changes what you hear.").assertExists()
        compose.onNodeWithContentDescription("Mute Remote Voice for me").assertExists()
        compose.onNodeWithText("Mute for me").performSemanticsAction(SemanticsActions.GetTextLayoutResult) { getLayout ->
            val layouts = mutableListOf<TextLayoutResult>()
            assertTrue(getLayout(layouts))
            assertEquals(TextColor, layouts.single().layoutInput.style.color)
        }

        // Your own row opens your Input and Output volume instead, with no hint.
        compose.onNodeWithContentDescription("Your audio controls").performClick()
        compose.onNodeWithContentDescription("Your audio settings").assertExists()
        compose.onNodeWithContentDescription("Input volume").assertExists()
        compose.onNodeWithContentDescription("Output volume").assertExists()
        compose.onNodeWithContentDescription("Remote Voice volume").assertDoesNotExist()
        compose.onNodeWithText("Only changes what you hear.").assertDoesNotExist()
        compose.onNodeWithText("Close").performClick()
        compose.onNodeWithText("In #design · 2 people").assertDoesNotExist()
        compose.runOnIdle { assertEquals(1, opened); assertEquals(0, left) }
    }

    @Test fun aloneInVoiceRendersSlimSingleRowDrawerWithNoParticipantStrip() {
        val voice = mutableStateOf(VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
            participants = listOf(person("self", "Fixture Owner")),
        ))
        showDrawer(narrow = false) { voice.value }

        compose.onNodeWithText("#design", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Volume", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("Fixture Owner", useUnmergedTree = true).assertDoesNotExist()
    }

    @Test fun aListedCallIsOneSlimRowWithoutTimerOrPeople() {
        val voice = VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
            participants = listOf(person("self", "Fixture Owner"), person("remote", "Remote Voice")),
        )
        showDrawer(listed = true, sessionStartedAt = System.currentTimeMillis() - 60_000) { voice }
        // The channel's card above carries the timer and the people.
        compose.onNodeWithText("#design", useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Call duration", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("Remote Voice", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("Volume", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText("#design", useUnmergedTree = true).performClick()
        compose.onNodeWithContentDescription("Disconnect").performClick()
        compose.runOnIdle { assertEquals(1, opened); assertEquals(1, left) }
    }

    @Test fun nothingInTheDrawerComesOrGoesWithSpeaking() {
        val voice = mutableStateOf(VoiceState(
            phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
            participants = listOf(person("self", "Fixture Owner"), person("remote", "Maya")),
        ))
        showDrawer(narrow = false) { voice.value }
        val quiet = compose.onNodeWithTag("live-call-card").getUnclippedBoundsInRoot()
        compose.runOnIdle { voice.value = voice.value.copy(speakingParticipants = setOf("remote")) }
        compose.onNodeWithText("Maya", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("speaking", substring = true, ignoreCase = true).assertDoesNotExist()
        assertEquals(quiet, compose.onNodeWithTag("live-call-card").getUnclippedBoundsInRoot())
    }

    @Test fun joiningShowsConnectingAndCancelWithoutOthersStrip() {
        showDrawer(narrow = true) {
            VoiceState(
                phase = VoiceState.Phase.CONNECTING, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
                participants = listOf(person("remote", "Remote Voice")),
            )
        }
        compose.onNodeWithText("Connecting…", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Cancel", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Volume", useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithContentDescription("Disconnect").performClick()
        compose.runOnIdle { assertEquals(1, left); assertEquals(0, opened) }
    }

    private fun capture(name: String, node: SemanticsNodeInteraction) {
        val directory = File(requireNotNull(InstrumentationRegistry.getArguments().getString("additionalTestOutputDir")))
        check(directory.mkdirs() || directory.isDirectory)
        val screenshot = node.captureToImage().asAndroidBitmap()
        try {
            File(directory, name).outputStream().use { output ->
                check(screenshot.compress(Bitmap.CompressFormat.PNG, 100, output))
            }
        } finally { screenshot.recycle() }
    }
}
