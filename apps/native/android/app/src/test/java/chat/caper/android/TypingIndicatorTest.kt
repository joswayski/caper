package chat.caper.android

import chat.caper.android.model.ChatAuthor
import chat.caper.android.model.TypingStatus
import org.junit.Assert.assertEquals
import org.junit.Test

class TypingIndicatorTest {
    private val status = TypingStatus(listOf("🔥", "🔥", "😎", "🙂"), " yapping ")
    private val rose = ChatAuthor("rose", "Rose", isGuest = false, typingStatus = status)
    private val sam = ChatAuthor("sam", "Sam", isGuest = false, typingStatus = status)

    @Test fun `one typist shows their word and up to three emoji in order`() {
        assertEquals(TypingIndicator("Rose is yapping…", listOf("🔥", "🔥", "😎")), typingIndicator(listOf(rose)))
    }

    @Test fun `one typist without a status, or with a blank word, reads typing`() {
        assertEquals(TypingIndicator("Sam is typing…", emptyList()), typingIndicator(listOf(sam.copy(typingStatus = null))))
        assertEquals(TypingIndicator("Sam is typing…", listOf("😎")), typingIndicator(listOf(sam.copy(typingStatus = TypingStatus(listOf("😎"), "  ")))))
    }

    @Test fun `two or more typists keep the plain wording and dots`() {
        assertEquals(TypingIndicator("Rose and Sam are typing…", emptyList()), typingIndicator(listOf(rose, sam)))
        assertEquals(TypingIndicator("Several people are typing…", emptyList()), typingIndicator(listOf(rose, sam, rose.copy(id = "ivy", name = "Ivy"))))
        assertEquals(TypingIndicator("", emptyList()), typingIndicator(emptyList()))
    }
}
