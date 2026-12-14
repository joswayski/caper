package chat.caper.android

import android.graphics.Bitmap
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Scaffold
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import chat.caper.android.model.MediaTrack
import chat.caper.android.model.Participant
import chat.caper.android.model.ScreenShareSettings
import chat.caper.android.ui.Blackout
import chat.caper.android.ui.CaperTheme
import chat.caper.android.ui.SurfaceConversation
import chat.caper.android.ui.SurfaceSidebar
import chat.caper.android.voice.OwnScreenShare
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceState
import java.io.File
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Screen sharing in your call: the share button, who is sharing, Watch cards, the viewer and "Still sharing?". */
@RunWith(AndroidJUnit4::class)
class ScreenShareUiTest {
    @get:Rule val compose = createComposeRule()

    // The share button's states, as they will look once the Play declaration lets the build offer it.
    @Before fun offerSharing() { screenSharingOffered = true }
    @After fun restore() { screenSharingOffered = false }

    private val settings = ScreenShareSettings(maxShares = 2, maxHeight = 1080, maxFrameRate = 60, maxBitrateKbps = 8000, checkAfterSeconds = 1800, answerWithinSeconds = 60)

    private fun person(id: String, name: String, sharing: Boolean = false) = Participant(id, name, muted = false, deafened = false,
        tracks = listOf(MediaTrack("$id-mic", "microphone")) + if (sharing) listOf(MediaTrack("$id-screen", "screen")) else emptyList())

    private fun call(vararg people: Participant, share: OwnScreenShare? = null, watching: Set<String> = emptySet(), notice: String? = null) = VoiceState(
        phase = VoiceState.Phase.CONNECTED, channelId = "design", spaceId = "space1", channelName = "design", selfId = "self",
        participants = people.toList(), screenShareSettings = settings, screenShare = share, watching = watching, screenShareNotice = notice,
    )

    private fun show(voice: VoiceState) {
        compose.setContent {
            CaperTheme {
                Scaffold(containerColor = Blackout) { padding ->
                    Column(Modifier.padding(padding)) {
                        Column(Modifier.width(280.dp).background(SurfaceSidebar).testTag("card")) {
                            AttachedVoiceDrawer(voice, null, otherSpaceName = null, sessionStartedAt = null, narrow = false, open = {}, leave = {})
                        }
                        Column(Modifier.width(390.dp).background(SurfaceConversation).padding(bottom = 12.dp).testTag("shares")) {
                            ScreenShares(voice, null, Modifier.fillMaxWidth())
                        }
                    }
                }
            }
        }
    }

    @Test fun someoneSharingShowsABadgeAndAWatchCard() {
        show(call(person("self", "Fixture Owner"), person("maya", "Maya", sharing = true)))
        compose.onNodeWithContentDescription("Share your screen").assertExists()
        compose.onNodeWithContentDescription("Maya, sharing their screen", useUnmergedTree = true).assertExists()
        compose.onNodeWithContentDescription("Fixture Owner (you)").assertDoesNotExist()
        compose.onNodeWithText("Watch").assertExists()
        compose.onNodeWithContentDescription("Watch Maya’s screen").assertExists()
        capture("screen-share-card.png", compose.onNodeWithTag("card"))
        capture("screen-share-watch-card.png", compose.onNodeWithTag("shares"))
    }

    @Test fun yourOwnShareOffersStopSharingAndAFullCallSaysSo() {
        show(call(person("self", "Fixture Owner", sharing = true), person("maya", "Maya", sharing = true),
            share = OwnScreenShare(published = true), notice = VoiceCallService.SHARED_WITHOUT_SOUND))
        compose.onNodeWithContentDescription("Stop sharing your screen").assertExists()
        compose.onNodeWithText("Stop sharing").assertExists()
        compose.onNodeWithText(VoiceCallService.SHARED_WITHOUT_SOUND).assertExists()
        capture("screen-share-sharing-card.png", compose.onNodeWithTag("card"))
        capture("screen-share-sharing.png", compose.onNodeWithTag("shares"))
    }

    @Test fun aCallWithItsMaximumSharesDisablesSharing() {
        show(call(person("self", "Fixture Owner"), person("maya", "Maya", sharing = true), person("bo", "Bo", sharing = true)))
        compose.onNodeWithContentDescription("Share your screen")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "2 people are already sharing"))
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Disabled))
    }

    @Test fun withoutStreamThereIsNoShareButtonButSharesCanBeWatched() {
        show(call(person("self", "Fixture Owner"), person("maya", "Maya", sharing = true)).copy(streamAllowed = false))
        compose.onNodeWithContentDescription("Share your screen").assertDoesNotExist()
        compose.onNodeWithContentDescription("Watch Maya’s screen").assertExists()
    }

    @Test fun watchingShowsTheViewerWithFullScreenAndStopWatching() {
        show(call(person("self", "Fixture Owner"), person("maya", "Maya", sharing = true), watching = setOf("maya")))
        // No call is running here, so the video never arrives.
        compose.onNodeWithText("Connecting to Maya’s screen…").assertExists()
        compose.onNodeWithContentDescription("Show Maya’s screen full screen").assertExists()
        compose.onNodeWithContentDescription("Stop watching Maya’s screen").assertExists()
        compose.onNodeWithText("Watch").assertDoesNotExist()
        capture("screen-share-viewer.png", compose.onNodeWithTag("shares"))
    }

    @Test fun stillSharingAsksWithTheTimeLeft() {
        compose.setContent { CaperTheme { ShareCheckDialog(System.currentTimeMillis() + 45_500) } }
        compose.onNodeWithText("Still sharing your screen?").assertExists()
        // Counting down from 46 seconds; a slow device may already show less.
        compose.onNodeWithText("seconds unless you keep it going.", substring = true).assertExists()
        compose.onNodeWithText("Keep sharing").assertExists()
        compose.onNodeWithText("Stop sharing").assertExists()
        capture("screen-share-check.png", compose.onNode(isDialog()))
    }

    private fun capture(name: String, node: SemanticsNodeInteraction) {
        val directory = File(requireNotNull(InstrumentationRegistry.getArguments().getString("additionalTestOutputDir")))
        check(directory.mkdirs() || directory.isDirectory)
        val screenshot = node.captureToImage().asAndroidBitmap()
        try {
            File(directory, name).outputStream().use { output -> check(screenshot.compress(Bitmap.CompressFormat.PNG, 100, output)) }
        } finally { screenshot.recycle() }
    }
}
