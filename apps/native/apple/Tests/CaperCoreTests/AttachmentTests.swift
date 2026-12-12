import CoreGraphics
import CoreMedia
import CryptoKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers
import XCTest
@testable import CaperCore
#if os(macOS)
import AppKit
#endif

private final class AttachmentTokenStore: TokenStore, @unchecked Sendable {
    var token: String?
    init(_ token: String?) { self.token = token }
    func load() throws -> String? { token }
    func save(_ token: String) throws { self.token = token }
    func clear() throws { token = nil }
}

/// Records every request (method, URL, headers, JSON body) and answers from `handler`.
private final class AttachmentURLProtocol: URLProtocol, @unchecked Sendable {
    struct Recorded { let method: String; let url: URL; let headers: [String: String]; let body: Data? }
    private static let lock = NSLock()
    nonisolated(unsafe) static var handler: ((URLRequest, Data?) throws -> (Int, Data))?
    nonisolated(unsafe) static var responseHeaders: [String: String] = ["content-type": "application/json"]
    nonisolated(unsafe) static var extraChunks: [Data] = []
    nonisolated(unsafe) private static var recorded: [Recorded] = []
    /// Each test's clients tag requests with the generation they were made in, so
    /// fire-and-forget work an earlier test left behind (a discarded draft's
    /// `cancel`) is refused instead of landing in a later test's recording.
    nonisolated(unsafe) private static var current = 0
    static let generationHeader = "X-Caper-Test-Generation"
    static var generation: Int { lock.withLock { current } }

    static var requests: [Recorded] { lock.withLock { recorded } }
    static func reset() {
        lock.withLock {
            recorded = []; handler = nil; current += 1
            responseHeaders = ["content-type": "application/json"]; extraChunks = []
        }
    }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let body = Self.body(of: request)
        var headers = request.allHTTPHeaderFields ?? [:]
        let tag = headers.removeValue(forKey: Self.generationHeader)
        let stale = Self.lock.withLock {
            if let tag, tag != String(Self.current) { return true }
            Self.recorded.append(Recorded(method: request.httpMethod ?? "GET", url: request.url!, headers: headers, body: body))
            return false
        }
        if stale { client?.urlProtocol(self, didFailWithError: URLError(.cancelled)); return }
        do {
            guard let handler = Self.handler else { throw URLError(.badURL) }
            let (status, data) = try handler(request, body)
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                                                  headerFields: Self.responseHeaders)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            for chunk in Self.extraChunks { client?.urlProtocol(self, didLoad: chunk) }
            client?.urlProtocolDidFinishLoading(self)
        } catch { client?.urlProtocol(self, didFailWithError: error) }
    }
    override func stopLoading() {}

    private static func body(of request: URLRequest) -> Data? {
        if let body = request.httpBody { return body }
        guard let stream = request.httpBodyStream else { return nil }
        stream.open()
        defer { stream.close() }
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = stream.read(&buffer, maxLength: buffer.count)
            if count <= 0 { break }
            data.append(buffer, count: count)
        }
        return data
    }
}

private func json(_ data: Data?) -> [String: Any]? {
    data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
}

private let futureExp = 4_102_444_800 // 2100-01-01
private let channelID = "Chan12345678"

final class AttachmentTests: XCTestCase {
    func testAttachmentSpoilerDefaultsAndRoundTrips() throws {
        let original = ChatAttachment(id: "Asset0000009", kind: .file, contentType: "text/plain", name: "notes.txt", size: 5)
        let encoder = JSONEncoder()
        let decoder = JSONDecoder()
        let legacy = try encoder.encode(original)
        XCTAssertFalse(try decoder.decode(ChatAttachment.self, from: legacy).spoiler)
        var hidden = original
        hidden.spoiler = true
        XCTAssertTrue(try decoder.decode(ChatAttachment.self, from: encoder.encode(hidden)).spoiler)
    }

    func testGalleryExcludesSpoilersUntilEachIsRevealed() {
        let visible = ChatAttachment(id: "visible", kind: .image, contentType: "image/png", name: "image.png", size: 5, url: "https://caper.invalid/image")
        let hidden = ChatAttachment(id: "hidden", kind: .image, contentType: "image/png", name: "secret.png", size: 5, url: "https://caper.invalid/secret", spoiler: true)
        let other = ChatAttachment(id: "other", kind: .video, contentType: "video/mp4", name: "secret.mp4", size: 5, url: "https://caper.invalid/other", spoiler: true)
        XCTAssertEqual(MediaViewerPolicy.items([visible, hidden, other]).map(\.id), ["visible"])
        XCTAssertEqual(MediaViewerPolicy.items([visible, hidden, other], revealedSpoilerIDs: ["hidden"]).map(\.id), ["visible", "hidden"])
    }

    override func tearDown() {
        AttachmentURLProtocol.reset()
        super.tearDown()
    }

    private func client(token: String? = "account-secret") -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [AttachmentURLProtocol.self]
        configuration.httpAdditionalHeaders = [AttachmentURLProtocol.generationHeader: String(AttachmentURLProtocol.generation)]
        return APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration),
                         tokenStore: AttachmentTokenStore(token))
    }

    @MainActor
    private func waitUntil(_ message: String = "condition", _ predicate: @escaping @MainActor () -> Bool) async {
        for _ in 0..<300 where !predicate() { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(predicate(), "timed out waiting for \(message)")
    }

    // MARK: Tolerant decoding

    func testMalformedAttachmentsAreSkippedWithoutRejectingMessagesOrHistory() async throws {
        let history = """
        {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channelID)","name":"general"},"cursor":"3","hasMore":false,"messages":[
          {"id":"m1","channelId":"\(channelID)","seq":"1","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c1",
           "content":{"version":1,"type":"text","text":"","attachments":[
             {"id":"Asset0000001","kind":"image","contentType":"image/png","name":"shot.png","size":2048,"width":800,"height":600,"preview":{},
              "url":"https://cdn.caper.chat/original/Asset0000001?exp=\(futureExp)&sig=a","previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=\(futureExp)&sig=b"},
             {"id":"Asset0000002","kind":"image","contentType":"image/png","name":"bad-size.png","size":"big"},
             {"id":"Asset0000003","kind":"sticker","contentType":"image/png","name":"unknown.png","size":1},
             {"id":"Asset0000004","kind":"file","contentType":"text/html","name":"x.html","size":1,"url":"javascript:alert(1)"},
             {"id":"Asset0000005","kind":"file","contentType":"application/pdf","name":"gone.pdf","size":10,"unavailable":true},
             {"id":"Asset0000006","kind":"video","contentType":"video/mp4","name":"neg.mp4","size":10,"width":-4},
             "not an object", null
           ]}},
          {"id":"m2","channelId":"\(channelID)","seq":"2","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c2",
           "content":{"version":1,"type":"text","text":"wrong shape","attachments":"oops"}},
          {"id":"m3","channelId":"\(channelID)","seq":"3","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c3",
           "content":{"version":1,"type":"text","text":"plain"}}
        ]}
        """
        AttachmentURLProtocol.handler = { _, _ in (200, Data(history.utf8)) }
        let page = try await client().history(channelID: channelID)
        XCTAssertEqual(page.messages.map(\.id), ["m1", "m2", "m3"], "no message or page is rejected for bad attachments")
        let attachments = try XCTUnwrap(page.messages[0].content.attachments)
        XCTAssertEqual(attachments.map(\.id), ["Asset0000001", "Asset0000005"])
        XCTAssertEqual(page.messages[0].content.text, "")
        XCTAssertTrue(attachments[0].hasPreview)
        XCTAssertEqual(attachments[0].kind, .image)
        XCTAssertEqual(attachments[0].width, 800)
        XCTAssertTrue(attachments[1].unavailable)
        XCTAssertNil(attachments[1].url)
        XCTAssertNil(page.messages[1].content.attachments, "a non-array field is ignored")
        XCTAssertNil(page.messages[2].content.attachments)

        // Gateway frames decode through the same model.
        let frame = Data(#"{"id":"m4","channelId":"c","seq":"4","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c4","content":{"version":1,"type":"text","text":"hi","attachments":[{"id":"A","kind":"audio","contentType":"audio/mpeg","name":"a.mp3","size":5,"durationMs":1200},{"id":7}]}}"#.utf8)
        let message = try JSONDecoder().decode(ChatMessage.self, from: frame)
        XCTAssertEqual(message.content.attachments?.map(\.durationMs), [1200])
    }

    func testAttachmentRoundTripsThroughEncoding() throws {
        let attachment = ChatAttachment(id: "A", kind: .video, contentType: "video/mp4", name: "v.mp4", size: 9, width: 4, height: 3,
                                        durationMs: 10, hasPreview: true, url: "https://cdn.invalid/o", previewUrl: "https://cdn.invalid/p")
        let content = ChatContent(version: 1, type: "text", text: "", attachments: [attachment])
        let decoded = try JSONDecoder().decode(ChatContent.self, from: JSONEncoder().encode(content))
        XCTAssertEqual(decoded, content)
    }

    func testAttachmentKindMatchesInlineAllowlist() {
        XCTAssertEqual(AttachmentKind(contentType: "image/webp"), .image)
        XCTAssertEqual(AttachmentKind(contentType: "IMAGE/PNG"), .image)
        XCTAssertEqual(AttachmentKind(contentType: "image/heic"), .file, "HEIC is not inline-renderable in browsers")
        XCTAssertEqual(AttachmentKind(contentType: "image/svg+xml"), .file)
        XCTAssertEqual(AttachmentKind(contentType: "video/quicktime"), .video)
        XCTAssertEqual(AttachmentKind(contentType: "audio/x-m4a"), .audio)
        XCTAssertEqual(AttachmentKind(contentType: "application/pdf"), .file)
    }

    // MARK: URL expiry and refresh

    func testSignedURLExpiryDecisions() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func url(_ exp: Int) -> String { "https://cdn.caper.chat/original/A?exp=\(exp)&sig=x" }
        XCTAssertEqual(AttachmentURLPolicy.expiry(of: url(1_800_000_123)), Date(timeIntervalSince1970: 1_800_000_123))
        XCTAssertTrue(AttachmentURLPolicy.needsRefresh(url(1_799_999_000), now: now), "past expiry")
        XCTAssertEqual(AttachmentURLPolicy.refreshMargin, 10 * 60)
        XCTAssertTrue(AttachmentURLPolicy.needsRefresh(url(1_800_000_300), now: now), "expires within 10 minutes")
        XCTAssertTrue(AttachmentURLPolicy.needsRefresh(url(1_800_000_600), now: now), "exactly 10 minutes left")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh(url(1_800_000_900), now: now), "15 minutes left")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh(url(1_800_003_600), now: now), "a fresh 1–2 hour link")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh(url(1_800_007_200), now: now), "two hours left")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh("https://cdn.caper.chat/original/A?sig=x", now: now), "no exp")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh("https://cdn.caper.chat/original/A?exp=soon", now: now))
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh("file:///tmp/local.png", now: now), "pending local copies never refresh")
        XCTAssertFalse(AttachmentURLPolicy.needsRefresh(nil, now: now))
        XCTAssertTrue(AttachmentURLPolicy.refreshesAfterFailure(status: 403))
        XCTAssertTrue(AttachmentURLPolicy.refreshesAfterFailure(status: 404))
        XCTAssertFalse(AttachmentURLPolicy.refreshesAfterFailure(status: 500))
    }

    private func historyWithAttachment(exp: Int) -> Data {
        Data("""
        {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channelID)","name":"general"},"cursor":"1","hasMore":false,"messages":[
          {"id":"m1","channelId":"\(channelID)","seq":"1","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c1",
           "content":{"version":1,"type":"text","text":"","attachments":[
             {"id":"Asset0000001","kind":"image","contentType":"image/png","name":"shot.png","size":2048,"preview":{},
              "url":"https://cdn.caper.chat/original/Asset0000001?exp=\(exp)&sig=old","previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=\(exp)&sig=old"}
           ]}}
        ]}
        """.utf8)
    }

    @MainActor
    func testExpiredURLsRefreshInOneBatchAndPatchTheTimeline() async throws {
        let history = historyWithAttachment(exp: 1_000)
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channelID)/messages"): return (200, history)
            case ("POST", "/api/assets/urls"):
                return (200, Data(#"{"urls":{"Asset0000001":{"url":"https://cdn.caper.chat/original/Asset0000001?exp=\#(futureExp)&sig=new","previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=\#(futureExp)&sig=new"}}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        XCTAssertTrue(AttachmentURLPolicy.needsRefresh(chat.messages.first?.content.attachments?.first?.url))
        chat.requestFreshAttachmentURLs(ids: ["Asset0000001"])
        chat.requestFreshAttachmentURLs(ids: ["Asset0000001"])
        await waitUntil("fresh URL") { chat.messages.first?.content.attachments?.first?.url?.contains("sig=new") == true }
        let refreshes = AttachmentURLProtocol.requests.filter { $0.url.path == "/api/assets/urls" }
        XCTAssertEqual(refreshes.count, 1, "duplicate requests are batched")
        XCTAssertEqual(json(refreshes.first?.body)?["ids"] as? [String], ["Asset0000001"])
        XCTAssertEqual(refreshes.first?.headers["Authorization"] ?? refreshes.first?.headers["authorization"], "Bearer account-secret")
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.previewUrl?.contains("sig=new"), true)
        let opened = await chat.currentURL(for: try XCTUnwrap(chat.messages.first?.content.attachments?.first))
        XCTAssertEqual(opened?.query?.contains("sig=new"), true)
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.url.path == "/api/assets/urls" }.count, 1, "fresh URLs are reused")
        await chat.stop()
    }

    @MainActor
    func testRefreshIsAttemptedOnceWhenAttachmentIsNoLongerVisible() async throws {
        let history = historyWithAttachment(exp: 1_000)
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channelID)/messages"): return (200, history)
            case ("POST", "/api/assets/urls"): return (200, Data(#"{"urls":{}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        chat.requestFreshAttachmentURLs(ids: ["Asset0000001"])
        await waitUntil("first refresh") { AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/urls" } }
        try await Task.sleep(for: .milliseconds(100))
        // A repeated load failure for the same stale URL must not loop.
        chat.requestFreshAttachmentURLs(ids: ["Asset0000001"])
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.url.path == "/api/assets/urls" }.count, 1)
        XCTAssertTrue(chat.messages.first?.content.attachments?.first?.url?.contains("sig=old") == true)
        await chat.stop()
    }

    // MARK: Processing status and live updates

    func testStatusAndAnimatedDecodeTolerantly() throws {
        func decode(_ json: String) throws -> ChatAttachment {
            try JSONDecoder().decode(ChatAttachment.self, from: Data(json.utf8))
        }
        let base = #""id":"Asset0000001","kind":"image","contentType":"image/heic","name":"IMG.heic","size":10"#
        XCTAssertEqual(try decode("{\(base)}").status, .ready, "absent status means ready (older payloads)")
        XCTAssertFalse(try decode("{\(base)}").animated)
        let processing = try decode(#"{\#(base),"status":"processing","width":4032,"height":3024,"preview":{},"previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=1&sig=p"}"#)
        XCTAssertEqual(processing.status, .processing)
        XCTAssertNil(processing.url)
        XCTAssertNotNil(processing.previewUrl)
        XCTAssertEqual(try decode(#"{\#(base),"status":"failed"}"#).status, .failed)
        XCTAssertEqual(try decode(#"{\#(base),"status":"queued"}"#).status, .processing, "unknown states without a URL wait")
        XCTAssertEqual(try decode(#"{\#(base),"status":"later","url":"https://cdn.caper.chat/original/A?exp=1&sig=o"}"#).status, .ready)
        XCTAssertEqual(try decode(#"{\#(base),"status":7}"#).status, .ready, "a malformed status never drops the file")
        let animated = try decode(#"{"id":"Asset0000002","kind":"video","contentType":"video/mp4","name":"party.mp4","size":10,"status":"ready","animated":true,"url":"https://cdn.caper.chat/original/Asset0000002?exp=1&sig=o"}"#)
        XCTAssertTrue(animated.animated)
        XCTAssertFalse(try decode(#"{\#(base),"animated":"yes"}"#).animated)

        let roundTrip = ChatAttachment(id: "A", kind: .video, contentType: "video/mp4", name: "a.mp4", size: 1, status: .processing, animated: true)
        XCTAssertEqual(try JSONDecoder().decode(ChatAttachment.self, from: JSONEncoder().encode(roundTrip)), roundTrip)
    }

    func testAttachmentsEventDecodingSkipsMalformedEntries() throws {
        let event = try JSONDecoder().decode(MessageAttachmentsEvent.self, from: Data(#"""
        {"type":"message.attachments","schemaVersion":1,"channelId":"Chan12345678","seq":"9","messageId":"Message00000001",
         "attachments":[{"id":"Asset0000001","kind":"image","contentType":"image/avif","name":"a.avif","size":5,"status":"ready",
                         "url":"https://cdn.caper.chat/original/Asset0000001?exp=1&sig=o"},{"id":7},null]}
        """#.utf8))
        XCTAssertTrue(event.isValid)
        XCTAssertEqual(event.attachments.map(\.id), ["Asset0000001"])
        XCTAssertThrowsError(try JSONDecoder().decode(MessageAttachmentsEvent.self, from: Data(#"""
        {"type":"message.attachments","schemaVersion":1,"channelId":"c","seq":"9","messageId":"m","attachments":"oops"}
        """#.utf8)))
        XCTAssertFalse(MessageAttachmentsEvent(channelId: "c", seq: "09", messageId: "m", attachments: []).isValid)
        XCTAssertFalse(MessageAttachmentsEvent(schemaVersion: 2, channelId: "c", seq: "9", messageId: "m", attachments: []).isValid)
    }

    func testAttachmentSnapshotsKeepTheNewestSequence() {
        let author = ChatAuthor(id: "u", name: "U", isGuest: false)
        let processing = ChatAttachment(id: "A", kind: .image, contentType: "image/png", name: "a.png", size: 1, status: .processing)
        var ready = processing
        ready.status = .ready
        ready.url = "https://cdn.caper.chat/original/A?exp=1&sig=o"
        func message(_ attachment: ChatAttachment, seq: String?) -> ChatMessage {
            ChatMessage(id: "Message00000001", channelId: channelID, seq: "1", author: author,
                        content: ChatContent(version: 1, type: "text", text: "", attachments: [attachment]),
                        createdAt: "now", clientMessageId: "c", attachmentsSeq: seq)
        }
        var snapshots = AttachmentSnapshots()
        XCTAssertTrue(snapshots.apply(messageID: "Message00000001", seq: "5", attachments: [ready]))
        XCTAssertFalse(snapshots.apply(messageID: "Message00000001", seq: "4", attachments: [processing]), "a replayed older event is ignored")
        XCTAssertFalse(snapshots.apply(messageID: "Message00000001", seq: "5", attachments: [processing]), "a duplicate is ignored")

        // A late send response (never updated by the worker) or an older page.
        snapshots.seed([message(processing, seq: nil)])
        XCTAssertEqual(snapshots.overlay(message(processing, seq: nil)).content.attachments?.first?.status, .ready)
        XCTAssertEqual(snapshots.overlay(message(processing, seq: "3")).attachmentsSeq, "5")
        // An equal or newer fetched snapshot wins (it may carry fresher URLs).
        var refreshed = ready
        refreshed.url = "https://cdn.caper.chat/original/A?exp=2&sig=new"
        XCTAssertEqual(snapshots.overlay(message(refreshed, seq: "5")).content.attachments?.first?.url, refreshed.url)
        snapshots.seed([message(processing, seq: "6")])
        XCTAssertEqual(snapshots.overlay(message(ready, seq: nil)).content.attachments?.first?.status, .processing)

        snapshots.reset()
        for index in 0..<AttachmentSnapshots.maximumUnseen {
            XCTAssertTrue(snapshots.apply(messageID: "unseen-\(index)", seq: "\(index + 1)", attachments: []))
        }
        XCTAssertFalse(snapshots.apply(messageID: "one-too-many", seq: "999", attachments: []))
        XCTAssertTrue(snapshots.unseenOverflowed)
    }

    private func processingHistory() -> Data {
        Data("""
        {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channelID)","name":"general"},"cursor":"1","hasMore":false,"messages":[
          {"id":"Message00000001","channelId":"\(channelID)","seq":"1","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c1",
           "content":{"version":1,"type":"text","text":"","attachments":[
             {"id":"Asset0000001","kind":"video","contentType":"video/quicktime","name":"clip.mov","size":9000,"width":1920,"height":1080,"status":"processing"}
           ]}}
        ]}
        """.utf8)
    }

    private func attachmentsEvent(seq: String, status: String, url: Bool, messageID: String = "Message00000001") -> [String: Any] {
        var attachment: [String: Any] = ["id": "Asset0000001", "kind": "video", "contentType": "video/mp4", "name": "clip.mp4", "size": 3000,
                                         "width": 1920, "height": 1080, "status": status, "preview": [String: Any](),
                                         "previewUrl": "https://cdn.caper.chat/preview/Asset0000001?exp=\(futureExp)&sig=p"]
        if url { attachment["url"] = "https://cdn.caper.chat/original/Asset0000001?exp=\(futureExp)&sig=o" }
        return ["type": "message.attachments", "schemaVersion": 1, "channelId": channelID, "seq": seq,
                "messageId": messageID, "attachments": [attachment]]
    }

    @MainActor
    func testAttachmentEventsAndProgressUpdateTheTimeline() async throws {
        let history = processingHistory()
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channelID)/messages"): return (200, history)
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        let generation = chat.eventGeneration
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.status, .processing)

        // Ephemeral progress, like typing: no sequence, applied to processing files only.
        chat.receive(["type": "attachment.progress", "channelId": channelID, "messageId": "Message00000001",
                      "attachmentId": "Asset0000001", "percent": 42], generation: generation, channelID: channelID)
        XCTAssertEqual(chat.attachmentProgress["Asset0000001"], 42)
        chat.receive(["type": "attachment.progress", "channelId": channelID, "messageId": "Message00000001",
                      "attachmentId": "Asset0000001", "percent": 180.4], generation: generation, channelID: channelID)
        XCTAssertEqual(chat.attachmentProgress["Asset0000001"], 100, "clamped")
        chat.receive(["type": "attachment.progress", "channelId": "Other1234567", "messageId": "Message00000001",
                      "attachmentId": "Asset0000001", "percent": 5], generation: generation, channelID: channelID)
        XCTAssertEqual(chat.attachmentProgress["Asset0000001"], 100, "other channels are ignored")
        XCTAssertNil(chat.error, "progress never resyncs")

        // A poster arrives first, then the result replaces the attachments.
        chat.receive(attachmentsEvent(seq: "2", status: "processing", url: false), generation: generation, channelID: channelID)
        var attachment = try XCTUnwrap(chat.messages.first?.content.attachments?.first)
        XCTAssertEqual(attachment.status, .processing)
        XCTAssertNotNil(attachment.previewUrl)
        XCTAssertEqual(chat.messages.first?.attachmentsSeq, "2")
        chat.receive(attachmentsEvent(seq: "3", status: "ready", url: true), generation: generation, channelID: channelID)
        attachment = try XCTUnwrap(chat.messages.first?.content.attachments?.first)
        XCTAssertEqual(attachment.status, .ready)
        XCTAssertEqual(attachment.contentType, "video/mp4")
        XCTAssertEqual(attachment.name, "clip.mp4")
        XCTAssertNotNil(attachment.url)
        XCTAssertEqual(chat.messages.first?.attachmentsSeq, "3")
        XCTAssertNil(chat.attachmentProgress["Asset0000001"], "finished files drop their progress")
        XCTAssertNil(chat.error)

        // A duplicate replay of an older state never reverts the result.
        chat.receive(attachmentsEvent(seq: "3", status: "processing", url: false), generation: generation, channelID: channelID)
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.status, .ready)
        chat.receive(["type": "attachment.progress", "channelId": channelID, "messageId": "Message00000001",
                      "attachmentId": "Asset0000001", "percent": 10], generation: generation, channelID: channelID)
        XCTAssertNil(chat.attachmentProgress["Asset0000001"], "late progress after ready is dropped")
        await chat.stop()
    }

    @MainActor
    func testFailedAttachmentEventAndSequenceGapResync() async throws {
        let history = processingHistory()
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channelID)/messages"): return (200, history)
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        let generation = chat.eventGeneration
        chat.receive(attachmentsEvent(seq: "2", status: "failed", url: false), generation: generation, channelID: channelID)
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.status, .failed)
        XCTAssertNil(chat.messages.first?.content.attachments?.first?.url)
        XCTAssertNil(chat.error)
        // A gap in the channel sequence asks for a refresh, like reactions.
        chat.receive(attachmentsEvent(seq: "5", status: "ready", url: true), generation: generation, channelID: channelID)
        XCTAssertEqual(chat.error, "Messages changed while reconnecting. Refreshing…")
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.status, .failed)
        await chat.stop()
    }

    // MARK: Composer decisions

    func testLocalKindsAndContentTypes() {
        XCTAssertEqual(AttachmentStaging.contentType(forFilename: "IMG_0001.HEIC"), "image/heic")
        XCTAssertEqual(AttachmentStaging.contentType(forFilename: "clip.mov"), "video/quicktime")
        XCTAssertEqual(AttachmentStaging.contentType(forFilename: "x.unknownext"), "application/octet-stream")
        XCTAssertEqual(AttachmentStaging.contentType(forFilename: "noext"), "application/octet-stream")
        XCTAssertEqual(AttachmentKind.local(contentType: "image/heic"), .image, "the device previews its own HEIC original")
        XCTAssertEqual(AttachmentKind.local(contentType: "video/quicktime"), .video)
        XCTAssertEqual(AttachmentKind.local(contentType: "audio/x-m4a"), .audio)
        XCTAssertEqual(AttachmentKind.local(contentType: "image/svg+xml"), .file)
        XCTAssertEqual(AttachmentKind.local(contentType: "application/pdf"), .file)
        XCTAssertEqual(AttachmentKind.local(contentType: "application/octet-stream"), .file)
    }

    func testDisplaySize() {
        XCTAssertTrue(AttachmentPolicy.displaySize(width: 1200, height: 600)! == (360, 180))
        XCTAssertTrue(AttachmentPolicy.displaySize(width: 600, height: 1200)! == (150, 300))
        XCTAssertNil(AttachmentPolicy.displaySize(width: nil, height: 10))
    }

    func testFormatBytesAndDraftLabels() {
        XCTAssertEqual(AttachmentPolicy.formatBytes(512), "512 B")
        XCTAssertEqual(AttachmentPolicy.formatBytes(1536), "1.5 KB")
        XCTAssertEqual(AttachmentPolicy.formatBytes(146_432), "143 KB")
        XCTAssertEqual(AttachmentPolicy.formatBytes(1_677_722), "1.6 MB")
        var draft = AttachmentDraft(id: "d", name: "shot.png", kind: .image, localURL: URL(fileURLWithPath: "/tmp/x"), sourceSize: 1_677_722)
        XCTAssertEqual(draft.statusLabel, "Compressing…")
        draft.preparing = false
        draft.progress = 0.42
        XCTAssertEqual(draft.statusLabel, "Uploading… 42%")
        draft.storedSize = 146_432
        draft.attachment = ChatAttachment(id: "A", kind: .image, contentType: "image/webp", name: "shot.webp", size: 146_432)
        #if os(iOS)
        XCTAssertEqual(draft.statusLabel, "143 KB")
        #else
        XCTAssertEqual(draft.statusLabel, "1.6 MB → 143 KB")
        #endif
        draft.storedSize = 1_677_722
        XCTAssertEqual(draft.statusLabel, "1.6 MB", "no arrow when nothing was saved")
        draft.storedSize = 2_097_152
        XCTAssertEqual(draft.statusLabel, "2.0 MB", "show the stored size even if conversion made the file larger")
        draft.storedSize = nil
        XCTAssertEqual(draft.statusLabel, "1.6 MB", "restored files can fall back to their source size")
        draft.error = "You’ve used all of your file storage."
        XCTAssertEqual(draft.statusLabel, "You’ve used all of your file storage.")
    }

    func testFileOnlyMessagesValidate() {
        XCTAssertEqual(MessageValidation.error(for: "  "), "Write a message first.")
        XCTAssertNil(MessageValidation.error(for: "", attachmentCount: 1))
        XCTAssertNotNil(MessageValidation.error(for: "", attachmentCount: 11))
    }

    func testRemoteImageDownloadBoundsDeclaredAndReceivedBytes() async throws {
        let encoded = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(encoded as CFMutableData, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, rgbaImage(width: 2, height: 2) { _, _ in [255, 0, 0, 255] }, nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let png = encoded as Data
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [AttachmentURLProtocol.self]
        let loader = AttachmentImageLoader(configuration: configuration)
        let url = URL(string: "https://caper.invalid/image.png")!
        let limit = 40 * 1024 * 1024
        AttachmentURLProtocol.handler = { _, _ in (200, png) }
        let image = try await loader.load(key: "normal", url: url, maxPixelSize: 2)
        XCTAssertEqual(image.width, 2)

        // A valid image body makes rejection depend on the transport bound,
        // not on a later ImageIO decode failure.
        for (key, headers, chunks) in [
            ("declared", ["Content-Length": String(limit + 1)], [Data]()),
            ("unknown", [String: String](), Array(repeating: Data(repeating: 0, count: 1024 * 1024), count: 40)),
            ("chunked", ["Transfer-Encoding": "chunked"], Array(repeating: Data(repeating: 0, count: 1024 * 1024), count: 40)),
            ("misleading", ["Content-Length": String(png.count)], Array(repeating: Data(repeating: 0, count: 1024 * 1024), count: 40)),
        ] {
            AttachmentURLProtocol.responseHeaders = headers
            AttachmentURLProtocol.extraChunks = chunks
            do {
                _ = try await loader.loadFrames(key: key, url: url, maxPixelSize: 2)
                XCTFail("accepted oversized \(key) image")
            } catch {
                XCTAssertEqual((error as? URLError)?.code, .dataLengthExceedsMaximum, key)
            }
            XCTAssertNil(loader.cached(key))
        }
        AttachmentURLProtocol.extraChunks = []
        AttachmentURLProtocol.responseHeaders = ["Content-Length": String(limit + 1)]
        AttachmentURLProtocol.handler = { _, _ in (403, png) }
        do {
            _ = try await loader.load(key: "forbidden", url: url, maxPixelSize: 2)
            XCTFail("accepted error response")
        } catch AttachmentLoadError.status(let status) {
            XCTAssertEqual(status, 403)
        }
        XCTAssertNil(loader.cached("forbidden"))
    }

    func testInlineGIFKeepsFramesAndTimingWithinItsMemoryBudget() async throws {
        let data = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(data as CFMutableData, UTType.gif.identifier as CFString, 2, nil))
        for (color, delay) in [([UInt8(255), 0, 0, 255], 0.08), ([UInt8(0), 0, 255, 255], 0.8)] {
            let frame = rgbaImage(width: 40, height: 20) { _, _ in color }
            CGImageDestinationAddImage(destination, frame, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: delay]] as CFDictionary)
        }
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).gif")
        try (data as Data).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let loader = AttachmentImageLoader()
        let frames = try await loader.loadFrames(key: "inline", url: url, maxPixelSize: 20, animationByteLimit: 32 * 1024 * 1024)
        XCTAssertEqual(frames.images.count, 2)
        XCTAssertEqual(frames.images.first?.width, 20)
        XCTAssertEqual(frames.images.first?.height, 10)
        XCTAssertEqual(frames.durations, [0.08, 0.8])
        let first = try XCTUnwrap(frames.images.first)
        let second = try XCTUnwrap(frames.images.dropFirst().first)
        let red = try XCTUnwrap(AttachmentPreparer.rgbaPixels(first)).straight
        let blue = try XCTUnwrap(AttachmentPreparer.rgbaPixels(second)).straight
        XCTAssertEqual(Array(red.prefix(4)), [255, 0, 0, 255])
        XCTAssertEqual(Array(blue.prefix(4)), [0, 0, 255, 255])
        let limited = try await loader.loadFrames(key: "limited", url: url, maxPixelSize: 20, animationByteLimit: 800)
        XCTAssertEqual(limited.images.count, 2, "reduce resolution, not animation")
        XCTAssertEqual(limited.durations, [0.08, 0.8])
        XCTAssertLessThanOrEqual(limited.images.reduce(0) { $0 + $1.bytesPerRow * $1.height }, 800)
        XCTAssertLessThan(try XCTUnwrap(limited.images.first).width, 20)
    }

    func testGIFScrolledBackOrOpenedDecodesAgainWithoutDownloadingAgain() async throws {
        let data = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(data as CFMutableData, UTType.gif.identifier as CFString, 2, nil))
        for color in [[UInt8(255), 0, 0, 255], [UInt8(0), 0, 255, 255]] {
            CGImageDestinationAddImage(destination, rgbaImage(width: 8, height: 8) { _, _ in color },
                                       [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 0.1]] as CFDictionary)
        }
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let gif = data as Data
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [AttachmentURLProtocol.self]
        let loader = AttachmentImageLoader(configuration: configuration)
        AttachmentURLProtocol.handler = { _, _ in (200, gif) }
        let signed = try XCTUnwrap(URL(string: "https://caper.invalid/a.gif?signature=1"))
        let resigned = try XCTUnwrap(URL(string: "https://caper.invalid/a.gif?signature=2"))
        // The inline tile, the same tile scrolled back into view, then the viewer at
        // its own size under a re-signed URL: one download between them.
        let inline = try await loader.loadFrames(key: "gif:inline-gif", url: signed, maxPixelSize: 8, file: "gif")
        let again = try await loader.loadFrames(key: "gif:inline-gif", url: signed, maxPixelSize: 8, file: "gif")
        let viewer = try await loader.loadFrames(key: "gif:original", url: resigned, maxPixelSize: 4096, file: "gif")
        XCTAssertEqual([inline.images.count, again.images.count, viewer.images.count], [2, 2, 2])
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.url.path == "/a.gif" }.count, 1)
    }

    func testInlineGIFOverThePixelBudgetStillPlaysItsLastFrameAndLoops() async throws {
        let data = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(data as CFMutableData, UTType.gif.identifier as CFString, 60, nil))
        for index in 0..<60 {
            let frame = rgbaImage(width: 720, height: 400) { _, _ in index == 59 ? [0, 0, 255, 255] : [255, 0, 0, 255] }
            let delay = index == 59 ? 0.8 : 0.1
            CGImageDestinationAddImage(destination, frame, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: delay]] as CFDictionary)
        }
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).gif")
        try (data as Data).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let frames = try await AttachmentImageLoader().loadFrames(key: "long-inline", url: url, maxPixelSize: 720, animationByteLimit: 32 * 1024 * 1024)
        XCTAssertEqual(frames.images.count, 60)
        XCTAssertEqual(frames.durations, Array(repeating: 0.1, count: 59) + [0.8])
        XCTAssertLessThanOrEqual(frames.images.reduce(0) { $0 + $1.bytesPerRow * $1.height }, 32 * 1024 * 1024)
        let first = try XCTUnwrap(frames.images.first)
        XCTAssertLessThan(first.width, 720)
        XCTAssertEqual(Double(first.width) / Double(first.height), 1.8, accuracy: 0.01)
        let last = try XCTUnwrap(frames.images.last)
        XCTAssertEqual(Array(try XCTUnwrap(AttachmentPreparer.rgbaPixels(last)).straight.prefix(4)), [0, 0, 255, 255])
        XCTAssertEqual(MediaViewerPolicy.frameIndex(at: 5.91, durations: frames.durations), 59)
        XCTAssertEqual(MediaViewerPolicy.frameIndex(at: 6.71, durations: frames.durations), 0)
    }

    // MARK: Compression decisions

    func testCompressionSettingsDecodeWithDefaults() throws {
        let decoded = try JSONDecoder().decode(AssetUsage.self, from: Data(#"{"used":5,"limit":10,"compression":{"imageQuality":80,"paletteColors":999,"previewEdge":320,"videoBitrateKbps":8000}}"#.utf8))
        XCTAssertEqual(decoded.used, 5)
        XCTAssertEqual(decoded.compression.imageQuality, 80)
        XCTAssertEqual(decoded.compression.paletteColors, 256, "out-of-range values fall back to defaults")
        XCTAssertEqual(decoded.compression.previewEdge, 320)
        XCTAssertEqual(decoded.compression.videoBitrateKbps, 8000)
        XCTAssertEqual(decoded.compression.imageMaxEdge, 4096)
        XCTAssertEqual(decoded.compression.videoMaxHeight, 1440)
        XCTAssertEqual(decoded.compression.audioBitrateKbps, 128)
        let legacy = try JSONDecoder().decode(AssetUsage.self, from: Data(#"{"used":0,"limit":10,"maxUploadBytes":5}"#.utf8))
        XCTAssertEqual(legacy.compression, AttachmentCompression())
        XCTAssertEqual(AttachmentCompression().videoBitrateKbps, 8000, "matches the API default")
        XCTAssertEqual(AttachmentCompression().videoSourceBitratePercent, 200)
        XCTAssertEqual(AttachmentCompression().videoHighFpsBoostPercent, 150)
        let tuned = try JSONDecoder().decode(AttachmentCompression.self,
                                             from: Data(#"{"videoSourceBitratePercent":0,"videoHighFpsBoostPercent":99}"#.utf8))
        XCTAssertEqual(tuned.videoSourceBitratePercent, 0, "0 removes the source cap")
        XCTAssertEqual(tuned.videoHighFpsBoostPercent, 150, "a boost below 100% falls back")
    }

    func testAVIFSettingsDecodeWithDefaults() throws {
        func compression(_ json: String) throws -> AttachmentCompression {
            try JSONDecoder().decode(AssetUsage.self, from: Data(#"{"used":0,"limit":10,"compression":\#(json)}"#.utf8)).compression
        }
        let older = try compression(#"{"imageQuality":90}"#)
        XCTAssertEqual(older.imageFormat, .webp, "an older server without imageFormat keeps WebP")
        XCTAssertEqual(older.avifQuality, 85)
        XCTAssertEqual(older.imageQuality, 90)
        XCTAssertEqual(AttachmentCompression().imageFormat, .webp)
        XCTAssertEqual(AttachmentCompression().avifQuality, 85)
        let avif = try compression(#"{"imageFormat":"avif","avifQuality":60,"futureField":true}"#)
        XCTAssertEqual(avif.imageFormat, .avif)
        XCTAssertEqual(avif.avifQuality, 60)
        XCTAssertEqual(try compression(#"{"imageFormat":"webp"}"#).imageFormat, .webp)
        XCTAssertEqual(try compression(#"{"imageFormat":"avif","avifQuality":1}"#).avifQuality, 1)
        XCTAssertEqual(try compression(#"{"imageFormat":"avif","avifQuality":100}"#).avifQuality, 100)
        XCTAssertEqual(try compression(#"{"avifQuality":0}"#).avifQuality, 85, "out of range")
        XCTAssertEqual(try compression(#"{"avifQuality":101}"#).avifQuality, 85, "out of range")
        XCTAssertEqual(try compression(#"{"avifQuality":"high"}"#).avifQuality, 85)
        XCTAssertEqual(try compression(#"{"imageFormat":"AVIF"}"#).imageFormat, .webp, "only the exact value avif enables AVIF")
        XCTAssertEqual(try compression(#"{"imageFormat":"jxl"}"#).imageFormat, .webp)
        XCTAssertEqual(try compression(#"{"imageFormat":7}"#).imageFormat, .webp)
        XCTAssertEqual(try compression(#"{"imageFormat":null,"avifQuality":null}"#), AttachmentCompression())
    }

    func testPhotosTryAVIFThenWebP() {
        var avifSettings = AttachmentCompression()
        avifSettings.imageFormat = .avif
        func candidates(_ type: String, _ source: AttachmentPolicy.StillSource, _ colors: Int? = nil,
                        _ settings: AttachmentCompression? = nil, avif: Bool = true) -> [AttachmentPolicy.StillCandidate] {
            AttachmentPolicy.stillCandidates(contentType: type, source: source, colorCount: colors, settings: settings ?? avifSettings, avifEncodable: avif)
        }
        XCTAssertEqual(candidates("image/jpeg", .photo), [.avif(quality: 85), .lossy(quality: 0.92)], "AVIF first, WebP/JPEG as the fallback")
        XCTAssertEqual(candidates("image/heic", .photo), [.avif(quality: 85), .lossy(quality: 0.92)])
        XCTAssertEqual(candidates("image/webp", .photo), [.avif(quality: 85), .lossy(quality: 0.92)])
        XCTAssertEqual(candidates("image/jpeg", .photo, 12), [.indexedPNG, .avif(quality: 85), .lossy(quality: 0.92)],
                       "a flat photo still tries the exact palette first")
        XCTAssertEqual(candidates("image/jpeg", .photo, avif: false), [.lossy(quality: 0.92)], "no AVIF encoder: WebP/JPEG")
        var webP = avifSettings
        webP.imageFormat = .webp
        XCTAssertEqual(candidates("image/jpeg", .photo, nil, webP), [.lossy(quality: 0.92)], "the server asked for WebP")
        XCTAssertEqual(candidates("image/jpeg", .photo, nil, AttachmentCompression()), [.lossy(quality: 0.92)],
                       "an older server that sends no imageFormat keeps WebP")
        var custom = avifSettings
        custom.avifQuality = 70
        custom.imageQuality = 80
        XCTAssertEqual(candidates("image/jpeg", .photo, nil, custom), [.avif(quality: 70), .lossy(quality: 0.8)])
        var lossyOff = avifSettings
        lossyOff.imageQuality = 100
        XCTAssertEqual(candidates("image/jpeg", .photo, nil, lossyOff), [], "100 disables lossy re-encoding in either format")
        XCTAssertEqual(candidates("image/heic", .photo, nil, lossyOff), [.lossy(quality: 1)], "HEIC still converts, through the WebP/JPEG path")
        XCTAssertEqual(AttachmentPolicy.stillCandidates(contentType: "image/jpeg", source: .photo, colorCount: nil, settings: avifSettings),
                       [.lossy(quality: 0.92)], "AVIF only when the caller says it can encode")
        for format in [AttachmentImageFormat.avif, .webp] {
            for colors in [nil, 2, 300] as [Int?] {
                var settings = AttachmentCompression()
                settings.imageFormat = format
                XCTAssertFalse(candidates("image/png", .lossless, colors, settings).contains(.avif(quality: 85)), "screenshots never become AVIF")
                XCTAssertEqual(candidates("image/gif", .unchanged, colors, settings), [])
                XCTAssertEqual(candidates("image/avif", .unchanged, colors, settings), [], "AVIF originals upload unchanged")
            }
        }
        XCTAssertEqual(AttachmentPolicy.renamed("IMG_0001.HEIC", contentType: "image/avif"), "IMG_0001.avif")
        XCTAssertEqual(AttachmentKind(contentType: "image/avif"), .image)
    }

    func testStillSourcesKeepLosslessFilesLossless() {
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/png"), .lossless)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/bmp"), .lossless)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/tiff"), .lossless)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/jpeg"), .photo)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/heic"), .photo)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/heif"), .photo)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/webp", webP: .lossy), .photo)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/webp", webP: .lossless), .lossless)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/webp", webP: nil), .lossless, "unknown WebP is never encoded lossily")
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/webp", webP: .animated), .unchanged)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/gif"), .unchanged)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/svg+xml"), .unchanged)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/avif"), .unchanged)
        XCTAssertEqual(AttachmentPolicy.stillSource(contentType: "image/x-icon"), .unchanged)

        let settings = AttachmentCompression()
        func candidates(_ type: String, _ source: AttachmentPolicy.StillSource, _ colors: Int?, _ settings: AttachmentCompression = AttachmentCompression())
            -> [AttachmentPolicy.StillCandidate] {
            AttachmentPolicy.stillCandidates(contentType: type, source: source, colorCount: colors, settings: settings)
        }
        // A real screenshot has thousands of colours: lossless WebP, never lossy.
        XCTAssertEqual(candidates("image/png", .lossless, nil), [.losslessWebP])
        XCTAssertEqual(candidates("image/png", .lossless, 12), [.indexedPNG, .losslessWebP])
        XCTAssertEqual(candidates("image/png", .lossless, 256), [.indexedPNG, .losslessWebP])
        XCTAssertEqual(candidates("image/jpeg", .photo, nil), [.lossy(quality: 0.92)])
        XCTAssertEqual(candidates("image/jpeg", .photo, 12), [.indexedPNG, .lossy(quality: 0.92)])
        XCTAssertEqual(candidates("image/gif", .unchanged, 2), [])
        var lossyOff = settings
        lossyOff.imageQuality = 100
        XCTAssertEqual(candidates("image/jpeg", .photo, nil, lossyOff), [], "100 disables lossy re-encoding")
        XCTAssertEqual(candidates("image/heic", .photo, nil, lossyOff), [.lossy(quality: 1)], "HEIC always converts")
        var paletteOff = settings
        paletteOff.paletteColors = 0
        XCTAssertEqual(candidates("image/png", .lossless, 2, paletteOff), [.losslessWebP], "0 disables the palette path")
        XCTAssertEqual(candidates("image/jpeg", .photo, 2, paletteOff), [.lossy(quality: 0.92)])
        var smallPalette = settings
        smallPalette.paletteColors = 16
        XCTAssertEqual(candidates("image/png", .lossless, 17, smallPalette), [.losslessWebP])

        for quality in [1, 50, 92, 100] {
            for colors in [nil, 2, 300] as [Int?] {
                var custom = settings
                custom.imageQuality = quality
                let lossy = candidates("image/png", .lossless, colors, custom).contains { candidate in
                    if case .lossy = candidate { return true }
                    return false
                }
                XCTAssertFalse(lossy, "quality \(quality), colours \(String(describing: colors))")
            }
        }
    }

    private func riffWebP(_ chunks: [[UInt8]]) -> Data {
        var bytes: [UInt8] = Array("RIFF".utf8)
        bytes += [0, 0, 0, 0] as [UInt8]
        bytes += Array("WEBP".utf8)
        for chunk in chunks { bytes += chunk }
        return Data(bytes)
    }

    private func webPChunk(_ tag: String, _ payload: [UInt8]) -> [UInt8] {
        var bytes: [UInt8] = Array(tag.utf8)
        bytes += [UInt8(payload.count), 0, 0, 0]
        bytes += payload
        if payload.count % 2 == 1 { bytes.append(0) }
        return bytes
    }

    func testWebPBitstreamSniffing() {
        XCTAssertEqual(AttachmentPolicy.webPFormat(riffWebP([webPChunk("VP8 ", [1, 2, 3, 4])])), .lossy)
        XCTAssertEqual(AttachmentPolicy.webPFormat(riffWebP([webPChunk("VP8L", [1, 2, 3, 4])])), .lossless)
        let alpha = webPChunk("VP8X", [0x10, 0, 0, 0, 9, 0, 0, 9, 0, 0])
        XCTAssertEqual(AttachmentPolicy.webPFormat(riffWebP([alpha, webPChunk("ALPH", [1, 2, 3]), webPChunk("VP8 ", [1, 2])])), .lossy,
                       "odd chunks are padded")
        XCTAssertEqual(AttachmentPolicy.webPFormat(riffWebP([webPChunk("VP8X", [0x02, 0, 0, 0, 9, 0, 0, 9, 0, 0])])), .animated)
        let icc = webPChunk("VP8X", [0x20, 0, 0, 0, 9, 0, 0, 9, 0, 0])
        XCTAssertEqual(AttachmentPolicy.webPFormat(riffWebP([icc, webPChunk("ICCP", [1, 2, 3]), webPChunk("VP8L", [1])])), .lossless)
        XCTAssertNil(AttachmentPolicy.webPFormat(Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0])))
        XCTAssertNil(AttachmentPolicy.webPFormat(riffWebP([])))
    }

    func testWebPICCWrapperLayout() throws {
        let simple = riffWebP([webPChunk("VP8L", [9, 8, 7, 6, 5])])
        let profile = Data([1, 2, 3])
        let wrapped = [UInt8](try XCTUnwrap(AttachmentPolicy.webPAddingICCProfile(simple, profile: profile, width: 300, height: 2, hasAlpha: true)))
        XCTAssertEqual(Array(wrapped[0..<4]), Array("RIFF".utf8))
        let riffSize = Int(wrapped[4]) | Int(wrapped[5]) << 8 | Int(wrapped[6]) << 16 | Int(wrapped[7]) << 24
        XCTAssertEqual(riffSize, wrapped.count - 8)
        XCTAssertEqual(Array(wrapped[12..<16]), Array("VP8X".utf8))
        XCTAssertEqual(wrapped[20], 0x30, "ICC and alpha flags")
        XCTAssertEqual(Array(wrapped[24..<27]), [43, 1, 0], "canvas width - 1 = 299")
        XCTAssertEqual(Array(wrapped[27..<30]), [1, 0, 0], "canvas height - 1 = 1")
        XCTAssertEqual(Array(wrapped[30..<34]), Array("ICCP".utf8))
        XCTAssertEqual(Array(wrapped[38..<42]), [1, 2, 3, 0], "odd profile padded")
        XCTAssertEqual(Array(wrapped[42...]), Array([UInt8](simple)[12...]), "the bitstream chunk is unchanged")
        XCTAssertEqual(AttachmentPolicy.webPFormat(Data(wrapped)), .lossless)
        XCTAssertNil(AttachmentPolicy.webPAddingICCProfile(Data(wrapped), profile: profile, width: 300, height: 2, hasAlpha: true),
                     "only simple-format input")
    }

    func testKeepReencodedThresholds() {
        XCTAssertTrue(AttachmentPolicy.keepReencoded(originalType: "image/jpeg", originalSize: 1000, encodedSize: 900, lossless: false))
        XCTAssertFalse(AttachmentPolicy.keepReencoded(originalType: "image/jpeg", originalSize: 1000, encodedSize: 901, lossless: false))
        XCTAssertTrue(AttachmentPolicy.keepReencoded(originalType: "image/png", originalSize: 1000, encodedSize: 999, lossless: true))
        XCTAssertFalse(AttachmentPolicy.keepReencoded(originalType: "image/png", originalSize: 1000, encodedSize: 1000, lossless: true))
        XCTAssertTrue(AttachmentPolicy.keepReencoded(originalType: "image/heic", originalSize: 1000, encodedSize: 5000, lossless: false))
        XCTAssertTrue(AttachmentPolicy.keepReencoded(originalType: "image/bmp", originalSize: 1000, encodedSize: 5000, lossless: true))
        XCTAssertFalse(AttachmentPolicy.keepReencoded(originalType: "image/heic", originalSize: 1000, encodedSize: 0, lossless: false))
        XCTAssertEqual(AttachmentPolicy.renamed("IMG_0001.HEIC", contentType: "image/jpeg"), "IMG_0001.jpg")
        XCTAssertEqual(AttachmentPolicy.renamed("Screen Shot.tiff", contentType: "image/png"), "Screen Shot.png")
        XCTAssertEqual(AttachmentPolicy.renamed("shot.png", contentType: "image/webp"), "shot.webp")
        XCTAssertEqual(AttachmentPolicy.renamed("clip.mov", contentType: "video/mp4"), "clip.mp4")
        XCTAssertEqual(AttachmentPolicy.renamed("noext", contentType: "image/webp"), "noext.webp")
        XCTAssertEqual(AttachmentPolicy.renamed("notes.txt", contentType: "text/plain"), "notes.txt")
    }

    func testPreviewSizing() {
        let settings = AttachmentCompression()
        XCTAssertTrue(AttachmentPolicy.needsPreview(kind: .image, width: 641, height: 10, byteSize: 100, settings: settings))
        XCTAssertFalse(AttachmentPolicy.needsPreview(kind: .image, width: 640, height: 480, byteSize: 524_288, settings: settings))
        XCTAssertTrue(AttachmentPolicy.needsPreview(kind: .image, width: 100, height: 100, byteSize: 524_289, settings: settings))
        XCTAssertTrue(AttachmentPolicy.needsPreview(kind: .video, width: 100, height: 100, byteSize: 1, settings: settings), "videos get a poster")
        XCTAssertFalse(AttachmentPolicy.needsPreview(kind: .audio, width: nil, height: nil, byteSize: 9_999_999, settings: settings))
        XCTAssertFalse(AttachmentPolicy.needsPreview(kind: .file, width: 4000, height: 4000, byteSize: 9_999_999, settings: settings))
        var off = settings
        off.previewEdge = 0
        XCTAssertFalse(AttachmentPolicy.needsPreview(kind: .image, width: 4000, height: 4000, byteSize: 1, settings: off))
        XCTAssertTrue(AttachmentPolicy.fitWithin(width: 4000, height: 3000, edge: 640) == (640, 480))
        XCTAssertTrue(AttachmentPolicy.fitWithin(width: 300, height: 9000, edge: 640) == (21, 640))
        XCTAssertTrue(AttachmentPolicy.fitWithin(width: 200, height: 100, edge: 640) == (200, 100), "never enlarged")
    }

    func testVideoOutputKeepsShortEdgeWithinLimit() {
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 3840, height: 2160, maxHeight: 1080) == (1920, 1080))
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 1920, height: 1080, maxHeight: 720) == (1280, 720))
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 1080, height: 1920, maxHeight: 1080) == (1080, 1920),
                      "the limit bounds the short edge, so portrait 1080p keeps its size")
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 2160, height: 3840, maxHeight: 1080) == (1080, 1920))
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 1440, height: 1920, maxHeight: 1080) == (1080, 1440),
                      "iPhone 1440×1920 clips shrink to 1080 wide")
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 640, height: 360, maxHeight: 1080) == (640, 360), "never enlarged")
        XCTAssertTrue(AttachmentPolicy.videoOutputSize(width: 641, height: 361, maxHeight: 1080) == (640, 360), "even dimensions")
    }

    func testOutputBitrateNeverExceedsTheSource() {
        let settings = AttachmentCompression()
        func output(_ source: Double?, h264: Bool = false, _ settings: AttachmentCompression = AttachmentCompression()) -> Int {
            AttachmentPolicy.outputKbps(targetKbps: 8000, sourceKbps: source, sourceIsH264: h264, settings: settings)
        }
        XCTAssertEqual(output(nil), 8000)
        XCTAssertEqual(output(10_683), 8000)
        XCTAssertEqual(output(2500), 5000, "HEVC gets twice its bitrate in H.264")
        XCTAssertEqual(output(2500, h264: true), 2500, "more bits cannot improve H.264")
        XCTAssertEqual(output(600), 1500, "floor")
        var uncapped = settings
        uncapped.videoSourceBitratePercent = 0
        XCTAssertEqual(output(2500, uncapped), 8000, "0 removes the cap")
    }

    func testVideoIsTranscodedOnlyWhenNeeded() {
        let settings = AttachmentCompression()
        func facts(_ width: Int, _ height: Int, h264: Bool = true, hdr: Bool = false, kbps: Double? = 4000, playable: Bool = true) -> AttachmentPolicy.VideoFacts {
            AttachmentPolicy.VideoFacts(width: width, height: height, isH264: h264, isHDR: hdr, bitrateKbps: kbps, playableContainer: playable)
        }
        func plan(_ facts: AttachmentPolicy.VideoFacts, _ settings: AttachmentCompression = AttachmentCompression()) -> AttachmentPolicy.VideoPlan {
            AttachmentPolicy.videoPlan(facts, settings: settings)
        }
        func transcode(_ width: Int, _ height: Int, _ kbps: Int, required: Bool) -> AttachmentPolicy.VideoPlan {
            .transcode(width: width, height: height, bitrateKbps: kbps, required: required)
        }
        XCTAssertEqual(plan(facts(1920, 1080)), .keep, "efficient 1080p H.264 is never re-compressed")
        XCTAssertEqual(plan(facts(1920, 1080, kbps: 10_000)), .keep, "up to 1.25 × the 8000 kbps target")
        XCTAssertEqual(plan(facts(1920, 1080, kbps: 10_100)), transcode(1920, 1080, 8000, required: false), "bitrate only: size-only transcode")
        XCTAssertEqual(plan(facts(3840, 2160, kbps: 20_000)), transcode(2560, 1440, 14_222, required: false), "short edge above 1440")
        XCTAssertEqual(plan(facts(2160, 3840, kbps: 20_000)), transcode(1440, 2560, 14_222, required: false), "portrait 4K")
        XCTAssertEqual(plan(facts(2880, 1800, kbps: 30_000)), transcode(2304, 1440, 12_800, required: false),
                       "a Retina screen recording keeps a 1440 short edge")
        XCTAssertEqual(plan(facts(1080, 1920, h264: false, kbps: 8000)), transcode(1080, 1920, 8000, required: true), "HEVC portrait 1080p keeps its size")
        XCTAssertEqual(plan(facts(1440, 1920, h264: false, kbps: 10_683)), transcode(1440, 1920, 10_667, required: true),
                       "iPhone 1440×1920 HEVC keeps its size at the scaled target")
        XCTAssertEqual(plan(facts(1920, 1080, h264: false, kbps: 3000)), transcode(1920, 1080, 6000, required: true),
                       "a lean HEVC clip gets up to twice its own bitrate in H.264")
        var fast = facts(1920, 1080, h264: false, kbps: 20_000)
        fast.fps = 60
        XCTAssertEqual(plan(fast), transcode(1920, 1080, 12_000, required: true), "60 fps gets 150% of the target")
        XCTAssertEqual(plan(facts(1920, 1080, h264: false, hdr: true, kbps: 10_000)), transcode(1920, 1080, 8000, required: true), "iPhone HDR (HEVC HLG)")
        XCTAssertEqual(plan(facts(1920, 1080, hdr: true)), transcode(1920, 1080, 4000, required: true), "HDR H.264 is tone mapped too")
        XCTAssertEqual(plan(facts(640, 360, kbps: 1875)), .keep, "small videos get the 1500 kbps floor")
        XCTAssertEqual(plan(facts(640, 360, kbps: 1900)), transcode(640, 360, 1500, required: false))
        XCTAssertEqual(plan(facts(1920, 1080, kbps: nil)), .keep, "unknown bitrate is not a reason")
        XCTAssertEqual(plan(facts(1920, 1080, playable: false)), .remux, "H.264 in an unplayable container is only rewrapped")
        XCTAssertEqual(plan(facts(1920, 1080, h264: false, playable: false)), transcode(1920, 1080, 8000, required: true))
        var off = settings
        off.videoMaxHeight = 0
        XCTAssertEqual(plan(facts(3840, 2160, h264: false, hdr: true), off), .keep, "0 uploads videos unchanged")
        var tiny = settings
        tiny.videoMaxHeight = 200
        XCTAssertEqual(plan(facts(1920, 1080, h264: false), tiny), transcode(356, 200, 1500, required: true), "any limit is honoured")

        XCTAssertEqual(AttachmentPolicy.videoTargetKbps(width: 1920, height: 1080, settings: settings), 8000)
        XCTAssertEqual(AttachmentPolicy.videoTargetKbps(width: 1280, height: 720, settings: settings), 8000 * 921_600 / 2_073_600, accuracy: 0.001)
        XCTAssertEqual(AttachmentPolicy.videoTargetKbps(width: 1920, height: 1080, settings: settings, fps: 24), 8000)
        XCTAssertEqual(AttachmentPolicy.videoTargetKbps(width: 1920, height: 1080, settings: settings, fps: 60), 12_000)
        XCTAssertEqual(AttachmentPolicy.videoTargetKbps(width: 320, height: 240, settings: settings), 1500)
    }

    func testTranscodedVideoMustBeSmallerSDRH264WithAudio() {
        func keep(required: Bool = false, size: Int = 800, h264: Bool = true, hdr: Bool = false, sourceAudio: Bool = true, outputAudio: Bool = true) -> Bool {
            AttachmentPolicy.keepTranscoded(required: required, originalSize: 1000, outputSize: size, outputIsH264: h264, outputIsHDR: hdr,
                                            sourceHasAudio: sourceAudio, outputHasAudio: outputAudio)
        }
        XCTAssertTrue(keep(size: 900))
        XCTAssertFalse(keep(size: 901), "a size-only transcode must save 10%")
        XCTAssertTrue(keep(required: true, size: 5000), "codec and HDR transcodes are kept at any size")
        XCTAssertFalse(keep(required: true, hdr: true), "never a washed-out or still-HDR file")
        XCTAssertFalse(keep(required: true, h264: false))
        XCTAssertFalse(keep(required: true, outputAudio: false), "audio is never dropped")
        XCTAssertTrue(keep(sourceAudio: false, outputAudio: false))
        XCTAssertFalse(keep(size: 0))
    }

    func testHDRTransferFunctionsAreDetected() throws {
        func format(_ transfer: CFString?) throws -> CMFormatDescription {
            var extensions: [CFString: Any] = [:]
            if let transfer { extensions[kCMFormatDescriptionExtension_TransferFunction] = transfer }
            var description: CMFormatDescription?
            let status = CMVideoFormatDescriptionCreate(allocator: kCFAllocatorDefault, codecType: kCMVideoCodecType_HEVC, width: 1920, height: 1080,
                                                        extensions: extensions as CFDictionary, formatDescriptionOut: &description)
            XCTAssertEqual(status, 0)
            return try XCTUnwrap(description)
        }
        XCTAssertTrue(AttachmentPreparer.isHDRFormat(try format(kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG)))
        XCTAssertTrue(AttachmentPreparer.isHDRFormat(try format(kCMFormatDescriptionTransferFunction_SMPTE_ST_2084_PQ)))
        XCTAssertFalse(AttachmentPreparer.isHDRFormat(try format(kCMFormatDescriptionTransferFunction_ITU_R_709_2)))
        XCTAssertFalse(AttachmentPreparer.isHDRFormat(try format(nil)))
    }

    // MARK: Image pipeline

    private func rgbaImage(width: Int, height: Int, space: CGColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!,
                           pixel: (Int, Int) -> [UInt8]) -> CGImage {
        var bytes: [UInt8] = []
        for y in 0..<height { for x in 0..<width { bytes += pixel(x, y) } }
        // Premultiply for CoreGraphics.
        for offset in stride(from: 0, to: bytes.count, by: 4) {
            let alpha = Int(bytes[offset + 3])
            for channel in 0..<3 { bytes[offset + channel] = UInt8((Int(bytes[offset + channel]) * alpha + 127) / 255) }
        }
        let provider = CGDataProvider(data: Data(bytes) as CFData)!
        return CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: space,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
    }

    /// Thousands of colours, like a real screenshot with anti-aliased text.
    private func manyColours(width: Int, height: Int, space: CGColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!) -> CGImage {
        rgbaImage(width: width, height: height, space: space) { x, y in [UInt8(x % 256), UInt8(y % 256), UInt8((x * 7 + y * 13) % 256), 255] }
    }

    /// Deterministic noise, like a photo.
    private func noise(width: Int, height: Int) -> CGImage {
        var state: UInt32 = 12_345
        func next() -> UInt8 {
            state = state &* 1_103_515_245 &+ 12_345
            return UInt8(truncatingIfNeeded: state >> 16)
        }
        return rgbaImage(width: width, height: height) { _, _ in [next(), next(), next(), 255] }
    }

    private func encoded(_ image: CGImage, type: UTType, quality: Double = 1, properties: [CFString: Any] = [:]) throws -> Data {
        let output = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(output as CFMutableData, type.identifier as CFString, 1, nil))
        var options = properties
        options[kCGImageDestinationLossyCompressionQuality] = quality
        CGImageDestinationAddImage(destination, image, options as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        return output as Data
    }

    private func properties(_ data: Data) throws -> [CFString: Any] {
        let source = try XCTUnwrap(CGImageSourceCreateWithData(data as CFData, nil))
        return try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
    }

    private func decodedPixels(_ data: Data) throws -> (width: Int, height: Int, rgba: [UInt8]) {
        let source = try XCTUnwrap(CGImageSourceCreateWithData(data as CFData, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image))
        return (image.width, image.height, pixels.straight)
    }

    @MainActor
    func testConfirmedAttachmentsPaintPreviousPreviewBeforeLoading() async throws {
        let id = UUID().uuidString
        let local = FileManager.default.temporaryDirectory.appendingPathComponent("\(id).png")
        defer { try? FileManager.default.removeItem(at: local) }
        let red = rgbaImage(width: 240, height: 180) { _, _ in [255, 0, 0, 255] }
        try encoded(red, type: .png).write(to: local)
        _ = try await AttachmentImageLoader.shared.load(key: "local:\(id)", url: local, maxPixelSize: 1200)
        try FileManager.default.removeItem(at: local)

        func pixel(_ attachment: ChatAttachment) throws -> [UInt8] {
            // A fresh view, before its asynchronous task can load the final URL.
            let renderer = ImageRenderer(content: MessageAttachmentsView(attachments: [attachment], chat: nil)
                .frame(width: 240, height: 180, alignment: .topLeading))
            // Render the same view into a CPU bitmap: ImageRenderer.cgImage
            // starts Metal, which aborts on hosted Intel Macs without a GPU.
            let context = try XCTUnwrap(CGContext(data: nil, width: 240, height: 180,
                bitsPerComponent: 8, bytesPerRow: 240 * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            renderer.render { _, draw in draw(context) }
            let image = try XCTUnwrap(context.makeImage())
            let rgba = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image)).straight
            let offset = (20 * image.width + 20) * 4
            return Array(rgba[offset..<offset + 4])
        }

        var attachment = ChatAttachment(id: id, kind: .image, contentType: "image/png", name: "photo.png", size: 1,
                                        width: 240, height: 180, status: .processing)
        XCTAssertEqual(try pixel(attachment), [255, 0, 0, 255], "processing without a URL keeps the sender's pixels")
        attachment.status = .ready
        attachment.url = "https://cdn.invalid/original/\(id)"
        attachment.previewUrl = "https://cdn.invalid/preview/\(id)"
        XCTAssertEqual(try pixel(attachment), [255, 0, 0, 255], "confirmation must not start with an empty image")
        attachment.kind = .video
        XCTAssertEqual(try pixel(attachment), [255, 0, 0, 255], "video posters use the same transition")
        attachment.animated = true
        XCTAssertEqual(try pixel(attachment), [255, 0, 0, 255], "converted animations keep their poster")

        let blue = rgbaImage(width: 240, height: 180) { _, _ in [0, 0, 255, 255] }
        try encoded(blue, type: .png).write(to: local)
        _ = try await AttachmentImageLoader.shared.load(key: "\(id):preview", url: local, maxPixelSize: 1200)
        attachment.kind = .image
        attachment.animated = false
        XCTAssertEqual(try pixel(attachment), [0, 0, 255, 255], "the final server preview wins over the local fallback")
        attachment.unavailable = true
        XCTAssertNotEqual(try pixel(attachment), [0, 0, 255, 255], "removed files never show cached pixels")
        attachment.unavailable = false
        attachment.status = .failed
        XCTAssertNotEqual(try pixel(attachment), [0, 0, 255, 255], "failed processing still shows its failure card")
    }

    /// Opaque pixels exactly equal; alpha equal everywhere.
    private func assertSamePixels(_ lhs: [UInt8], _ rhs: [UInt8], file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(lhs.count, rhs.count, file: file, line: line)
        guard lhs.count == rhs.count else { return }
        var mismatches = 0
        for offset in stride(from: 0, to: lhs.count, by: 4) {
            if lhs[offset + 3] != rhs[offset + 3] { mismatches += 1; continue }
            if lhs[offset + 3] == 255, lhs[offset..<offset + 3] != rhs[offset..<offset + 3] { mismatches += 1 }
        }
        XCTAssertEqual(mismatches, 0, "pixels differ", file: file, line: line)
    }

    func testIndexedPNGRoundTripsExactPixelsThroughImageIO() throws {
        let colors: [[UInt8]] = [[255, 0, 0, 255], [0, 128, 255, 255], [0, 0, 0, 0], [20, 200, 40, 255]]
        let width = 7, height = 5
        var rgba: [UInt8] = []
        for y in 0..<height { for x in 0..<width { rgba += colors[(x * 3 + y) % colors.count] } }
        let palette = try XCTUnwrap(IndexedPNG.palette(width: width, height: height, rgba: rgba))
        XCTAssertEqual(palette.colors.count, 4)
        XCTAssertEqual(palette.colors.first, 0x0000_0000, "translucent colours come first for a short tRNS chunk")
        let png = try XCTUnwrap(IndexedPNG.encode(palette))
        XCTAssertEqual(Array(png.prefix(8)), [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
        XCTAssertEqual(png[24], 2, "four colours pack at two bits per pixel")
        XCTAssertEqual(png[25], 3, "colour type 3 (indexed)")
        XCTAssertNotNil(png.range(of: Data("tRNS".utf8)))

        let decoded = try decodedPixels(png)
        XCTAssertEqual(decoded.width, width)
        XCTAssertEqual(decoded.height, height)
        assertSamePixels(decoded.rgba, rgba)
    }

    func testIndexedPNGEightBitAndTranslucentPalette() throws {
        let width = 30, height = 8 // 240 distinct colours
        var rgba: [UInt8] = []
        for y in 0..<height { for x in 0..<width { rgba += [UInt8(x * 6), UInt8(y * 20), 77, x == 0 ? 128 : 255] } }
        let palette = try XCTUnwrap(IndexedPNG.palette(width: width, height: height, rgba: rgba))
        XCTAssertEqual(IndexedPNG.bitDepth(colorCount: palette.colors.count), 8)
        let decoded = try decodedPixels(try XCTUnwrap(IndexedPNG.encode(palette)))
        for pixel in 0..<(width * height) {
            for channel in 0..<4 {
                let expected = Int(rgba[pixel * 4 + channel]), actual = Int(decoded.rgba[pixel * 4 + channel])
                // Half-transparent colours pass through premultiplied drawing; allow rounding.
                XCTAssertLessThanOrEqual(abs(expected - actual), rgba[pixel * 4 + 3] == 255 ? 0 : 2, "pixel \(pixel) channel \(channel)")
            }
        }
        var many: [UInt8] = []
        for value in 0..<257 { many += [UInt8(value % 256), UInt8(value / 256), 0, 255] }
        XCTAssertNil(IndexedPNG.palette(width: 257, height: 1, rgba: many), "more than 256 colours")
        XCTAssertNil(IndexedPNG.palette(width: 2, height: 1, rgba: [0, 0, 0, 255, 1, 1, 1, 255], maxColors: 1))
    }

    func testIndexedPNGEmbedsAWideGamutProfile() throws {
        let p3 = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let profile = try XCTUnwrap(p3.copyICCData().map { $0 as Data })
        let rgba: [UInt8] = [123, 47, 81, 255, 21, 179, 96, 255, 208, 93, 42, 255]
        let palette = try XCTUnwrap(IndexedPNG.palette(width: 3, height: 1, rgba: rgba))
        let png = try XCTUnwrap(IndexedPNG.encode(palette, iccProfile: profile))
        XCTAssertEqual(Array(png[37..<41]), Array("iCCP".utf8), "the colour chunk follows IHDR")
        let source = try XCTUnwrap(CGImageSourceCreateWithData(png as CFData, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        let space = try XCTUnwrap(image.colorSpace)
        XCTAssertEqual(space.model, .indexed)
        // An indexed space maps its palette through the base RGB space; the
        // wrapper itself has no ICC profile to copy.
        let base = try XCTUnwrap(space.baseColorSpace)
        XCTAssertEqual(base.model, .rgb)
        XCTAssertEqual(try XCTUnwrap(base.copyICCData().map { $0 as Data }), profile, "ImageIO reads the original Display P3 profile")
        XCTAssertEqual(try XCTUnwrap(AttachmentPreparer.draw(image, in: p3)), rgba, "the profile preserves the palette's colour values")

        let srgbPNG = try XCTUnwrap(IndexedPNG.encode(palette))
        let srgbSource = try XCTUnwrap(CGImageSourceCreateWithData(srgbPNG as CFData, nil))
        let srgbImage = try XCTUnwrap(CGImageSourceCreateImageAtIndex(srgbSource, 0, nil))
        XCTAssertNotEqual(try XCTUnwrap(AttachmentPreparer.draw(srgbImage, in: p3)), rgba, "an sRGB replacement must not pass the P3 round-trip")
    }

    func testChecksumsMatchKnownVectors() {
        XCTAssertEqual(IndexedPNG.adler32(Array("Wikipedia".utf8)), 0x11E6_0398)
        XCTAssertEqual(IndexedPNG.crc32(Array("IEND".utf8)), 0xAE42_6082)
        let large = [UInt8](repeating: 0xFF, count: 100_000)
        var a: UInt32 = 1, b: UInt32 = 0
        for byte in large { a = (a + UInt32(byte)) % 65521; b = (b + a) % 65521 }
        XCTAssertEqual(IndexedPNG.adler32(large), b << 16 | a)
    }

    func testLosslessWebPRoundTripsExactPixelsThroughImageIO() throws {
        let image = rgbaImage(width: 300, height: 200) { x, y in
            [UInt8(x % 256), UInt8(y % 256), UInt8((x * 7 + y * 13) % 256), x % 5 == 0 ? 0 : (x % 3 == 0 ? 128 : 255)]
        }
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image))
        XCTAssertNil(pixels.iccProfile, "sRGB needs no profile")
        let webP = try XCTUnwrap(AttachmentPreparer.encodeLosslessWebP(pixels))
        XCTAssertEqual(AttachmentPolicy.webPFormat(webP), .lossless)
        XCTAssertTrue(AttachmentPreparer.reproduces(webP, pixels))
        let decoded = try decodedPixels(webP)
        XCTAssertEqual(decoded.width, 300)
        XCTAssertEqual(decoded.height, 200)
        assertSamePixels(decoded.rgba, pixels.straight)
    }

    func testLosslessWebPKeepsAWideGamutProfile() throws {
        let p3 = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let image = manyColours(width: 120, height: 80, space: p3)
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image))
        XCTAssertNotNil(pixels.iccProfile, "drawn in its own Display P3 space, not converted to sRGB")
        let webP = try XCTUnwrap(AttachmentPreparer.encodeLosslessWebP(pixels))
        XCTAssertEqual(Array([UInt8](webP)[12..<16]), Array("VP8X".utf8))
        XCTAssertEqual(AttachmentPolicy.webPFormat(webP), .lossless)
        XCTAssertTrue(AttachmentPreparer.reproduces(webP, pixels), "decodes to the same Display P3 values")
    }

    func testScreenshotWithManyColoursBecomesLosslessWebPNeverLossy() async throws {
        let png = try encoded(manyColours(width: 800, height: 300), type: .png)
        let original = try AttachmentStaging.stage(data: png, filename: "shot.png")
        defer { AttachmentStaging.remove(original.url) }
        for quality in [92, 100] {
            var settings = AttachmentCompression()
            settings.imageQuality = quality
            let prepared = await AttachmentPreparer.prepare(original, settings: settings)
            defer { AttachmentStaging.remove(prepared.fileURL) }
            XCTAssertEqual(prepared.contentType, "image/webp", "quality \(quality)")
            XCTAssertEqual(prepared.name, "shot.webp")
            XCTAssertLessThan(prepared.byteSize, png.count)
            let data = try Data(contentsOf: prepared.fileURL)
            XCTAssertEqual(data.count, prepared.byteSize)
            XCTAssertEqual(AttachmentPolicy.webPFormat(data), .lossless)
            assertSamePixels(try decodedPixels(data).rgba, try decodedPixels(png).rgba)
            XCTAssertEqual(prepared.width, 800)
            XCTAssertEqual(prepared.height, 300)
            XCTAssertNotNil(prepared.preview, "800 px exceeds the 640 px preview edge")
        }
    }

    func testFlatPNGBecomesAnExactSmallerLosslessFile() async throws {
        let png = try encoded(rgbaImage(width: 900, height: 500) { x, _ in x < 450 ? [12, 13, 15, 255] : [182, 77, 50, 255] }, type: .png)
        let original = try AttachmentStaging.stage(data: png, filename: "ui.png")
        defer { AttachmentStaging.remove(original.url) }
        let prepared = await AttachmentPreparer.prepare(original, settings: AttachmentCompression())
        defer { AttachmentStaging.remove(prepared.fileURL) }
        XCTAssertTrue(["image/png", "image/webp"].contains(prepared.contentType), prepared.contentType)
        XCTAssertLessThan(prepared.byteSize, png.count)
        assertSamePixels(try decodedPixels(try Data(contentsOf: prepared.fileURL)).rgba, try decodedPixels(png).rgba)
    }

    func testPrepareImageConvertsFlatJPEGToIndexedPNGWithPreview() async throws {
        let jpeg = try encoded(rgbaImage(width: 900, height: 500) { _, _ in [99, 122, 67, 255] }, type: .jpeg)
        let original = try AttachmentStaging.stage(data: jpeg, filename: "screen.jpg")
        defer { AttachmentStaging.remove(original.url) }
        XCTAssertEqual(original.contentType, "image/jpeg")
        let prepared = await AttachmentPreparer.prepare(original, settings: AttachmentCompression())
        defer { AttachmentStaging.remove(prepared.fileURL) }
        XCTAssertEqual(prepared.contentType, "image/png")
        XCTAssertEqual(prepared.name, "screen.png")
        XCTAssertEqual(prepared.kind, .image)
        XCTAssertEqual(prepared.width, 900)
        XCTAssertEqual(prepared.height, 500)
        XCTAssertEqual(prepared.sourceSize, jpeg.count)
        XCTAssertLessThan(prepared.byteSize, jpeg.count)
        XCTAssertEqual((try prepared.fileURL.resourceValues(forKeys: [.fileSizeKey])).fileSize, prepared.byteSize)
        let preview = try XCTUnwrap(prepared.preview, "900 px exceeds the 640 px preview edge")
        XCTAssertTrue(["image/webp", "image/jpeg"].contains(preview.contentType))
        XCTAssertLessThanOrEqual(preview.data.count, 512 * 1024)
        let previewPixels = try decodedPixels(preview.data)
        XCTAssertEqual(max(previewPixels.width, previewPixels.height), 640)

        var capped = AttachmentCompression()
        capped.imageMaxEdge = 300
        let scaled = await AttachmentPreparer.prepare(original, settings: capped)
        defer { AttachmentStaging.remove(scaled.fileURL) }
        XCTAssertEqual(scaled.width, 300)
        XCTAssertTrue((166...167).contains(scaled.height ?? 0), "\(String(describing: scaled.height))")
    }

    func testPhotoIsReencodedScaledRotatedAndLosesGPS() async throws {
        let gps: [CFString: Any] = [kCGImagePropertyGPSLatitude: 37.3349, kCGImagePropertyGPSLatitudeRef: "N",
                                    kCGImagePropertyGPSLongitude: 122.009, kCGImagePropertyGPSLongitudeRef: "W"]
        let jpeg = try encoded(noise(width: 600, height: 400), type: .jpeg, quality: 1,
                               properties: [kCGImagePropertyOrientation: 6, kCGImagePropertyGPSDictionary: gps])
        XCTAssertNotNil(try properties(jpeg)[kCGImagePropertyGPSDictionary], "fixture carries a location")
        let original = try AttachmentStaging.stage(data: jpeg, filename: "IMG_0001.JPG")
        defer { AttachmentStaging.remove(original.url) }
        var avifSettings = AttachmentCompression()
        avifSettings.imageFormat = .avif
        let prepared = await AttachmentPreparer.prepare(original, settings: avifSettings)
        defer { AttachmentStaging.remove(prepared.fileURL) }
        XCTAssertEqual(prepared.contentType, "image/avif", "the server asked for AVIF")
        XCTAssertEqual(prepared.name, "IMG_0001.avif")
        XCTAssertNotEqual(prepared.fileURL, original.url)
        XCTAssertLessThanOrEqual(Double(prepared.byteSize), Double(jpeg.count) * 0.9)
        XCTAssertEqual(prepared.width, 400, "orientation 6 is applied")
        XCTAssertEqual(prepared.height, 600)
        let output = try properties(try Data(contentsOf: prepared.fileURL))
        XCTAssertNil(output[kCGImagePropertyGPSDictionary])
        XCTAssertEqual((output[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1, 1)

        var capped = avifSettings
        capped.imageMaxEdge = 300
        let scaled = await AttachmentPreparer.prepare(original, settings: capped)
        defer { AttachmentStaging.remove(scaled.fileURL) }
        XCTAssertEqual(scaled.height, 300, "longest edge scaled to imageMaxEdge")
        XCTAssertEqual(scaled.width, 200)
        XCTAssertEqual(scaled.contentType, "image/avif")
        let scaledPixels = try decodedPixels(try Data(contentsOf: scaled.fileURL))
        XCTAssertEqual(scaledPixels.width, 200, "ImageIO decodes the AVIF at its stored size")
        XCTAssertEqual(scaledPixels.height, 300)

        // Older servers send no imageFormat: WebP (or JPEG) as before.
        let legacy = await AttachmentPreparer.prepare(original, settings: AttachmentCompression())
        defer { AttachmentStaging.remove(legacy.fileURL) }
        XCTAssertTrue(["image/webp", "image/jpeg"].contains(legacy.contentType), legacy.contentType)
        XCTAssertEqual(legacy.width, 400)
        XCTAssertEqual(legacy.height, 600)
    }

    func testAVIFEncoderIsBundled() {
        XCTAssertTrue(AttachmentPreparer.avifEncodable, "libavif is built with the aom encoder")
        // The pinned joswayski/libavif-apple release, encoder only (no aom decoder).
        XCTAssertEqual(AttachmentPreparer.avifLibraryVersions, "libavif 1.4.2 aom [enc]:v3.15.1")
        XCTAssertEqual(AttachmentPreparer.avifSpeed, 6, "all-intra good-quality mode, as avifenc -s 6")
        XCTAssertEqual(AttachmentPreparer.avifColorTune, "ssim", "keeps avifenc 1.0's quality scale instead of tune=iq")
    }

    func testAVIFEncodesALargePhoto() throws {
        // A 3 MP opaque noisy gradient through the optimised build at the real settings.
        let width = 2048, height = 1536
        var bytes = [UInt8](repeating: 255, count: width * height * 4)
        for y in 0..<height {
            for x in 0..<width {
                let offset = (y * width + x) * 4
                bytes[offset] = UInt8(truncatingIfNeeded: x / 8 + (x &* 7 &+ y &* 13) % 5)
                bytes[offset + 1] = UInt8(truncatingIfNeeded: y / 6)
                bytes[offset + 2] = UInt8(truncatingIfNeeded: (x + y) / 14)
            }
        }
        let provider = try XCTUnwrap(CGDataProvider(data: Data(bytes) as CFData))
        let image = try XCTUnwrap(CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                                          space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
                                          bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue),
                                          provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent))
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image))
        let avif = try XCTUnwrap(AttachmentPreparer.encodeAVIF(pixels, quality: 85))
        let props = try properties(avif)
        XCTAssertEqual((props[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue, width)
        XCTAssertEqual((props[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue, height)
        XCTAssertLessThan(avif.count, pixels.straight.count / 8)
    }

    func testAVIFRoundTripsThroughImageIO() throws {
        // A smooth photo-like gradient.
        let image = rgbaImage(width: 96, height: 64) { x, y in [UInt8(x * 2), UInt8(y * 3), UInt8((x + y) % 256), 255] }
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(image))
        XCTAssertNil(pixels.iccProfile)
        let avif = try XCTUnwrap(AttachmentPreparer.encodeAVIF(pixels, quality: 85))
        let bytes = [UInt8](avif)
        XCTAssertEqual(Array(bytes[4..<12]), Array("ftypavif".utf8), "ISO BMFF with the avif major brand the API sniffs for")
        XCTAssertNotNil(avif.range(of: Data("colrnclx".utf8)), "sRGB is signalled as CICP")
        XCTAssertNil(avif.range(of: Data("Exif".utf8)))
        let source = try XCTUnwrap(CGImageSourceCreateWithData(avif as CFData, nil))
        XCTAssertEqual(CGImageSourceGetType(source) as String?, "public.avif")
        let props = try properties(avif)
        XCTAssertEqual((props[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue, 96)
        XCTAssertEqual((props[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue, 64)
        XCTAssertNil(props[kCGImagePropertyGPSDictionary])
        XCTAssertEqual((props[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1, 1)
        let decoded = try decodedPixels(avif)
        XCTAssertEqual(decoded.width, 96)
        XCTAssertEqual(decoded.height, 64)
        var error = 0
        for offset in stride(from: 0, to: decoded.rgba.count, by: 4) {
            XCTAssertEqual(decoded.rgba[offset + 3], 255, "opaque photos have no alpha plane")
            for channel in 0..<3 { error += abs(Int(decoded.rgba[offset + channel]) - Int(pixels.straight[offset + channel])) }
        }
        XCTAssertLessThan(Double(error) / Double(96 * 64 * 3), 4, "quality 85 stays close to the source")
        let lower = try XCTUnwrap(AttachmentPreparer.encodeAVIF(AttachmentPreparer.rgbaPixels(noise(width: 64, height: 64)), quality: 40))
        let higher = try XCTUnwrap(AttachmentPreparer.encodeAVIF(AttachmentPreparer.rgbaPixels(noise(width: 64, height: 64)), quality: 90))
        XCTAssertLessThan(lower.count, higher.count, "quality is passed to libavif")
    }

    func testAVIFKeepsAWideGamutProfile() throws {
        let p3 = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(manyColours(width: 64, height: 48, space: p3)))
        let profile = try XCTUnwrap(pixels.iccProfile, "drawn in its own Display P3 space")
        let avif = try XCTUnwrap(AttachmentPreparer.encodeAVIF(pixels, quality: 85))
        XCTAssertNotNil(avif.range(of: Data("colrprof".utf8)), "the ICC profile is embedded like the WebP path's")
        XCTAssertNotNil(avif.range(of: profile))
        let decoded = try XCTUnwrap(CGImageSourceCreateImageAtIndex(try XCTUnwrap(CGImageSourceCreateWithData(avif as CFData, nil)), 0, nil))
        let decodedProfile = decoded.colorSpace?.copyICCData().map { $0 as Data }
        let decodedName = decoded.colorSpace?.name.map { $0 as String }
        XCTAssertTrue(decodedProfile == profile || decodedName == (CGColorSpace.displayP3 as String), "ImageIO decodes it as Display P3")
    }

    func testAVIFFailuresFallBack() throws {
        XCTAssertNil(AttachmentPreparer.encodeAVIF(nil, quality: 85))
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(noise(width: 16, height: 16)))
        XCTAssertNil(AttachmentPreparer.encodeAVIF(pixels, quality: 0))
        XCTAssertNil(AttachmentPreparer.encodeAVIF(pixels, quality: 101))
        let pq = try XCTUnwrap(CGColorSpace(name: CGColorSpace.itur_2100_PQ))
        let hdr = AttachmentPreparer.RGBAPixels(width: 16, height: 16, straight: pixels.straight, space: pq, iccProfile: nil)
        XCTAssertNil(AttachmentPreparer.encodeAVIF(hdr, quality: 85), "HDR photos take the WebP/JPEG path")
        let short = AttachmentPreparer.RGBAPixels(width: 16, height: 17, straight: pixels.straight, space: pixels.space, iccProfile: nil)
        XCTAssertNil(AttachmentPreparer.encodeAVIF(short, quality: 85))
    }

    func testNonMediaFilesUploadUnchanged() async throws {
        let original = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        defer { AttachmentStaging.remove(original.url) }
        let prepared = await AttachmentPreparer.prepare(original, settings: AttachmentCompression())
        XCTAssertEqual(prepared.fileURL, original.url)
        XCTAssertEqual(prepared.contentType, "text/plain")
        XCTAssertEqual(prepared.kind, .file)
        XCTAssertEqual(prepared.byteSize, 5)
        XCTAssertNil(prepared.preview)
    }

    // MARK: Metadata on unchanged originals

    func testSharedMetadataFixtures() async throws {
        struct Fixture: Decodable {
            let file: String
            let contentType: String
            let expected: String
        }
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<6 { root.deleteLastPathComponent() }
        let directory = root.appendingPathComponent("shared/media/metadata")
        let fixtures = try JSONDecoder().decode([Fixture].self, from: Data(contentsOf: directory.appendingPathComponent("cases.json")))
        XCTAssertFalse(fixtures.isEmpty, "The shared metadata corpus must not be empty")
        for fixture in fixtures {
            let source = directory.appendingPathComponent("inputs").appendingPathComponent(fixture.file)
            let context = "\(fixture.file) (\(fixture.contentType))"
            let originalHash = try metadataHash(source)
            do {
                let output = try await AttachmentMetadata.cleanCopy(of: source, contentType: fixture.contentType)
                defer { AttachmentStaging.remove(output.url) }
                XCTAssertEqual(try metadataHash(output.url), fixture.expected, context)
                XCTAssertEqual(output.size, try output.url.resourceValues(forKeys: [.fileSizeKey]).fileSize, context)
            } catch {
                // The public Apple boundary deliberately presents unsupported
                // and malformed media as the same non-technical refusal.
                XCTAssertTrue(["refused:unsupported", "refused:malformed"].contains(fixture.expected), "\(context): \(error)")
                XCTAssertEqual((error as? APIError)?.code, "media_metadata", context)
                XCTAssertEqual((error as? APIError)?.message, AttachmentMetadata.refusalMessage, context)
            }
            XCTAssertEqual(try metadataHash(source), originalHash, "Cleaner changed source: \(context)")
        }
    }

    private func metadataHash(_ url: URL) throws -> String {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        var hash = SHA256()
        while let bytes = try file.read(upToCount: 1024 * 1024), !bytes.isEmpty { hash.update(data: bytes) }
        return hash.finalize().map { String(format: "%02x", $0) }.joined()
    }

    private func cleaned(_ data: Data, contentType: String) async throws -> Data {
        let file = try await AttachmentMetadata.cleanCopy(of: data, contentType: contentType)
        defer { AttachmentStaging.remove(file.url) }
        let output = try Data(contentsOf: file.url)
        XCTAssertEqual(output.count, file.size)
        return output
    }

    func testKeptJPEGLosesLocationButKeepsOrientationAndScanData() async throws {
        let gps: [CFString: Any] = [kCGImagePropertyGPSLatitude: 51.5, kCGImagePropertyGPSLatitudeRef: "N",
                                    kCGImagePropertyGPSLongitude: 0.12, kCGImagePropertyGPSLongitudeRef: "W"]
        let jpeg = try encoded(noise(width: 64, height: 48), type: .jpeg, quality: 0.5,
                               properties: [kCGImagePropertyOrientation: 6, kCGImagePropertyGPSDictionary: gps])
        XCTAssertNotNil(try properties(jpeg)[kCGImagePropertyGPSDictionary])
        let stripped = try await cleaned(jpeg, contentType: "image/jpeg")
        let output = try properties(stripped)
        XCTAssertNil(output[kCGImagePropertyGPSDictionary], "location removed")
        XCTAssertEqual((output[kCGImagePropertyOrientation] as? NSNumber)?.intValue, 6, "orientation kept in a minimal Exif segment")
        // Baseline JPEG has one SOS; entropy-coded data never contains FF DA.
        let scan = Data([0xFF, 0xDA])
        let originalScan = try XCTUnwrap(jpeg.range(of: scan, options: .backwards)).lowerBound
        let strippedScan = try XCTUnwrap(stripped.range(of: scan, options: .backwards)).lowerBound
        XCTAssertLessThan(stripped.count, jpeg.count)
        XCTAssertEqual(jpeg[originalScan...], stripped[strippedScan...], "entropy-coded data is byte-identical")
        XCTAssertEqual(try decodedPixels(stripped).rgba, try decodedPixels(jpeg).rgba)

        let uprightJPEG = try encoded(noise(width: 64, height: 48), type: .jpeg, quality: 0.5,
                                     properties: [kCGImagePropertyOrientation: 1, kCGImagePropertyGPSDictionary: gps])
        let upright = try await cleaned(uprightJPEG, contentType: "image/jpeg")
        XCTAssertNil(try properties(upright)[kCGImagePropertyGPSDictionary])
        XCTAssertEqual((try properties(upright)[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1, 1)
        let again = try await cleaned(stripped, contentType: "image/jpeg")
        XCTAssertEqual(again, stripped, "cleaning is idempotent")
    }

    func testJPEGKeptAtFullQualityUploadsAStrippedCopy() async throws {
        let gps: [CFString: Any] = [kCGImagePropertyGPSLatitude: 1.0, kCGImagePropertyGPSLatitudeRef: "N"]
        let jpeg = try encoded(noise(width: 64, height: 48), type: .jpeg, quality: 0.5, properties: [kCGImagePropertyGPSDictionary: gps])
        let original = try AttachmentStaging.stage(data: jpeg, filename: "photo.jpg")
        defer { AttachmentStaging.remove(original.url) }
        var settings = AttachmentCompression()
        settings.imageQuality = 100
        let prepared = await AttachmentPreparer.prepare(original, settings: settings)
        defer { AttachmentStaging.remove(prepared.fileURL) }
        XCTAssertEqual(prepared.contentType, "image/jpeg")
        XCTAssertEqual(prepared.name, "photo.jpg")
        AttachmentURLProtocol.handler = { request, _ in
            if request.httpMethod == "PUT" { return (200, Data()) }
            if request.url?.path == "/api/assets" {
                return (201, Data(#"{"id":"Asset0000001","upload":{"method":"PUT","url":"https://r2.invalid/photo","headers":{}}}"#.utf8))
            }
            return (200, Data(#"{"id":"Asset0000001","kind":"image","contentType":"image/jpeg","name":"photo.jpg","size":1}"#.utf8))
        }
        _ = try await AttachmentUploader.upload(prepared, channelID: channelID, api: client()) { _ in }
        let data = try XCTUnwrap(AttachmentURLProtocol.requests.first { $0.method == "PUT" }?.body)
        let input = try XCTUnwrap(json(AttachmentURLProtocol.requests.first?.body))
        XCTAssertEqual(input["byteSize"] as? Int, data.count)
        XCTAssertLessThan(data.count, jpeg.count)
        XCTAssertNil(try properties(data)[kCGImagePropertyGPSDictionary])
        XCTAssertEqual(try Data(contentsOf: original.url), jpeg, "the picked original stays unchanged")
    }

    private func pngChunk(_ type: String, _ payload: [UInt8]) -> [UInt8] {
        let length = UInt32(payload.count)
        var chunk: [UInt8] = [UInt8(length >> 24 & 0xFF), UInt8(length >> 16 & 0xFF), UInt8(length >> 8 & 0xFF), UInt8(length & 0xFF)]
        var body = Array(type.utf8)
        body += payload
        chunk += body
        let crc = IndexedPNG.crc32(body)
        chunk += [UInt8(crc >> 24 & 0xFF), UInt8(crc >> 16 & 0xFF), UInt8(crc >> 8 & 0xFF), UInt8(crc & 0xFF)]
        return chunk
    }

    func testKeptPNGLosesTextAndExifChunks() async throws {
        let palette = try XCTUnwrap(IndexedPNG.palette(width: 2, height: 1, rgba: [255, 0, 0, 255, 0, 0, 255, 255]))
        let png = [UInt8](try XCTUnwrap(IndexedPNG.encode(palette)))
        let idat = try XCTUnwrap(Data(png).range(of: Data("IDAT".utf8))).lowerBound - 4
        var tagged = Array(png[..<idat])
        tagged += pngChunk("tEXt", Array("Location\u{0}Home".utf8))
        tagged += pngChunk("eXIf", [0x4D, 0x4D, 0x00, 0x2A])
        tagged += pngChunk("iTXt", Array("Comment\u{0}\u{0}\u{0}\u{0}\u{0}hi".utf8))
        tagged += pngChunk("zTXt", [0x41, 0x00, 0x00, 0x78, 0x9C])
        tagged += png[idat...]
        let stripped = try await cleaned(Data(tagged), contentType: "image/png")
        XCTAssertEqual(stripped, Data(png), "every other chunk is copied byte for byte")
        let again = try await cleaned(stripped, contentType: "image/png")
        XCTAssertEqual(again, stripped, "nothing left to remove")
    }

    private func concat(_ parts: [UInt8]...) -> [UInt8] { parts.flatMap { $0 } }

    private func mp4RawBox(_ type: [UInt8], _ payload: [UInt8], sizeField: Int? = nil) -> [UInt8] {
        let size = sizeField ?? (8 + payload.count)
        var box: [UInt8] = [UInt8(size >> 24 & 0xFF), UInt8(size >> 16 & 0xFF), UInt8(size >> 8 & 0xFF), UInt8(size & 0xFF)]
        box += type
        box += payload
        return box
    }

    private func mp4Box(_ type: String, _ payload: [UInt8], sizeField: Int? = nil) -> [UInt8] {
        mp4RawBox(Array(type.utf8), payload, sizeField: sizeField)
    }

    /// `size == 1` with a 64-bit length.
    private func mp4LargeBox(_ type: String, _ payload: [UInt8]) -> [UInt8] {
        let size = UInt64(16 + payload.count)
        var box: [UInt8] = [0, 0, 0, 1]
        box += Array(type.utf8)
        for shift in stride(from: 56, through: 0, by: -8) { box.append(UInt8(size >> UInt64(shift) & 0xFF)) }
        box += payload
        return box
    }

    func testQuickTimeLocationBoxesAreRenamedWithoutMovingSamples() async throws {
        let location = mp4RawBox([0xA9, 0x78, 0x79, 0x7A], Array("+37.3349-122.0090/".utf8)) // ©xyz
        let keys = mp4Box("meta", Array("com.apple.quicktime.location.ISO6709 +51.5-000.1/".utf8))
        let trackHeader = mp4Box("tkhd", concat([UInt8](repeating: 0, count: 12), [0, 0, 0, 1], [UInt8](repeating: 0, count: 68)))
        let trackUserData = mp4Box("udta", mp4Box("name", Array("cam".utf8)))
        let media = mp4Box("mdia", mp4Box("hdlr", concat([UInt8](repeating: 0, count: 8), Array("vide".utf8), [UInt8](repeating: 0, count: 12))))
        let track = mp4Box("trak", concat(trackHeader, trackUserData, media))
        let movieHeader = mp4Box("mvhd", [UInt8](repeating: 0, count: 20))
        let moov = mp4Box("moov", concat(movieHeader, mp4Box("udta", location), keys, track))
        let samples: [UInt8] = (0..<200).map { UInt8(truncatingIfNeeded: $0 &* 37) }
        // moov at the end, after a 64-bit mdat.
        let file = concat(mp4Box("ftyp", Array("qt  0000".utf8)), mp4LargeBox("mdat", samples), moov)
        let original = try AttachmentStaging.stage(data: Data(file), filename: "IMG_0002.MOV")
        defer { AttachmentStaging.remove(original.url) }

        let cleanedFile = try await AttachmentMetadata.cleanCopy(of: original.url, contentType: "video/quicktime")
        defer { AttachmentStaging.remove(cleanedFile.url) }
        let stripped = [UInt8](try Data(contentsOf: cleanedFile.url))
        XCTAssertEqual(stripped.count, file.count, "no box changes size")
        XCTAssertEqual([UInt8](try Data(contentsOf: original.url)), file, "the staged original is untouched")
        let text = String(decoding: stripped, as: UTF8.self)
        XCTAssertFalse(text.contains("+37.3349-122.0090"), "location bytes are zeroed, not just hidden")
        XCTAssertFalse(text.contains("ISO6709"), "QuickTime location keys are zeroed")
        let mdatStart = 16
        XCTAssertEqual(Array(stripped[mdatStart..<mdatStart + 16 + samples.count]), Array(file[mdatStart..<mdatStart + 16 + samples.count]),
                       "sample data is byte-identical")

        let expectedTrack = mp4Box("trak", concat(trackHeader, mp4Box("free", [UInt8](repeating: 0, count: trackUserData.count - 8)), media))
        let expectedMovie = mp4Box("moov", concat(movieHeader, mp4Box("free", [UInt8](repeating: 0, count: location.count)),
                                                 mp4Box("free", [UInt8](repeating: 0, count: keys.count - 8)), expectedTrack))
        XCTAssertEqual(stripped, concat(mp4Box("ftyp", Array("qt  0000".utf8)), mp4LargeBox("mdat", samples), expectedMovie))
        let again = try await cleaned(Data(stripped), contentType: "video/quicktime")
        XCTAssertEqual(again, Data(stripped), "nothing left to remove")
    }

    func testQuickTimeStripperHandlesSizeZeroAndRejectsMalformedFiles() async throws {
        let moov = mp4Box("moov", mp4Box("udta", mp4RawBox([0xA9, 0x78, 0x79, 0x7A], [1, 2, 3])))
        let tail = mp4Box("mdat", [9, 9, 9, 9], sizeField: 0) // Runs to the end of the file.
        let file = concat(mp4Box("ftyp", Array("isom".utf8)), moov, tail)
        let stripped = try await cleaned(Data(file), contentType: "video/mp4")
        XCTAssertEqual(stripped.suffix(tail.count), Data(tail))
        XCTAssertEqual(stripped.count, file.count)

        var broken = file
        broken[15] = 0xFF // moov now claims more bytes than the file has.
        for data in [Data(broken), Data("plain text, not a movie".utf8)] {
            do {
                _ = try await cleaned(data, contentType: "video/quicktime")
                XCTFail("unsafe media must fail before uploading")
            } catch {
                XCTAssertEqual((error as? APIError)?.code, "media_metadata")
            }
        }
    }

    // MARK: Upload sequence

    private func header(_ request: AttachmentURLProtocol.Recorded, _ name: String) -> String? {
        request.headers.first { $0.key.lowercased() == name }?.value
    }

    func testMetadataRefusalOnOriginalOrPreviewNeverReservesAnUpload() async throws {
        let invalid = try AttachmentStaging.stage(data: Data("not a media file".utf8), filename: "broken.mp3")
        let document = try AttachmentStaging.stage(data: Data("notes".utf8), filename: "notes.txt")
        defer { AttachmentStaging.remove(invalid.url); AttachmentStaging.remove(document.url) }
        var withInvalidPreview = PreparedAttachment(original: document)
        withInvalidPreview.preview = AttachmentPreviewImage(data: Data("not a preview".utf8), contentType: "image/png")
        for file in [PreparedAttachment(original: invalid), withInvalidPreview] {
            do {
                _ = try await AttachmentUploader.upload(file, channelID: channelID, api: client()) { _ in }
                XCTFail("uncleanable media must never upload")
            } catch {
                XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(error), AttachmentMetadata.refusalMessage)
            }
        }
        XCTAssertTrue(AttachmentURLProtocol.requests.isEmpty, "refusal happens before even reserving storage")
        XCTAssertTrue(FileManager.default.fileExists(atPath: invalid.url.path), "the draft remains available to remove or retry")
    }

    @MainActor
    func testChannelAndProfileDraftsKeepTheMetadataRefusalMessage() async throws {
        AttachmentURLProtocol.handler = composerHandler()
        let api = client()
        let chat = ChatModel(api: api)
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        chat.addAttachments([try AttachmentStaging.stage(data: Data("broken".utf8), filename: "broken.mp3")])
        await waitUntil("metadata refusal") { chat.attachmentDrafts.first?.error != nil }
        XCTAssertEqual(chat.attachmentDrafts.first?.statusLabel, AttachmentMetadata.refusalMessage)
        let id = try XCTUnwrap(chat.attachmentDrafts.first?.id)
        chat.retryAttachmentDraft(id: id)
        await waitUntil("metadata refusal after retry") { chat.attachmentDrafts.first?.error != nil }
        XCTAssertEqual(chat.attachmentDrafts.first?.error, AttachmentMetadata.refusalMessage)
        chat.removeAttachmentDraft(id: id)
        await chat.stop()

        let draft = ProfileMessageDraft()
        draft.add([try AttachmentStaging.stage(data: Data("broken".utf8), filename: "broken.mp3")])
        defer { draft.clear() }
        do {
            _ = try await draft.upload(channelID: channelID, api: api)
            XCTFail("uncleanable profile attachment must not upload")
        } catch {
            XCTAssertEqual((error as? APIError)?.code, "media_metadata")
        }
        XCTAssertEqual(draft.files.first?.uploadError, AttachmentMetadata.refusalMessage)
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.method == "POST" && $0.url.path == "/api/assets" })
    }

    func testUploadReservesPutsPreviewThenFileWithExactHeadersWithoutCredentialsThenCompletes() async throws {
        let pixels = try XCTUnwrap(AttachmentPreparer.rgbaPixels(noise(width: 16, height: 12)))
        let webP = try XCTUnwrap(AttachmentPreparer.encodeLosslessWebP(pixels))
        let original = try AttachmentStaging.stage(data: webP, filename: "shot.webp")
        defer { AttachmentStaging.remove(original.url) }
        var prepared = PreparedAttachment(original: original)
        prepared.sourceSize = 9000
        prepared.width = 800
        prepared.height = 600
        let gps: [CFString: Any] = [kCGImagePropertyGPSLatitude: 51.5, kCGImagePropertyGPSLatitudeRef: "N"]
        let preview = try encoded(noise(width: 8, height: 6), type: .jpeg, quality: 0.5,
                                  properties: [kCGImagePropertyGPSDictionary: gps])
        prepared.preview = AttachmentPreviewImage(data: preview, contentType: "image/jpeg")
        let completes = FractionLog()
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.absoluteString ?? "") {
            case ("POST", "https://caper.invalid/api/assets"):
                return (201, Data(#"{"id":"Asset0000001","kind":"image","upload":{"method":"PUT","url":"https://r2.invalid/original/Asset0000001?X-Amz-Signature=o","headers":{"content-type":"image/webp","content-disposition":"attachment; filename=\"shot.webp\""}},"previewUpload":{"method":"PUT","url":"https://r2.invalid/preview/Asset0000001?X-Amz-Signature=p","headers":{"content-type":"image/jpeg"}},"storage":{"used":2148,"limit":10000}}"#.utf8))
            case ("PUT", _): return (200, Data())
            case ("POST", "https://caper.invalid/api/assets/Asset0000001/complete"):
                completes.append(1)
                // Storage has not reported the object yet on the first attempt.
                if completes.values.count < 2 { return (409, Data(#"{"error":"upload not finished"}"#.utf8)) }
                return (200, Data(#"{"id":"Asset0000001","kind":"image","contentType":"image/webp","name":"shot.webp","size":2048,"width":800,"height":600,"preview":{}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let fractions = FractionLog()
        let attachment = try await AttachmentUploader.upload(prepared, channelID: channelID, api: client(),
                                                             completeRetryDelays: [.zero]) { fractions.append($0) }
        XCTAssertEqual(attachment.id, "Asset0000001")
        XCTAssertTrue(attachment.hasPreview)
        XCTAssertEqual(attachment.status, .ready, "today's API omits status")

        let requests = AttachmentURLProtocol.requests
        XCTAssertEqual(requests.map { "\($0.method) \($0.url.host ?? "")\($0.url.path)" }, [
            "POST caper.invalid/api/assets",
            "PUT r2.invalid/preview/Asset0000001",
            "PUT r2.invalid/original/Asset0000001",
            "POST caper.invalid/api/assets/Asset0000001/complete",
            "POST caper.invalid/api/assets/Asset0000001/complete",
        ])
        let body = try XCTUnwrap(json(requests[0].body))
        XCTAssertEqual(Set(body.keys), ["channelId", "filename", "contentType", "byteSize", "sourceByteSize", "width", "height", "preview", "multipart"],
                       "absent values are omitted, not null")
        XCTAssertEqual(body["channelId"] as? String, channelID)
        XCTAssertEqual(body["filename"] as? String, "shot.webp")
        XCTAssertEqual(body["contentType"] as? String, "image/webp")
        XCTAssertEqual(body["byteSize"] as? Int, webP.count)
        XCTAssertEqual(requests[2].body, webP)
        XCTAssertEqual(body["sourceByteSize"] as? Int, 9000)
        XCTAssertEqual(body["width"] as? Int, 800)
        let uploadedPreview = try XCTUnwrap(requests[1].body)
        XCTAssertLessThan(uploadedPreview.count, preview.count)
        XCTAssertNil(try properties(uploadedPreview)[kCGImagePropertyGPSDictionary])
        XCTAssertEqual((body["preview"] as? [String: Any])?["byteSize"] as? Int, uploadedPreview.count)
        XCTAssertEqual((body["preview"] as? [String: Any])?["contentType"] as? String, "image/jpeg")
        XCTAssertEqual(header(requests[0], "authorization"), "Bearer account-secret")
        XCTAssertEqual(header(requests[1], "content-type"), "image/jpeg")
        XCTAssertEqual(header(requests[2], "content-type"), "image/webp")
        XCTAssertEqual(header(requests[2], "content-disposition"), "attachment; filename=\"shot.webp\"")
        for storage in requests[1...2] {
            XCTAssertNil(header(storage, "authorization"), "storage PUTs never carry the account credential")
            XCTAssertNil(header(storage, "cookie"))
        }
        XCTAssertEqual(header(requests[3], "authorization"), "Bearer account-secret")
        XCTAssertEqual(fractions.values.last, 1)
    }

    func testDeclaredPreviewWithoutAPreviewUploadFailsBeforeStorage() async throws {
        let png = try encoded(noise(width: 2, height: 3), type: .png)
        let original = try AttachmentStaging.stage(data: png, filename: "a.png")
        defer { AttachmentStaging.remove(original.url) }
        var prepared = PreparedAttachment(original: original)
        prepared.preview = AttachmentPreviewImage(data: try encoded(noise(width: 2, height: 3), type: .jpeg), contentType: "image/jpeg")
        AttachmentURLProtocol.handler = { _, _ in
            (201, Data(#"{"id":"Asset0000004","upload":{"method":"PUT","url":"https://r2.invalid/o","headers":{"content-type":"image/png"}}}"#.utf8))
        }
        do {
            _ = try await AttachmentUploader.upload(prepared, channelID: channelID, api: client()) { _ in }
            XCTFail("expected an invalid reservation")
        } catch {
            XCTAssertEqual((error as? APIError)?.status, 502)
        }
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.method == "PUT" })
    }

    func testCompleteGivesUpAfterRepeated409() async throws {
        let original = try AttachmentStaging.stage(data: Data(repeating: 1, count: 10), filename: "a.bin")
        defer { AttachmentStaging.remove(original.url) }
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/assets"):
                return (201, Data(#"{"id":"Asset0000003","upload":{"method":"PUT","url":"https://r2.invalid/o","headers":{"content-type":"application/octet-stream"}}}"#.utf8))
            case ("PUT", _): return (200, Data())
            default: return (409, Data(#"{"error":"not uploaded"}"#.utf8))
            }
        }
        do {
            _ = try await AttachmentUploader.upload(PreparedAttachment(original: original), channelID: channelID, api: client(),
                                                    completeRetryDelays: [.zero, .zero]) { _ in }
            XCTFail("expected 409")
        } catch {
            XCTAssertEqual((error as? APIError)?.status, 409)
            XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(error), "The upload didn’t finish. Remove it and try again.")
        }
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.url.path.hasSuffix("/complete") }.count, 3, "one attempt plus two retries")
    }

    func testLargeFilesGoUpInPartsAndOnlyAFailedPartIsSignedAgain() async throws {
        let palette = try XCTUnwrap(IndexedPNG.palette(width: 2, height: 1, rgba: [255, 0, 0, 255, 0, 0, 255, 255]))
        let bytes = try XCTUnwrap(IndexedPNG.encode(palette))
        let tagged = bytes.prefix(8) + Data(pngChunk("tEXt", Array("Location\u{0}Home".utf8))) + bytes.dropFirst(8)
        let original = try AttachmentStaging.stage(data: tagged, filename: "big.png")
        defer { AttachmentStaging.remove(original.url) }
        let partBytes = (bytes.count + 2) / 3
        let lock = NSLock()
        nonisolated(unsafe) var failedOnce = false
        nonisolated(unsafe) var received: [Int: Data] = [:]
        AttachmentURLProtocol.handler = { request, body in
            let path = request.url?.path ?? ""
            switch (request.httpMethod ?? "GET", path) {
            case ("POST", "/api/assets"):
                XCTAssertEqual(json(body)?["byteSize"] as? Int, bytes.count)
                return (201, Data(#"{"id":"Asset0000005","kind":"image","multipart":{"partBytes":\#(partBytes),"partCount":3}}"#.utf8))
            case ("POST", "/api/assets/Asset0000005/parts"):
                let asked = (json(body)?["parts"] as? [Int]) ?? []
                let parts = asked.map { #"{"number":\#($0),"method":"PUT","url":"https://r2.invalid/part/\#($0)?sig=s","headers":{}}"# }
                return (200, Data(("{\"parts\":[" + parts.joined(separator: ",") + "]}").utf8))
            case ("PUT", let put) where put.hasPrefix("/part/"):
                let number = Int(put.dropFirst("/part/".count)) ?? 0
                // Part 2 first fails only once part 3 has started, so its retry must not sign part 3 again.
                if number == 2 && !lock.withLock({ failedOnce }) {
                    let deadline = Date().addingTimeInterval(5)
                    while lock.withLock({ received[3] == nil }) && Date() < deadline { usleep(5_000) }
                }
                return lock.withLock {
                    if number == 2 && !failedOnce { failedOnce = true; return (500, Data()) }
                    received[number] = body ?? Data()
                    return (200, Data())
                }
            case ("POST", "/api/assets/Asset0000005/complete"):
                return (200, Data(#"{"id":"Asset0000005","kind":"video","contentType":"video/mp4","name":"big.mp4","size":10}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let fractions = FractionLog()
        let attachment = try await AttachmentUploader.upload(PreparedAttachment(original: original), channelID: channelID, api: client(),
                                                             partRetryDelays: [.zero]) { fractions.append($0) }
        XCTAssertEqual(attachment.id, "Asset0000005")
        XCTAssertEqual(fractions.values.last, 1)
        let requests = AttachmentURLProtocol.requests
        XCTAssertEqual(json(requests[0].body)?["multipart"] as? Bool, true)
        XCTAssertEqual(requests.filter { $0.method == "PUT" }.count, 4, "three parts plus one retry")
        lock.withLock {
            XCTAssertEqual(received.keys.sorted(), [1, 2, 3])
            XCTAssertEqual((1...3).map { received[$0]!.count }, [partBytes, partBytes, bytes.count - 2 * partBytes])
            XCTAssertEqual((1...3).reduce(Data()) { $0 + received[$1]! }, bytes)
        }
        for put in requests where put.method == "PUT" {
            XCTAssertNil(header(put, "authorization"), "storage PUTs never carry the account credential")
        }
        let asked = requests.filter { $0.url.path.hasSuffix("/parts") }.flatMap { (json($0.body)?["parts"] as? [Int]) ?? [] }
        XCTAssertEqual(asked.sorted(), [1, 2, 2, 3], "only the failed part is signed again")
    }

    func testMissingPartsAreNotRetriedAtCompleteAndTooLargeMediaReadsLikeWeb() async throws {
        let original = try AttachmentStaging.stage(data: Data(repeating: 1, count: 10), filename: "a.bin")
        defer { AttachmentStaging.remove(original.url) }
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/assets"):
                return (201, Data(#"{"id":"Asset0000006","upload":{"method":"PUT","url":"https://r2.invalid/o","headers":{}}}"#.utf8))
            case ("PUT", _): return (200, Data())
            case ("POST", "/api/assets/Asset0000006/complete"):
                return (409, Data(#"{"error":"upload incomplete","code":"upload_incomplete"}"#.utf8))
            default: return (204, Data())
            }
        }
        do {
            _ = try await AttachmentUploader.upload(PreparedAttachment(original: original), channelID: channelID, api: client(),
                                                    completeRetryDelays: [.zero, .zero]) { _ in }
            XCTFail("expected upload_incomplete")
        } catch {
            XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(error), "This file didn’t upload completely. Try again.")
        }
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.url.path.hasSuffix("/complete") }.count, 1, "not retried")
        XCTAssertTrue(AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/Asset0000006/cancel" })
        XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(APIError(status: 413, message: "x", code: "media_too_large")),
                       "Photos, videos and audio can be up to 5 GB.")
    }

    func testStorageFullAndStorageRefusalErrorsAreExplained() async throws {
        let original = try AttachmentStaging.stage(data: Data(repeating: 1, count: 10), filename: "a.bin")
        defer { AttachmentStaging.remove(original.url) }
        AttachmentURLProtocol.handler = { _, _ in (413, Data(#"{"error":"storage limit reached","code":"storage_full"}"#.utf8)) }
        do {
            _ = try await AttachmentUploader.upload(PreparedAttachment(original: original), channelID: channelID, api: client()) { _ in }
            XCTFail("expected storage_full")
        } catch {
            XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(error), "You’ve used all of your file storage.")
        }
        XCTAssertEqual(AttachmentURLProtocol.requests.count, 1, "nothing is uploaded after a refused reservation")

        AttachmentURLProtocol.reset()
        AttachmentURLProtocol.handler = { request, _ in
            if request.httpMethod == "PUT" { return (403, Data()) }
            return (201, Data(#"{"id":"Asset0000002","upload":{"method":"PUT","url":"https://r2.invalid/o","headers":{"content-type":"application/octet-stream"}}}"#.utf8))
        }
        do {
            _ = try await AttachmentUploader.upload(PreparedAttachment(original: original), channelID: channelID, api: client()) { _ in }
            XCTFail("expected storage refusal")
        } catch {
            XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(error), "Couldn’t upload this file. Try again.")
        }
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.url.path.hasSuffix("/complete") })
        XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(APIError(status: 429, message: "x")), "Uploading too quickly. Try again shortly.")
        XCTAssertEqual(AttachmentPolicy.uploadErrorMessage(APIError(status: 422, message: "Cannot clean this media safely.", code: "media_metadata")), "Cannot clean this media safely.")
    }

    @MainActor
    func testVoiceMessageUploadsAsVoiceAndSendsAloneKeepingTheComposer() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        XCTAssertFalse(chat.canRecordVoice(), "the microphone waits for uploads to be available")
        await chat.checkUploadAvailability()
        chat.draft = "still typing"
        chat.addAttachments([try AttachmentStaging.stage(data: Data("notes".utf8), filename: "notes.txt")])
        await waitUntil("draft upload") { chat.attachmentDrafts.first?.attachment != nil }
        XCTAssertTrue(chat.canRecordVoice())

        // Too short: discarded without reserving anything.
        let short = try AttachmentStaging.stage(data: Data(repeating: 7, count: 512), filename: VoiceMessage.uploadFilename)
        await chat.sendVoice(VoiceRecording(fileURL: short.url, durationMs: 600, waveform: []))
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path == "/api/assets" }.count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: short.url.path))

        let recording = try AttachmentStaging.stage(data: Data(repeating: 7, count: 2048), filename: VoiceMessage.uploadFilename)
        let waveform = VoiceWaveform.build(rms: (0..<200).map { Float($0 % 10) / 10 })
        await chat.sendVoice(VoiceRecording(fileURL: recording.url, durationMs: 4200, waveform: waveform))
        XCTAssertNil(chat.error)
        XCTAssertNil(chat.pendingMessage)
        let reserve = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/assets" })
        let input = try XCTUnwrap(json(reserve.body))
        XCTAssertEqual(input["voice"] as? Bool, true)
        XCTAssertEqual(input["durationMs"] as? Int, 4200)
        XCTAssertEqual(input["waveform"] as? String, VoiceWaveform.encode(waveform))
        XCTAssertEqual(input["contentType"] as? String, "audio/mp4")
        XCTAssertEqual(input["byteSize"] as? Int, 2048, "uploaded as recorded")
        XCTAssertEqual(input["channelId"] as? String, channelID)
        let send = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/chat/channels/\(channelID)/messages" })
        let body = try XCTUnwrap(json(send.body))
        XCTAssertEqual(body["attachmentIds"] as? [String], ["Asset0000002"], "only the voice message is sent")
        XCTAssertEqual(body["text"] as? String, "")
        XCTAssertEqual(chat.draft, "still typing", "the composer's text stays")
        XCTAssertEqual(chat.attachmentDrafts.map(\.name), ["notes.txt"], "and so do its files")
        XCTAssertEqual(chat.messages.last?.content.attachments?.map(\.id), ["Asset0000002"])
        await chat.stop()
    }

    @MainActor
    func testStagedVoiceMessageGoesWithTextAndFilesAndRemovalCancelsItsUpload() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        XCTAssertTrue(chat.canStageVoice())
        chat.draft = "listen to this"
        chat.addAttachments([try AttachmentStaging.stage(data: Data("photo".utf8), filename: "notes.txt")])
        await waitUntil("file upload") { chat.attachmentDrafts.first?.attachment != nil }

        // Staged, then removed: the upload is cancelled and the recording deleted.
        let first = try AttachmentStaging.stage(data: Data(repeating: 5, count: 1024), filename: VoiceMessage.uploadFilename)
        chat.stageVoice(VoiceRecording(fileURL: first.url, durationMs: 2500, waveform: [10, 200]))
        XCTAssertEqual(chat.attachmentDrafts.filter(\.isVoice).count, 1)
        XCTAssertFalse(chat.canStageVoice(), "one voice note per message")
        await waitUntil("voice upload") { chat.attachmentDrafts.first(where: \.isVoice)?.attachment != nil }
        let removedID = try XCTUnwrap(chat.attachmentDrafts.first(where: \.isVoice)?.attachment?.id)
        chat.removeAttachmentDraft(id: try XCTUnwrap(chat.attachmentDrafts.first(where: \.isVoice)?.id))
        await waitUntil("cancel") { AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/\(removedID)/cancel" } }
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.url.path))
        XCTAssertTrue(chat.canStageVoice())

        let recording = try AttachmentStaging.stage(data: Data(repeating: 7, count: 2048), filename: VoiceMessage.uploadFilename)
        chat.stageVoice(VoiceRecording(fileURL: recording.url, durationMs: 4200, waveform: [0, 128, 255]))
        await waitUntil("voice upload") { chat.attachmentDrafts.first(where: \.isVoice)?.attachment != nil }
        let reserve = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/assets" })
        XCTAssertEqual(json(reserve.body)?["voice"] as? Bool, true, "uploaded as a voice note before Send, so transcription starts")
        XCTAssertEqual(json(reserve.body)?["durationMs"] as? Int, 4200)
        let ids = chat.attachmentDrafts.compactMap { $0.attachment?.id }
        XCTAssertEqual(ids.count, 2)
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.url.path.hasSuffix("/messages") && $0.method == "POST" },
                       "staging never sends")

        await chat.send()
        XCTAssertNil(chat.error)
        let send = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/chat/channels/\(channelID)/messages" })
        let body = try XCTUnwrap(json(send.body))
        XCTAssertEqual(body["text"] as? String, "listen to this", "one message: text, file and voice note")
        XCTAssertEqual(body["attachmentIds"] as? [String], ids)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        XCTAssertEqual(chat.draft, "")
        await chat.stop()
    }

    private func composerHandler(uniqueAssets: Bool = false) -> (URLRequest, Data?) throws -> (Int, Data) {
        let lock = NSLock()
        var assets: [String: [String: Any]] = [:]
        return { request, body in
            lock.lock()
            defer { lock.unlock() }
            let path = request.url?.path ?? ""
            let components = path.split(separator: "/").map(String.init)
            let channel = components.count > 3 ? components[3] : channelID
            switch (request.httpMethod ?? "GET", path) {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", _) where path.hasSuffix("/thread"):
                let root: [String: Any] = ["id": components[5], "channelId": channel, "seq": "1", "createdAt": "now", "clientMessageId": "root",
                    "author": ["id": "self", "name": "Me", "isGuest": false], "content": ["version": 1, "type": "text", "text": "Root"]]
                return (200, try JSONSerialization.data(withJSONObject: ["root": root, "messages": [], "cursor": "1", "hasMore": false]))
            case ("GET", _) where path.hasSuffix("/messages"):
                return (200, Data(#"{"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\#(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
            case ("GET", "/api/assets/usage"):
                return (200, Data(#"{"used":0,"limit":1000000,"compression":{"imageQuality":90,"imageMaxEdge":4096,"paletteColors":256,"previewEdge":640,"videoMaxHeight":1080,"videoBitrateKbps":6000,"audioBitrateKbps":128}}"#.utf8))
            case ("POST", "/api/assets"):
                let id = uniqueAssets ? String(format: "Asset%07d", assets.count + 1) : "Asset0000009"
                let input = json(body) ?? [:]
                assets[id] = ["id": id, "kind": "file", "contentType": input["contentType"] as? String ?? "text/plain",
                    "name": input["filename"] as? String ?? "notes.txt", "size": input["byteSize"] as? Int ?? 5]
                return (201, Data(#"{"id":"\#(id)","kind":"file","upload":{"method":"PUT","url":"https://r2.invalid/original/\#(id)","headers":{"content-type":"text/plain"}}}"#.utf8))
            case ("PUT", _): return (200, Data())
            case ("POST", _) where path.hasSuffix("/complete"):
                return (200, try JSONSerialization.data(withJSONObject: assets[components[2]] ?? [:]))
            case ("POST", _) where path.hasSuffix("/cancel"): return (204, Data())
            case ("POST", _) where path.hasSuffix("/messages"):
                let input = json(body) ?? [:]
                var response: [String: Any] = [
                    "id": "Message0000001", "channelId": channel, "seq": uniqueAssets ? "2" : "1", "createdAt": "2026-10-03T00:00:00Z",
                    "clientMessageId": input["clientMessageId"] as? String ?? "", "author": ["id": "self", "name": "Me", "isGuest": false],
                    "content": ["version": 1, "type": "text", "text": input["text"] as? String ?? "",
                                "attachments": (input["attachmentIds"] as? [String] ?? []).compactMap { assets[uniqueAssets ? $0 : "Asset0000009"] }],
                ]
                response["threadRootId"] = input["threadRootId"]
                response["broadcast"] = input["broadcast"]
                return (200, try JSONSerialization.data(withJSONObject: response))
            default: throw URLError(.badURL)
            }
        }
    }

    @MainActor
    func testEmptySendDoesNotLeaveAWarningOrCreateAMessage() async throws {
        AttachmentURLProtocol.handler = composerHandler()
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.openThread("Root00000001")
        for text in ["", " \t\n "] {
            chat.draft = text
            chat.threadDraft = text
            for inThread in [false, true] {
                await chat.send(inThread: inThread)
                XCTAssertNil(chat.error)
                XCTAssertNil(chat.pendingMessage)
                XCTAssertEqual(chat.draft, text)
                XCTAssertEqual(chat.threadDraft, text)
            }
        }
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.method == "POST" && $0.url.path.hasSuffix("/messages") })
        await chat.stop()
    }

    @MainActor
    func testSendRetriesFailedUploadsWithoutSendingSubsetOrLosingDraft() async throws {
        for outcome in ["success", "failure", "changed", "thread", "removed", "channel", "account"] {
            AttachmentURLProtocol.reset()
            let base = composerHandler(uniqueAssets: true)
            var puts = 0
            AttachmentURLProtocol.handler = { request, body in
                if request.httpMethod == "PUT" {
                    puts += 1
                    if puts == 1 || outcome == "failure" { return (503, Data()) }
                    Thread.sleep(forTimeInterval: 0.1)
                }
                return try base(request, body)
            }
            let chat = ChatModel(api: client())
            await chat.open(channelID: channelID, displayName: "Me")
            await chat.checkUploadAvailability()
            await chat.openThread("Root00000001")
            chat.threadDraft = "keep this text"
            chat.addAttachments([
                try AttachmentStaging.stage(data: Data("one".utf8), filename: "one.txt"),
                try AttachmentStaging.stage(data: Data("two".utf8), filename: "two.txt"),
            ], inThread: true)
            await waitUntil("initial uploads settle") {
                chat.threadAttachmentDrafts.count == 2 && chat.threadAttachmentDrafts.allSatisfy { $0.error != nil || $0.attachment != nil }
            }
            XCTAssertTrue(chat.canSubmit(inThread: true))
            let ids = chat.threadAttachmentDrafts.map(\.id)
            let send = Task { await chat.send(inThread: true) }
            if outcome == "success" {
                await waitUntil("retry starts") { chat.threadAttachmentDrafts.allSatisfy { $0.error == nil } }
                await chat.send(inThread: true)
            }
            if !["success", "failure"].contains(outcome) {
                await waitUntil("retry starts") { chat.threadAttachmentDrafts.allSatisfy { $0.error == nil } }
                switch outcome {
                case "changed": chat.threadDraft = "edited text"
                case "thread": await chat.openThread("Root00000002")
                case "removed": chat.removeAttachmentDraft(id: ids[0])
                case "channel": await chat.open(channelID: "Channel00002", displayName: "Me")
                default: await chat.stop(discardingDrafts: true)
                }
            }
            await send.value
            let sends = AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path.hasSuffix("/messages") }
            XCTAssertEqual(sends.count, outcome == "success" ? 1 : 0, outcome)
            if outcome == "success" {
                XCTAssertEqual((json(sends[0].body)?["attachmentIds"] as? [String])?.count, 2)
                XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty)
            } else if outcome == "failure" {
                XCTAssertEqual(chat.threadDraft, "keep this text")
                XCTAssertEqual(chat.threadAttachmentDrafts.map(\.id), ids)
                XCTAssertTrue(chat.threadAttachmentDrafts.contains { $0.error != nil })
                XCTAssertNil(chat.pendingMessage)
                XCTAssertTrue(chat.canSubmit(inThread: true))
                await chat.send(inThread: true)
                XCTAssertEqual(chat.threadDraft, "keep this text")
                XCTAssertEqual(chat.threadAttachmentDrafts.map(\.id), ids)
                XCTAssertTrue(chat.threadAttachmentDrafts.allSatisfy { $0.error != nil })
                XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.method == "POST" && $0.url.path.hasSuffix("/messages") })
            }
            await chat.stop(discardingDrafts: true)
        }
    }

    @MainActor
    func testComposerCompressesUploadsThenSendsFileOnlyMessageWithAttachmentIDs() async throws {
        AttachmentURLProtocol.handler = composerHandler()
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        XCTAssertFalse(chat.canAttach, "hidden until usage succeeds")
        XCTAssertEqual(chat.attachUnavailableReason, "Checking file uploads…")
        await chat.checkUploadAvailability()
        XCTAssertTrue(chat.canAttach)
        XCTAssertEqual(chat.attachmentCompression.imageQuality, 90, "the server's settings are applied")
        XCTAssertFalse(chat.canSubmit, "nothing to send yet")

        let file = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        chat.addAttachments([file])
        XCTAssertEqual(chat.attachmentDrafts.count, 1)
        XCTAssertEqual(chat.attachmentDrafts.first?.statusLabel, "Compressing…")
        chat.toggleAttachmentSpoiler(id: try XCTUnwrap(chat.attachmentDrafts.first?.id))
        await waitUntil("upload") { chat.attachmentDrafts.first?.attachment != nil }
        XCTAssertEqual(chat.attachmentDrafts.first?.spoiler, true, "selection survives preparation and upload")
        XCTAssertNil(chat.attachmentDrafts.first?.error)
        XCTAssertEqual(chat.attachmentDrafts.first?.storedSize, 5)
        XCTAssertEqual(chat.attachmentDrafts.first?.attachment?.status, .ready)
        XCTAssertTrue(chat.canSubmit)
        let reserve = try XCTUnwrap(AttachmentURLProtocol.requests.first { $0.method == "POST" && $0.url.path == "/api/assets" })
        XCTAssertEqual(json(reserve.body)?["sourceByteSize"] as? Int, 5)
        XCTAssertNil(json(reserve.body)?["preview"], "files have no preview")

        await chat.send()
        XCTAssertNil(chat.error)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        let send = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/chat/channels/\(channelID)/messages" })
        let body = try XCTUnwrap(json(send.body))
        XCTAssertEqual(body["attachmentIds"] as? [String], ["Asset0000009"])
        XCTAssertEqual(body["spoilerAttachmentIds"] as? [String], ["Asset0000009"])
        XCTAssertEqual(body["text"] as? String, "")
        XCTAssertEqual(chat.messages.first?.content.attachments?.first?.id, "Asset0000009")
        await chat.stop()
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path), "staged files are removed when the conversation closes")
    }

    @MainActor
    func testRemovedLibraryFileIsParkedThenRestoredWithoutUploadingAgain() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        func photo() throws -> LocalAttachmentFile {
            var file = try AttachmentStaging.stage(data: Data("photo".utf8), filename: "notes.txt")
            file.source = "photos:ABC"
            return file
        }
        chat.addAttachments([try photo()])
        await waitUntil("upload") { chat.attachmentDrafts.first?.attachment != nil }
        let id = try XCTUnwrap(chat.attachmentDrafts.first?.id)
        chat.toggleAttachmentSpoiler(id: id)
        chat.removeAttachmentDraft(id: id)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty, "a parked file is hidden")
        XCTAssertFalse(chat.canSubmit, "and never sent")
        let copy = try photo()
        chat.addAttachments([copy])
        XCTAssertEqual(chat.attachmentDrafts.map(\.id), [id], "re-adding the same item restores the parked draft")
        XCTAssertEqual(chat.attachmentDrafts.first?.attachment?.id, "Asset0000001")
        XCTAssertEqual(chat.attachmentDrafts.first?.spoiler, false)
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.url.path), "the fresh copy is deleted")
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path == "/api/assets" }.count, 1)
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.url.path.hasSuffix("/cancel") })
        chat.removeAttachmentDraft(id: id)
        await chat.stop(discardingDrafts: true)
        await waitUntil("parked file released on sign-out") {
            AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/Asset0000001/cancel" }
        }
    }

    @MainActor
    func testThreadFileOnlySendKeepsChannelAndOtherThreadDrafts() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        chat.draft = "channel draft"
        chat.addAttachments([try AttachmentStaging.stage(data: Data("channel".utf8), filename: "channel.txt")])
        await waitUntil("channel upload") { chat.attachmentDrafts.first?.attachment != nil }
        let channelFiles = chat.attachmentDrafts
        await chat.openThread("Root00000002")
        chat.threadDraft = "other thread draft"
        chat.addAttachments([try AttachmentStaging.stage(data: Data("other".utf8), filename: "other.txt")], inThread: true)
        await waitUntil("other thread upload") { chat.threadAttachmentDrafts.first?.attachment != nil }
        let otherFiles = chat.threadAttachmentDrafts

        await chat.openThread("Root00000001")
        XCTAssertFalse(chat.canSubmit(inThread: true), "another composer's files cannot enable Send reply")
        XCTAssertFalse(chat.composerHasContent(inThread: true), "another composer's files do not show Send reply")
        XCTAssertTrue(chat.composerHasContent(inThread: false), "the channel keeps its own draft and files")
        chat.threadDraft = " \n "
        XCTAssertFalse(chat.composerHasContent(inThread: true), "whitespace alone is nothing to send")
        chat.threadDraft = ""
        let file = try AttachmentStaging.stage(data: Data("reply".utf8), filename: "reply.txt")
        chat.addAttachments([file], inThread: true)
        XCTAssertFalse(chat.canSubmit(inThread: true), "preparation/upload must finish first")
        XCTAssertTrue(chat.canPressSend(inThread: true), "Send can be pressed while files upload; it waits for them")
        XCTAssertTrue(chat.composerHasContent(inThread: true), "a staged file shows Send reply")
        await waitUntil("thread upload") { chat.threadAttachmentDrafts.first?.attachment != nil }
        let assetID = try XCTUnwrap(chat.threadAttachmentDrafts.first?.attachment?.id)
        XCTAssertTrue(chat.canSubmit(inThread: true), "ready files need no text")
        chat.threadBroadcast = true
        await chat.send(inThread: true)
        XCTAssertNil(chat.error)
        XCTAssertNil(chat.pendingMessage)
        XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty)
        XCTAssertFalse(chat.composerHasContent(inThread: true), "Send reply leaves once the reply is confirmed")
        XCTAssertFalse(chat.threadBroadcast)
        let send = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path.hasSuffix("/messages") })
        let body = try XCTUnwrap(json(send.body))
        XCTAssertEqual(body["text"] as? String, "")
        XCTAssertEqual(body["attachmentIds"] as? [String], [assetID])
        XCTAssertEqual(body["threadRootId"] as? String, "Root00000001")
        XCTAssertEqual(body["broadcast"] as? Bool, true)
        XCTAssertEqual(chat.displayedThreadMessages.first?.content.attachments?.first?.name, "reply.txt")
        await chat.send(retryPending: true)
        XCTAssertEqual(chat.attachmentDrafts, channelFiles)
        XCTAssertEqual(chat.draft, "channel draft")
        await chat.openThread("Root00000002")
        XCTAssertEqual(chat.threadDraft, "other thread draft")
        XCTAssertEqual(chat.threadAttachmentDrafts, otherFiles)
        await chat.stop(discardingDrafts: true)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))
        for draft in channelFiles + otherFiles { XCTAssertFalse(FileManager.default.fileExists(atPath: draft.localURL.path)) }
    }

    #if os(macOS)
    @MainActor
    func testAppKitDropKeepsFileOrderAndOriginalThreadWithoutTypingPaths() async throws {
        _ = NSApplication.shared
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let model = AppModel(api: client())
        let chat = model.chat
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        await chat.openThread("Root00000001")
        let sources = try ["first.txt", "second.caperunknown"].enumerated().map { index, name in
            try AttachmentStaging.stage(data: Data([UInt8(index + 7), 0, 255]), filename: name)
        }
        defer { sources.forEach { AttachmentStaging.remove($0.url) } }
        let drag = AttachmentDrag()
        defer { drag.draggingPasteboard.releaseGlobally() }
        // Mixed representations must attach the real files, never type paths.
        XCTAssertTrue(drag.draggingPasteboard.writeObjects(sources.map { source in
            let item = NSPasteboardItem()
            item.setString(source.url.absoluteString, forType: .fileURL)
            item.setString(source.url.path, forType: .string)
            return item
        }))
        let destination = AppKitFileDropView(model: model, inThread: true)
        let composer = ComposerTextView()
        composer.string = "Keep my text"
        composer.attachmentDropDestination = destination
        XCTAssertEqual(composer.draggingEntered(drag), .copy)
        XCTAssertTrue(composer.prepareForDragOperation(drag))
        XCTAssertTrue(composer.performDragOperation(drag))
        composer.concludeDragOperation(drag)
        // Change before the background-copy callback can run on the main actor.
        chat.threadRootID = "Root00000002"
        await waitUntil("drop uploads to original thread") {
            AttachmentURLProtocol.requests.filter { $0.url.path.hasSuffix("/complete") }.count == 2
        }
        XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        XCTAssertEqual(composer.string, "Keep my text")
        chat.threadRootID = "Root00000001"
        let copies = chat.threadAttachmentDrafts
        XCTAssertEqual(copies.map(\.name), ["first.txt", "second.caperunknown"])
        XCTAssertNil(chat.threadAttachmentNotice)
        for (index, copy) in copies.enumerated() {
            XCTAssertNotEqual(copy.localURL, sources[index].url)
            XCTAssertEqual(try Data(contentsOf: copy.localURL), Data([UInt8(index + 7), 0, 255]))
            XCTAssertTrue(FileManager.default.fileExists(atPath: sources[index].url.path))
        }
        await chat.send(inThread: true)
        let sent = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path.hasSuffix("/messages") })
        XCTAssertEqual(json(sent.body)?["threadRootId"] as? String, "Root00000001")
        XCTAssertEqual((json(sent.body)?["attachmentIds"] as? [String])?.count, 2)
        await chat.stop(discardingDrafts: true)
        for copy in copies { XCTAssertFalse(FileManager.default.fileExists(atPath: copy.localURL.path)) }
    }

    @MainActor
    func testAppKitDropRejectsLinksCancelledAndStaleDragsAndKeepsCapacity() async throws {
        _ = NSApplication.shared
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let model = AppModel(api: client())
        let chat = model.chat
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let destination = AppKitFileDropView(model: model)
        let drag = AttachmentDrag()
        defer { drag.draggingPasteboard.releaseGlobally() }
        for type in [NSPasteboard.PasteboardType.string, .URL, .html] {
            drag.draggingPasteboard.clearContents()
            drag.draggingPasteboard.setString("https://example.com", forType: type)
            XCTAssertEqual(destination.draggingEntered(drag), [])
            XCTAssertFalse(destination.performDragOperation(drag))
        }
        let sources = try (0..<11).map { try AttachmentStaging.stage(data: Data([UInt8($0)]), filename: "file\($0).txt") }
        defer { sources.forEach { AttachmentStaging.remove($0.url) } }
        drag.draggingPasteboard.clearContents()
        XCTAssertTrue(drag.draggingPasteboard.writeObjects(sources.map { $0.url as NSURL }))
        drag.draggingSourceOperationMask = .move
        XCTAssertEqual(destination.draggingEntered(drag), [])
        drag.draggingSourceOperationMask = .copy
        XCTAssertEqual(destination.draggingEntered(drag), .copy)
        destination.draggingExited(drag)
        XCTAssertFalse(destination.performDragOperation(drag))
        XCTAssertEqual(destination.draggingEntered(drag), .copy)
        await chat.open(channelID: "Chan12345679", displayName: "Me")
        XCTAssertEqual(destination.draggingUpdated(drag), [])
        XCTAssertFalse(destination.performDragOperation(drag))
        await chat.checkUploadAvailability()
        chat.sending = true
        XCTAssertEqual(destination.draggingEntered(drag), [])
        chat.sending = false
        model.whatsNew.workspaceModalOpen = true
        XCTAssertEqual(destination.draggingEntered(drag), [])
        model.whatsNew.workspaceModalOpen = false
        XCTAssertEqual(destination.draggingEntered(drag), .copy)
        XCTAssertTrue(destination.performDragOperation(drag))
        await waitUntil("bounded drop") { chat.attachmentDrafts.count == 10 }
        XCTAssertEqual(chat.attachmentDrafts.map(\.name), (0..<10).map { "file\($0).txt" })
        XCTAssertEqual(chat.attachmentNotice, "You can attach up to 10 files.")
        XCTAssertEqual(destination.draggingEntered(drag), .copy, "A full composer still shows the remove-one overlay")
        XCTAssertFalse(destination.performDragOperation(drag))
        XCTAssertEqual(chat.attachmentDrafts.count, 10)
        await chat.stop(discardingDrafts: true)
    }

    @MainActor
    func testAppKitDropReportsUnreadableAndDirectoryInputsWithoutLosingValidFiles() async throws {
        _ = NSApplication.shared
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let model = AppModel(api: client())
        let chat = model.chat
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let source = try AttachmentStaging.stage(data: Data("valid".utf8), filename: "valid.txt")
        defer { AttachmentStaging.remove(source.url) }
        let drag = AttachmentDrag()
        defer { drag.draggingPasteboard.releaseGlobally() }
        XCTAssertTrue(drag.draggingPasteboard.writeObjects([
            source.url.deletingLastPathComponent() as NSURL,
            source.url.appendingPathExtension("missing") as NSURL,
            source.url as NSURL,
        ]))
        let destination = AppKitFileDropView(model: model)
        XCTAssertEqual(destination.draggingEntered(drag), .copy)
        XCTAssertTrue(destination.performDragOperation(drag))
        await waitUntil("valid drop after failures") { chat.attachmentDrafts.first?.attachment != nil }
        XCTAssertEqual(chat.attachmentDrafts.map(\.name), ["valid.txt"])
        XCTAssertEqual(chat.attachmentNotice, "Some files couldn’t be added. Try selecting them with Files.")
        XCTAssertEqual(try Data(contentsOf: source.url), Data("valid".utf8))
        await chat.stop(discardingDrafts: true)
    }
    #endif

    @MainActor
    func testLatePickerTargetsKeepFilesAcrossThreadsAndConversationsAndInvalidateOnSignOut() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let channelTarget = try XCTUnwrap(chat.attachmentTarget())
        await chat.openThread("Root00000001")
        let threadTarget = try XCTUnwrap(chat.attachmentTarget(inThread: true))
        chat.closeThread()
        await chat.open(channelID: "Chan12345679", displayName: "Me")
        await chat.openThread("Root00000001")
        let channelFile = try AttachmentStaging.stage(data: Data("channel".utf8), filename: "channel.txt")
        let threadFile = try AttachmentStaging.stage(data: Data("thread".utf8), filename: "thread.txt")
        chat.addAttachments([channelFile], to: channelTarget)
        chat.addAttachments([threadFile], to: threadTarget)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty, "same root in another channel is a different composer")
        await waitUntil("original conversation uploads") {
            AttachmentURLProtocol.requests.filter { $0.url.path.hasSuffix("/complete") }.count == 2
        }
        let reservations = AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path == "/api/assets" }
        XCTAssertEqual(reservations.compactMap { json($0.body)?["channelId"] as? String }, [channelID, channelID])
        await chat.open(channelID: channelID, displayName: "Me")
        XCTAssertEqual(chat.attachmentDrafts.first?.name, "channel.txt")
        await chat.openThread("Root00000001")
        await waitUntil("restored thread ready") { chat.threadAttachmentDrafts.first?.attachment != nil }
        XCTAssertEqual(chat.threadAttachmentDrafts.first?.name, "thread.txt")
        chat.closeThread()
        await chat.openThread("Root00000001")
        XCTAssertEqual(chat.threadAttachmentDrafts.first?.localURL, threadFile.url)
        chat.removeAttachmentDraft(id: try XCTUnwrap(chat.threadAttachmentDrafts.first?.id))
        XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty)
        XCTAssertEqual(chat.attachmentDrafts.count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: threadFile.url.path))

        let overflow = try (0..<11).map { try AttachmentStaging.stage(data: Data("file".utf8), filename: "file\($0).txt") }
        chat.addAttachments(overflow, inThread: true)
        XCTAssertEqual(chat.threadAttachmentDrafts.count, 10, "the channel's file does not use the thread's allowance")
        XCTAssertEqual(chat.attachmentDrafts.count, 1)
        XCTAssertNotNil(chat.threadAttachmentNotice)
        XCTAssertNil(chat.attachmentNotice)
        XCTAssertFalse(FileManager.default.fileExists(atPath: overflow[10].url.path))
        await chat.stop(discardingDrafts: true)
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        await chat.openThread("Root00000001")
        _ = chat.attachmentTarget(inThread: true)
        let late = try AttachmentStaging.stage(data: Data("stale".utf8), filename: "late.txt")
        chat.addAttachments([late], to: threadTarget)
        XCTAssertTrue(chat.threadAttachmentDrafts.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: late.url.path), "a prior account's picker cannot resurrect its drafts")
        XCTAssertFalse(FileManager.default.fileExists(atPath: channelFile.url.path))
        await chat.stop(discardingDrafts: true)
    }

    @MainActor
    func testThreadPendingRejectedAndUnavailableRecoveryKeepsOriginalFilesAndNextDrafts() async throws {
        for refusal in [503, 400, 409] {
            AttachmentURLProtocol.reset()
            let base = composerHandler(uniqueAssets: true)
            var sends: [[String: Any]] = []
            var failedInitial = false
            var failedRenewal = false
            AttachmentURLProtocol.handler = { request, body in
                if request.httpMethod == "POST", request.url?.path.hasSuffix("/messages") == true {
                    sends.append(try XCTUnwrap(json(body)))
                    if sends.count == 1 {
                        return (refusal, Data((refusal == 409 ? #"{"code":"attachment_unavailable","error":"expired"}"# : #"{"error":"controlled refusal"}"#).utf8))
                    }
                }
                if refusal == 409, sends.count == 1, request.httpMethod == "PUT", !failedRenewal {
                    failedRenewal = true
                    return (503, Data())
                }
                if refusal == 409, sends.isEmpty, request.httpMethod == "PUT", !failedInitial {
                    failedInitial = true
                    return (503, Data())
                }
                return try base(request, body)
            }
            let chat = ChatModel(api: client())
            await chat.open(channelID: channelID, displayName: "Me")
            await chat.checkUploadAvailability()
            await chat.openThread("Root00000001")
            chat.threadDraft = "original reply"
            chat.threadBroadcast = true
            let file = try AttachmentStaging.stage(data: Data("original".utf8), filename: "original.txt")
            chat.addAttachments([file], inThread: true)
            if refusal == 409 {
                await waitUntil("failed initial upload") { chat.threadAttachmentDrafts.first?.error != nil }
                XCTAssertTrue(chat.canSubmit(inThread: true))
                chat.retryAttachmentDraft(id: try XCTUnwrap(chat.threadAttachmentDrafts.first?.id))
            }
            await waitUntil("original upload") { chat.threadAttachmentDrafts.first?.attachment != nil }
            await chat.send(inThread: true)
            XCTAssertNotNil(chat.pendingMessage)
            XCTAssertEqual(chat.sendRejected, refusal == 400)
            XCTAssertEqual(chat.sendUploadFailed, refusal == 409)
            let pendingID = try XCTUnwrap(chat.pendingMessage?.id)
            await chat.openThread("Root00000002")
            chat.threadDraft = "next reply"
            chat.addAttachments([try AttachmentStaging.stage(data: Data("next".utf8), filename: "next.txt")], inThread: true)
            await waitUntil("next upload") { chat.threadAttachmentDrafts.first?.attachment != nil }
            let nextFiles = chat.threadAttachmentDrafts
            await chat.send(inThread: true)
            XCTAssertEqual(sends.count, 1, "another thread's submit cannot retry or replace the original pending message")
            XCTAssertEqual(chat.pendingMessage?.id, pendingID)
            if refusal == 400 {
                XCTAssertTrue(chat.discardRejected(edit: true))
                XCTAssertEqual(chat.threadDraft, "next reply", "editing restores the original root, not the selected root")
                await chat.openThread("Root00000001")
                XCTAssertEqual(chat.threadAttachmentDrafts.first?.localURL, file.url)
                XCTAssertEqual(chat.threadDraft, "original reply")
                XCTAssertTrue(chat.threadBroadcast)
                await chat.send(inThread: true)
            } else if refusal == 503 {
                chat.closeThread()
                await chat.send(inThread: true, retryPending: true)
            } else {
                chat.refreshDraftUploads()
                await waitUntil("pending renewal") { chat.pendingMessage == nil }
            }
            XCTAssertNil(chat.error)
            XCTAssertNil(chat.pendingMessage)
            XCTAssertEqual(sends.count, 2)
            XCTAssertEqual(sends.last?["threadRootId"] as? String, "Root00000001")
            XCTAssertEqual(sends.last?["text"] as? String, "original reply")
            XCTAssertEqual(sends.last?["broadcast"] as? Bool, true)
            if refusal == 503 {
                XCTAssertEqual(sends.last?["clientMessageId"] as? String, pendingID, "unknown outcome must reuse the same command")
                XCTAssertEqual(sends.first?["attachmentIds"] as? [String], sends.last?["attachmentIds"] as? [String])
            } else {
                XCTAssertNotEqual(sends.first?["clientMessageId"] as? String, sends.last?["clientMessageId"] as? String)
            }
            if refusal == 409 { XCTAssertNotEqual(sends.first?["attachmentIds"] as? [String], sends.last?["attachmentIds"] as? [String]) }
            await chat.openThread("Root00000002")
            XCTAssertEqual(chat.threadDraft, "next reply")
            XCTAssertEqual(chat.threadAttachmentDrafts, nextFiles)
            await chat.stop(discardingDrafts: true)
        }
    }

    @MainActor
    func testProfileFileOnlySendRetriesUploadedAssetAndPreservesActiveDraftFiles() async throws {
        let api = client()
        let model = AppModel(api: api)
        model.account = Account(id: "self", username: "owner", displayName: "Me")
        model.selectedChannelID = channelID
        let destination = DirectMessageConversation(id: "dm0000000002", peer: DirectMessagePeer(id: "peer00000001", username: "jordan", displayName: "Jordan"), lastSeq: "0", readSeq: "0")
        let person = MentionCardPerson(id: try XCTUnwrap(destination.peer).id, username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        let ordinary = composerHandler()
        var sends: [[String: Any]] = []
        var sent: ChatMessage?
        AttachmentURLProtocol.handler = { request, body in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("GET", "/api/dms"): return (200, Data(#"{"conversations":[]}"#.utf8))
            case ("POST", "/api/dms"): return (200, try JSONEncoder().encode(destination))
            case ("POST", "/api/assets") where json(body)?["channelId"] as? String == destination.id:
                return (201, Data(#"{"id":"Asset0000008","upload":{"method":"PUT","url":"https://r2.invalid/original/Asset0000008","headers":{"content-type":"text/plain"}}}"#.utf8))
            case ("POST", "/api/assets/Asset0000008/complete"):
                return (200, Data(#"{"id":"Asset0000008","kind":"file","contentType":"text/plain","name":"profile.txt","size":9}"#.utf8))
            case ("POST", "/api/chat/channels/\(destination.id)/messages"):
                let input = try XCTUnwrap(json(body))
                sends.append(input)
                if sends.count == 1 { return (503, Data(#"{"error":"unavailable"}"#.utf8)) }
                sent = ChatMessage(id: "Message00000001", channelId: destination.id, seq: "1",
                    author: ChatAuthor(id: "self", name: "Me", isGuest: false),
                    content: ChatContent(version: 1, type: "text", text: "", attachments: [
                        ChatAttachment(id: "Asset0000008", kind: .file, contentType: "text/plain", name: "profile.txt", size: 9),
                    ]), createdAt: "now", clientMessageId: try XCTUnwrap(input["clientMessageId"] as? String))
                return (200, try JSONEncoder().encode(sent!))
            case ("GET", "/api/chat/channels/\(destination.id)/messages"):
                return (200, try JSONEncoder().encode(ChatHistory(space: HistoryIdentity(id: "", name: "Direct messages"),
                    channel: HistoryIdentity(id: destination.id, name: "Jordan", direct: true), messages: [sent].compactMap { $0 }, cursor: "1", hasMore: false)))
            case ("POST", "/api/auth/logout"), ("POST", "/api/dms/\(destination.id)/read"): return (204, Data())
            default: return try ordinary(request, body)
            }
        }
        await model.chat.open(channelID: channelID, displayName: "Me")
        await model.chat.checkUploadAvailability()
        model.chat.draft = "Active composer text"
        model.chat.addAttachments([try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")])
        await waitUntil("active upload") { model.chat.attachmentDrafts.first?.attachment != nil }
        let draft = model.profileMessageDraft(person: person)
        let file = try AttachmentStaging.stage(data: Data("file only".utf8), filename: "profile.txt")
        draft.add([file])
        XCTAssertTrue(draft.canSend, "file-only composition is supported")
        await waitUntil("profile uploaded before Send") { draft.files.first?.attachment != nil }
        XCTAssertTrue(sends.isEmpty, "picking uploads but never posts a message")
        XCTAssertEqual(model.selectedChannelID, channelID, "picking never navigates")
        XCTAssertEqual(model.chat.draft, "Active composer text")
        XCTAssertTrue(draft === model.profileMessageDraft(personID: person.id))
        let first = await model.sendProfileMessage(to: person)
        XCTAssertFalse(first)
        XCTAssertEqual(model.selectedChannelID, channelID)
        XCTAssertEqual(model.chat.draft, "Active composer text")
        XCTAssertEqual(model.chat.attachmentDrafts.first?.name, "notes.txt")
        XCTAssertEqual(draft.files.first?.local, file)
        let retry = await model.sendProfileMessage(to: person)
        XCTAssertTrue(retry)
        XCTAssertEqual(sends.count, 2)
        XCTAssertEqual(sends.first?["text"] as? String, "")
        XCTAssertEqual(sends.first?["clientMessageId"] as? String, sends.last?["clientMessageId"] as? String)
        XCTAssertEqual(sends.first?["attachmentIds"] as? [String], ["Asset0000008"])
        XCTAssertEqual(sends.last?["attachmentIds"] as? [String], ["Asset0000008"])
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path == "/api/assets" && json($0.body)?["channelId"] as? String == destination.id }.count, 1)
        XCTAssertTrue(draft.files.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))
        await model.chat.open(channelID: channelID, displayName: "Me")
        await model.chat.checkUploadAvailability()
        XCTAssertEqual(model.chat.draft, "Active composer text")
        let restored = try XCTUnwrap(model.chat.attachmentDrafts.first)
        XCTAssertEqual(restored.name, "notes.txt")
        XCTAssertEqual(try Data(contentsOf: restored.localURL), Data("hello".utf8))
        await model.logout()
        XCTAssertFalse(FileManager.default.fileExists(atPath: restored.localURL.path))
    }

    @MainActor
    func testProfileVoiceMessageSendsAloneKeepsTypedTextAndRetriesTheSameMessage() async throws {
        let api = client()
        let model = AppModel(api: api)
        model.account = Account(id: "self", username: "owner", displayName: "Me")
        model.selectedChannelID = channelID
        let destination = DirectMessageConversation(id: "dm0000000002", peer: DirectMessagePeer(id: "peer00000001", username: "jordan", displayName: "Jordan"), lastSeq: "0", readSeq: "0")
        let person = MentionCardPerson(id: try XCTUnwrap(destination.peer).id, username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        let ordinary = composerHandler()
        var sends: [[String: Any]] = []
        var reservations: [[String: Any]] = []
        var sent: ChatMessage?
        let voice = ChatAttachment(id: "Asset0000007", kind: .audio, contentType: "audio/mp4", name: "Voice message.m4a", size: 3000,
                                   durationMs: 4200, voice: true, waveform: "/wCA", transcript: .pending)
        AttachmentURLProtocol.handler = { request, body in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("GET", "/api/dms"): return (200, Data(#"{"conversations":[]}"#.utf8))
            case ("POST", "/api/dms"): return (200, try JSONEncoder().encode(destination))
            case ("POST", "/api/assets") where json(body)?["channelId"] as? String == destination.id:
                reservations.append(try XCTUnwrap(json(body)))
                return (201, Data(#"{"id":"Asset0000007","upload":{"method":"PUT","url":"https://r2.invalid/original/Asset0000007","headers":{"content-type":"audio/mp4"}}}"#.utf8))
            case ("POST", "/api/assets/Asset0000007/complete"):
                return (200, try JSONEncoder().encode(voice))
            case ("POST", "/api/chat/channels/\(destination.id)/messages"):
                let input = try XCTUnwrap(json(body))
                sends.append(input)
                if sends.count == 1 { return (503, Data(#"{"error":"unavailable"}"#.utf8)) }
                sent = ChatMessage(id: "Message00000001", channelId: destination.id, seq: "1",
                    author: ChatAuthor(id: "self", name: "Me", isGuest: false),
                    content: ChatContent(version: 1, type: "text", text: "", attachments: [voice]),
                    createdAt: "now", clientMessageId: try XCTUnwrap(input["clientMessageId"] as? String))
                return (200, try JSONEncoder().encode(sent!))
            case ("GET", "/api/chat/channels/\(destination.id)/messages"):
                return (200, try JSONEncoder().encode(ChatHistory(space: HistoryIdentity(id: "", name: "Direct messages"),
                    channel: HistoryIdentity(id: destination.id, name: "Jordan", direct: true), messages: [sent].compactMap { $0 }, cursor: "1", hasMore: false)))
            case ("POST", "/api/auth/logout"), ("POST", "/api/dms/\(destination.id)/read"): return (204, Data())
            default: return try ordinary(request, body)
            }
        }
        await model.chat.open(channelID: channelID, displayName: "Me")
        let draft = model.profileMessageDraft(person: person)
        draft.text = "typed but not sent"
        XCTAssertTrue(draft.canRecordVoice)

        // Too short: nothing staged or uploaded.
        let short = try AttachmentStaging.stage(data: Data(repeating: 1, count: 300), filename: VoiceMessage.uploadFilename)
        let tooShort = await model.sendProfileVoice(VoiceRecording(fileURL: short.url, durationMs: 500, waveform: []), to: person)
        XCTAssertFalse(tooShort)
        XCTAssertNil(draft.voice)
        XCTAssertFalse(FileManager.default.fileExists(atPath: short.url.path))

        let recording = try AttachmentStaging.stage(data: Data(repeating: 7, count: 3000), filename: VoiceMessage.uploadFilename)
        let first = await model.sendProfileVoice(VoiceRecording(fileURL: recording.url, durationMs: 4200, waveform: [255, 0, 128]), to: person)
        XCTAssertFalse(first, "an unknown outcome keeps the card open")
        XCTAssertNotNil(draft.voice?.command, "Retry resends the frozen message")
        XCTAssertFalse(draft.canRecordVoice, "one voice message at a time")
        XCTAssertNotNil(draft.error)
        XCTAssertEqual(draft.text, "typed but not sent")
        XCTAssertEqual(model.selectedChannelID, channelID, "nothing navigates before the message is confirmed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: recording.url.path))

        let retry = await model.sendProfileVoice(nil, to: person)
        XCTAssertTrue(retry)
        XCTAssertEqual(reservations.count, 1, "Retry reuses the upload")
        XCTAssertEqual(reservations.first?["voice"] as? Bool, true)
        XCTAssertEqual(reservations.first?["durationMs"] as? Int, 4200)
        XCTAssertEqual(reservations.first?["waveform"] as? String, "/wCA")
        XCTAssertEqual(sends.count, 2)
        XCTAssertEqual(sends.first?["clientMessageId"] as? String, sends.last?["clientMessageId"] as? String)
        XCTAssertEqual(sends.last?["attachmentIds"] as? [String], ["Asset0000007"], "only the voice message is sent")
        XCTAssertEqual(sends.last?["text"] as? String, "")
        XCTAssertNil(draft.voice)
        XCTAssertNil(draft.error)
        XCTAssertEqual(draft.text, "typed but not sent", "typed text stays in the card's draft")
        XCTAssertFalse(FileManager.default.fileExists(atPath: recording.url.path))
        XCTAssertEqual(model.selectedDirectMessageID, destination.id, "like Send, success opens the DM")
        await model.logout()
    }

    @MainActor
    func testProfileEagerUploadsCoalesceAndRemovalDoesNotShiftResults() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let api = client()
        let draft = ProfileMessageDraft()
        draft.prepareUploads = { [weak draft] in
            guard let draft else { throw CancellationError() }
            _ = try await draft.upload(channelID: channelID, api: api)
        }
        let first = try AttachmentStaging.stage(data: Data("first".utf8), filename: "first.txt")
        let second = try AttachmentStaging.stage(data: Data("second".utf8), filename: "second.txt")
        draft.add([first, second])
        let removedID = try XCTUnwrap(draft.files.first?.id)
        draft.remove(id: removedID)
        draft.startUploads()
        try await draft.awaitUploads()
        XCTAssertEqual(draft.files.map(\.local.name), ["second.txt"])
        XCTAssertNotNil(draft.files.first?.attachment)
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.url.path))
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path == "/api/assets" }.count, 1,
                       "the cancelled first task and repeated starts cannot reserve duplicate assets")
        let assetID = try XCTUnwrap(draft.files.first?.attachment?.id)
        draft.remove(id: try XCTUnwrap(draft.files.first?.id))
        await waitUntil("profile asset cancelled") {
            AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/\(assetID)/cancel" }
        }
        XCTAssertTrue(draft.files.isEmpty)
    }

    @MainActor
    func testProfileCardStagesOneVoiceNoteBesideFilesAndUploadsItAsRecorded() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let api = client()
        let draft = ProfileMessageDraft()
        draft.prepareUploads = { [weak draft] in
            guard let draft else { throw CancellationError() }
            _ = try await draft.upload(channelID: channelID, api: api)
        }
        draft.text = "kept"
        draft.add([try AttachmentStaging.stage(data: Data("photo".utf8), filename: "photo.txt")])
        try await draft.awaitUploads()
        XCTAssertTrue(draft.canStageVoice)
        let recording = try AttachmentStaging.stage(data: Data(repeating: 9, count: 1500), filename: VoiceMessage.uploadFilename)
        XCTAssertTrue(draft.stageVoice(VoiceRecording(fileURL: recording.url, durationMs: 3000, waveform: [1, 2, 3])))
        XCTAssertFalse(draft.canStageVoice, "one voice note per message")
        let another = try AttachmentStaging.stage(data: Data(repeating: 9, count: 1500), filename: VoiceMessage.uploadFilename)
        XCTAssertFalse(draft.stageVoice(VoiceRecording(fileURL: another.url, durationMs: 3000, waveform: [])))
        XCTAssertFalse(FileManager.default.fileExists(atPath: another.url.path), "a refused recording is deleted")
        try await draft.awaitUploads()
        XCTAssertEqual(draft.files.count, 2)
        XCTAssertEqual(draft.text, "kept")
        let voice = try XCTUnwrap(draft.files.last)
        XCTAssertEqual(voice.voiceDurationMs, 3000)
        XCTAssertNotNil(voice.attachment)
        let reserve = try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "POST" && $0.url.path == "/api/assets" })
        XCTAssertEqual(json(reserve.body)?["voice"] as? Bool, true)
        XCTAssertEqual(json(reserve.body)?["byteSize"] as? Int, 1500, "uploaded as recorded")
        let assetID = try XCTUnwrap(voice.attachment?.id)
        draft.remove(id: voice.id)
        await waitUntil("voice asset cancelled") { AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/\(assetID)/cancel" } }
        XCTAssertFalse(FileManager.default.fileExists(atPath: recording.url.path))
        XCTAssertTrue(draft.canStageVoice)
    }

    @MainActor
    func testRemovingADraftWhileCompressingNeverUploads() async throws {
        AttachmentURLProtocol.handler = composerHandler()
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let file = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        chat.addAttachments([file])
        chat.removeAttachmentDraft(id: try XCTUnwrap(chat.attachmentDrafts.first?.id))
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        XCTAssertFalse(AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets" }, "nothing is reserved")
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))
        await chat.stop()
    }

    @MainActor
    func testEditingAReadyDraftCancelsItsUploadAndUploadsTheEditedOriginal() async throws {
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let halves = rgbaImage(width: 16, height: 8) { x, _ in x < 8 ? [255, 0, 0, 255] : [0, 0, 255, 255] }
        let file = try AttachmentStaging.stage(data: try encoded(halves, type: .png), filename: "shot.png")
        chat.addAttachments([file])
        await waitUntil("uploaded") { chat.attachmentDrafts.first?.attachment != nil }
        let first = try XCTUnwrap(chat.attachmentDrafts.first)
        XCTAssertTrue(first.editable, "a still can be edited")
        XCTAssertEqual(first.original, file)
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.url.path), "the original is kept for the editor")
        let firstAsset = try XCTUnwrap(first.attachment?.id)
        chat.toggleAttachmentSpoiler(id: first.id)

        let edit = AttachmentEdit(rotation: 90)
        chat.editAttachmentDraft(id: first.id, edit: edit, preview: nil)
        XCTAssertNil(chat.attachmentDrafts.first?.attachment, "the earlier upload is dropped at once")
        XCTAssertEqual(chat.attachmentDrafts.first?.preparing, true)
        XCTAssertFalse(chat.canSubmit)
        await waitUntil("cancelled") { AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/\(firstAsset)/cancel" } }
        await waitUntil("uploaded again") { chat.attachmentDrafts.first?.attachment != nil }
        let edited = try XCTUnwrap(chat.attachmentDrafts.first)
        XCTAssertEqual(chat.attachmentDrafts.map(\.id), [first.id], "the same draft, in the same place")
        XCTAssertEqual(edited.edit, edit)
        XCTAssertTrue(edited.spoiler, "the spoiler mark survives the edit and its new upload")
        XCTAssertNotEqual(edited.attachment?.id, firstAsset)
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.url.path), "kept to edit again")
        let uploaded = try decodedPixels(try XCTUnwrap(AttachmentURLProtocol.requests.last { $0.method == "PUT" }?.body))
        XCTAssertEqual(uploaded.width, 8, "turned a quarter clockwise")
        XCTAssertEqual(uploaded.height, 16)
        XCTAssertEqual(Array(uploaded.rgba[0..<4]), [255, 0, 0, 255], "the left (red) half is now on top")
        XCTAssertEqual(Array(uploaded.rgba[(15 * 8) * 4..<(15 * 8) * 4 + 4]), [0, 0, 255, 255])

        let puts = AttachmentURLProtocol.requests.filter { $0.method == "PUT" }.count
        chat.editAttachmentDraft(id: first.id, edit: edit, preview: nil)
        XCTAssertNotNil(chat.attachmentDrafts.first?.attachment, "saving the same edit changes nothing")
        XCTAssertEqual(AttachmentURLProtocol.requests.filter { $0.method == "PUT" }.count, puts)

        chat.removeAttachmentDraft(id: first.id)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path), "removing the draft removes its original")
        await chat.stop()
    }

    @MainActor
    func testFilesTheEditorCantOpenGetNoPencilAndLoseTheirOriginal() async throws {
        AttachmentURLProtocol.handler = composerHandler()
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let file = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        chat.addAttachments([file])
        await waitUntil("uploaded") { chat.attachmentDrafts.first?.attachment != nil }
        let draft = try XCTUnwrap(chat.attachmentDrafts.first)
        XCTAssertFalse(draft.editable)
        XCTAssertNil(draft.original)
        chat.editAttachmentDraft(id: draft.id, edit: AttachmentEdit(rotation: 90), preview: nil)
        XCTAssertEqual(chat.attachmentDrafts.first?.attachment, draft.attachment, "only editable drafts take edits")
        await chat.stop()
    }

    @MainActor
    func testProfileDraftsKeepEditsForSendAndDropWhatWasPrepared() async throws {
        let draft = ProfileMessageDraft()
        let halves = rgbaImage(width: 16, height: 8) { x, _ in x < 8 ? [255, 0, 0, 255] : [0, 0, 255, 255] }
        let file = try AttachmentStaging.stage(data: try encoded(halves, type: .png), filename: "shot.png")
        draft.add([file])
        await waitUntil("editable") { draft.files.first?.editable == true }
        let id = try XCTUnwrap(draft.files.first?.id)
        draft.toggleSpoiler(id: id)
        let preview = try XCTUnwrap(AttachmentPreparer.writeStaged(Data([1]), name: "edit-preview.png"))
        draft.setEdit(id: id, edit: AttachmentEdit(rotation: 270), preview: preview)
        XCTAssertEqual(draft.files.first?.edit, AttachmentEdit(rotation: 270))
        XCTAssertEqual(draft.files.first?.editPreview, preview)
        XCTAssertEqual(draft.files.first?.spoiler, true, "an edit keeps the spoiler mark")
        draft.setEdit(id: id, edit: .original, preview: nil)
        XCTAssertNil(draft.files.first?.editPreview, "back to the original shows the original")
        XCTAssertFalse(FileManager.default.fileExists(atPath: preview.path))
        AttachmentURLProtocol.handler = composerHandler(uniqueAssets: true)
        let api = client()
        draft.prepareUploads = { [weak draft] in
            guard let draft else { throw CancellationError() }
            _ = try await draft.upload(channelID: channelID, api: api)
        }
        draft.startUploads()
        try await draft.awaitUploads()
        let originalAsset = try XCTUnwrap(draft.files.first?.attachment?.id)
        draft.setEdit(id: id, edit: AttachmentEdit(rotation: 90), preview: nil)
        XCTAssertNil(draft.files.first?.attachment)
        try await draft.awaitUploads()
        XCTAssertNotEqual(draft.files.first?.attachment?.id, originalAsset)
        XCTAssertEqual(draft.files.first?.spoiler, true)
        await waitUntil("unedited profile asset cancelled") {
            AttachmentURLProtocol.requests.contains { $0.url.path == "/api/assets/\(originalAsset)/cancel" }
        }
        draft.clear()
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))
    }

    @MainActor
    func testReadyDraftRemovalCancelsAndUnavailableSendReuploadsWithoutLosingText() async throws {
        try await checkUnavailableRecovery(failRenewal: false)
        try await checkUnavailableRecovery(failRenewal: true)
    }

    @MainActor
    func testAFileThatFailedOnTheNetworkUploadsAgainWhenTheConnectionReturns() async throws {
        for refused in [false, true] {
            AttachmentURLProtocol.reset()
            let base = composerHandler()
            var failing = true
            AttachmentURLProtocol.handler = { request, body in
                if failing, request.httpMethod == "POST", request.url?.path == "/api/assets" {
                    if refused { return (413, Data(#"{"error":"too large"}"#.utf8)) }
                    throw URLError(.networkConnectionLost)
                }
                return try base(request, body)
            }
            let chat = ChatModel(api: client())
            await chat.open(channelID: channelID, displayName: "Me")
            await chat.checkUploadAvailability()
            chat.receiveGatewayState(.connected, error: nil)
            chat.addAttachments([try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")])
            await waitUntil("failed") { chat.attachmentDrafts.first?.error != nil }
            failing = false
            chat.receiveGatewayState(.reconnecting, error: nil)
            chat.receiveGatewayState(.connected, error: nil)
            if refused {
                for _ in 0..<30 { await Task.yield() }
                try await Task.sleep(for: .milliseconds(100))
                XCTAssertNotNil(chat.attachmentDrafts.first?.error, "a file the server refused waits for the reader")
                XCTAssertNil(chat.attachmentDrafts.first?.attachment)
            } else {
                await waitUntil("uploaded again") { chat.attachmentDrafts.first?.attachment != nil }
                XCTAssertNil(chat.attachmentDrafts.first?.error)
            }
            await chat.stop()
        }
    }

    @MainActor
    private func checkUnavailableRecovery(failRenewal: Bool) async throws {
        AttachmentURLProtocol.reset()
        let base = composerHandler()
        AttachmentURLProtocol.handler = { request, body in
            if request.url?.path.hasSuffix("/cancel") == true { return (204, Data()) }
            let sends = AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path.hasSuffix("/messages") }.count
            if request.httpMethod == "POST", request.url?.path.hasSuffix("/messages") == true, sends == 1 {
                return (409, Data(#"{"code":"attachment_unavailable","error":"must remain invisible"}"#.utf8))
            }
            if failRenewal, request.httpMethod == "PUT", AttachmentURLProtocol.requests.filter({ $0.method == "PUT" }).count == 3 {
                return (503, Data())
            }
            var original = request
            if let url = request.url { original.url = URL(string: url.absoluteString.replacingOccurrences(of: "Asset0000010", with: "Asset0000009")) }
            let (status, data) = try base(original, body)
            return (status, sends > 0 ? Data(String(decoding: data, as: UTF8.self).replacingOccurrences(of: "Asset0000009", with: "Asset0000010").utf8) : data)
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        await chat.checkUploadAvailability()
        let file = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        chat.addAttachments([file])
        await waitUntil("ready") { chat.attachmentDrafts.first?.attachment != nil }
        chat.removeAttachmentDraft(id: try XCTUnwrap(chat.attachmentDrafts.first?.id))
        await waitUntil("cancel") { AttachmentURLProtocol.requests.contains { $0.url.path.hasSuffix("/cancel") } }
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))

        let next = try AttachmentStaging.stage(data: Data("hello".utf8), filename: "notes.txt")
        chat.addAttachments([next])
        chat.toggleAttachmentSpoiler(id: try XCTUnwrap(chat.attachmentDrafts.first?.id))
        await waitUntil("ready again") { chat.attachmentDrafts.first?.attachment != nil }
        chat.draft = "keep this message"
        await chat.send()
        if failRenewal {
            XCTAssertFalse(chat.sendRejected)
            XCTAssertTrue(chat.sendUploadFailed)
            XCTAssertEqual(chat.error, "Failed to upload.")
            XCTAssertEqual(chat.pendingMessage?.text, "keep this message")
            chat.draft = "keep this message" // Same text, but a new draft.
            await chat.send()
            XCTAssertEqual(chat.draft, "keep this message")
        }
        XCTAssertNil(chat.error)
        XCTAssertFalse(chat.sendUploadFailed)
        XCTAssertNil(chat.pendingMessage)
        XCTAssertEqual(chat.messages.first?.content.text, "keep this message")
        let sends = AttachmentURLProtocol.requests.filter { $0.method == "POST" && $0.url.path.hasSuffix("/messages") }.compactMap { json($0.body) }
        XCTAssertEqual(sends.count, 2)
        XCTAssertNotEqual(sends[0]["clientMessageId"] as? String, sends[1]["clientMessageId"] as? String)
        XCTAssertEqual(sends[1]["attachmentIds"] as? [String], ["Asset0000010"])
        XCTAssertEqual(sends[0]["spoilerAttachmentIds"] as? [String], sends[0]["attachmentIds"] as? [String])
        XCTAssertEqual(sends[1]["spoilerAttachmentIds"] as? [String], ["Asset0000010"], "renewal uses the new asset id without losing the spoiler selection")
        XCTAssertTrue(AttachmentURLProtocol.requests.filter { $0.method == "PUT" }.allSatisfy { $0.body == Data("hello".utf8) })
        await chat.stop()
    }

    func testTextOnlySendOmitsAttachmentIDs() async throws {
        AttachmentURLProtocol.handler = { _, body in
            let input = json(body) ?? [:]
            let response: [String: Any] = [
                "id": "Message0000001", "channelId": channelID, "seq": "1", "createdAt": "now",
                "clientMessageId": input["clientMessageId"] as? String ?? "", "author": ["id": "self", "name": "Me", "isGuest": false],
                "content": ["version": 1, "type": "text", "text": "hi"],
            ]
            return (200, try JSONSerialization.data(withJSONObject: response))
        }
        _ = try await client().send(channelID: channelID, sessionToken: "chat", clientMessageID: "c", text: "hi")
        let body = try XCTUnwrap(json(AttachmentURLProtocol.requests.first?.body))
        XCTAssertNil(body["attachmentIds"], "the key is included only when non-empty")
        XCTAssertNil(body["spoilerAttachmentIds"])
    }

    @MainActor
    func testProcessingFilesRefreshTheirPreviewURLWithoutAFileURL() async throws {
        let history = Data("""
        {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channelID)","name":"general"},"cursor":"1","hasMore":false,"messages":[
          {"id":"m1","channelId":"\(channelID)","seq":"1","author":{"id":"u","name":"U","isGuest":false},"createdAt":"now","clientMessageId":"c1",
           "content":{"version":1,"type":"text","text":"","attachments":[
             {"id":"Asset0000001","kind":"video","contentType":"video/mp4","name":"v.mp4","size":2048,"preview":{},"status":"processing",
              "previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=1000&sig=old"}
           ]}}
        ]}
        """.utf8)
        AttachmentURLProtocol.handler = { request, _ in
            switch (request.httpMethod ?? "GET", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"): return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channelID)/messages"): return (200, history)
            case ("POST", "/api/assets/urls"):
                return (200, Data(#"{"urls":{"Asset0000001":{"previewUrl":"https://cdn.caper.chat/preview/Asset0000001?exp=\#(futureExp)&sig=new"}}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channelID, displayName: "Me")
        chat.requestFreshAttachmentURLs(ids: ["Asset0000001"])
        await waitUntil("fresh preview") { chat.messages.first?.content.attachments?.first?.previewUrl?.contains("sig=new") == true }
        XCTAssertNil(chat.messages.first?.content.attachments?.first?.url, "only ready files have url")
        await chat.stop()
    }
}

private final class FractionLog: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: [Double] = []
    func append(_ value: Double) { lock.withLock { stored.append(value) } }
    var values: [Double] { lock.withLock { stored } }
}

#if os(macOS)
/// Real isolated pasteboard and file IO; only AppKit's drag-session envelope is
/// simulated here. Finder/promised-file pointer checks belong to the UI run.
private final class AttachmentDrag: NSObject, NSDraggingInfo {
    let draggingPasteboard = NSPasteboard(name: .init("caper-drop-tests-\(UUID().uuidString)"))
    var draggingSourceOperationMask: NSDragOperation = .copy
    var draggingDestinationWindow: NSWindow? { nil }
    var draggingSource: Any? { nil }
    var draggingLocation: NSPoint { .zero }
    var draggedImageLocation: NSPoint { .zero }
    var draggedImage: NSImage? { NSImage(size: NSSize(width: 1, height: 1)) }
    var draggingSequenceNumber: Int { 1 }
    var draggingFormation: NSDraggingFormation = .default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 0
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
    func slideDraggedImage(to screenPoint: NSPoint) {}
    override func namesOfPromisedFilesDropped(atDestination dropDestination: URL) -> [String]? { nil }
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions, for view: NSView?, classes classArray: [AnyClass],
                                searchOptions: [NSPasteboard.ReadingOptionKey: Any], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
}
#endif
