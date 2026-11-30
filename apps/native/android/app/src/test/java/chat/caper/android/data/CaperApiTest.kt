package chat.caper.android.data

import chat.caper.android.model.TurnResponse
import chat.caper.android.model.ChatAuthor
import chat.caper.android.model.Space
import chat.caper.android.model.SpaceList
import chat.caper.android.model.SpaceDetail
import chat.caper.android.model.ServerDraft
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import okhttp3.Call
import okhttp3.EventListener
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

class CaperApiTest {
    private val server = MockWebServer()

    @After fun close() { server.close() }

    @Test fun `notification inbox encodes opaque cursors and only acknowledges explicit ids`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"items":[],"nextCursor":"opaque+/=&?","unreadCount":17}"""))
        val page = api.activityInbox("account-secret", ActivityFilter.Mentions, true, "opaque+/=&?")
        assertEquals(17, page.unreadCount)
        assertEquals("opaque+/=&?", page.nextCursor)
        val get = server.takeRequest()
        assertEquals("GET", get.method)
        assertEquals("/api/notifications/inbox?filter=mentions&unread=true&cursor=opaque%2B%2F%3D%26%3F", get.path)
        assertEquals("Bearer account-secret", get.headers["Authorization"])
        assertEquals(1, server.requestCount)
        server.enqueue(MockResponse().setBody("""{"unreadCount":16}"""))
        assertEquals(16, api.readActivity("account-secret", listOf("opaque:/item+1")).unreadCount)
        val read = server.takeRequest()
        assertEquals("POST", read.method)
        assertEquals("/api/notifications/inbox/read", read.path)
        assertEquals("{\"ids\":[\"opaque:/item+1\"]}", read.body.readUtf8())
        assertEquals("Bearer account-secret", read.headers["Authorization"])
    }

    @Test fun `notification refresh fills displaced pages and crosses a removed oldest row`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        fun item(id: String, date: String = "2026-11-04T12:00:00Z") = ActivityItem(
            id = id, kind = "message", actorId = "actor", actorName = "Person", body = id, createdAt = date, unread = true)
        fun page(items: List<ActivityItem>, cursor: String) = MockResponse().setBody(
            Json.encodeToString(ActivityPage.serializer(), ActivityPage(items, cursor, 4)))
        val oldest = item("oldest")
        for (removed in listOf(false, true)) {
            server.enqueue(page(listOf(item("new"), item("kept")), "page2"))
            server.enqueue(page(listOf(item("displaced")), "page3"))
            val tail = if (removed) item("past", "2026-11-04T11:59:59Z") else oldest
            server.enqueue(page(listOf(tail), "page4"))
            val result = api.activityInbox("account", ActivityFilter.All, true, null, through = oldest)
            assertEquals(listOf("new", "kept", "displaced", tail.id), result.items.map { it.id })
            assertEquals("page4", result.nextCursor)
            assertEquals(4, result.unreadCount)
            repeat(3) { assertEquals("GET", server.takeRequest().method) }
        }
    }

    @Test fun `direct recipient lookup returns a person without creating a conversation`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"id":"account00002","username":"mira","displayName":"Mira","avatarId":2}"""))
        val person = api.lookupDirectPerson("account-secret", "mira")
        assertEquals("Mira", person.displayName)
        assertEquals("mira", person.username)
        assertEquals(2, person.avatarId)
        val request = server.takeRequest()
        assertEquals("POST", request.method)
        assertEquals("/api/dms/lookup", request.path)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertEquals("{\"username\":\"mira\"}", request.body.readUtf8())
        assertEquals(1, server.requestCount)
        server.enqueue(MockResponse().setResponseCode(404).setBody("""{"error":"Account not found."}"""))
        assertTrue(runCatching { api.lookupDirectPerson("account-secret", "missing") }.exceptionOrNull() is ApiException)
    }

    @Test fun `space voice activity is an authenticated lightweight snapshot`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"spaceIds":["space0000001","space0000002"]}"""))
        assertEquals(listOf("space0000001", "space0000002"), api.spaceVoiceActivity("account-secret").spaceIds)
        val request = server.takeRequest()
        assertEquals("GET", request.method)
        assertEquals("/api/spaces/voice-activity", request.path)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertNull(request.headers["x-caper-chat-token"])
        server.enqueue(MockResponse().setBody("""{"spaceIds":[]}"""))
        assertTrue(api.spaceVoiceActivity("account-secret").spaceIds.isEmpty())
        server.enqueue(MockResponse().setResponseCode(503))
        assertTrue(runCatching { api.spaceVoiceActivity("account-secret") }.isFailure)
    }

    @Test fun `space order is a PUT of every space id in rail order`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setResponseCode(204))
        api.orderSpaces("account-secret", listOf("space0000002", "space0000001", "space0000003"))
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertEquals("/api/spaces/order", put.path)
        assertEquals("Bearer account-secret", put.headers["Authorization"])
        assertEquals("""{"spaces":["space0000002","space0000001","space0000003"]}""", put.body.readUtf8())
        server.enqueue(MockResponse().setResponseCode(503))
        assertTrue(runCatching { api.orderSpaces("account-secret", listOf("space0000001")) }.isFailure)
    }

    @Test fun `official space offer, join, dismiss and the join channel use their routes`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"space":{"id":"space0000001","name":"Caper","ownerId":"owner0000001","official":true},"memberCount":4,"member":false,"offer":true}"""))
        val offer = api.officialSpace("account-secret")
        assertTrue(offer.offer && offer.space!!.official)
        server.takeRequest().let { assertEquals("GET", it.method); assertEquals("/api/official-space", it.path); assertEquals("Bearer account-secret", it.headers["Authorization"]) }
        server.enqueue(MockResponse().setBody("""{"space":{"id":"space0000001","name":"Caper","ownerId":"owner0000001","official":true},"channelId":"channel00001","joined":true}"""))
        val joined = api.joinOfficialSpace("account-secret")
        assertEquals("channel00001", joined.channelId)
        assertTrue(joined.space.official)
        server.takeRequest().let { assertEquals("POST", it.method); assertEquals("/api/official-space/join", it.path) }
        server.enqueue(MockResponse().setResponseCode(204))
        api.dismissOfficialSpace("account-secret")
        server.takeRequest().let { assertEquals("POST", it.method); assertEquals("/api/official-space/dismiss", it.path) }
        server.enqueue(MockResponse().setBody("""{"channelId":"channel00001"}"""))
        assertEquals("channel00001", api.setJoinChannel("account-secret", "space0000001", "channel00001").channelId)
        server.takeRequest().let {
            assertEquals("PUT", it.method); assertEquals("/api/spaces/space0000001/join-channel", it.path)
            assertEquals("""{"channelId":"channel00001"}""", it.body.readUtf8())
        }
        server.enqueue(MockResponse().setBody("""{"channelId":null}"""))
        assertNull(api.setJoinChannel("account-secret", "space0000001", null).channelId)
        assertEquals("""{"channelId":null}""", server.takeRequest().body.readUtf8())
        server.enqueue(MockResponse().setResponseCode(403).setBody("""{"error":"you can't join this space; ask the owner to invite you"}"""))
        assertEquals(403, (runCatching { api.joinOfficialSpace("account-secret") }.exceptionOrNull() as ApiException).status)
    }

    @Test fun `member pages send the cursor and search as encoded query parameters`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"members":[{"id":"member00001","username":"ben","displayName":"Ben","owner":false}],"next":"ben","memberCount":900}"""))
        val page = api.memberPage("account-secret", "space0000001", after = "ana_b")
        assertEquals("ben", page.next)
        assertEquals(900, page.memberCount)
        server.takeRequest().let {
            assertEquals("GET", it.method); assertEquals("/api/spaces/space0000001/members?after=ana_b", it.path)
            assertEquals("Bearer account-secret", it.headers["Authorization"])
        }
        server.enqueue(MockResponse().setBody("""{"members":[],"next":null,"memberCount":900}"""))
        assertNull(api.memberPage("account-secret", "space0000001", query = "zoë & co").next)
        assertEquals("/api/spaces/space0000001/members?q=zo%C3%AB+%26+co", server.takeRequest().path)
        server.enqueue(MockResponse().setBody("""{"members":[],"next":null}"""))
        api.memberPage("account-secret", "space0000001", query = "  ")
        assertEquals("a blank search sends no q", "/api/spaces/space0000001/members", server.takeRequest().path)
    }

    @Test fun `thread unread uses account authentication and acknowledges an exact decimal sequence`() = runTest {
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody("""{"threads":[{"rootId":"message00000001","seq":"9007199254740993"}]}"""))
        val unread = api.unreadThreads("account-secret", "channel00001")
        assertEquals("9007199254740993", unread.threads.single().seq)
        val get = server.takeRequest()
        assertEquals("GET", get.method)
        assertEquals("/api/chat/channels/channel00001/threads/unread", get.path)
        assertEquals("Bearer account-secret", get.headers["Authorization"])
        assertNull(get.headers["x-caper-chat-token"])
        server.enqueue(MockResponse().setResponseCode(204))
        api.markThreadRead("account-secret", "channel00001", "message00000001", unread.threads.single().seq)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001/thread/read", put.path)
        assertEquals("Bearer account-secret", put.headers["Authorization"])
        assertEquals("{\"seq\":\"9007199254740993\"}", put.body.readUtf8())
        assertTrue(runCatching { api.markThreadRead("account-secret", "channel00001", "message00000001", "-1") }.isFailure)
        server.enqueue(MockResponse().setResponseCode(503))
        assertTrue(runCatching { api.markThreadRead("account-secret", "channel00001", "message00000001", "9") }.isFailure)
    }

    @Test fun `release notes are a bounded public request pinned to the exact source revision`() = runTest {
        val revision = "a".repeat(40)
        val body = """{"schema":1,"platform":"android","revision":"$revision","sequence":3,"releases":[{"sequence":3,"revision":"$revision","publishedAt":"2026-10-11T19:00:00Z","highlights":[]}]}"""
        val api = CaperApi(baseUrl = server.url("/").toString())
        server.enqueue(MockResponse().setBody(body))
        assertEquals(3L, api.whatsNew(revision).sequence)
        val request = server.takeRequest()
        assertEquals("GET", request.method)
        assertEquals("/api/whats-new?platform=android&revision=$revision", request.path)
        assertNull(request.headers["Authorization"])
        server.enqueue(MockResponse().setBody(body.replace(revision, "b".repeat(40))))
        assertTrue(runCatching { api.whatsNew(revision) }.isFailure)
        server.enqueue(MockResponse().setBody(body.replace("\"sequence\":3", "\"sequence\":\"3\"")))
        assertTrue(runCatching { api.whatsNew(revision) }.isFailure)
        server.enqueue(MockResponse().setChunkedBody(" ".repeat(WHATS_NEW_MAX_BYTES + 1), 1024))
        assertTrue(runCatching { api.whatsNew(revision) }.exceptionOrNull() is IllegalArgumentException)
    }

    @Test fun `editing keeps identity and sends revision and capabilities correctly`() = runTest {
        val body = """{"id":"message00000001","channelId":"channel00001","seq":"3","author":{"id":"account00001","name":"Jose","isGuest":false},"content":{"version":1,"type":"text","text":"corrected 🙂"},"createdAt":"2026-09-23T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000123","revision":2,"editSeq":"12","editedAt":"2026-10-06T00:00:00Z"}"""
        server.enqueue(MockResponse().setBody(body))
        server.enqueue(MockResponse().setBody(body))
        server.enqueue(MockResponse().setBody("""{"messageId":"message00000001","versions":[{"revision":1,"content":{"version":1,"type":"text","text":"original"},"createdAt":"2026-09-23T00:00:00Z"}],"hasMore":false}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val edited = api.editMessage("account-secret", "chat-secret", "channel00001", "message00000001", "corrected 🙂", 1)
        assertEquals("message00000001", edited.id)
        assertEquals("3", edited.seq)
        assertEquals("12", edited.editSeq)
        assertEquals(2, api.loadMessage("account-secret", "channel00001", "message00000001").revision)
        assertEquals("original", api.messageVersions("account-secret", "channel00001", "message00000001", 2).versions.single().content.text)
        val edit = server.takeRequest()
        assertEquals("PUT", edit.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001", edit.path)
        assertEquals("Bearer account-secret", edit.headers["Authorization"])
        assertEquals("chat-secret", edit.headers["x-caper-chat-token"])
        assertEquals("{\"text\":\"corrected 🙂\",\"expectedRevision\":1}", edit.body.readUtf8())
        assertNull(server.takeRequest().headers["x-caper-chat-token"])
        val versions = server.takeRequest()
        assertEquals("/api/chat/channels/channel00001/messages/message00000001/versions?before=2", versions.path)
        assertEquals("Bearer account-secret", versions.headers["Authorization"])
        assertNull(versions.headers["x-caper-chat-token"])
    }

    @Test fun `deleting sends an authenticated DELETE and returns the tombstone`() = runTest {
        val tombstone = """{"id":"message00000001","channelId":"channel00001","seq":"3","author":{"id":"account00001","name":"Jose","isGuest":false},"content":{"version":1,"type":"text","text":""},"createdAt":"2026-09-23T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000123","revision":3,"editSeq":"14","editedAt":"2026-10-07T00:00:00Z","attachmentsSeq":"14","deletedAt":"2026-10-07T00:00:00Z"}"""
        server.enqueue(MockResponse().setBody(tombstone))
        server.enqueue(MockResponse().setResponseCode(403).setBody("""{"error":"only the author can delete this message"}"""))
        server.enqueue(MockResponse().setBody(tombstone.replace(""","deletedAt":"2026-10-07T00:00:00Z"""", "")))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val deleted = api.deleteMessage("account-secret", "chat-secret", "channel00001", "message00000001")
        assertEquals("2026-10-07T00:00:00Z", deleted.deletedAt)
        assertEquals("", deleted.content.text)
        assertEquals(3, deleted.revision)
        val failure = runCatching { api.deleteMessage("account-secret", "chat-secret", "channel00001", "message00000001") }.exceptionOrNull()
        assertEquals(403, (failure as ApiException).status)
        assertEquals("only the author can delete this message", failure.message)
        assertTrue(runCatching { api.deleteMessage("account-secret", "chat-secret", "channel00001", "message00000001") }.isFailure)
        assertTrue(runCatching { api.deleteMessage("account-secret", "chat-secret", "channel00001", "../message") }.isFailure)
        val request = server.takeRequest()
        assertEquals("DELETE", request.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001", request.path)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertEquals("chat-secret", request.headers["x-caper-chat-token"])
        assertEquals(0L, request.bodySize)
        assertEquals(3, server.requestCount)
    }

    @Test fun `replies to a deleted message carry the deleted quote`() = runTest {
        server.enqueue(MockResponse().setBody("""{"id":"message00000002","channelId":"channel00001","seq":"5","author":{"id":"account00002","name":"Ann","isGuest":false},"content":{"version":1,"type":"text","text":"reply"},"createdAt":"2026-09-23T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000124","replyTo":{"id":"message00000001","author":{"id":"account00001","name":"Jose","isGuest":false},"text":"","hasAttachments":false,"deleted":true}}"""))
        val reply = CaperApi(baseUrl = server.url("/").toString()).loadMessage("account-secret", "channel00001", "message00000002")
        assertTrue(reply.replyTo?.deleted == true)
        assertNull(reply.deletedAt)
    }

    @Test fun `logout sends an authenticated POST with an empty object`() = runTest {
        server.enqueue(MockResponse().setResponseCode(204))
        CaperApi(baseUrl = server.url("/").toString()).logout("account-secret")

        val request = server.takeRequest()
        assertEquals("POST", request.method)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertEquals("{}", request.body.readUtf8())
        assertNull(request.requestUrl?.query)
    }

    @Test fun `people list is an authenticated GET`() = runTest {
        server.enqueue(MockResponse().setBody("""{"people":[{"id":"account00002","username":"mira","displayName":"Mira","avatarId":null}]}"""))
        val people = CaperApi(baseUrl = server.url("/").toString()).people("account-secret").people

        assertEquals("mira", people.single().username)
        assertNull(people.single().avatarId)
        val request = server.takeRequest()
        assertEquals("GET", request.method)
        assertEquals("/api/people", request.path)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
    }

    @Test fun `direct message contract uses global routes and string read cursor`() = runTest {
        server.enqueue(MockResponse().setBody("""{"conversations":[{"id":"direct000001","peer":{"id":"account00002","username":"mira","displayName":"Mira"},"lastSeq":"9007199254740993","readSeq":"7"}]}"""))
        server.enqueue(MockResponse().setBody("""{"id":"direct000001","peer":{"id":"account00002","username":"mira","displayName":"Mira"},"lastSeq":"9007199254740993","readSeq":"7"}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertEquals("9007199254740993", api.directConversations("account-secret").conversations.single().lastSeq)
        api.startDirectConversation("account-secret", " mira ")
        api.markDirectConversationRead("account-secret", "direct000001", "9007199254740993")

        assertEquals("/api/dms?groups=1", server.takeRequest().path)
        assertEquals("{\"username\":\"mira\"}", server.takeRequest().body.readUtf8())
        val read = server.takeRequest()
        assertEquals("/api/dms/direct000001/read", read.path)
        assertEquals("{\"seq\":\"9007199254740993\"}", read.body.readUtf8())
        assertEquals("Bearer account-secret", read.headers["Authorization"])
    }

    @Test fun `group DMs decode without a peer and use the group routes`() = runTest {
        val group = """"group":{"name":null,"title":"Maya, Alex","ownerId":"maya00000001","members":[{"id":"maya00000001","username":"maya","displayName":"Maya","avatarId":3,"admin":false},{"id":"self00000001","username":"me","displayName":"Me","admin":false},{"id":"alex00000001","username":"alex","displayName":"Alex","avatarAsset":"pic00000000000000001","avatarUrl":"https://cdn.example/a","admin":false}]}"""
        server.enqueue(MockResponse().setBody("""{"conversations":[{"id":"group0000001",$group,"lastSeq":"5","readSeq":"4","unreadCount":1,"status":"accepted","blocked":false},{"id":"direct000001","peer":{"id":"maya00000001","username":"maya","displayName":"Maya"},"lastSeq":"2","readSeq":"2"}]}"""))
        server.enqueue(MockResponse().setBody("""{"id":"group0000002",$group,"lastSeq":"0","readSeq":"0","status":"accepted","blocked":false,"reused":false}"""))
        server.enqueue(MockResponse().setBody("""{"id":"group0000002",${group.replace("\"name\":null,\"title\":\"Maya, Alex\"", "\"name\":\"Trip\",\"title\":\"Trip\"")},"lastSeq":"0","readSeq":"0"}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        val api = CaperApi(baseUrl = server.url("/").toString())

        val (listed, pair) = api.directConversations("account-secret").conversations
        assertNull(listed.peer)
        assertEquals("Maya, Alex", listed.title)
        assertEquals(listOf("maya", "me", "alex"), listed.group?.members?.map { it.username })
        assertEquals(listOf("maya", "alex"), listed.group?.others("self00000001")?.map { it.username })
        assertEquals("pic00000000000000001", listed.group?.members?.last()?.avatarAsset)
        assertEquals("Maya", pair.title)
        assertNull(pair.group)
        assertSame(listed, chat.caper.android.model.groupWith(listOf(pair, listed), listOf("alex00000001", "self00000001", "maya00000001")))
        assertNull(chat.caper.android.model.groupWith(listOf(pair, listed), listOf("alex00000001", "self00000001")))
        assertEquals("/api/dms?groups=1", server.takeRequest().path)

        assertEquals("group0000002", api.startGroupConversation("account-secret", listOf("maya", " alex "), separate = true).id)
        val start = server.takeRequest()
        assertEquals("POST" to "/api/dms/groups", start.method to start.path)
        assertEquals("""{"usernames":["maya","alex"],"new":true}""", start.body.readUtf8())

        assertEquals("Trip", api.renameGroup("account-secret", "group0000002", "  ").title)
        val rename = server.takeRequest()
        assertEquals("PATCH" to "/api/dms/group0000002/group", rename.method to rename.path)
        assertEquals("""{"name":null}""", rename.body.readUtf8())

        api.removeGroupMember("account-secret", "group0000002", "self00000001")
        val leave = server.takeRequest()
        assertEquals("DELETE" to "/api/dms/group0000002/members/self00000001", leave.method to leave.path)
        assertEquals("Bearer account-secret", leave.headers["Authorization"])
    }

    @Test fun `feedback inbox pages are authenticated GETs with a decimal cursor`() = runTest {
        server.enqueue(MockResponse().setBody("""{"reports":[{"id":"message00000002","messageId":"message00000002","threadRootId":"message00000002","createdAt":"2026-10-11T19:00:00+00:00","text":"","attachments":1,"reporter":{"id":"alice0000001","username":"alice","displayName":"Alice","avatarId":12},"channel":{"id":"direct000001","name":"Alice","direct":true},"space":null,"replyCount":0,"answered":false}],"cursor":"77"}"""))
        server.enqueue(MockResponse().setBody("""{"reports":[],"cursor":null}"""))
        server.enqueue(MockResponse().setResponseCode(404).setBody("""{"error":"not found"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val first = api.feedback("account-secret")
        assertEquals("Sent 1 file", feedbackPreview(first.reports.single()))
        assertEquals("77", first.cursor)
        assertNull(api.feedback("account-secret", "77").cursor)
        assertEquals(404, (runCatching { api.feedback("account-secret") }.exceptionOrNull() as ApiException).status)
        assertTrue(runCatching { api.feedback("account-secret", "1;drop") }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..3).map { server.takeRequest() }
        assertEquals(listOf("GET /api/feedback", "GET /api/feedback?before=77", "GET /api/feedback"), requests.map { "${it.method} ${it.path}" })
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
    }

    @Test fun `archived feedback is its own list and archiving is a PUT per thread`() = runTest {
        server.enqueue(MockResponse().setBody("""{"reports":[],"cursor":"12"}"""))
        server.enqueue(MockResponse().setBody("""{"reports":[],"cursor":null}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(404).setBody("""{"error":"not found"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertEquals("12", api.feedback("account-secret", archived = true).cursor)
        api.feedback("account-secret", "12", archived = true)
        api.archiveFeedback("account-secret", "channel00001", "message00000001", true)
        api.archiveFeedback("account-secret", "direct000001", "message00000002", false)
        assertEquals(404, (runCatching { api.archiveFeedback("account-secret", "channel00001", "message00000001", true) }.exceptionOrNull() as ApiException).status)
        assertTrue(runCatching { api.archiveFeedback("account-secret", "channel00001", "../x", true) }.exceptionOrNull() is IllegalArgumentException)
        assertTrue(runCatching { api.archiveFeedback("account-secret", "bad", "message00000001", true) }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..5).map { server.takeRequest() }
        assertEquals(listOf("GET /api/feedback?archived=true", "GET /api/feedback?archived=true&before=12",
            "PUT /api/feedback/archive", "PUT /api/feedback/archive", "PUT /api/feedback/archive"), requests.map { "${it.method} ${it.path}" })
        assertEquals("""{"channelId":"channel00001","threadRootId":"message00000001","archived":true}""", requests[2].body.readUtf8())
        assertEquals("""{"channelId":"direct000001","threadRootId":"message00000002","archived":false}""", requests[3].body.readUtf8())
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
    }

    @Test fun `scheduled messages use the chat token to schedule and the account token to list, move and cancel`() = runTest {
        val item = """{"id":"sched0000000001","channelId":"channel00001","spaceId":"space0000001","conversationName":"general","text":"hi",
            "attachments":[],"suppressEmbeds":false,"sendAt":"2026-12-03T14:00:00.000Z","timeZone":"America/New_York","status":"pending","future":1}"""
        server.enqueue(MockResponse().setBody(item))
        server.enqueue(MockResponse().setBody("""{"scheduled":[$item,{"id":"sched0000000002","channelId":"direct000001","spaceId":null,"conversationName":"Bob",
            "text":"","attachments":[],"suppressEmbeds":true,"sendAt":"2026-12-02T14:00:00.000Z","timeZone":"Europe/Paris","status":"failed","failure":"You were blocked."}]}"""))
        server.enqueue(MockResponse().setBody(item.replace("2026-12-03T14:00:00.000Z", "2026-12-04T14:00:00.000Z")))
        server.enqueue(MockResponse().setBody(item.replace("\"pending\"", "\"canceled\"")))
        server.enqueue(MockResponse().setBody("""{"timeZone":"America/New_York"}"""))
        server.enqueue(MockResponse().setBody("""{"recipient":{"name":"Bob","timeZone":null},"zones":[{"timeZone":"Europe/Paris","members":2}],"unknown":1}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val key = UUID.fromString("00000000-0000-4000-8000-000000000001")
        val scheduled = api.scheduleMessage("account-secret", "chat-secret", "channel00001", key, "hi", listOf("File000000000001"), listOf("File000000000001"),
            suppressEmbeds = true, sendAt = java.time.Instant.parse("2026-12-03T14:00:00Z"), timeZone = "America/New_York")
        assertEquals("sched0000000001", scheduled.id); assertEquals("pending", scheduled.status); assertNull(scheduled.failure)
        val list = api.scheduledMessages("account-secret").scheduled
        assertEquals(listOf("pending", "failed"), list.map { it.status })
        assertEquals("You were blocked.", list[1].failure); assertNull(list[1].spaceId); assertTrue(list[1].suppressEmbeds)
        assertEquals("2026-12-04T14:00:00.000Z", api.rescheduleMessage("account-secret", "sched0000000001", java.time.Instant.parse("2026-12-04T14:00:00Z"), "Europe/Paris").sendAt)
        assertEquals("canceled", api.cancelScheduledMessage("account-secret", "sched0000000001").status)
        api.setTimeZone("account-secret", "America/New_York")
        val zones = api.conversationTimeZones("account-secret", "direct000001")
        assertEquals("Bob", zones.recipient?.name); assertNull(zones.recipient?.timeZone); assertFalse(zones.recipient!!.paused)
        assertEquals(2, zones.zones.single().members); assertEquals(1, zones.unknown)
        assertTrue(runCatching { api.cancelScheduledMessage("account-secret", "../x") }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..6).map { server.takeRequest() }
        assertEquals(listOf("POST /api/chat/channels/channel00001/scheduled", "GET /api/scheduled-messages", "PATCH /api/scheduled-messages/sched0000000001",
            "DELETE /api/scheduled-messages/sched0000000001", "PUT /api/account/time-zone", "GET /api/conversations/direct000001/time-zones"),
            requests.map { "${it.method} ${it.path}" })
        assertEquals("chat-secret", requests[0].headers["x-caper-chat-token"])
        assertEquals("""{"clientMessageId":"00000000-0000-4000-8000-000000000001","text":"hi","attachmentIds":["File000000000001"],"spoilerAttachmentIds":["File000000000001"],"suppressEmbeds":true,"sendAt":"2026-12-03T14:00:00Z","timeZone":"America/New_York"}""",
            requests[0].body.readUtf8())
        assertEquals("""{"sendAt":"2026-12-04T14:00:00Z","timeZone":"Europe/Paris"}""", requests[2].body.readUtf8())
        assertEquals("""{"timeZone":"America/New_York"}""", requests[4].body.readUtf8())
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
    }

    @Test fun `editing a scheduled message patches only its text, and a DM says whether its recipient is paused`() = runTest {
        val item = """{"id":"sched0000000001","channelId":"direct000001","text":"new words","sendAt":"2026-12-03T14:00:00.000Z","timeZone":"America/New_York","status":"pending"}"""
        server.enqueue(MockResponse().setBody(item))
        server.enqueue(MockResponse().setBody("""{"recipient":{"name":"Bob Smith","timeZone":"Europe/Paris","paused":true},"zones":[],"unknown":0}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val edited = api.editScheduledMessage("account-secret", "sched0000000001", "new words")
        assertEquals("new words", edited.text); assertEquals("2026-12-03T14:00:00.000Z", edited.sendAt)
        assertTrue(api.conversationTimeZones("account-secret", "direct000001").recipient!!.paused)
        assertTrue(runCatching { api.editScheduledMessage("account-secret", "../x", "hi") }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..2).map { server.takeRequest() }
        assertEquals(listOf("PATCH /api/scheduled-messages/sched0000000001", "GET /api/conversations/direct000001/time-zones"), requests.map { "${it.method} ${it.path}" })
        assertEquals("""{"text":"new words"}""", requests[0].body.readUtf8())
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
    }

    @Test fun `scheduled replies and forwards carry their reference both ways`() = runTest {
        val base = """"channelId":"channel00002","text":"","sendAt":"2026-12-03T14:00:00.000Z","timeZone":"America/New_York","status":"pending""""
        server.enqueue(MockResponse().setBody("""{"id":"sched0000000001",$base,"replyTo":{"id":"message00000001","authorName":"Bob"}}"""))
        server.enqueue(MockResponse().setBody("""{"id":"sched0000000002",$base,"forward":{"channelId":"channel00001","messageId":"message00000002","authorName":null}}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val at = java.time.Instant.parse("2026-12-03T14:00:00Z")
        val reply = api.scheduleMessage("account-secret", "chat-secret", "channel00002", UUID.fromString("00000000-0000-4000-8000-000000000001"), "yes",
            emptyList(), emptyList(), false, at, "America/New_York", replyToId = "message00000001")
        assertEquals(chat.caper.android.model.ScheduledReply("message00000001", "Bob"), reply.replyTo); assertNull(reply.forward)
        val source = chat.caper.android.model.ChatMessage("message00000002", "channel00001", "1", ChatAuthor("account00002", "Bob", false),
            chat.caper.android.model.ChatContent(1, "text", "original"), "2026-12-01T14:00:00.000Z", "00000000-0000-4000-8000-000000000009")
        val forward = api.scheduleMessage("account-secret", "chat-secret", "channel00002", UUID.fromString("00000000-0000-4000-8000-000000000002"), "",
            emptyList(), emptyList(), false, at, "America/New_York", forward = source)
        assertEquals(chat.caper.android.model.ScheduledForward("channel00001", "message00000002", null), forward.forward); assertNull(forward.replyTo)
        // A forward has no files, reply or embed choice.
        assertTrue(runCatching { api.scheduleMessage("account-secret", "chat-secret", "channel00002", UUID.randomUUID(), "", emptyList(), emptyList(), false, at,
            "America/New_York", replyToId = "message00000001", forward = source) }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..2).map { server.takeRequest() }
        assertEquals(listOf("POST /api/chat/channels/channel00002/scheduled", "POST /api/chat/channels/channel00002/scheduled"), requests.map { "${it.method} ${it.path}" })
        assertTrue(requests.all { it.headers["x-caper-chat-token"] == "chat-secret" })
        assertEquals("""{"clientMessageId":"00000000-0000-4000-8000-000000000001","text":"yes","replyToId":"message00000001","sendAt":"2026-12-03T14:00:00Z","timeZone":"America/New_York"}""",
            requests[0].body.readUtf8())
        assertEquals("""{"clientMessageId":"00000000-0000-4000-8000-000000000002","text":"","forward":{"sourceChannelId":"channel00001","sourceMessageId":"message00000002"},"sendAt":"2026-12-03T14:00:00Z","timeZone":"America/New_York"}""",
            requests[1].body.readUtf8())
    }

    @Test fun `drafts are an authenticated list and a PUT per conversation or thread`() = runTest {
        server.enqueue(MockResponse().setBody("""{"drafts":[{"channelId":"channel00001","threadRootId":null,"text":"hi","updatedAt":"2026-11-27T18:04:05.123456Z"}]}"""))
        server.enqueue(MockResponse().setBody("""{"channelId":"channel00001","threadRootId":"message00000001","text":"a reply","updatedAt":"2026-11-27T18:04:06.000000Z"}"""))
        server.enqueue(MockResponse().setBody("""{"channelId":"direct000001","threadRootId":null,"text":"","updatedAt":"2026-11-27T18:04:07.000000Z"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertEquals(listOf(ServerDraft("channel00001", null, "hi", updatedAt = "2026-11-27T18:04:05.123456Z")), api.drafts("account-secret").drafts)
        assertEquals("2026-11-27T18:04:06.000000Z", api.saveDraft("account-secret", "channel00001", "message00000001", "a reply").updatedAt)
        assertEquals("", api.saveDraft("account-secret", "direct000001", null, "").text)
        assertTrue(runCatching { api.saveDraft("account-secret", "channel00001", "../x", "x") }.exceptionOrNull() is IllegalArgumentException)
        assertTrue(runCatching { api.saveDraft("account-secret", "bad", null, "x") }.exceptionOrNull() is IllegalArgumentException)

        val requests = (1..3).map { server.takeRequest() }
        assertEquals(listOf("GET /api/drafts", "PUT /api/drafts", "PUT /api/drafts"), requests.map { "${it.method} ${it.path}" })
        assertEquals("""{"channelId":"channel00001","threadRootId":"message00000001","text":"a reply"}""", requests[1].body.readUtf8())
        assertEquals("""{"channelId":"direct000001","text":""}""", requests[2].body.readUtf8())
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
    }

    @Test fun `draft files come signed in tile order and save as IDs with their spoiler marks`() = runTest {
        server.enqueue(MockResponse().setBody("""{"drafts":[{"channelId":"channel00001","threadRootId":null,"text":"","updatedAt":"2026-11-27T18:04:05.123456Z",
            "attachments":[{"id":"file000000000001","kind":"image","contentType":"image/avif","name":"a.avif","size":12,"width":4,"height":3,"preview":{},
            "url":"https://cdn.caper.chat/assets/file000000000001?sig=s","previewUrl":"https://cdn.caper.chat/preview/file000000000001?sig=s","spoiler":true},
            {"id":"file000000000002","kind":"file","contentType":"application/pdf","name":"b.pdf","size":34,"url":"https://cdn.caper.chat/assets/file000000000002?sig=s"}]}]}"""))
        server.enqueue(MockResponse().setBody("""{"channelId":"channel00001","threadRootId":"message00000001","text":"x","attachments":[],"updatedAt":"2026-11-27T18:04:06.000000Z"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val files = api.drafts("account-secret").drafts.single().attachments
        assertEquals(listOf("file000000000001", "file000000000002"), files.map { it.id })
        assertEquals(listOf(true, false), files.map { it.spoiler })
        assertEquals("https://cdn.caper.chat/preview/file000000000001?sig=s", files[0].previewUrl)
        api.saveDraft("account-secret", "channel00001", "message00000001", "x", listOf("file000000000002", "file000000000001"), listOf("file000000000001", "file000000000009"))
        assertTrue(runCatching { api.saveDraft("account-secret", "channel00001", null, "x", listOf("../escape")) }.exceptionOrNull() is IllegalArgumentException)
        server.takeRequest()
        assertEquals("""{"channelId":"channel00001","threadRootId":"message00000001","text":"x","attachmentIds":["file000000000002","file000000000001"],"spoilerAttachmentIds":["file000000000001"]}""",
            server.takeRequest().body.readUtf8())
    }

    @Test fun `a synced file downloads without credentials and within its size`() = runTest {
        val folder = java.nio.file.Files.createTempDirectory("download").toFile()
        try {
            server.enqueue(MockResponse().setBody("picture bytes"))
            server.enqueue(MockResponse().setBody("much more than declared"))
            server.enqueue(MockResponse().setResponseCode(403))
            val api = CaperApi(baseUrl = server.url("/").toString())
            val target = java.io.File(folder, "edit/source")
            api.download(server.url("/assets/file000000000001?sig=s").toString(), target, 13)
            assertEquals("picture bytes", target.readText())
            val request = server.takeRequest()
            assertEquals("/assets/file000000000001?sig=s", request.path)
            assertNull(request.headers["Authorization"])
            assertTrue(runCatching { api.download(server.url("/assets/x").toString(), java.io.File(folder, "big"), 13) }.isFailure)
            assertEquals(403, (runCatching { api.download(server.url("/assets/y").toString(), java.io.File(folder, "denied"), 13) }.exceptionOrNull() as ApiException).status)
            // Signed CDN URLs are HTTPS beside a real API.
            assertTrue(runCatching { CaperApi(baseUrl = "https://caper.chat").download("http://cdn.example/assets/x", java.io.File(folder, "plain"), 13) }.exceptionOrNull() is IllegalArgumentException)
        } finally { folder.deleteRecursively() }
    }

    @Test fun `request, block and privacy routes`() = runTest {
        server.enqueue(MockResponse().setBody("""{"id":"direct000003","peer":{"id":"stranger0001","username":"jordan","displayName":"Jordan","avatarId":412},"lastSeq":"1","readSeq":"0","status":"accepted","blocked":false}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setBody("""{"blocks":[{"id":"member000001","username":"maya","displayName":"Maya","avatarId":null}]}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setBody("""{"directMessages":"anyone"}"""))
        server.enqueue(MockResponse().setBody("""{"directMessages":"nobody"}"""))
        server.enqueue(MockResponse().setResponseCode(403).setBody("""{"error":"not accepting","code":"dm_not_accepted"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertEquals("accepted", api.acceptDirectRequest("account-secret", "direct000003").status)
        api.declineDirectRequest("account-secret", "direct000003")
        assertEquals("maya", api.blocks("account-secret").blocks.single().username)
        api.block("account-secret", "member000001")
        api.unblock("account-secret", "member000001")
        assertEquals("anyone", api.directPrivacy("account-secret").directMessages)
        assertEquals("nobody", api.setDirectPrivacy("account-secret", "nobody").directMessages)
        val refused = runCatching { api.startDirectConversation("account-secret", "jordan") }.exceptionOrNull() as ApiException
        assertEquals("dm_not_accepted", refused.code)

        val expected = listOf(
            "POST /api/dms/direct000003/accept", "POST /api/dms/direct000003/decline", "GET /api/blocks",
            "PUT /api/blocks/member000001", "DELETE /api/blocks/member000001", "GET /api/account/privacy", "PUT /api/account/privacy",
        )
        val requests = expected.map { server.takeRequest() }
        assertEquals(expected, requests.map { "${it.method} ${it.path}" })
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
        assertEquals("{\"directMessages\":\"nobody\"}", requests.last().body.readUtf8())
    }

    @Test fun `redirect is rejected without forwarding bearer credential`() = runTest {
        val target = MockWebServer()
        try {
            server.enqueue(MockResponse().setResponseCode(302).addHeader("Location", target.url("/stolen")))
            val error = runCatching { CaperApi(baseUrl = server.url("/").toString()).me("account-secret") }.exceptionOrNull()
            assertTrue(error is ApiException)
            assertEquals(302, (error as ApiException).status)
            assertEquals(0, target.requestCount)
            assertEquals("Bearer account-secret", server.takeRequest().headers["Authorization"])
        } finally { target.close() }
    }

    @Test fun `retry can reuse exact client message id and text while capabilities stay in headers`() = runTest {
        val body = """{"id":"message00001","channelId":"channel00001","seq":"8","author":{"id":"account00001","name":"Jose","isGuest":false},"content":{"version":1,"type":"text","text":"hello"},"createdAt":"2026-09-23T00:00:00Z","clientMessageId":"00000000-0000-0000-0000-000000000123"}"""
        server.enqueue(MockResponse().setBody(body)); server.enqueue(MockResponse().setBody(body))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val id = UUID.fromString("00000000-0000-0000-0000-000000000123")
        repeat(2) { api.sendMessage("account-secret", "chat-secret", "channel00001", ChatAuthor("account00001", "Jose", false), id, "hello") }

        val first = server.takeRequest(); val second = server.takeRequest()
        assertEquals(first.body.readUtf8(), second.body.readUtf8())
        assertEquals("chat-secret", first.headers["x-caper-chat-token"])
        assertEquals("Bearer account-secret", first.headers["Authorization"])
        assertFalse(first.requestUrl.toString().contains("secret"))
    }

    @Test fun `turn urls accept provider string and array shapes`() {
        val response = Json.decodeFromString<TurnResponse>(
            """{"iceServers":[{"urls":"stun:one"},{"urls":["turn:one","turns:two"],"username":"u","credential":"p"}],"turn":{"generation":"g","refreshAfterMs":10,"expiresInMs":20}}""",
        )
        assertEquals(listOf("stun:one"), response.iceServers[0].urls)
        assertEquals(listOf("turn:one", "turns:two"), response.iceServers[1].urls)
    }

    @Test fun `reaction PUT validates message id and sends capability header`() = runTest {
        server.enqueue(MockResponse().setBody("""{"type":"message.reactions","schemaVersion":1,"channelId":"channel00001","seq":"9","messageId":"message00000001","reactions":[]}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        api.setReaction("account-secret", "chat-secret", "channel00001", "message00000001", "👍", true)
        val request = server.takeRequest()
        assertEquals("PUT", request.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001/reactions", request.path)
        assertEquals("chat-secret", request.headers["x-caper-chat-token"])
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertEquals("""{"emoji":"👍","active":true}""", request.body.readUtf8())
        assertThrows(IllegalArgumentException::class.java) { runBlocking { api.setReaction(null, "x", "channel00001", "short", "👍", true) } }
    }

    @Test fun `reactor list uses the history credential and rejects another message's list`() = runTest {
        val body = """{"messageId":"message00000001","reactionSeq":"12","reactions":[{"emoji":"👍","authors":[{"id":"bob","username":"bob","displayName":"Bob B","avatarId":101},{"id":"alice","username":"alice","displayName":"Alice A","avatarId":100}]}]}"""
        server.enqueue(MockResponse().setBody(body))
        server.enqueue(MockResponse().setBody(body))
        server.enqueue(MockResponse().setResponseCode(404).setBody("""{"error":"message not found"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())

        val list = api.reactors("account-secret", "channel00001", "message00000001")
        assertEquals(listOf("Bob B", "Alice A"), list.reactions.single().authors.map { it.displayName })
        val request = server.takeRequest()
        assertEquals("GET", request.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001/reactions", request.path)
        assertEquals("Bearer account-secret", request.headers["Authorization"])
        assertNull(request.headers["x-caper-chat-token"])

        assertThrows(IllegalArgumentException::class.java) { runBlocking { api.reactors(null, "channel00001", "message00000002") } }
        assertNull("public previews read without an account", server.takeRequest().headers["Authorization"])
        val missing = runCatching { api.reactors(null, "channel00001", "message00000001") }.exceptionOrNull()
        assertEquals(404, (missing as ApiException).status)
        assertThrows(IllegalArgumentException::class.java) { runBlocking { api.reactors(null, "channel00001", "short") } }
        assertEquals(3, server.requestCount)
    }

    @Test fun `pin PUT sends active and returns full message event`() = runTest {
        server.enqueue(MockResponse().setBody("""{"type":"message.pin","schemaVersion":1,"channelId":"channel00001","seq":"9","message":{"id":"message00000001","channelId":"channel00001","seq":"3","author":{"id":"author","name":"A","isGuest":false},"content":{"version":1,"type":"text","text":"hello"},"createdAt":"2026-10-01T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000001","pin":{"author":{"id":"author","name":"A","isGuest":false},"createdAt":"2026-10-02T00:00:00Z"},"pinSeq":"9"}}"""))
        CaperApi(baseUrl = server.url("/").toString()).setPin("account-secret", "chat-secret", "channel00001", "message00000001", true)
        val request = server.takeRequest()
        assertEquals("PUT", request.method)
        assertEquals("/api/chat/channels/channel00001/messages/message00000001/pin", request.path)
        assertEquals("chat-secret", request.headers["x-caper-chat-token"])
        assertEquals("""{"active":true}""", request.body.readUtf8())
    }

    @Test fun `space list defaults invitations for old APIs`() {
        val response = Json.decodeFromString<SpaceList>(
            """{"spaces":[],"limits":{"ownedSpaces":20,"totalSpaces":100,"channelsPerSpace":100}}""",
        )
        assertTrue(response.invitations.isEmpty())
    }

    @Test fun `channel joining and invitation fields decode with legacy defaults`() {
        val legacy = Json.decodeFromString<SpaceDetail>(
            """{"space":{"id":"space0000001","name":"Studio"},"channels":[{"id":"channel00001","spaceId":"space0000001","name":"general","private":false}],"members":[]}""",
        )
        assertTrue(legacy.channels.single().joined)
        assertTrue(legacy.channelInvitations.isEmpty())
        val current = Json.decodeFromString<SpaceDetail>(
            """{"space":{"id":"space0000001","name":"Studio"},"channels":[{"id":"channel00001","spaceId":"space0000001","name":"general","private":false,"joined":false}],"members":[],"channelInvitations":[{"channel":{"id":"private00001","spaceId":"space0000001","name":"plans","private":true,"joined":false},"inviter":{"username":"host","displayName":"Host"}}]}""",
        )
        assertFalse(current.channels.single().joined)
        assertEquals("host", current.channelInvitations.single().inviter.username)
    }

    @Test fun `channel membership and invitation operations use consent routes`() = runTest {
        val joined = """{"id":"channel00001","spaceId":"space0000001","name":"general","private":false,"joined":true}"""
        server.enqueue(MockResponse().setBody(joined)); server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setBody(joined)); server.enqueue(MockResponse().setResponseCode(204))
        val api = CaperApi(baseUrl = server.url("/").toString())
        api.joinChannel("token", "space0000001", "channel00001")
        api.leaveChannel("token", "space0000001", "channel00001")
        api.acceptChannelInvitation("token", "space0000001", "channel00001")
        api.declineChannelInvitation("token", "space0000001", "channel00001")
        val requests = List(4) { server.takeRequest() }
        assertEquals(listOf("POST", "DELETE", "POST", "DELETE"), requests.map { it.method })
        assertEquals("/api/spaces/space0000001/channels/channel00001/membership", requests[0].path)
        assertEquals("/api/spaces/space0000001/channels/channel00001/membership", requests[1].path)
        assertEquals("/api/spaces/space0000001/channels/channel00001/invitation", requests[2].path)
        assertEquals("/api/spaces/space0000001/channels/channel00001/invitation", requests[3].path)
    }

    @Test fun `space invitation decodes inviter while older metadata stays compatible`() {
        val legacy = """{"id":"space0000001","name":"Studio","ownerId":"owner0000001"}"""
        assertNull(Json.decodeFromString<Space>(legacy).inviter)
        val response = Json.decodeFromString<Space>(
            """{"id":"space0000001","name":"Studio","ownerId":"owner0000001","inviter":{"username":"host_user","displayName":"Space Host"}}""",
        )
        assertEquals("host_user", response.inviter?.username)
        assertEquals("Space Host", response.inviter?.displayName)
    }

    @Test fun `invitation operations use consent endpoints`() = runTest {
        server.enqueue(MockResponse().setBody("""{"id":"space0000001","name":"Studio","ownerId":"owner0000001"}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertEquals("Studio", api.acceptSpaceInvitation("account-secret", "space0000001").name)
        api.declineSpaceInvitation("account-secret", "space0000001")

        val accept = server.takeRequest(); val decline = server.takeRequest()
        assertEquals("POST", accept.method)
        assertEquals("/api/spaces/space0000001/invitation", accept.path)
        assertEquals("DELETE", decline.method)
        assertEquals("/api/spaces/space0000001/invitation", decline.path)
        assertEquals("Bearer account-secret", decline.headers["Authorization"])
    }

    @Test(timeout = 10000) fun `slow response body does not block owner stop and cancellation`() = runBlocking {
        // Send the first byte promptly so responseBodyStart fires, then hold
        // back the rest of the body for four seconds.
        server.enqueue(MockResponse().setBody("""{"ready":true}""").throttleBody(1, 4, TimeUnit.SECONDS))
        val owner = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
        try {
            val bodyStarted = CompletableDeferred<Unit>()
            val client = OkHttpClient.Builder().eventListener(object : EventListener() {
                override fun responseBodyStart(call: Call) { bodyStarted.complete(Unit) }
            }).build()
            val api = CaperApi(client = client, baseUrl = server.url("/").toString())
            val completed = CompletableDeferred<Unit>()
            val request = launch(owner) {
                api.get<JsonObject>("/api/account/me")
                completed.complete(Unit)
            }
            assertNotNull(server.takeRequest(2, TimeUnit.SECONDS))
            // This event fires when OkHttp begins consuming the response body,
            // not merely when the server receives a request or sends headers.
            withTimeout(2000) { bodyStarted.await() }
            withTimeout(1000) {
                val stopped = CompletableDeferred<Unit>()
                launch(owner) {
                    assertFalse("body must still be pending at stop", completed.isCompleted)
                    stopped.complete(Unit)
                    request.cancel()
                }
                stopped.await()
                request.join()
            }
            assertTrue(request.isCancelled)
            assertFalse(completed.isCompleted)
        } finally {
            owner.close()
        }
    }

    @Test fun `voice status reads the web media roots and sends the account token only to channels`() = runTest {
        server.enqueue(MockResponse().setBody("""{"enabled":true}"""))
        server.enqueue(MockResponse().setBody("""{"enabled":false}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        assertTrue(api.mediaStatus("account-secret", "chan00000001", demo = true).enabled)
        assertFalse(api.mediaStatus("account-secret", "chan00000002", demo = false).enabled)

        val demo = server.takeRequest(); val channel = server.takeRequest()
        assertEquals("GET", demo.method)
        assertEquals("/api/media/status", demo.path)
        assertNull(demo.headers["Authorization"])
        assertEquals("/api/channels/chan00000002/media/status", channel.path)
        assertEquals("Bearer account-secret", channel.headers["Authorization"])
    }

    @Test fun `push devices send the platform, token and application ID`() = runTest {
        server.enqueue(MockResponse().setResponseCode(204))
        server.enqueue(MockResponse().setResponseCode(204))
        val api = CaperApi(baseUrl = server.url("/").toString())
        api.registerPush("account-secret", "fcm-token:1", "chat.caper.android.debug")
        api.unregisterPush("account-secret", "fcm-token:1", "chat.caper.android.debug")

        val register = server.takeRequest(); val unregister = server.takeRequest()
        assertEquals("POST", register.method)
        assertEquals("/api/push/devices", register.path)
        assertEquals("Bearer account-secret", register.headers["Authorization"])
        assertEquals("""{"platform":"fcm","token":"fcm-token:1","appId":"chat.caper.android.debug"}""", register.body.readUtf8())
        assertEquals("DELETE", unregister.method)
        assertEquals("""{"platform":"fcm","token":"fcm-token:1","appId":"chat.caper.android.debug"}""", unregister.body.readUtf8())
    }

    @Test fun `notification settings routes send only the changed keys`() = runTest {
        val settings = """{"level":"mentions","mobile":"always","overrides":[{"spaceId":"space0000001","level":"future","mutedUntil":null}]}"""
        server.enqueue(MockResponse().setBody(settings))
        server.enqueue(MockResponse().setBody(settings))
        server.enqueue(MockResponse().setBody("""{"spaceId":"space0000001","level":null,"mutedUntil":"forever"}"""))
        server.enqueue(MockResponse().setBody("""{"spaceId":"space0000001","channelId":"channel00001","level":"nothing","mutedUntil":null}"""))
        server.enqueue(MockResponse().setBody("""{"conversationId":"direct000001","level":null,"mutedUntil":"2026-10-08T05:00:00Z"}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())

        val loaded = api.notificationSettings("account-secret")
        assertEquals(LEVEL_MENTIONS, loaded.level)
        assertEquals(MOBILE_ALWAYS, loaded.mobile)
        assertEquals(LEVEL_MENTIONS, loaded.overrides.single().level)
        assertEquals(LEVEL_MENTIONS, api.updateNotificationSettings("account-secret", level = LEVEL_MENTIONS).level)
        assertEquals("forever", api.setSpaceNotifications("account-secret", "space0000001", OverrideChange.Mute("forever")).mutedUntil)
        assertEquals(LEVEL_NOTHING, api.setChannelNotifications("account-secret", "space0000001", "channel00001", OverrideChange.Level(LEVEL_NOTHING)).level)
        assertEquals("2026-10-08T05:00:00Z", api.setDirectNotifications("account-secret", "direct000001", OverrideChange.Mute("2026-10-08T05:00:00Z")).mutedUntil)

        val requests = List(5) { server.takeRequest() }
        assertEquals(
            listOf(
                "GET /api/notifications/settings", "PUT /api/notifications/settings", "PUT /api/spaces/space0000001/notifications",
                "PUT /api/spaces/space0000001/channels/channel00001/notifications", "PUT /api/dms/direct000001/notifications",
            ),
            requests.map { "${it.method} ${it.path}" },
        )
        assertTrue(requests.all { it.headers["Authorization"] == "Bearer account-secret" })
        assertEquals(
            listOf("", """{"level":"mentions"}""", """{"mutedUntil":"forever"}""", """{"level":"nothing"}""", """{"mutedUntil":"2026-10-08T05:00:00Z"}"""),
            requests.map { it.body.readUtf8() },
        )
    }

    @Test fun `an override answer for another scope is rejected`() = runTest {
        server.enqueue(MockResponse().setBody("""{"spaceId":"space0000002","level":"all","mutedUntil":null}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val mismatch = runCatching { api.setSpaceNotifications("account-secret", "space0000001", OverrideChange.Level(LEVEL_ALL)) }.exceptionOrNull()
        assertTrue(mismatch is IllegalArgumentException)
        val invalid = runCatching { api.setDirectNotifications("account-secret", "../direct", OverrideChange.Mute(null)) }.exceptionOrNull()
        assertTrue(invalid is IllegalArgumentException)
        assertEquals(1, server.requestCount)
    }
}
