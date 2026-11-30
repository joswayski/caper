package chat.caper.android

import chat.caper.android.model.Channel
import chat.caper.android.model.ChannelCategory
import chat.caper.android.model.SpaceDetail
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ChannelCategoriesTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun `space detail decodes categories in order and channels' category IDs`() {
        val detail = json.decodeFromString<SpaceDetail>(
            """{"space":{"id":"space0000001","name":"Studio","ownerId":"owner0000001"},"members":[],
            "categories":[{"id":"categoryWork","name":"Work","emoji":"💼"},{"id":"categoryFun1","name":"Fun"}],
            "channels":[
              {"id":"channel00001","spaceId":"space0000001","name":"general","private":false},
              {"id":"channel00002","spaceId":"space0000001","name":"standup","private":false,"categoryId":"categoryWork"}
            ]}""",
        )
        assertEquals(listOf(ChannelCategory("categoryWork", "Work", "💼"), ChannelCategory("categoryFun1", "Fun")), detail.categories)
        assertNull(detail.channels[0].categoryId)
        assertEquals("categoryWork", detail.channels[1].categoryId)
        // Older servers send neither.
        val legacy = json.decodeFromString<SpaceDetail>(
            """{"space":{"id":"space0000001","name":"Studio"},"members":[],"channels":[{"id":"channel00001","spaceId":"space0000001","name":"general","private":false}]}""",
        )
        assertEquals(emptyList<ChannelCategory>(), legacy.categories)
    }

    @Test fun `sidebar lists uncategorized channels first, then each category in order`() {
        fun channel(id: String, category: String? = null) = Channel(id, "space0000001", id, false, categoryId = category)
        val work = ChannelCategory("categoryWork", "Work", "💼")
        val fun1 = ChannelCategory("categoryFun1", "Fun")
        val empty = ChannelCategory("categoryNone", "Later")
        val detail = SpaceDetail(
            space = chat.caper.android.model.Space("space0000001", "Studio"), members = emptyList(),
            categories = listOf(fun1, work, empty),
            channels = listOf(
                channel("standup", work.id), channel("general"), channel("games", fun1.id),
                // A category the space doesn't list counts as none.
                channel("orphan", "categoryGone"), channel("design", work.id),
            ),
        )
        val sections = detail.channelSections()
        assertEquals(listOf(null, fun1, work, empty), sections.map { it.category })
        assertEquals(
            listOf(listOf("general", "orphan"), listOf("games"), listOf("standup", "design"), emptyList()),
            sections.map { section -> section.channels.map { it.id } },
        )
        assertNull(detail.categoryOf(detail.channels.first { it.id == "orphan" }))
        assertEquals("💼 Work", categoryLabel(work))
        assertEquals("Fun", categoryLabel(fun1))
    }
}
