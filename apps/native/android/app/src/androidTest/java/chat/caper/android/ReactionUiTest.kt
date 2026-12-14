package chat.caper.android

import android.content.ClipboardManager
import android.graphics.Bitmap
import android.view.KeyEvent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import chat.caper.android.model.*
import chat.caper.android.ui.Blackout
import chat.caper.android.ui.CaperTheme
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ReactionUiTest {
    @get:Rule val compose = createComposeRule()

    @Test fun pinnedBodyTapIsOptInAndKeepsChildActionsAndLongPress() {
        val message = ChatMessage(
            "message00000001", "channel00001", "1", ChatAuthor("other", "Fixture Author", false, avatarId = 719),
            ChatContent(1, "text", "TEST FIXTURE — pinned navigation"),
            "2026-09-29T10:00:00Z", "fixture-client",
            listOf(MessageReaction("👍", listOf("other"))), "2",
        )
        val enabled = mutableStateOf(false)
        val showReactions = mutableStateOf(true)
        var jumps = 0
        var actions = 0
        var profiles = 0
        var reactions = 0
        var pickers = 0
        compose.setContent {
            CaperTheme {
                ReactionMessageRow(message.copy(reactions = if (showReactions.value) message.reactions else emptyList()), rememberMessageRowState(AppUiState(chatAuthorId = "self",
                    selectedChannel = Channel("channel00001", "space0000001", "general", private = false, joined = true))),
                    { _, _, _ -> reactions++ }, { _, _ -> }, { _, _ -> },
                    openReactors = { _, _ -> }, openAuthor = { profiles++ },
                    openPicker = { pickers++ },
                    openMessage = if (enabled.value) ({ jumps++ }) else null,
                    openActions = { actions++ })
            }
        }
        compose.onNodeWithText(message.content.text).performTouchInput { click() }
        compose.runOnIdle { assertEquals(0, jumps); enabled.value = true }
        compose.onNodeWithText(message.content.text).performTouchInput { click() }
        compose.runOnIdle { assertEquals(1, jumps) }
        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithText("Fixture Author").performTouchInput { click() }
        compose.onNodeWithContentDescription("👍 reaction, 1").performTouchInput { click() }
        compose.onNodeWithContentDescription("Add reaction").performClick()
        compose.runOnIdle {
            assertEquals(1, jumps)
            assertEquals(1, actions)
            assertEquals(1, profiles)
            assertEquals(1, reactions)
            assertEquals(1, pickers)
            showReactions.value = false
        }
        compose.onNodeWithContentDescription("Add reaction").assertDoesNotExist()
    }

    @Test fun longPressQuickReactionsClipboardAndRestrictions() {
        val joined = Channel("channel00001", "space0000001", "general", private = false, joined = true)
        val state = mutableStateOf(AppUiState(chatAuthorId = "self", selectedChannel = joined))
        val message = ChatMessage(
            "message00000001", "channel00001", "1", ChatAuthor("other", "Fixture Author", false, avatarId = 719),
            ChatContent(1, "text", "TEST FIXTURE — reaction chips, not a live conversation."),
            "2026-09-29T10:00:00Z", "fixture-client",
            listOf(MessageReaction("👍", listOf("self", "other")), MessageReaction("❤️", listOf("other")),
                MessageReaction("🎉", listOf("other")), MessageReaction("👀", listOf("other")), MessageReaction("🚀", listOf("other"))),
            "2",
        )
        var submitted: Triple<String, String, Boolean>? = null
        val target = mutableStateOf<ChatMessage?>(null)
        val picker = mutableStateOf(false)
        compose.setContent {
            CaperTheme {
                Scaffold(containerColor = Blackout) { padding ->
                    Column(Modifier.padding(padding)) {
                        Text("Reaction UI test fixture")
                        ReactionMessageRow(message, rememberMessageRowState(state.value),
                            { id, emoji, active -> submitted = Triple(id, emoji, active) }, { _, _ -> }, { _, _ -> },
                            openReactors = { _, _ -> }, openPicker = { picker.value = true }) { target.value = it }
                    }
                }
                target.value?.let {
                    MessageActionsSheet(it, state.value, { target.value = null },
                        { id, emoji, active -> submitted = Triple(id, emoji, active) },
                        { target.value = null; picker.value = true })
                }
                if (picker.value) EmojiPicker({ picker.value = false }) { emoji ->
                    picker.value = false
                    submitted = Triple(message.id, emoji, true)
                }
            }
        }
        compose.onNodeWithContentDescription("👍 reaction, 2").assertIsSelected().performClick()
        compose.runOnIdle { assertEquals(Triple(message.id, "👍", false), submitted) }
        compose.onNodeWithContentDescription("❤️ reaction, 1").assertIsNotSelected().performClick()
        compose.runOnIdle { assertEquals(Triple(message.id, "❤️", true), submitted) }
        capture("reaction-chips-test-fixture.png", compose.onRoot())
        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithText("Message actions").assertIsDisplayed().assert(isHeading())
        // TalkBack announces the sheet by its pane title (web: aria-label).
        compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, "Message actions")).assertExists()
        // Tap once the sheet has settled: the sheet treats a press that moves under the finger as a swipe.
        val quick = compose.onNodeWithContentDescription("React with 👍").assertIsSelected()
        var settled: androidx.compose.ui.geometry.Rect? = null
        compose.waitUntil(5_000) { quick.fetchSemanticsNode().boundsInRoot.let { (it == settled).also { _ -> settled = it } } }
        quick.performClick()
        compose.runOnIdle { assertEquals(Triple(message.id, "👍", false), submitted) }

        // The row shortcut opens the same full picker without holding the message.
        compose.onNodeWithContentDescription("Add reaction").performClick()
        compose.onNodeWithContentDescription("Smileys & people").assertIsSelected()
        compose.onNodeWithContentDescription("grinning-face").assertIsDisplayed()
        compose.onNodeWithContentDescription("Activities").performClick().assertIsSelected()
        compose.onNodeWithContentDescription("grinning-face").assertDoesNotExist()
        // Search is global even while Activities is the current category.
        compose.onNode(hasSetTextAction()).performTextReplacement("grinning-face")
        compose.onNodeWithContentDescription("grinning-face").assertIsDisplayed()
        compose.onNodeWithContentDescription("Activities").performClick().assertIsSelected()
        assertEquals("", compose.onNode(hasSetTextAction()).fetchSemanticsNode().config[SemanticsProperties.EditableText].text)
        compose.onNodeWithContentDescription("grinning-face").assertDoesNotExist()
        capture("reaction-picker-test-fixture.png", compose.onNode(isDialog()))
        compose.onNode(hasSetTextAction()).performTextInput("definitely-no-such-emoji")
        compose.onNodeWithText("No emoji found.").assertIsDisplayed()
        capture("reaction-empty-test-fixture.png", compose.onNode(isDialog()))
        compose.onNode(hasSetTextAction()).performTextReplacement("rocket")
        compose.onNodeWithContentDescription("rocket").performClick()
        compose.runOnIdle { assertEquals(Triple(message.id, "🚀", true), submitted) }
        compose.onNodeWithText("Search emoji").assertDoesNotExist()
        compose.runOnIdle { state.value = state.value.copy(reactionSaves = mapOf("${message.id}:🚀" to ReactionSaveUi("🚀", true))) }
        compose.onNodeWithContentDescription("👍 reaction, 2").assertIsEnabled()
        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithContentDescription("React with 👍").assertIsEnabled()
        // The sheet's picker button and the row's shortcut beside the chips.
        compose.onAllNodesWithContentDescription("Add reaction").assertCountEquals(2).assertAll(isEnabled())
        compose.onNodeWithText("Copy text").assertIsEnabled()
        // The sheet holds window focus; Espresso.pressBack targets the unfocused activity root.
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Message actions").fetchSemanticsNodes().isEmpty() }
        compose.runOnIdle {
            state.value = state.value.copy(reactionSaves = mapOf("${message.id}:🚀" to ReactionSaveUi("🚀", true, false, "Simulated save failure")))
        }
        compose.onNodeWithText("Simulated save failure").assertIsDisplayed()
        compose.onNodeWithText("Retry").assertIsEnabled()
        compose.onNodeWithText("Dismiss").assertIsEnabled()
        capture("reaction-error-test-fixture.png", compose.onRoot())

        // Public previews retain readable reaction ownership, but only expose copy actions.
        compose.runOnIdle { state.value = state.value.copy(selectedChannel = joined.copy(joined = false)) }
        compose.onNodeWithContentDescription("👍 reaction, 2").assertIsSelected().assertHasNoClickAction()
        compose.onNodeWithContentDescription("Add reaction").assertDoesNotExist()
        compose.onNodeWithText("2").assertIsDisplayed()
        compose.onNodeWithText("Retry").assertIsNotEnabled()
        compose.onNodeWithText("Dismiss").assertIsEnabled()

        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithContentDescription("Add reaction").assertDoesNotExist()
        compose.onNodeWithContentDescription("React with 👍").assertDoesNotExist()
        compose.onNodeWithText("Copy text").performClick()
        assertClipboard(message.content.text)
        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithText("Copy link").performClick()
        assertClipboard("https://caper.chat/m/${message.channelId}/${message.id}")

        compose.onNodeWithText(message.content.text).performTouchInput { longClick() }
        compose.onNodeWithText("Message actions").assertIsDisplayed()
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Message actions").fetchSemanticsNodes().isEmpty() }
    }

    @Test fun pressAndHoldShowsWhoReactedWithoutToggling() {
        val joined = Channel("channel00001", "space0000001", "general", private = false, joined = true)
        val state = mutableStateOf(AppUiState(chatAuthorId = "self", selectedChannel = joined))
        val message = mutableStateOf(ChatMessage(
            "message00000001", "channel00001", "1", ChatAuthor("other", "Fixture Author", false, avatarId = 719),
            ChatContent(1, "text", "TEST FIXTURE — who reacted, not a live conversation."),
            "2026-09-29T10:00:00Z", "fixture-client",
            listOf(MessageReaction("👍", listOf("self", "other")), MessageReaction("❤️", listOf("other"))),
            "2",
        ))
        val self = Reactor("self", "fixture_self", "Fixture Self", 12)
        val reactor = Reactor("other", "fixture_reactor", "Fixture Reactor", 719)
        val names = ReactorList(message.value.id, "2", listOf(ReactorGroup("👍", listOf(self, reactor)), ReactorGroup("❤️", listOf(reactor))))
        val gate = CompletableDeferred<Unit>()
        var failNext = false
        var loads = 0
        var submitted: Triple<String, String, Boolean>? = null
        val target = mutableStateOf<String?>(null)
        compose.setContent {
            CaperTheme {
                Scaffold(containerColor = Blackout) { padding ->
                    Column(Modifier.padding(padding)) {
                        Text("Who reacted UI test fixture")
                        ReactionMessageRow(message.value, rememberMessageRowState(state.value),
                            { id, emoji, active -> submitted = Triple(id, emoji, active) }, { _, _ -> }, { _, _ -> },
                            openReactors = { _, emoji -> target.value = emoji }) {}
                    }
                }
                target.value?.let { emoji ->
                    ReactorsSheet(message.value, emoji, "self", null, { shown ->
                        loads++
                        gate.await()
                        if (failNext) { failNext = false; throw IOException("Simulated reactor load failure") }
                        names.copy(reactionSeq = shown.reactionSeq ?: "0")
                    }) { target.value = null }
                }
            }
        }

        // Press and hold opens the sheet on the pressed emoji and never toggles it.
        compose.onNodeWithContentDescription("❤️ reaction, 1").performTouchInput { longClick() }
        compose.onNodeWithText("Reactions").assertIsDisplayed()
        compose.runOnIdle { assertEquals(null, submitted) }
        compose.onNodeWithContentDescription("❤️ 1").assertIsSelected()
        compose.onNodeWithContentDescription("👍 2").assertIsNotSelected()
        compose.onNodeWithText("Loading…").assertIsDisplayed()
        compose.onNodeWithContentDescription("1 person reacted with :red-heart:").assertIsDisplayed()
        compose.runOnIdle { gate.complete(Unit) }
        compose.onNodeWithText("Fixture Reactor").assertIsDisplayed()
        compose.onNodeWithText("@fixture_reactor").assertIsDisplayed()
        compose.onNodeWithText(":red-heart:").assertIsDisplayed()
        compose.onNodeWithContentDescription("Fixture Reactor reacted with :red-heart:").assertIsDisplayed()

        compose.onNodeWithContentDescription("👍 2").performClick().assertIsSelected()
        compose.onNodeWithText(":thumbs-up:").assertIsDisplayed()
        compose.onNodeWithText("Fixture Self").assertIsDisplayed()
        compose.onNodeWithContentDescription("You and Fixture Reactor reacted with :thumbs-up:").assertIsDisplayed()
        captureScreen("reaction-reactors-sheet-test-fixture.png")

        // A changed snapshot refetches; a removed selected emoji falls back to the first one.
        compose.runOnIdle {
            failNext = true
            message.value = message.value.copy(reactions = listOf(MessageReaction("❤️", listOf("other"))), reactionSeq = "3")
        }
        compose.onNodeWithContentDescription("❤️ 1").assertIsSelected()
        compose.onNodeWithText("Couldn’t load reactions").assertIsDisplayed()
        compose.onNodeWithText("Retry").performClick()
        compose.onNodeWithText("Fixture Reactor").assertIsDisplayed()
        compose.runOnIdle { assertEquals(3, loads) }
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        // The sheet animates away before it leaves the hierarchy.
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Reactions").fetchSemanticsNodes().isEmpty() }

        // TalkBack's custom action opens the same sheet; removing every reaction closes it.
        val chip = compose.onNodeWithContentDescription("❤️ reaction, 1").fetchSemanticsNode()
        compose.runOnIdle { chip.config[SemanticsActions.CustomActions].single { it.label == "Show who reacted" }.action() }
        compose.onNodeWithText("Reactions").assertIsDisplayed()
        compose.runOnIdle { message.value = message.value.copy(reactions = emptyList(), reactionSeq = "4") }
        compose.waitForIdle()
        compose.onNodeWithText("Reactions").assertDoesNotExist()

        // Read-only previews cannot toggle, but can still see who reacted.
        compose.runOnIdle {
            message.value = message.value.copy(reactions = listOf(MessageReaction("👍", listOf("other"))), reactionSeq = "5")
            state.value = state.value.copy(selectedChannel = joined.copy(joined = false))
        }
        compose.onNodeWithContentDescription("👍 reaction, 1").assertHasNoClickAction().performTouchInput { longClick() }
        compose.onNodeWithText("Reactions").assertIsDisplayed()
        compose.onNodeWithText("Fixture Reactor").assertIsDisplayed()
        compose.runOnIdle { assertEquals(null, submitted) }
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        compose.waitUntil(5_000) { compose.onAllNodesWithText("Reactions").fetchSemanticsNodes().isEmpty() }
    }

    private fun assertClipboard(expected: String) {
        compose.runOnIdle {
            val context = InstrumentationRegistry.getInstrumentation().targetContext
            val clipboard = context.getSystemService(ClipboardManager::class.java)
            assertEquals(expected, clipboard.primaryClip?.getItemAt(0)?.text?.toString())
        }
    }

    private fun capture(name: String, node: SemanticsNodeInteraction) = save(name, node.captureToImage().asAndroidBitmap())

    /** The whole screen, including the bottom sheet's own window. */
    private fun captureScreen(name: String) {
        compose.waitForIdle()
        save(name, checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()) { "Screenshot failed." })
    }

    private fun save(name: String, screenshot: Bitmap) {
        val directory = File(requireNotNull(InstrumentationRegistry.getArguments().getString("additionalTestOutputDir")))
        check(directory.mkdirs() || directory.isDirectory)
        try {
            File(directory, name).outputStream().use { check(screenshot.compress(Bitmap.CompressFormat.PNG, 100, it)) }
        } finally { screenshot.recycle() }
    }
}
