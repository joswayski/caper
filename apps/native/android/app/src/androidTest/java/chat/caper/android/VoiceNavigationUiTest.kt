package chat.caper.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import chat.caper.android.ui.CaperTheme
import chat.caper.android.voice.VoiceState
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class VoiceNavigationUiTest {
    @get:Rule val compose = createComposeRule()

    @Test fun attachedDrawerOpensItsChannelWhileLeaveRemainsIndependentAndHidesDuplicateMuteOnWide() {
        var opened = 0
        var left = 0
        val narrow = mutableStateOf(false)
        // A call in another space than the one being viewed names its space.
        val voice = VoiceState(phase = VoiceState.Phase.CONNECTED, spaceId = "other", spaceName = "Fixture Studio", channelName = "Planning")
        compose.setContent {
            CaperTheme {
                Column(Modifier.width(280.dp)) {
                    AttachedVoiceDrawer(
                        voice = voice,
                        account = null,
                        otherSpaceName = "Fixture Studio",
                        sessionStartedAt = null,
                        narrow = narrow.value,
                        open = { opened++ },
                        leave = { left++ },
                    )
                }
            }
        }

        compose.onNodeWithText("#Planning", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("Fixture Studio", useUnmergedTree = true).assertExists()
        // Wide layout has permanent AudioSplitControl below: ZERO duplicate Mute/Deafen in the drawer.
        compose.onNodeWithContentDescription("Mute microphone").assertDoesNotExist()
        compose.onNodeWithContentDescription("Deafen audio").assertDoesNotExist()

        compose.onNodeWithText("#Planning", useUnmergedTree = true).performClick()
        compose.onNodeWithText("Fixture Studio", useUnmergedTree = true).performClick()
        compose.runOnIdle { assertEquals(2, opened); assertEquals(0, left) }

        compose.onNodeWithContentDescription("Disconnect").performClick()
        compose.runOnIdle { assertEquals(2, opened); assertEquals(1, left) }

        // Narrow phone layout hides AudioSplitControl below, so Mute & Deafen live right in the drawer.
        compose.runOnIdle { narrow.value = true }
        compose.onNodeWithContentDescription("Mute microphone").assertExists()
        compose.onNodeWithContentDescription("Deafen audio").assertExists()
    }
}
