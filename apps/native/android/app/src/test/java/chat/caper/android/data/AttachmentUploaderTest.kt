package chat.caper.android.data

import chat.caper.android.model.ChatAuthor
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.SocketPolicy
import org.junit.After
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class AttachmentUploaderTest {
    private val server = MockWebServer()
    @get:Rule val folder = TemporaryFolder()

    @After fun close() { server.close() }

    private val id = "AbCdEfGh12345678"
    private val disposition = "attachment; filename=\"shot.png\"; filename*=UTF-8''shot.png"

    private fun reservation(preview: Boolean) = """{"id":"$id","kind":"image",
        "upload":{"method":"PUT","url":"${server.url("/r2/original/$id?X-Amz-Signature=abc")}","headers":{"content-type":"image/png","content-disposition":${JsonPrimitive(disposition)}}},
        ${if (preview) """"previewUpload":{"method":"PUT","url":"${server.url("/r2/preview/$id?X-Amz-Signature=def")}","headers":{"content-type":"image/webp"}},""" else ""}
        "storage":{"used":2048,"limit":1073741824}}"""

    private fun prepared(preview: Boolean): PreparedAttachment {
        val file = folder.newFile("shot.png").apply { writeBytes(MetadataFixtures.taggedPng) }
        val small = if (preview) folder.newFile("preview.webp").apply { writeBytes(MetadataFixtures.taggedWebp) } else null
        return PreparedAttachment(file, "shot.png", "image/png", "image", sourceSize = 9000, width = 1920, height = 1080,
            preview = small, previewContentType = small?.let { "image/webp" })
    }

    @Test fun `reserve, put preview and original with exact headers, complete, then send ids`() = runTest {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = true)))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setBody("""{"id":"$id","kind":"image","contentType":"image/png","name":"shot.png","size":1500,"width":1920,"height":1080,"preview":{}}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val progress = mutableListOf<Float>()

        val attachment = AttachmentUploader(api).upload("account-secret", "channel00001", prepared(preview = true)) { progress += it }

        assertEquals(id, attachment.id)
        assertEquals(1f, progress.last())
        assertTrue(progress.zipWithNext().all { (a, b) -> b >= a })

        val create = server.takeRequest()
        assertEquals("POST", create.method)
        assertEquals("/api/assets", create.path)
        assertEquals("Bearer account-secret", create.headers["Authorization"])
        val body = Json.parseToJsonElement(create.body.readUtf8()).jsonObject
        assertEquals(setOf("channelId", "filename", "contentType", "byteSize", "sourceByteSize", "width", "height", "preview", "multipart"), body.keys)
        assertEquals("channel00001", body["channelId"]!!.jsonPrimitive.content)
        assertEquals(MetadataFixtures.png.size.toLong(), body["byteSize"]!!.jsonPrimitive.long)
        assertEquals(9000L, body["sourceByteSize"]!!.jsonPrimitive.long)
        assertEquals(1920, body["width"]!!.jsonPrimitive.int)
        assertEquals("image/webp", body["preview"]!!.jsonObject["contentType"]!!.jsonPrimitive.content)
        assertEquals(MetadataFixtures.webp.size.toLong(), body["preview"]!!.jsonObject["byteSize"]!!.jsonPrimitive.long)

        val previewPut = server.takeRequest()
        assertEquals("PUT", previewPut.method)
        assertEquals("/r2/preview/$id?X-Amz-Signature=def", previewPut.path)
        assertEquals("image/webp", previewPut.headers["Content-Type"])
        assertEquals(MetadataFixtures.webp.size.toString(), previewPut.headers["Content-Length"])
        assertNull("no credentials go to storage", previewPut.headers["Authorization"])
        assertArrayEquals(MetadataFixtures.webp, previewPut.body.readByteArray())

        val originalPut = server.takeRequest()
        assertEquals("/r2/original/$id?X-Amz-Signature=abc", originalPut.path)
        assertEquals("image/png", originalPut.headers["Content-Type"])
        assertEquals(disposition, originalPut.headers["Content-Disposition"])
        assertEquals(MetadataFixtures.png.size.toString(), originalPut.headers["Content-Length"])
        assertNull(originalPut.headers["Authorization"])
        assertNull(originalPut.headers["x-caper-chat-token"])
        assertArrayEquals(MetadataFixtures.png, originalPut.body.readByteArray())

        val complete = server.takeRequest()
        assertEquals("POST", complete.method)
        assertEquals("/api/assets/$id/complete", complete.path)
        assertEquals("Bearer account-secret", complete.headers["Authorization"])

        // The message carries the ids; text may be empty for a file-only send.
        server.enqueue(MockResponse().setBody("""{"id":"message00001","channelId":"channel00001","seq":"9","author":{"id":"account00001","name":"Jose","isGuest":false},"content":{"version":1,"type":"text","text":"","attachments":[{"id":"$id","kind":"image","contentType":"image/png","name":"shot.png","size":1500,"url":"https://cdn.caper.chat/original/$id?exp=1790000000&sig=s"}]},"createdAt":"2026-10-03T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000009"}"""))
        val sent = api.sendMessage("account-secret", "chat-secret", "channel00001", ChatAuthor("account00001", "Jose", false),
            UUID.fromString("00000000-0000-4000-8000-000000000009"), "", listOf(id), spoilerAttachmentIds = listOf(id))
        assertEquals(id, sent.content.attachments.single().id)
        val send = Json.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertEquals(listOf(id), send["attachmentIds"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals(listOf(id), send["spoilerAttachmentIds"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertFalse(sent.content.attachments.single().spoiler)
    }

    @Test fun `no preview reservation means a single storage put and text-only sends omit ids`() = runTest {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setBody("""{"id":"$id","kind":"image","contentType":"image/png","name":"shot.png","size":1500}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        AttachmentUploader(api).upload("account-secret", "channel00001", prepared(preview = false))
        val create = Json.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertFalse("preview" in create.keys)
        assertEquals("/r2/original/$id?X-Amz-Signature=abc", server.takeRequest().path)
        assertEquals("/api/assets/$id/complete", server.takeRequest().path)

        server.enqueue(MockResponse().setBody("""{"id":"message00001","channelId":"channel00001","seq":"9","author":{"id":"account00001","name":"Jose","isGuest":false},"content":{"version":1,"type":"text","text":"hi"},"createdAt":"2026-10-03T00:00:00Z","clientMessageId":"00000000-0000-4000-8000-000000000009"}"""))
        api.sendMessage("account-secret", "chat-secret", "channel00001", ChatAuthor("account00001", "Jose", false),
            UUID.fromString("00000000-0000-4000-8000-000000000009"), "hi")
        assertEquals("""{"clientMessageId":"00000000-0000-4000-8000-000000000009","text":"hi"}""", server.takeRequest().body.readUtf8())
    }

    @Test fun `storage full stops before any bytes are sent`() = runTest {
        server.enqueue(MockResponse().setResponseCode(413).setBody("""{"error":"storage limit reached","code":"storage_full"}"""))
        val error = runCatching {
            AttachmentUploader(CaperApi(baseUrl = server.url("/").toString())).upload("account-secret", "channel00001", prepared(preview = false))
        }.exceptionOrNull()
        assertEquals("You’ve used all of your file storage.", AttachmentPolicy.uploadErrorMessage(error!!))
        assertEquals(1, server.requestCount)
    }

    @Test(timeout = 10000) fun `a refused storage put is reported and never completed`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setResponseCode(403))
        server.enqueue(MockResponse().setResponseCode(204))
        val error = runCatching {
            AttachmentUploader(CaperApi(baseUrl = server.url("/").toString())).upload("account-secret", "channel00001", prepared(preview = false))
        }.exceptionOrNull()
        assertTrue(error is UploadException)
        assertEquals("Couldn’t upload this file (403). Try again.", AttachmentPolicy.uploadErrorMessage(error!!))
        assertEquals(3, server.requestCount)
        repeat(2) { server.takeRequest() }
        val cancelled = server.takeRequest()
        assertEquals("/api/assets/$id/cancel", cancelled.path)
        assertEquals("Bearer account-secret", cancelled.headers["Authorization"])
    }

    @Test(timeout = 10000) fun `cancelling an in-flight put still cancels its reservation`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))
        server.enqueue(MockResponse().setResponseCode(204))
        val file = prepared(preview = false)
        val api = CaperApi(baseUrl = server.url("/").toString())
        val upload = launch(Dispatchers.Default) {
            AttachmentUploader(api).upload("account-secret", "channel00001", file)
        }
        assertEquals("/api/assets", server.takeRequest(2, TimeUnit.SECONDS)?.path)
        assertEquals("PUT", server.takeRequest(2, TimeUnit.SECONDS)?.method)
        upload.cancelAndJoin()
        assertTrue(upload.isCancelled)
        val cancelled = server.takeRequest(2, TimeUnit.SECONDS)
        assertEquals("/api/assets/$id/cancel", cancelled?.path)
        assertEquals("Bearer account-secret", cancelled?.headers?.get("Authorization"))
        assertEquals(3, server.requestCount)
    }

    @Test(timeout = 10000) fun `complete retries while storage has not seen the upload, other errors are not retried`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setResponseCode(409).setBody("""{"error":"upload not finished"}"""))
        server.enqueue(MockResponse().setBody("""{"id":"$id","kind":"image","contentType":"image/png","name":"shot.png","size":1500}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val uploader = AttachmentUploader(api, completeRetryDelaysMs = listOf(1, 1))
        assertEquals(id, uploader.upload("account-secret", "channel00001", prepared(preview = false)).id)
        assertEquals(4, server.requestCount)
        repeat(4) { server.takeRequest() }

        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setResponseCode(422).setBody("""{"error":"size mismatch"}"""))
        server.enqueue(MockResponse().setResponseCode(204))
        val file = folder.newFile("again.png").apply { writeBytes(MetadataFixtures.taggedPng) }
        val mismatch = runCatching {
            uploader.upload("account-secret", "channel00001", PreparedAttachment(file, "again.png", "image/png", "image", 10))
        }.exceptionOrNull()
        assertEquals("The file changed while uploading. Try again.", AttachmentPolicy.uploadErrorMessage(mismatch!!))
        assertEquals(8, server.requestCount)
    }

    @Test fun `empty files are refused before reserving`() = runTest {
        val file = folder.newFile("empty.bin")
        val error = runCatching {
            AttachmentUploader(CaperApi(baseUrl = server.url("/").toString()))
                .upload("account-secret", "channel00001", PreparedAttachment(file, "empty.bin", "application/octet-stream", "file", 0))
        }.exceptionOrNull()
        assertEquals("This file is empty.", AttachmentPolicy.uploadErrorMessage(error!!))
        assertEquals(0, server.requestCount)
    }

    @Test fun `usage parses compression settings with the api defaults when absent`() {
        val usage = Json { ignoreUnknownKeys = true }.decodeFromString<chat.caper.android.model.AssetUsage>("""{"used":1,"limit":2}""")
        assertEquals(chat.caper.android.model.CompressionSettings(92, 4096, 256, 640, 1440, 8000, 128, "webp", 85, 200, 150), usage.compression)
    }

    @Test fun `usage and url refresh use bearer auth and ignore unrequested ids`() = runTest {
        server.enqueue(MockResponse().setBody("""{"used":1,"limit":2,"compression":{"imageQuality":80,"imageMaxEdge":2048,"paletteColors":64,"previewEdge":512,"videoMaxHeight":720,"videoBitrateKbps":2500,"audioBitrateKbps":96,"newSetting":1}}"""))
        server.enqueue(MockResponse().setBody("""{"urls":{"$id":{"url":"https://cdn.caper.chat/original/$id?exp=1790086400&sig=n","previewUrl":"https://cdn.caper.chat/preview/$id?exp=1790086400&sig=p"},"ZZZZZZZZZZZZZZZZ":{"url":"https://cdn.caper.chat/original/z?exp=1&sig=z"}}}"""))
        val api = CaperApi(baseUrl = server.url("/").toString())
        val usage = api.assetUsage("account-secret")
        assertEquals(80, usage.compression.imageQuality)
        assertEquals(64, usage.compression.paletteColors)
        assertEquals(720, usage.compression.videoMaxHeight)
        val urls = api.attachmentUrls("account-secret", listOf(id))
        assertEquals(setOf(id), urls.keys)
        assertEquals(1790086400L, attachmentUrlExpiry(urls.getValue(id).url))
        assertEquals("/api/assets/usage", server.takeRequest().path)
        val refresh = server.takeRequest()
        assertEquals("/api/assets/urls", refresh.path)
        assertEquals("Bearer account-secret", refresh.headers["Authorization"])
        assertEquals("""{"ids":["$id"]}""", refresh.body.readUtf8())
    }

    @Test fun `unconfigured uploads fail the usage check so the control stays disabled`() = runTest {
        server.enqueue(MockResponse().setResponseCode(503).setBody("""{"error":"uploads unavailable"}"""))
        val error = runCatching { CaperApi(baseUrl = server.url("/").toString()).assetUsage("account-secret") }.exceptionOrNull()
        assertEquals(503, (error as ApiException).status)
    }

    @Test(timeout = 10000) fun `large files go up in parts with fresh urls for a failed part, then complete`() = runBlocking {
        val bytes = MetadataFixtures.png
        val partSize = bytes.size / 3 + 1
        val file = folder.newFile("big.png").apply { writeBytes(MetadataFixtures.taggedPng) }
        val created = java.util.concurrent.atomic.AtomicReference<String>()
        val partRequests = java.util.Collections.synchronizedList(mutableListOf<String>())
        val puts = java.util.concurrent.ConcurrentHashMap<String, ByteArray>()
        val issued = java.util.concurrent.atomic.AtomicInteger()
        val failedOnce = java.util.concurrent.atomic.AtomicBoolean()
        server.dispatcher = object : okhttp3.mockwebserver.Dispatcher() {
            override fun dispatch(request: okhttp3.mockwebserver.RecordedRequest): MockResponse {
                val path = request.path!!
                return when {
                    path == "/api/assets" -> {
                        created.set(request.body.readUtf8())
                        MockResponse().setResponseCode(201).setBody("""{"id":"$id","kind":"image","multipart":{"partBytes":$partSize,"partCount":3}}""")
                    }
                    path == "/api/assets/$id/parts" -> {
                        val body = request.body.readUtf8()
                        partRequests += body
                        val numbers = Json.parseToJsonElement(body).jsonObject["parts"]!!.jsonArray.map { it.jsonPrimitive.int }
                        MockResponse().setBody(numbers.joinToString(",", """{"parts":[""", "]}") {
                            """{"number":$it,"method":"PUT","url":"${server.url("/r2/part/$it?sig=${issued.incrementAndGet()}")}","headers":{}}"""
                        })
                    }
                    path.startsWith("/r2/part/") -> {
                        val number = path.removePrefix("/r2/part/").substringBefore("?")
                        if (number == "2" && failedOnce.compareAndSet(false, true)) MockResponse().setResponseCode(500)
                        else MockResponse().also { puts[path] = request.body.readByteArray() }
                    }
                    path == "/api/assets/$id/complete" ->
                        MockResponse().setBody("""{"id":"$id","kind":"video","contentType":"video/mp4","name":"big.mp4","size":10}""")
                    else -> MockResponse().setResponseCode(404)
                }
            }
        }
        val progress = java.util.Collections.synchronizedList(mutableListOf<Float>())
        val uploader = AttachmentUploader(CaperApi(baseUrl = server.url("/").toString()), partRetryDelaysMs = listOf(1, 1))

        val attachment = uploader.upload("account-secret", "channel00001", PreparedAttachment(file, "big.png", "image/png", "image", file.length())) { progress += it }

        assertEquals(id, attachment.id)
        assertEquals(true, Json.parseToJsonElement(created.get()).jsonObject["multipart"]!!.jsonPrimitive.content.toBoolean())
        assertEquals(bytes.size.toLong(), Json.parseToJsonElement(created.get()).jsonObject["byteSize"]!!.jsonPrimitive.long)
        // Each part carries exactly its slice; the short last part included.
        val received = puts.entries.sortedBy { it.key.removePrefix("/r2/part/").substringBefore("?") }
        assertEquals(listOf("1", "2", "3"), received.map { it.key.removePrefix("/r2/part/").substringBefore("?") })
        assertArrayEquals(bytes, received.fold(ByteArray(0)) { all, part -> all + part.value })
        assertEquals(listOf(partSize, partSize, bytes.size - 2 * partSize), received.map { it.value.size })
        // The failed part was sent again with a URL asked for after the failure.
        assertTrue(failedOnce.get())
        val asked = partRequests.flatMap { body -> Json.parseToJsonElement(body).jsonObject["parts"]!!.jsonArray.map { it.jsonPrimitive.int } }
        assertEquals("a fresh URL was asked for the retried part only", listOf(1, 2, 2, 3), asked.sorted())
        assertEquals(1f, progress.last())
    }

    @Test(timeout = 10000) fun `missing parts are not retried at complete and the reservation is cancelled`() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(201).setBody(reservation(preview = false)))
        server.enqueue(MockResponse().setResponseCode(200))
        server.enqueue(MockResponse().setResponseCode(409).setBody("""{"error":"upload incomplete","code":"upload_incomplete"}"""))
        server.enqueue(MockResponse().setResponseCode(200))
        val uploader = AttachmentUploader(CaperApi(baseUrl = server.url("/").toString()), completeRetryDelaysMs = listOf(1, 1))

        val error = runCatching { uploader.upload("account-secret", "channel00001", prepared(preview = false)) }.exceptionOrNull()

        assertEquals("This file didn’t upload completely. Try again.", AttachmentPolicy.uploadErrorMessage(error!!))
        listOf("/api/assets", "/r2/original/$id?X-Amz-Signature=abc", "/api/assets/$id/complete", "/api/assets/$id/cancel")
            .forEach { assertEquals(it, server.takeRequest().path) }
        assertEquals(4, server.requestCount)
    }

    @Test(timeout = 10000) fun `uncleanable originals and previews refuse before any request and remove scratch files`() = runBlocking {
        val ready = prepared(preview = true)
        val invalid = folder.newFile("invalid").apply { writeBytes(ByteArray(7)) }
        val uploader = AttachmentUploader(CaperApi(baseUrl = server.url("/").toString()))
        for (candidate in listOf(ready.copy(file = invalid), ready.copy(preview = invalid))) {
            val error = runCatching { uploader.upload("secret", "channel00001", candidate) }.exceptionOrNull()
            assertEquals(MetadataStrip.REFUSED, AttachmentPolicy.uploadErrorMessage(error!!))
            assertEquals(0, server.requestCount)
            assertFalse(folder.root.listFiles()!!.any { it.name.startsWith(".clean-") })
        }
        assertArrayEquals(MetadataFixtures.taggedPng, ready.file.readBytes())
        assertArrayEquals(MetadataFixtures.taggedWebp, ready.preview!!.readBytes())
    }

    @Test fun `invalid asset ids never reach a url path`() {
        assertThrows(IllegalArgumentException::class.java) { "../../secret".assetPathId() }
        assertEquals(id, id.assetPathId())
    }
}
