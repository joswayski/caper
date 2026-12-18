import XCTest
@testable import CaperCore

private final class MemoryTokenStore: TokenStore, @unchecked Sendable {
    var token: String?
    init(_ token: String? = nil) { self.token = token }
    func load() throws -> String? { token }
    func save(_ token: String) throws { self.token = token }
    func clear() throws { token = nil }
}

private final class MockURLProtocol: URLProtocol, @unchecked Sendable {
    static var handler: ((URLRequest) throws -> (Int, Data))!
    static var deferred: ((MockURLProtocol, URLRequest) -> Bool)?
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        if Self.deferred?(self, request) == true { return }
        // A previous test's background task can still send after tearDown; fail it
        // rather than crash the whole bundle on the cleared handler.
        guard let handler = Self.handler else {
            client?.urlProtocol(self, didFailWithError: URLError(.cancelled)); return
        }
        do {
            let (status, data) = try handler(request)
            respond(status: status, data: data)
        } catch { client?.urlProtocol(self, didFailWithError: error) }
    }
    override func stopLoading() {}

    func respond(status: Int, data: Data = Data()) {
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: ["content-type": "application/json"])!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
}

/// Request paths recorded from URLSession's threads, which call a mock's
/// handler concurrently.
private final class RequestedPaths: @unchecked Sendable {
    private let lock = NSLock()
    private var paths: [String] = []
    func append(_ path: String) {
        lock.lock(); defer { lock.unlock() }
        paths.append(path)
    }
    var all: [String] {
        lock.lock(); defer { lock.unlock() }
        return paths
    }
}

/// A gateway socket that never opens or delivers anything until cancelled.
private final class SilentSocket: GatewaySocket, @unchecked Sendable {
    private let lock = NSLock()
    private var waiter: CheckedContinuation<GatewaySocketMessage, Error>?
    private var cancelled = false
    func resume() {}
    func receive() async throws -> GatewaySocketMessage {
        try await withCheckedThrowingContinuation { continuation in
            lock.lock(); defer { lock.unlock() }
            if cancelled { continuation.resume(throwing: CancellationError()) } else { waiter = continuation }
        }
    }
    func send(_ message: GatewaySocketMessage) async throws {}
    func cancel() {
        lock.lock(); let waiter = self.waiter; self.waiter = nil; cancelled = true; lock.unlock()
        waiter?.resume(throwing: CancellationError())
    }
}

private func requestBodyData(_ request: URLRequest) throws -> Data? {
    if let body = request.httpBody { return body }
    guard let stream = request.httpBodyStream else { return nil }
    stream.open()
    defer { stream.close() }
    var body = Data()
    var buffer = [UInt8](repeating: 0, count: 4096)
    while true {
        let count = stream.read(&buffer, maxLength: buffer.count)
        if count < 0 { throw try XCTUnwrap(stream.streamError) }
        if count == 0 { break }
        body.append(buffer, count: count)
    }
    return body
}

private func chatHistory(_ channel: String, sequences: [Int], cursor: Int, hasMore: Bool, label: String = "message") -> Data {
    let messages = sequences.map { sequence in
        """
        {"id":"m\(sequence)","channelId":"\(channel)","seq":"\(sequence)","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":"\(label) \(sequence)"},"createdAt":"now","clientMessageId":"c\(sequence)"}
        """
    }.joined(separator: ",")
    return Data("""
    {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[\(messages)],"cursor":"\(cursor)","hasMore":\(hasMore)}
    """.utf8)
}

final class APIClientTests: XCTestCase {
    override func tearDown() {
        MockURLProtocol.handler = nil
        MockURLProtocol.deferred = nil
        super.tearDown()
    }

    private func client(token: String = "account-secret") -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        return APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: MemoryTokenStore(token))
    }

    func testChannelCategoryRequestsSendNullsAndOmitAnUnsetChannelCategory() async throws {
        var seen: [(String, String, [String: Any]?)] = []
        MockURLProtocol.handler = { request in
            let body = try requestBodyData(request).flatMap { try JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            seen.append((request.httpMethod ?? "", request.url?.path ?? "", body))
            switch (request.httpMethod, request.url?.path) {
            case ("POST", "/api/spaces/Space1234567/channels"):
                return (201, Data(#"{"id":"Chan12345678","spaceId":"Space1234567","name":"plans","private":false}"#.utf8))
            case ("PUT", _), ("DELETE", _): return (204, Data())
            default: return (200, Data(#"{"id":"Cate12345678","name":"Work"}"#.utf8))
            }
        }
        let api = client()
        let created = try await api.createCategory(spaceID: "Space1234567", name: "Work", emoji: nil)
        XCTAssertEqual(created, ChannelCategory(id: "Cate12345678", name: "Work"))
        _ = try await api.updateCategory(spaceID: "Space1234567", categoryID: "Cate12345678", name: "Work", emoji: "💼")
        try await api.setChannelCategory(spaceID: "Space1234567", channelID: "Chan12345678", categoryID: nil)
        try await api.deleteCategory(spaceID: "Space1234567", categoryID: "Cate12345678")
        _ = try await api.createChannel(spaceID: "Space1234567", name: "plans", privateChannel: false)
        _ = try await api.createChannel(spaceID: "Space1234567", name: "plans", privateChannel: false, categoryID: "Cate12345678")
        XCTAssertEqual(seen.map { "\($0.0) \($0.1)" }, ["POST /api/spaces/Space1234567/categories", "PATCH /api/spaces/Space1234567/categories/Cate12345678",
                                                       "PUT /api/spaces/Space1234567/channels/Chan12345678/category",
                                                       "DELETE /api/spaces/Space1234567/categories/Cate12345678",
                                                       "POST /api/spaces/Space1234567/channels", "POST /api/spaces/Space1234567/channels"])
        XCTAssertTrue(seen[0].2?["emoji"] is NSNull, "no emoji sends null, which also clears one")
        XCTAssertEqual(seen[1].2?["emoji"] as? String, "💼")
        XCTAssertTrue(seen[2].2?["category"] is NSNull, "no category sends null")
        XCTAssertNil(seen[4].2?["category"], "an unset category is left out of the create body")
        XCTAssertEqual(seen[5].2?["category"] as? String, "Cate12345678")
    }

    @MainActor
    func testNativeForwardDialogKeepsAmbiguousIntentAndDoesNotResendConfirmedDestinations() async throws {
        let source = ChatMessage(id: "Message00000001", channelId: "Source000001", seq: "1",
            author: ChatAuthor(id: "other", name: "Other", isGuest: false),
            content: ChatContent(version: 1, type: "text", text: "Original"), createdAt: "now", clientMessageId: "source")
        for failure in [503, 403] {
            // The service stores an ambiguous delivery but loses its answer.
            // A definite rejection stores nothing and permits a new intent.
            var delivered: [String: [String]] = [:]
            var failed = false
            var closed = false
            MockURLProtocol.handler = { request in
                switch request.url?.path {
                case "/api/chat/forward-destinations":
                    return (200, Data(#"{"destinations":[{"id":"Channel00002","name":"design","spaceName":"Zeta","direct":false},{"id":"Channel00001","name":"general","spaceName":"Alpha","direct":false}]}"#.utf8))
                case "/api/chat/session":
                    return (200, Data(#"{"token":"chat-secret","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
                case "/api/chat/channels/Channel00001/forwards", "/api/chat/channels/Channel00002/forwards":
                    let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: String])
                    let id = try XCTUnwrap(request.url?.pathComponents.dropLast().last)
                    let key = try XCTUnwrap(body["clientMessageId"])
                    let text = try XCTUnwrap(body["text"])
                    XCTAssertEqual(body["sourceMessageId"], source.id)
                    let failing = id == "Channel00002" && !failed
                    if !failing || failure == 503 { delivered[key] = [id, text] }
                    if failing { failed = true; return (failure, Data(#"{"error":"Try again"}"#.utf8)) }
                    var forward = ChatMessage(id: "Forward00000001", channelId: id, seq: "1",
                        author: ChatAuthor(id: "me", name: "Me", isGuest: false),
                        content: ChatContent(version: 1, type: "text", text: text), createdAt: "now", clientMessageId: key)
                    forward.forward = MessageForward(message: source, seq: "1")
                    return (200, try JSONEncoder().encode(forward))
                default: throw URLError(.badURL)
                }
            }
            let chat = ChatModel(api: client())
            let dialog = NativeForwardPicker(chat: chat, message: source) { closed = true }
            dialog.load()
            await waitUntil { dialog.destinations != nil }
            XCTAssertEqual(dialog.visible.map(\.id), ["Channel00001", "Channel00002"])
            dialog.toggle("Channel00001"); dialog.toggle("Channel00002")
            dialog.search = "#DESIGN zeta"
            XCTAssertEqual(dialog.visible.map(\.id), ["Channel00002"])
            XCTAssertEqual(dialog.selected.count, 2, "Filtering must not drop a selection")
            dialog.note = String(repeating: "e\u{301}", count: 2001)
            XCTAssertFalse(dialog.canSend, "The limit is scalars, not graphemes")
            dialog.note = String(repeating: "e\u{301}", count: 2000)
            XCTAssertTrue(dialog.canSend)
            dialog.note = "  First note\n"
            dialog.send()
            await waitUntil { !dialog.sending }
            XCTAssertFalse(closed)
            XCTAssertEqual(dialog.selected, Set(["Channel00002"]))
            XCTAssertTrue(dialog.error?.contains("Forwarded to 1 destination.") == true)
            XCTAssertEqual(dialog.editable, failure == 403)
            if failure == 403 { dialog.note = "Second note" }
            dialog.send()
            await waitUntil { closed }
            XCTAssertEqual(delivered.count, 2, "Retry must not duplicate either a confirmed or ambiguously accepted forward")
            XCTAssertEqual(delivered.values.filter { $0[0] == "Channel00001" }, [["Channel00001", "First note"]])
            XCTAssertEqual(delivered.values.filter { $0[0] == "Channel00002" }, [["Channel00002", failure == 403 ? "Second note" : "First note"]])
            dialog.stop(); await chat.stop()
        }
    }

    func testActivityInboxEncodesCursorAndAcknowledgesOnlyExplicitIDs() async throws {
        let api = client()
        var requests = 0
        MockURLProtocol.handler = { request in
            requests += 1
            XCTAssertEqual(request.httpMethod, "GET")
            XCTAssertEqual(request.url?.path, "/api/notifications/inbox")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            let query = URLComponents(url: request.url!, resolvingAgainstBaseURL: false)!.queryItems!
            XCTAssertEqual(query.first { $0.name == "filter" }?.value, "mentions")
            XCTAssertEqual(query.first { $0.name == "unread" }?.value, "true")
            XCTAssertEqual(query.first { $0.name == "cursor" }?.value, "opaque+/=&?")
            XCTAssertFalse(request.url!.absoluteString.contains("+"))
            return (200, Data(#"{"items":[],"nextCursor":"opaque+/=&?","unreadCount":17}"#.utf8))
        }
        let page = try await api.activityInbox(filter: .mentions, unread: true, cursor: "opaque+/=&?")
        XCTAssertEqual(page.unreadCount, 17)
        XCTAssertEqual(page.nextCursor, "opaque+/=&?")
        XCTAssertEqual(requests, 1)
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/notifications/inbox/read")
            let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: [String]]
            XCTAssertEqual(body, ["ids": ["opaque:/item+1"]])
            return (200, Data(#"{"unreadCount":16}"#.utf8))
        }
        let read = try await api.readActivity(ids: ["opaque:/item+1"])
        XCTAssertEqual(read.unreadCount, 16)
    }

    @MainActor
    func testActivityPollingRevalidatesOlderPagesAndReadOnlyAcknowledgesOneItem() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "me", username: "me", displayName: "Me")
        XCTAssertTrue(model.activityUnreadOnly)
        model.activityUnreadOnly = false
        func page(_ ids: [String], cursor: String, date: String = "2026-11-04T12:00:00Z") throws -> Data {
            let items = ids.map { id in
                ["id": id, "kind": "reaction", "actorId": "person", "actorName": "Person", "body": "Preview",
                 "createdAt": date, "unread": true] as [String: Any]
            }
            return try JSONSerialization.data(withJSONObject: ["items": items, "nextCursor": cursor, "unreadCount": 4])
        }
        let pages = [try page(["removed", "kept"], cursor: "page2"), try page(["older"], cursor: "page3"),
                     try page(["new", "kept"], cursor: "newpage2"), try page(["displaced"], cursor: "newpage3"),
                     try page(["past"], cursor: "page4", date: "2026-11-04T11:59:59Z")]
        var gets = 0
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "GET", "Opening and polling never acknowledge entries")
            defer { gets += 1 }
            return (200, pages[gets])
        }
        await model.loadActivity(reset: true)
        await model.loadActivity(reset: false)
        await model.loadActivity(reset: true, poll: true)
        XCTAssertEqual(model.activityItems.map(\.id), ["new", "kept", "displaced", "past"],
                       "Refresh crosses timestamp ties and a removed oldest row without leaving a gap")
        XCTAssertEqual(model.activityCursor, "page4")
        XCTAssertEqual(model.activityUnread, 4)
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/notifications/inbox/read")
            let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: [String]]
            XCTAssertEqual(body, ["ids": ["kept"]])
            return (200, Data(#"{"unreadCount":3}"#.utf8))
        }
        let success = await model.readActivity(ActivityGroup(items: [model.activityItems[1]]))
        XCTAssertTrue(success)
        XCTAssertEqual(model.activityItems.map(\.unread), [true, false, true, true])
        XCTAssertEqual(model.activityUnread, 3)
        MockURLProtocol.handler = { _ in (503, Data(#"{"error":"Offline"}"#.utf8)) }
        let failed = await model.readActivity(ActivityGroup(items: [model.activityItems[0]]))
        XCTAssertFalse(failed)
        XCTAssertEqual(model.activityItems.map(\.unread), [true, false, true, true], "A failed read puts the row back")
        XCTAssertEqual(model.activityUnread, 3)
        XCTAssertNotNil(model.activityError)

        // A group is one request with all of its IDs; the count drops by its unread items.
        var posts = 0
        MockURLProtocol.handler = { request in
            posts += 1
            let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: [String]]
            XCTAssertEqual(body, ["ids": ["displaced", "past"]])
            return (200, Data(#"{"unreadCount":1}"#.utf8))
        }
        let grouped = await model.readActivity(ActivityGroup(items: Array(model.activityItems[2...3])))
        XCTAssertTrue(grouped)
        XCTAssertEqual(posts, 1)
        XCTAssertEqual(model.activityItems.map(\.unread), [true, false, false, false])
        XCTAssertEqual(model.activityUnread, 1)
        // A failed group read restores every removed row in place, and only the unread ones count.
        model.activityUnreadOnly = true
        MockURLProtocol.handler = { request in
            posts += 1
            let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: [String]]
            XCTAssertEqual(body, ["ids": ["new", "kept"]])
            return (503, Data(#"{"error":"Offline"}"#.utf8))
        }
        let failedGroup = await model.readActivity(ActivityGroup(items: Array(model.activityItems[0...1])))
        XCTAssertFalse(failedGroup)
        XCTAssertEqual(posts, 2)
        XCTAssertEqual(model.activityItems.map(\.id), ["new", "kept", "displaced", "past"])
        XCTAssertEqual(model.activityItems.map(\.unread), [true, false, false, false])
        XCTAssertEqual(model.activityUnread, 1)
    }

    func testDirectRecipientLookupReturnsPersonWithoutCreatingConversation() async throws {
        let api = client()
        var requests = 0
        MockURLProtocol.handler = { request in
            requests += 1
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/dms/lookup")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: String]
            XCTAssertEqual(body, ["username": "mira"])
            return (200, Data(#"{"id":"account00002","username":"mira","displayName":"Mira","avatarId":2}"#.utf8))
        }
        let person = try await api.lookupDirectPerson(username: "mira")
        XCTAssertEqual(person.username, "mira")
        XCTAssertEqual(person.displayName, "Mira")
        XCTAssertEqual(person.avatarId, 2)
        XCTAssertEqual(requests, 1)
        MockURLProtocol.handler = { _ in (404, Data(#"{"error":"Account not found."}"#.utf8)) }
        do {
            _ = try await api.lookupDirectPerson(username: "missing")
            XCTFail("Missing recipients must fail lookup")
        } catch let error as APIError { XCTAssertEqual(error.status, 404) }
    }

    func testSpaceVoiceActivityUsesAuthenticatedLightweightSnapshot() async throws {
        let api = client()
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "GET")
            XCTAssertEqual(request.url?.path, "/api/spaces/voice-activity")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            XCTAssertNil(request.value(forHTTPHeaderField: "x-caper-chat-token"))
            return (200, Data(#"{"spaceIds":["space0000001","space0000002"]}"#.utf8))
        }
        let snapshot = try await api.spaceVoiceActivity()
        XCTAssertEqual(snapshot.spaceIds, ["space0000001", "space0000002"])
        MockURLProtocol.handler = { _ in (200, Data(#"{"spaceIds":[]}"#.utf8)) }
        let empty = try await api.spaceVoiceActivity()
        XCTAssertTrue(empty.spaceIds.isEmpty)
        MockURLProtocol.handler = { _ in (503, Data(#"{"error":"Unavailable"}"#.utf8)) }
        do {
            _ = try await api.spaceVoiceActivity()
            XCTFail("Failed snapshots must not be accepted")
        } catch { }
    }

    func testUnreadThreadContractUsesAuthenticatedGetAndVisibleSequencePut() async throws {
        let api = client()
        let root = "root00000000001"
        let sequence = "9007199254740993"
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            if request.httpMethod == "GET" {
                XCTAssertEqual(request.url?.path, "/api/chat/channels/chan00000001/threads/unread")
                return (200, Data("{\"threads\":[{\"rootId\":\"\(root)\",\"seq\":\"\(sequence)\"}]}".utf8))
            }
            XCTAssertEqual(request.httpMethod, "PUT")
            XCTAssertEqual(request.url?.path, "/api/chat/channels/chan00000001/messages/\(root)/thread/read")
            let body = try XCTUnwrap(requestBodyData(request))
            XCTAssertEqual(try JSONSerialization.jsonObject(with: body) as? [String: String], ["seq": sequence])
            return (204, Data())
        }
        let rows = try await api.unreadThreads(channelID: "chan00000001")
        XCTAssertEqual(rows.map(\.rootId), [root])
        XCTAssertEqual(rows.map(\.seq), [sequence])
        try await api.markThreadRead(channelID: "chan00000001", rootID: root, seq: sequence)
    }

    func testUnreadThreadRejectsMalformedSequenceRatherThanClearingBadge() async throws {
        let api = client()
        MockURLProtocol.handler = { _ in
            (200, Data(#"{"threads":[{"rootId":"root00000000001","seq":"invalid"}]}"#.utf8))
        }
        do {
            _ = try await api.unreadThreads(channelID: "chan00000001")
            XCTFail("Invalid unread state must fail, not become an empty snapshot")
        } catch let error as APIError { XCTAssertEqual(error.status, 502) }
        MockURLProtocol.handler = { _ in
            XCTFail("Invalid visible sequences must never reach the server")
            return (204, Data())
        }
        do {
            try await api.markThreadRead(channelID: "chan00000001", rootID: "root00000000001", seq: "invalid")
            XCTFail("Invalid sequence accepted")
        } catch { }
    }

    @MainActor
    func testThreadReadRequiresVisibleLatestReplyAndPreservesLaterUnread() async throws {
        let channel = "chan00000001", rootID = "Message00000001"
        let reply = ChatMessage(id: "Message00000003", channelId: channel, seq: "3",
                                author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                content: ChatContent(version: 1, type: "text", text: "Reply"),
                                createdAt: "now", clientMessageId: "reply", threadRootId: rootID)
        let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [reply], cursor: "3", hasMore: false)
        var latestUnread = "3"
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            XCTAssertTrue(request.url?.path.hasSuffix("/threads/unread") == true)
            return (200, Data("{\"threads\":[{\"rootId\":\"\(rootID)\",\"seq\":\"\(latestUnread)\"}]}".utf8))
        }
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")
        chat.threadRootID = rootID
        await chat.refreshUnreadThreads()
        XCTAssertTrue(chat.threadUnread(rootID))
        chat.acknowledgeVisibleThread() // Merely opening/fetching cannot acknowledge.
        chat.visibleThreadReply = (rootID, "2")
        chat.acknowledgeVisibleThread() // A scrolled-away/old reply cannot acknowledge.
        chat.visibleThreadReply = (rootID, "3")
        chat.threadHasNewer = true
        chat.acknowledgeVisibleThread() // An older window cannot acknowledge.
        await Task.yield()
        XCTAssertTrue(chat.threadUnread(rootID))

        let started = expectation(description: "visible reply read started")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.httpMethod == "PUT" else { return false }
            held = request; started.fulfill(); return true
        }
        chat.threadHasNewer = false
        chat.acknowledgeVisibleThread()
        await fulfillment(of: [started], timeout: 2)
        latestUnread = "4"
        await chat.refreshUnreadThreads()
        held?.respond(status: 204)
        for _ in 0..<20 { await Task.yield() }
        XCTAssertEqual(chat.unreadThreads[rootID], "4", "A delayed read must not erase a later reply")
        await chat.stop()
        XCTAssertFalse(chat.threadUnread(rootID))
    }

    func testGroupDirectMessageRequests() async throws {
        let group = #"{"id":"dm0000000009","group":{"name":null,"title":"Maya, Alex","ownerId":"me","members":[{"id":"me","username":"me","displayName":"Me"},{"id":"member000001","username":"maya","displayName":"Maya"},{"id":"member000002","username":"alex","displayName":"Alex"}]},"lastSeq":"0","readSeq":"0","status":"accepted","blocked":false}"#
        var seen: [(String, String, [String: Any]?)] = []
        MockURLProtocol.handler = { request in
            let body = try requestBodyData(request).flatMap { try JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            seen.append((request.httpMethod ?? "", request.url?.path ?? "", body))
            switch (request.httpMethod, request.url?.path) {
            case ("GET", "/api/dms"):
                // Without groups=1 the server leaves groups out for older builds.
                XCTAssertEqual(URLComponents(url: request.url!, resolvingAgainstBaseURL: true)?.queryItems, [URLQueryItem(name: "groups", value: "1")])
                return (200, Data(#"{"conversations":[\#(group)]}"#.utf8))
            case ("DELETE", _): return (204, Data())
            default: return (200, Data(group.utf8))
            }
        }
        let api = client()
        let listed = try await api.directMessages()
        XCTAssertEqual(listed.first?.group?.title, "Maya, Alex")
        _ = try await api.createGroupDirectMessage(usernames: ["maya", "alex"], separate: true)
        _ = try await api.renameGroup(id: "dm0000000009", name: nil)
        _ = try await api.addGroupMembers(id: "dm0000000009", usernames: ["sam"])
        try await api.removeGroupMember(id: "dm0000000009", accountID: "member000002")
        XCTAssertEqual(seen.map { "\($0.0) \($0.1)" }, ["GET /api/dms", "POST /api/dms/groups", "PATCH /api/dms/dm0000000009/group",
                                                       "POST /api/dms/dm0000000009/members", "DELETE /api/dms/dm0000000009/members/member000002"])
        XCTAssertEqual(seen[1].2?["usernames"] as? [String], ["maya", "alex"])
        XCTAssertEqual(seen[1].2?["new"] as? Bool, true)
        XCTAssertTrue(seen[2].2?["name"] is NSNull, "clearing a name sends null, not an omitted field")
        XCTAssertEqual(seen[3].2?["usernames"] as? [String], ["sam"])
    }

    func testReleaseNotesArePublicBoundedAndPinnedToSourceRevision() async throws {
        let revision = String(repeating: "a", count: 40)
        func body(_ sha: String) -> Data {
            Data("""
            {"schema":1,"platform":"macos","revision":"\(sha)","sequence":3,"releases":[{"sequence":3,"revision":"\(sha)","publishedAt":"2026-10-11T19:00:00Z","highlights":[]}]}
            """.utf8)
        }
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "GET")
            XCTAssertEqual(request.url?.path, "/api/whats-new")
            XCTAssertEqual(URLComponents(url: request.url!, resolvingAgainstBaseURL: true)?.queryItems,
                           [URLQueryItem(name: "platform", value: "macos"), URLQueryItem(name: "revision", value: revision)])
            XCTAssertNil(request.value(forHTTPHeaderField: "authorization"))
            return (200, body(revision))
        }
        let api = client()
        let snapshot = try await api.whatsNew(platform: "macos", revision: revision)
        XCTAssertEqual(snapshot.sequence, 3)
        MockURLProtocol.handler = { _ in (200, body(String(repeating: "b", count: 40))) }
        do { _ = try await api.whatsNew(platform: "macos", revision: revision); XCTFail("Wrong revision must fail") } catch { }
        MockURLProtocol.handler = { _ in (200, Data(repeating: 32, count: WhatsNewSnapshot.maximumBytes + 1)) }
        do { _ = try await api.whatsNew(platform: "macos", revision: revision); XCTFail("Oversized response must fail") } catch { }
    }

    @MainActor
    func testSwitchingConversationsKeepsEachUnsentDraftUntilSignOut() async throws {
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            guard let url = request.url, url.path.hasSuffix("/messages"), let channel = url.pathComponents.dropLast().last else {
                throw URLError(.badURL)
            }
            return (200, chatHistory(channel, sequences: [], cursor: 0, hasMore: false))
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: "chan00000001", displayName: "Me")
        chat.draft = "first draft"
        await chat.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(chat.draft, "", "drafts belong to one conversation")
        chat.draft = "second draft"
        await chat.open(channelID: "chan00000001", displayName: "Me")
        XCTAssertEqual(chat.draft, "first draft")
        chat.draft = ""
        await chat.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(chat.draft, "second draft")
        await chat.open(channelID: "chan00000001", displayName: "Me")
        XCTAssertEqual(chat.draft, "", "a cleared draft stays cleared")
        await chat.stop()
        await chat.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(chat.draft, "second draft", "leaving the conversation view keeps drafts")
        await chat.stop(discardingDrafts: true)
        await chat.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(chat.draft, "", "signing out discards drafts")
    }

    @MainActor
    func testServerDraftsReplaceCleanComposersAndLocalEditsSaveOnFlush() async throws {
        var saves: [[String: String]] = []
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            if request.url?.path == "/api/drafts", request.httpMethod == "PUT" {
                let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: String])
                saves.append(body)
                let root: Any = body["threadRootId"].map { $0 as Any } ?? NSNull()
                let saved: [String: Any] = ["channelId": body["channelId"] ?? "", "threadRootId": root,
                                            "text": body["text"] ?? "", "updatedAt": "2026-11-27T18:00:0\(saves.count).000000Z"]
                return (200, try JSONSerialization.data(withJSONObject: saved))
            }
            guard let url = request.url, url.path.hasSuffix("/messages"), let channel = url.pathComponents.dropLast().last else {
                throw URLError(.badURL)
            }
            return (200, chatHistory(channel, sequences: [], cursor: 0, hasMore: false))
        }
        let suite = "DraftSync.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let chat = ChatModel(api: client())
        chat.draftDefaults = defaults
        chat.viewerAccountID = { "alice" }
        await chat.open(channelID: "chan00000001", displayName: "Me")
        XCTAssertTrue(saves.isEmpty, "restoring a conversation is not an edit")

        func server(_ channel: String, _ root: String?, _ text: String, _ at: String) -> ServerDraft {
            ServerDraft(channelId: channel, threadRootId: root, text: text, updatedAt: at)
        }
        chat.receiveServerDraft(server("chan00000001", nil, "from web", "2026-11-27T17:00:01.000000Z"))
        XCTAssertEqual(chat.draft, "from web", "the open composer shows it")
        chat.receiveServerDraft(server("chan00000001", nil, "stale", "2026-11-27T17:00:00.000000Z"))
        XCTAssertEqual(chat.draft, "from web", "an older draft is ignored")
        chat.receiveServerDraft(server("chan00000002", nil, "elsewhere", "2026-11-27T17:00:02.000000Z"))
        chat.receiveServerDraft(server("chan00000001", "root00000001", "a reply", "2026-11-27T17:00:02.000000Z"))

        chat.draft = "typed here"
        chat.receiveServerDraft(server("chan00000001", nil, "from phone", "2026-11-27T17:30:00.000000Z"))
        XCTAssertEqual(chat.draft, "typed here", "a dirty draft keeps its local edit")
        chat.flushDraftSaves()
        for _ in 0..<200 where saves.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(saves.first, ["channelId": "chan00000001", "text": "typed here"], "leaving or backgrounding saves at once")
        // The save's own echo changes nothing.
        chat.receiveServerDraft(server("chan00000001", nil, "typed here", "2026-11-27T18:00:01.000000Z"))
        XCTAssertEqual(chat.draft, "typed here")

        await chat.openThread("root00000001")
        XCTAssertEqual(chat.threadDraft, "a reply", "a thread reply applied while closed")
        await chat.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(chat.draft, "elsewhere")
        XCTAssertEqual(saves.count, 1, "applied drafts are not saved back")
        await chat.stop(discardingDrafts: true)
    }

    @MainActor
    func testSyncedFilesShowAsTilesAndRemovingOneSavesWithoutCancellingIt() async throws {
        var saves: [[String: Any]] = []
        var cancels: [String] = []
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            if let path = request.url?.path, path.hasSuffix("/cancel") { cancels.append(path); return (204, Data()) }
            if request.url?.path == "/api/drafts", request.httpMethod == "PUT" {
                saves.append(try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: Any]))
                let saved: [String: Any] = ["channelId": "chan00000001", "threadRootId": NSNull(), "text": "", "attachments": [Any](),
                                            "updatedAt": "2026-11-27T19:00:00.000000Z"]
                return (200, try JSONSerialization.data(withJSONObject: saved))
            }
            guard let url = request.url, url.path.hasSuffix("/messages"), let channel = url.pathComponents.dropLast().last else {
                throw URLError(.badURL)
            }
            return (200, chatHistory(channel, sequences: [], cursor: 0, hasMore: false))
        }
        let suite = "DraftSync.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let chat = ChatModel(api: client())
        chat.draftDefaults = defaults
        chat.viewerAccountID = { "alice" }
        await chat.open(channelID: "chan00000001", displayName: "Me")

        let photo = ChatAttachment(id: "Asset0000001", kind: .image, contentType: "image/webp", name: "photo.webp", size: 10,
                                   url: "https://cdn.caper.invalid/photo?exp=2", spoiler: true)
        var listed = ServerDraft(channelId: "chan00000001", threadRootId: nil, text: "", updatedAt: "2026-11-27T18:00:00.000000Z")
        listed.attachments = [photo]
        chat.receiveServerDraft(listed)
        let tile = try XCTUnwrap(chat.attachmentDrafts.first, "a server draft's file shows in the open composer")
        XCTAssertTrue(tile.synced)
        XCTAssertEqual(tile.attachment?.id, "Asset0000001")
        XCTAssertTrue(tile.spoiler)
        XCTAssertTrue(chat.canSubmit, "it sends by its ID, with no upload")
        XCTAssertTrue(saves.isEmpty, "applying a server draft is not an edit")

        chat.removeAttachmentDraft(id: tile.id)
        XCTAssertTrue(chat.attachmentDrafts.isEmpty)
        for _ in 0..<200 where saves.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(saves.first?["attachmentIds"] as? [String], [], "removing it saves the draft without it")
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertTrue(cancels.isEmpty, "a file another device picked is never cancelled here")
        await chat.stop(discardingDrafts: true)
    }

    @MainActor
    func testDraftsAndThreadRepliesSurviveARelaunchPerAccountUntilLogout() async throws {
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            guard let url = request.url, url.path.hasSuffix("/messages"), let channel = url.pathComponents.dropLast().last else {
                throw URLError(.badURL)
            }
            return (200, chatHistory(channel, sequences: [], cursor: 0, hasMore: false))
        }
        let suite = "SavedDrafts.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        func launch(_ account: String) -> ChatModel {
            let chat = ChatModel(api: client())
            chat.draftDefaults = defaults
            chat.viewerAccountID = { account }
            return chat
        }
        let first = launch("alice")
        await first.open(channelID: "chan00000001", displayName: "Me")
        first.draft = "kept"
        await first.openThread("root00000001")
        first.threadDraft = "a reply"
        await first.open(channelID: "chan00000002", displayName: "Me")
        first.draft = "open when quit"
        // Quitting resigns active first, which flushes saves still waiting out
        // their keystroke throttle (`applicationActivityChanged(active: false)`).
        first.flushDraftSaves()

        let relaunched = launch("alice")
        await relaunched.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(relaunched.draft, "open when quit", "the open conversation's draft is saved too")
        await relaunched.open(channelID: "chan00000001", displayName: "Me")
        XCTAssertEqual(relaunched.draft, "kept")
        await relaunched.openThread("root00000001")
        XCTAssertEqual(relaunched.threadDraft, "a reply")
        relaunched.draft = ""

        let other = launch("bob")
        await other.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(other.draft, "", "another account never sees them")

        let sent = launch("alice")
        await sent.open(channelID: "chan00000001", displayName: "Me")
        XCTAssertEqual(sent.draft, "", "a cleared draft stays cleared")
        await sent.stop(discardingDrafts: true)
        let afterLogout = launch("alice")
        await afterLogout.open(channelID: "chan00000002", displayName: "Me")
        XCTAssertEqual(afterLogout.draft, "", "logout removes the saved drafts")
        XCTAssertNil(defaults.data(forKey: SavedDrafts.key(accountID: "alice")))
    }

    @MainActor
    func testRepeatThreadOpenKeepsPendingLoadAndReusesPaginationUntilHistoryReset() async throws {
        let channel = "chan00000001"
        let author = ChatAuthor(id: "other", name: "Other", isGuest: false)
        let root = ChatMessage(id: "Message00000001", channelId: channel, seq: "1", author: author,
                               content: ChatContent(version: 1, type: "text", text: "Parent"), createdAt: "now", clientMessageId: "root")
        let latest = ChatMessage(id: "Message00000003", channelId: channel, seq: "3", author: author,
                                 content: ChatContent(version: 1, type: "text", text: "Latest reply"), createdAt: "now", clientMessageId: "latest", threadRootId: root.id)
        let older = ChatMessage(id: "Message00000002", channelId: channel, seq: "2", author: author,
                                content: ChatContent(version: 1, type: "text", text: "Older reply"), createdAt: "now", clientMessageId: "older", threadRootId: root.id)
        let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [root], cursor: "3", hasMore: false)
        let started = expectation(description: "initial thread request started")
        var held: MockURLProtocol?
        var threadRequests = 0
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path.hasSuffix("/thread") == true, held == nil else { return false }
            threadRequests += 1; held = request; started.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            guard request.url?.path.hasSuffix("/thread") == true else { throw URLError(.badURL) }
            threadRequests += 1
            XCTAssertEqual(request.url?.query, "before=3")
            return (200, try JSONEncoder().encode(ThreadHistory(root: root, messages: [older], cursor: "3", hasMore: false, hasNewer: false)))
        }
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")
        let opening = Task { await chat.openThread(root.id) }
        await fulfillment(of: [started], timeout: 2)
        await chat.openThread(root.id)
        XCTAssertEqual(threadRequests, 1)
        XCTAssertTrue(chat.threadLoading)
        held?.respond(status: 200, data: try JSONEncoder().encode(ThreadHistory(root: root, messages: [latest], cursor: "3", hasMore: true, hasNewer: false)))
        await opening.value
        chat.threadDraft = "Keep this draft"
        await chat.openThread(root.id)
        XCTAssertEqual(threadRequests, 1)
        await chat.loadThread(older: true)
        XCTAssertEqual(threadRequests, 2)
        chat.closeThread()
        await chat.openThread(root.id)
        XCTAssertEqual(threadRequests, 2)
        XCTAssertFalse(chat.threadLoading)
        XCTAssertFalse(chat.threadHasMore)
        XCTAssertEqual(chat.threadDraft, "Keep this draft")
        XCTAssertEqual(chat.messages.filter { $0.threadRootId == root.id }.map(\.id), [older.id, latest.id])
        // A new authorized history replaces reply rows and must discard their cache.
        await chat.preview(history: history)
        MockURLProtocol.handler = { request in
            // Opening also reads the thread's follow state; only history counts.
            guard request.url?.path.hasSuffix("/thread") == true else { throw URLError(.badURL) }
            threadRequests += 1
            return (200, try JSONEncoder().encode(ThreadHistory(root: root, messages: [], cursor: "3", hasMore: false, hasNewer: false)))
        }
        await chat.openThread(root.id)
        XCTAssertEqual(threadRequests, 3)
        XCTAssertTrue(chat.messages.allSatisfy { $0.threadRootId == nil })
        await chat.stop()
    }

    func testReactionPUTUsesChatTokenBodyAndFifteenCharacterMessageID() async throws {
        let channel = "Channel12345"
        let message = "Message00000001"
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "PUT")
            XCTAssertEqual(request.url?.path, "/api/chat/channels/\(channel)/messages/\(message)/reactions")
            XCTAssertEqual(request.value(forHTTPHeaderField: "x-caper-chat-token"), "chat-secret")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            var bodyData = request.httpBody ?? Data()
            // URLSession may turn the body into a stream before URLProtocol sees it.
            if let stream = request.httpBodyStream {
                stream.open()
                defer { stream.close() }
                var buffer = [UInt8](repeating: 0, count: 1_024)
                while true {
                    let count = stream.read(&buffer, maxLength: buffer.count)
                    guard count >= 0 else { throw stream.streamError ?? URLError(.cannotDecodeRawData) }
                    if count == 0 { break }
                    bodyData.append(contentsOf: buffer.prefix(count))
                }
            }
            let body = try XCTUnwrap(JSONSerialization.jsonObject(with: bodyData) as? [String: Any])
            XCTAssertEqual(body["emoji"] as? String, "👍")
            XCTAssertEqual(body["active"] as? Bool, true)
            return (200, Data("""
            {"type":"message.reactions","schemaVersion":1,"channelId":"\(channel)","seq":"9","messageId":"\(message)","reactions":[{"emoji":"👍","authorIds":["self"]}]}
            """.utf8))
        }
        let event = try await client().setReaction(channelID: channel, messageID: message, sessionToken: "chat-secret", emoji: "👍", active: true)
        XCTAssertEqual(event.seq, "9")
        do {
            _ = try await client().setReaction(channelID: channel, messageID: "only-twelve1", sessionToken: "chat-secret", emoji: "👍", active: true)
            XCTFail("Expected local message ID rejection")
        } catch let error as APIError { XCTAssertEqual(error.status, 400) }
    }

    func testReactorsGETUsesAccountAuthorizationAndRejectsAnotherMessage() async throws {
        let channel = "Channel12345"
        let message = "Message00000001"
        var routes: [String] = []
        MockURLProtocol.handler = { request in
            routes.append("\(request.httpMethod ?? "") \(request.url?.path ?? "")")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            XCTAssertNil(request.value(forHTTPHeaderField: "x-caper-chat-token"), "who reacted needs no chat session")
            return (200, Data("""
            {"messageId":"\(message)","reactionSeq":"12","reactions":[{"emoji":"👍","authors":[{"id":"bob","username":"bob","displayName":"Bob B","avatarId":101},{"id":"alice","username":null,"displayName":null,"avatarId":100}]}]}
            """.utf8))
        }
        let list = try await client().reactors(channelID: channel, messageID: message)
        XCTAssertEqual(routes, ["GET /api/chat/channels/\(channel)/messages/\(message)/reactions"])
        XCTAssertEqual(list.reactions.first?.authors.map(\.name), ["Bob B", "Someone"])
        do {
            _ = try await client().reactors(channelID: channel, messageID: "Message00000002")
            XCTFail("A list for another message must be rejected")
        } catch let error as APIError { XCTAssertEqual(error.status, 502) }
        do {
            _ = try await client().reactors(channelID: channel, messageID: "only-twelve1")
            XCTFail("Expected local message ID rejection")
        } catch let error as APIError { XCTAssertEqual(error.status, 400) }
    }

    @MainActor
    func testReactorListsAreCachedByReactionSequenceAndRefetchedAfterChanges() async throws {
        let channel = "chan00000001"
        let messageID = "Message00000001"
        var reactorRequests = 0
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages/\(messageID)/reactions" where request.httpMethod == "GET":
                reactorRequests += 1
                if reactorRequests == 3 { return (500, Data(#"{"error":"unavailable"}"#.utf8)) }
                let third = reactorRequests == 1 ? "" : #",{"id":"third","username":"third","displayName":"Third T","avatarId":4}"#
                return (200, Data("""
                {"messageId":"\(messageID)","reactionSeq":"\(reactorRequests)","reactions":[{"emoji":"👍","authors":[{"id":"other","username":"other","displayName":"Other O","avatarId":3}\(third)]}]}
                """.utf8))
            default: throw URLError(.badURL)
            }
        }
        let message = ChatMessage(id: messageID, channelId: channel, seq: "1",
                                  author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                  content: ChatContent(version: 1, type: "text", text: "Hello"), createdAt: "now",
                                  clientMessageId: "client", reactions: [MessageReaction(emoji: "👍", authorIds: ["other"])],
                                  reactionSeq: "1")
        let history = ChatHistory(space: HistoryIdentity(id: "Space1234567", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [message], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")
        let other = ReactorPerson(id: "other", username: "other", displayName: "Other O", avatarId: 3)
        let third = ReactorPerson(id: "third", username: "third", displayName: "Third T", avatarId: 4)

        XCTAssertEqual(chat.reactorsState(for: chat.messages[0], emoji: "👍", viewerID: "self"),
                       .loaded([ReactorPerson(id: "other", displayName: "Other")]),
                       "a reactor who wrote in the loaded history is named before the list loads")
        _ = await chat.requestReactors(messageID: messageID)?.value
        XCTAssertEqual(chat.reactorsState(for: chat.messages[0], emoji: "👍", viewerID: "self"), .loaded([other]))
        XCTAssertNil(chat.requestReactors(messageID: messageID), "an unchanged reaction sequence reuses the list")
        XCTAssertEqual(reactorRequests, 1)

        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "2",
                      "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["other", "third"]]]],
                     generation: 1, channelID: channel)
        XCTAssertEqual(chat.messages[0].reactionSeq, "2")
        XCTAssertEqual(chat.reactorsState(for: chat.messages[0], emoji: "👍", viewerID: "self"), .loading,
                       "a stale list cannot name the new reactor and is refetched")
        _ = await chat.requestReactors(messageID: messageID)?.value
        XCTAssertEqual(reactorRequests, 2)
        XCTAssertEqual(chat.reactorsState(for: chat.messages[0], emoji: "👍", viewerID: "self"), .loaded([other, third]))

        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "3",
                      "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["other", "third", "fourth"]]]],
                     generation: 1, channelID: channel)
        _ = await chat.requestReactors(messageID: messageID)?.value
        XCTAssertEqual(reactorRequests, 3)
        XCTAssertEqual(chat.reactorsState(for: chat.messages[0], emoji: "👍", viewerID: "self"), .failed)
        await chat.stop()
        XCTAssertNil(chat.requestReactors(messageID: messageID), "a stopped chat has no message to load")
    }

    func testChatSessionIsReusedPerSignInAndReplacedOnlyAfter401OrRename() async throws {
        var sessions = 0
        var reactionStatus = 403
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                sessions += 1
                return (200, Data(#"{"token":"chat-\#(sessions)","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/Channel12345/messages/Message00000001/reactions":
                return (reactionStatus, Data(#"{"error":"this person isn't accepting direct messages","code":"dm_not_accepted"}"#.utf8))
            case "/api/account/profile":
                return (200, Data(#"{"id":"self","username":"me","displayName":"Renamed"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let api = client()
        let react = { () async -> APIError? in
            do {
                _ = try await api.setReaction(channelID: "Channel12345", messageID: "Message00000001",
                                              sessionToken: "chat-1", emoji: "👍", active: true)
                return nil
            } catch { return error as? APIError }
        }
        let first = try await api.chatSession(name: "Me")
        let forward = try await api.chatSession(name: "Forward")
        XCTAssertEqual(first.token, "chat-1")
        XCTAssertEqual(forward.token, "chat-1", "opening another conversation reuses the session")
        let refusal = await react()
        XCTAssertEqual(refusal?.code, "dm_not_accepted")
        let kept = try await api.chatSession(name: "Me")
        XCTAssertEqual(kept.token, "chat-1", "a block refusal is not an invalid session")
        reactionStatus = 401
        _ = await react()
        let replaced = try await api.chatSession(name: "Me")
        XCTAssertEqual(replaced.token, "chat-2")
        _ = try await api.updateProfile(username: "me", displayName: "Renamed")
        let renamed = try await api.chatSession(name: "Renamed")
        XCTAssertEqual(renamed.token, "chat-3", "a rename mints a session with the new author name")
        XCTAssertEqual(sessions, 3)
    }

    func testPinPUTUsesChatTokenAndDecodesMessagePayload() async throws {
        let channel = "Channel12345", message = "Message00000001"
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "PUT")
            XCTAssertEqual(request.url?.path, "/api/chat/channels/\(channel)/messages/\(message)/pin")
            XCTAssertEqual(request.value(forHTTPHeaderField: "x-caper-chat-token"), "chat-secret")
            let body = try XCTUnwrap(try requestBodyData(request))
            XCTAssertEqual((try JSONSerialization.jsonObject(with: body) as? [String: Bool])?["active"], true)
            return (200, Data("""
            {"type":"message.pin","schemaVersion":1,"channelId":"\(channel)","seq":"9","message":{"id":"\(message)","channelId":"\(channel)","seq":"2","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":"old row"},"createdAt":"now","clientMessageId":"c2","pin":{"author":{"id":"p","name":"Pinner","isGuest":false},"createdAt":"now"},"pinSeq":"9"}}
            """.utf8))
        }
        let event = try await client().setPin(channelID: channel, messageID: message, sessionToken: "chat-secret", active: true)
        XCTAssertEqual(event.message.seq, "2", "pinning retains original creation sequence")
        XCTAssertEqual(event.message.pinSeq, event.seq)
        XCTAssertEqual(event.message.pin?.author.name, "Pinner")
    }

    func testMessageDELETEUsesChatTokenWithoutBodyAndReturnsTombstone() async throws {
        let channel = "Channel12345", message = "Message00000001"
        func respond(deletedAt: String?) {
            MockURLProtocol.handler = { request in
                XCTAssertEqual(request.httpMethod, "DELETE")
                XCTAssertEqual(request.url?.path, "/api/chat/channels/\(channel)/messages/\(message)")
                XCTAssertEqual(request.value(forHTTPHeaderField: "x-caper-chat-token"), "chat-secret")
                XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
                XCTAssertTrue(try requestBodyData(request)?.isEmpty ?? true)
                let marker = deletedAt.map { #","deletedAt":"\#($0)""# } ?? ""
                return (200, Data("""
                {"id":"\(message)","channelId":"\(channel)","seq":"2","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":""},"createdAt":"now","clientMessageId":"c2","revision":3,"editedAt":"2026-10-18T00:00:00.123Z","editSeq":"9","attachmentsSeq":"9"\(marker)}
                """.utf8))
            }
        }
        respond(deletedAt: "2026-10-18T00:00:00.123Z")
        let tombstone = try await client().deleteMessage(channelID: channel, messageID: message, sessionToken: "chat-secret")
        XCTAssertEqual(tombstone.deletedAt, "2026-10-18T00:00:00.123Z")
        XCTAssertTrue(tombstone.isDeleted)
        XCTAssertEqual(tombstone.content.text, "")
        XCTAssertEqual(tombstone.revision, 3)
        XCTAssertEqual(tombstone.attachmentsSeq, "9")
        // An empty message that is not a tombstone is not a valid answer.
        respond(deletedAt: nil)
        do {
            _ = try await client().deleteMessage(channelID: channel, messageID: message, sessionToken: "chat-secret")
            XCTFail("Expected an invalid deletion")
        } catch let error as APIError { XCTAssertEqual(error.status, 502) }
        MockURLProtocol.handler = { _ in (403, Data(#"{"error":"only the author can delete this message"}"#.utf8)) }
        do {
            _ = try await client().deleteMessage(channelID: channel, messageID: message, sessionToken: "chat-secret")
            XCTFail("Expected the server's refusal")
        } catch let error as APIError {
            XCTAssertEqual(error.status, 403)
            XCTAssertEqual(error.message, "only the author can delete this message")
        }
        do {
            _ = try await client().deleteMessage(channelID: channel, messageID: "only-twelve1", sessionToken: "chat-secret")
            XCTFail("Expected local message ID rejection")
        } catch let error as APIError { XCTAssertEqual(error.status, 400) }
    }

    func testHistoryDefaultsMissingPinnedMessagesToEmpty() throws {
        let history = try JSONDecoder().decode(ChatHistory.self, from: chatHistory("Channel12345", sequences: [1], cursor: 1, hasMore: false))
        XCTAssertEqual(history.pinnedMessages.count, 0)
    }

    @MainActor
    private func waitUntil(_ predicate: @escaping @MainActor () -> Bool) async {
        for _ in 0..<100 where !predicate() { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(predicate(), "timed out waiting for chat recovery")
    }

    func testSpacesResponseDefaultsMissingInvitationsToEmpty() throws {
        let response = try JSONDecoder().decode(SpacesResponse.self, from: Data(#"{"spaces":[],"limits":{"ownedSpaces":2,"totalSpaces":5,"channelsPerSpace":10}}"#.utf8))
        XCTAssertEqual(response.invitations, [])
    }

    func testChannelAndDetailDecodeLegacyAndMembershipFields() throws {
        let legacy = try JSONDecoder().decode(Channel.self, from: Data(#"{"id":"Chan12345678","spaceId":"Space1234567","name":"general","private":false}"#.utf8))
        XCTAssertTrue(legacy.joined)
        let detail = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"channels":[{"id":"Chan12345678","spaceId":"Space1234567","name":"lobby","private":false,"joined":false}],"members":[],"channelInvitations":[{"channel":{"id":"Priv12345678","spaceId":"Space1234567","name":"private","private":true,"joined":false},"inviter":{"username":"host","displayName":"Host"}}]}"#.utf8))
        XCTAssertFalse(detail.channels[0].joined)
        XCTAssertEqual(detail.channelInvitations.first?.inviter.username, "host")
        let oldDetail = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"channels":[],"members":[]}"#.utf8))
        XCTAssertTrue(oldDetail.channelInvitations.isEmpty)
    }

    func testChannelMembershipAndInvitationRoutes() async throws {
        var routes: [String] = []
        MockURLProtocol.handler = { request in
            routes.append("\(request.httpMethod!) \(request.url!.path)")
            if request.httpMethod == "POST" { return (200, Data(#"{"id":"Chan12345678","spaceId":"Space1234567","name":"general","private":false,"joined":true}"#.utf8)) }
            return (204, Data())
        }
        let api = client()
        _ = try await api.joinChannel(spaceID: "Space1234567", channelID: "Chan12345678")
        try await api.leaveChannel(spaceID: "Space1234567", channelID: "Chan12345678")
        _ = try await api.acceptChannelInvitation(spaceID: "Space1234567", channelID: "Chan12345678")
        try await api.declineChannelInvitation(spaceID: "Space1234567", channelID: "Chan12345678")
        XCTAssertEqual(routes, [
            "POST /api/spaces/Space1234567/channels/Chan12345678/membership",
            "DELETE /api/spaces/Space1234567/channels/Chan12345678/membership",
            "POST /api/spaces/Space1234567/channels/Chan12345678/invitation",
            "DELETE /api/spaces/Space1234567/channels/Chan12345678/invitation",
        ])
    }

    func testInvitationDecodesInviterAndLegacyMetadata() throws {
        let legacy = try JSONDecoder().decode(Space.self, from: Data(#"{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"}"#.utf8))
        XCTAssertNil(legacy.inviter)
        let invitation = try JSONDecoder().decode(Space.self, from: Data(#"{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567","inviter":{"username":"host_user","displayName":"Space Host"}}"#.utf8))
        XCTAssertEqual(invitation.inviter?.username, "host_user")
        XCTAssertEqual(invitation.inviter?.displayName, "Space Host")
    }

    func testInvitationMembershipEndpoints() async throws {
        let spaceID = "Space1234567"
        let userID = "Member123456"
        var requests: [String] = []
        MockURLProtocol.handler = { request in
            requests.append("\(request.httpMethod ?? "") \(request.url!.path)")
            switch (request.httpMethod, request.url?.path) {
            case ("GET", "/api/spaces/\(spaceID)/invitations"):
                return (200, Data(#"{"members":[]}"#.utf8))
            case ("POST", "/api/spaces/\(spaceID)/invitation"):
                return (200, Data(#"{"id":"Space1234567","name":"Invited","ownerId":"Owner1234567"}"#.utf8))
            default: return (204, Data())
            }
        }
        let api = client()
        let pending = try await api.spaceInvitations(spaceID: spaceID)
        let accepted = try await api.acceptSpaceInvitation(spaceID: spaceID)
        XCTAssertEqual(pending, [])
        XCTAssertEqual(accepted.name, "Invited")
        try await api.declineSpaceInvitation(spaceID: spaceID)
        try await api.cancelSpaceInvitation(spaceID: spaceID, userID: userID)
        XCTAssertEqual(requests, [
            "GET /api/spaces/\(spaceID)/invitations",
            "POST /api/spaces/\(spaceID)/invitation",
            "DELETE /api/spaces/\(spaceID)/invitation",
            "DELETE /api/spaces/\(spaceID)/invitations/\(userID)",
        ])
    }

    func testDefaultInviteLinkPostsNoBodyAndDecodesExistingLink() async throws {
        let json = #"{"code":"aB3dE5gH9k","channel":null,"createdBy":{"username":"owner","displayName":"Owner"},"uses":12,"maxUses":100,"expiresAt":"2026-10-27T12:00:00Z","createdAt":"2026-10-11T12:00:00Z"}"#
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/spaces/Space1234567/invite-links/default")
            XCTAssertNil(request.url?.query)
            XCTAssertNil(try requestBodyData(request))
            return (200, Data(json.utf8))
        }
        let api = client()
        let first = try await api.defaultInviteLink(spaceID: "Space1234567")
        let reopened = try await api.defaultInviteLink(spaceID: "Space1234567")
        XCTAssertEqual(first, reopened)
        XCTAssertNil(first.channel)
        XCTAssertEqual(first.uses, 12)
        XCTAssertEqual(first.maxUses, 100)
        XCTAssertEqual(first.createdAt, "2026-10-11T12:00:00Z")
        XCTAssertEqual(first.expiresAt, "2026-10-27T12:00:00Z")
    }

    func testSelectedInviteChannelPostsQueryWithoutBodyAndDecodesActualChannel() async throws {
        let json = #"{"code":"aB3dE5gH9k","channel":{"id":"Channel12345","name":"feedback"},"createdBy":{"username":"owner","displayName":"Owner"},"uses":12,"maxUses":100,"expiresAt":"2026-11-14T12:00:00Z","createdAt":"2026-10-15T12:00:00Z"}"#
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/spaces/Space1234567/invite-links/default")
            XCTAssertEqual(request.url?.query, "channelId=Channel12345")
            XCTAssertNil(try requestBodyData(request))
            return (200, Data(json.utf8))
        }
        let api = client()
        let first = try await api.defaultInviteLink(spaceID: "Space1234567", channelID: "Channel12345")
        let reused = try await api.defaultInviteLink(spaceID: "Space1234567", channelID: "Channel12345")
        XCTAssertEqual(first, reused)
        XCTAssertEqual(first.channel?.id, "Channel12345")
        XCTAssertEqual(first.channel?.name, "feedback")
        XCTAssertEqual(first.maxUses, 100)
    }

    func testRegenerateInviteLinkPostsSelectedCodeWithoutBody() async throws {
        let json = #"{"code":"NewLink1234","channel":{"id":"Channel12345","name":"feedback"},"createdBy":{"username":"owner","displayName":"Owner"},"uses":0,"maxUses":100,"expiresAt":"2026-11-14T12:00:00Z","createdAt":"2026-10-15T12:00:00Z"}"#
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "POST")
            XCTAssertEqual(request.url?.path, "/api/spaces/Space1234567/invite-links/aB3dE5gH9k/regenerate")
            XCTAssertNil(try requestBodyData(request))
            return (201, Data(json.utf8))
        }
        let link = try await client().regenerateInviteLink(spaceID: "Space1234567", code: "aB3dE5gH9k")
        XCTAssertEqual(link.code, "NewLink1234")
        XCTAssertEqual(link.maxUses, 100)
        XCTAssertEqual(link.uses, 0)
        XCTAssertEqual(link.channel?.id, "Channel12345")
    }

    func testSpaceMemberPageSendsCursorAndSearch() async throws {
        var queries: [[URLQueryItem]] = []
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.httpMethod, "GET")
            XCTAssertEqual(request.url?.path, "/api/spaces/Space1234567/members")
            XCTAssertFalse(request.url!.absoluteString.contains("+"))
            queries.append(URLComponents(url: request.url!, resolvingAgainstBaseURL: false)!.queryItems ?? [])
            return (200, Data(#"{"members":[{"id":"Member123456","username":"zed","displayName":"Zed","owner":false}],"next":"zed","memberCount":801}"#.utf8))
        }
        let api = client()
        let page = try await api.spaceMemberPage(spaceID: "Space1234567", after: "user199")
        XCTAssertEqual(page.members.map(\.username), ["zed"])
        XCTAssertEqual(page.next, "zed")
        XCTAssertEqual(page.memberCount, 801)
        _ = try await api.spaceMemberPage(spaceID: "Space1234567", query: "a+b c")
        XCTAssertEqual(queries.count, 2)
        XCTAssertEqual(queries[0].map(\.name), ["after"])
        XCTAssertEqual(queries[0].first?.value, "user199")
        XCTAssertEqual(queries[1].map(\.name), ["q"])
        XCTAssertEqual(queries[1].first?.value, "a+b c")
    }

    func testInviteLinkEndpoints() async throws {
        let spaceID = "Space1234567"
        let code = "aB3dE5gH9k"
        let link = #"{"code":"aB3dE5gH9k","channel":{"id":"Channel12345","name":"feedback"},"createdBy":{"username":"owner","displayName":"Owner","avatarId":2},"uses":0,"maxUses":10,"expiresAt":"2026-10-18T12:00:00.123456Z","createdAt":"2026-10-11T12:00:00.123456Z"}"#
        var requests: [String] = []
        var bodies: [String] = []
        MockURLProtocol.handler = { request in
            requests.append("\(request.httpMethod ?? "") \(request.url!.path)")
            if let body = try requestBodyData(request) { bodies.append(String(decoding: body, as: UTF8.self)) }
            switch (request.httpMethod, request.url?.path) {
            case ("GET", "/api/invites/\(code)"):
                return (200, Data(#"{"code":"aB3dE5gH9k","space":{"name":"Studio"},"channel":null,"inviter":{"username":"owner","displayName":"Owner","avatarId":2},"memberCount":3,"expiresAt":null,"alreadyMember":true}"#.utf8))
            case ("POST", "/api/invites/\(code)/join"):
                return (200, Data(#"{"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"channelId":null,"joined":true}"#.utf8))
            case ("GET", "/api/spaces/\(spaceID)/invite-links"):
                return (200, Data(#"{"links":[\#(link)]}"#.utf8))
            case ("POST", "/api/spaces/\(spaceID)/invite-links"):
                return (201, Data(link.utf8))
            default: return (204, Data())
            }
        }
        let api = client()
        let preview = try await api.invitePreview(code: code)
        XCTAssertEqual(preview.space.name, "Studio")
        XCTAssertNil(preview.channel)
        XCTAssertEqual(preview.memberCount, 3)
        XCTAssertEqual(preview.alreadyMember, true)
        XCTAssertEqual(InviteLinks.membersLine(preview), "You’re already a member, along with 2 others")
        XCTAssertEqual(InviteLinks.invitedLine(preview).map(\.text).joined(), "Owner invited you.")
        let joined = try await api.joinInvite(code: code)
        XCTAssertEqual(joined.space.id, spaceID)
        XCTAssertTrue(joined.joined)
        let links = try await api.inviteLinks(spaceID: spaceID)
        XCTAssertEqual(links.map(\.code), [code])
        XCTAssertEqual(links.first?.channel?.name, "feedback")
        let created = try await api.createInviteLink(spaceID: spaceID, channelID: "Channel12345", maxAge: 604_800, maxUses: nil)
        XCTAssertEqual(created.maxUses, 10)
        _ = try await api.createInviteLink(spaceID: spaceID, channelID: nil, maxAge: nil, maxUses: 5)
        try await api.revokeInviteLink(spaceID: spaceID, code: code)
        XCTAssertEqual(requests, [
            "GET /api/invites/\(code)",
            "POST /api/invites/\(code)/join",
            "GET /api/spaces/\(spaceID)/invite-links",
            "POST /api/spaces/\(spaceID)/invite-links",
            "POST /api/spaces/\(spaceID)/invite-links",
            "DELETE /api/spaces/\(spaceID)/invite-links/\(code)",
        ])
        let sent = try bodies.map { try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        XCTAssertEqual(sent.count, 2)
        XCTAssertEqual(sent[0]?["channelId"] as? String, "Channel12345")
        XCTAssertEqual(sent[0]?["maxAge"] as? Int, 604_800)
        XCTAssertNil(sent[0]?["maxUses"] as? Int)
        XCTAssertNil(sent[1]?["channelId"] as? String)
        XCTAssertNil(sent[1]?["maxAge"] as? Int)
        XCTAssertEqual(sent[1]?["maxUses"] as? Int, 5)

        // A malformed code never reaches the server and reads as a dead link.
        do { _ = try await api.invitePreview(code: "ab"); XCTFail("Expected a rejected code") }
        catch let error as APIError { XCTAssertEqual(error.status, 404) }
        XCTAssertEqual(requests.count, 6)
    }

    func testInviteUsernameNormalizationAndValidation() {
        XCTAssertEqual(WorkspaceValidation.normalizeUsername(" Alice-TEAM! "), "aliceteam")
        XCTAssertNil(WorkspaceValidation.usernameError("alice_123"))
        XCTAssertNotNil(WorkspaceValidation.usernameError("Alice"))
        XCTAssertNotNil(WorkspaceValidation.usernameError("ab"))
    }

    func testInviteChecksAndWordingMatchWeb() {
        let sam = Member(id: "member000003", username: "sam", displayName: "Sam", owner: false)
        let kai = Member(id: "member000004", username: "kai", displayName: "Kai", owner: false)
        XCTAssertEqual(WorkspaceValidation.invitationSent, "Invitation sent. They must accept before joining.")
        XCTAssertEqual(WorkspaceValidation.inviteError(username: "sam", members: [sam], invited: [kai], channel: false),
                       "This person is already in the space.")
        XCTAssertEqual(WorkspaceValidation.inviteError(username: "sam", members: [sam], invited: [], channel: true),
                       "This person already has access to this channel.")
        XCTAssertEqual(WorkspaceValidation.inviteError(username: "kai", members: [sam], invited: [kai], channel: false),
                       "This person already has a pending invitation.")
        XCTAssertNil(WorkspaceValidation.inviteError(username: "alex", members: [sam], invited: [kai], channel: false))
        XCTAssertEqual(WorkspaceValidation.memberMessage(APIError(status: 404, message: "user not found")),
                       "User not found. Check the username and try again.")
        XCTAssertEqual(WorkspaceValidation.memberMessage(APIError(status: 409, message: "user already invited")),
                       "This person already has a pending invitation.")
        XCTAssertEqual(WorkspaceValidation.memberMessage(APIError(status: 409, message: "user already in channel")),
                       "This person already has access to this channel.")
        XCTAssertEqual(WorkspaceValidation.memberMessage(APIError(status: 500, message: "Something else.")), "Something else.")
    }

    @MainActor
    func testProfileEditPreservesConversationDraftAndRejectedSend() async throws {
        var historyRequests = 0
        var sessionRequests = 0
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                sessionRequests += 1
                return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Old Name","isGuest":false,"admin":true}}"#.utf8))
            case "/api/chat/channels/Design123456/messages":
                if request.httpMethod == "POST" { return (400, Data(#"{"error":"Rejected message"}"#.utf8)) }
                historyRequests += 1
                return (200, Data(#"{"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"Design123456","name":"design"},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
            case "/api/account/profile":
                return (200, Data(#"{"id":"self","username":"new_user","displayName":"New Name"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let model = AppModel(api: client())
        model.account = Account(id: "self", username: "old_user", displayName: "Old Name")
        model.phase = .ready
        model.selectedSpaceID = "Space1234567"
        model.selectedChannelID = "Design123456"
        await model.chat.open(channelID: "Design123456", displayName: "Old Name")
        XCTAssertEqual(model.chat.currentAuthor?.admin, true, "pending sends keep the session's admin badge")
        model.chat.draft = "rejected first message"
        await model.chat.send()
        let pending = try XCTUnwrap(model.chat.pendingMessage)
        model.chat.draft = "successor draft"
        let own = Member(id: "self", username: "old_user", displayName: "Old Name", owner: true)
        let other = Member(id: "other", username: "other_user", displayName: "Old Name", owner: false)
        let detail = SpaceDetail(space: Space(id: "Space1234567", name: "Space", ownerId: "self"), channels: [], members: [own, other])
        model.detail = detail
        let author = ChatAuthor(id: "self", name: "Old Name", isGuest: false)
        let original = ChatMessage(id: "original", channelId: "Design123456", seq: "1", author: author,
            content: ChatContent(version: 1, type: "text", text: "Keep @old_user"), createdAt: "now", clientMessageId: "original-client")
        var message = original
        message.author = ChatAuthor(id: "other", name: "Old Name", isGuest: false)
        message.pin = MessagePin(author: author, createdAt: "now")
        message.thread = ThreadSummary(replyCount: 1, participants: [author, message.author], seq: "1")
        message.forward = MessageForward(message: original, seq: "1")
        model.chat.messages = [message]
        model.chat.pinnedMessages = [message]
        await model.saveProfile(username: "new_user", displayName: "New Name")
        XCTAssertNil(model.error)
        XCTAssertEqual(model.selectedChannelID, "Design123456")
        XCTAssertEqual(model.chat.draft, "successor draft")
        XCTAssertEqual(model.chat.pendingMessage?.id, pending.id)
        XCTAssertTrue(model.chat.sendRejected)
        XCTAssertEqual(model.chat.currentAuthor?.name, "New Name")
        XCTAssertEqual(model.chat.currentAuthor?.admin, true, "profile changes must not remove the pending badge")
        XCTAssertEqual(model.detail?.members.map(\.displayName), ["New Name", "Old Name"])
        XCTAssertEqual(model.detail?.members.first?.username, "new_user")
        XCTAssertEqual(model.chat.messages.first?.author.name, "Old Name")
        XCTAssertEqual(model.chat.messages.first?.pin?.author.name, "New Name")
        XCTAssertEqual(model.chat.messages.first?.thread?.participants.map(\.name), ["New Name", "Old Name"])
        XCTAssertEqual(model.chat.messages.first?.forward?.message?.author.name, "New Name")
        XCTAssertEqual(model.chat.displayedPins.first?.pin?.author.name, "New Name")
        XCTAssertEqual(model.chat.messages.first?.content.text, "Keep @old_user")
        model.detail = detail // A late read cannot restore the old self identity.
        model.chat.messages = [message]
        XCTAssertEqual(model.detail?.members.first?.username, "new_user")
        XCTAssertEqual(model.chat.messages.first?.pin?.author.name, "New Name")
        XCTAssertEqual(historyRequests, 1)
        XCTAssertEqual(sessionRequests, 1)
        await model.chat.stop()
    }

    @MainActor
    func testSendClearsOnlySubmittedDraftAcrossHTTPGatewayAndLateError() async throws {
        let channel = "Aaaaaaaaaaaa"
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        let requested = expectation(description: "first message request")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.httpMethod == "POST", urlRequest.url?.path == "/api/chat/channels/\(channel)/messages" else { return false }
            held = request; requested.fulfill(); return true
        }
        chat.draft = "submitted first"
        let send = Task { await chat.send() }
        await fulfillment(of: [requested], timeout: 2)
        let command = try XCTUnwrap(chat.pendingMessage)
        XCTAssertEqual(command.text, "submitted first")
        XCTAssertEqual(chat.draft, "")
        chat.draft = "new next draft"
        let payload: [String: Any] = [
            "id": "message-one", "channelId": channel, "seq": "1", "clientMessageId": command.id.lowercased(),
            "author": ["id": "self", "name": "Me", "isGuest": false],
            "content": ["version": 1, "type": "text", "text": command.text], "createdAt": "2026-01-01T00:00:00Z",
        ]
        chat.receive(["type": "message.created", "seq": "1", "message": payload], generation: 1, channelID: channel)
        XCTAssertNil(chat.pendingMessage)
        XCTAssertEqual(chat.draft, "new next draft", "gateway confirmation must not erase the next draft")
        held?.respond(status: 500, data: Data(#"{"error":"late failure"}"#.utf8))
        await send.value
        // The independent WebSocket may report a reconnect while HTTP finishes.
        // Only this already-confirmed send's late failure must be ignored.
        XCTAssertNotEqual(chat.error?.contains("late failure"), true)
        XCTAssertFalse(chat.sendRejected)
        XCTAssertNil(chat.pendingMessage)
        XCTAssertEqual(chat.draft, "new next draft", "late HTTP failure must not erase confirmed successor")
        XCTAssertEqual(chat.messages.map(\.content.text), ["submitted first"])
        await chat.stop()
    }

    @MainActor
    func testHTTPConfirmationCannotClearNextDraftBeforeGatewayReplay() async throws {
        let channel = "Aaaaaaaaaaaa"
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        let requested = expectation(description: "held HTTP confirmation")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.httpMethod == "POST" else { return false }
            held = request; requested.fulfill(); return true
        }
        chat.draft = "submitted first"
        let send = Task { await chat.send() }
        await fulfillment(of: [requested], timeout: 2)
        let command = try XCTUnwrap(chat.pendingMessage)
        chat.draft = "different new draft"
        let response = Data("""
        {"id":"m1","channelId":"\(channel)","seq":"1","clientMessageId":"\(command.id.lowercased())","author":{"id":"self","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"submitted first"},"createdAt":"2026-01-01T00:00:00Z"}
        """.utf8)
        held?.respond(status: 200, data: response)
        await send.value
        XCTAssertNil(chat.pendingMessage)
        XCTAssertNil(chat.error, "a canonical UUID response is a successful send, not an invalid message")
        XCTAssertEqual(chat.draft, "different new draft")
        let payload = try XCTUnwrap(JSONSerialization.jsonObject(with: response) as? [String: Any])
        chat.receive(["type": "message.created", "seq": "1", "message": payload], generation: 1, channelID: channel)
        XCTAssertEqual(chat.draft, "different new draft")
        XCTAssertEqual(chat.messages.count, 1)
        await chat.stop()
    }

    @MainActor
    func testUncertainRetryPreservesEvenIdenticalNextDraft() async throws {
        let channel = "Aaaaaaaaaaaa"
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            case "/api/chat/channels/\(channel)/messages": return (500, Data(#"{"error":"unknown outcome"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        chat.draft = "same text"
        await chat.send()
        let pending = try XCTUnwrap(chat.pendingMessage)
        XCTAssertFalse(chat.sendRejected)
        XCTAssertEqual(chat.draft, "")
        chat.draft = "same text"
        await chat.send()
        XCTAssertEqual(chat.pendingMessage, pending)
        XCTAssertEqual(chat.draft, "same text", "retry owns the pending command, not a newly typed identical draft")
        await chat.stop()
    }

    @MainActor
    func testSendLostToANetworkDropRetriesOnReconnectWithTheSameClientMessageID() async throws {
        let channel = "Aaaaaaaaaaaa"
        var sentIDs: [String] = []
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            case "/api/chat/channels/\(channel)/messages":
                let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: Any])
                let id = try XCTUnwrap(body["clientMessageId"] as? String)
                sentIDs.append(id)
                if sentIDs.count == 1 { throw URLError(.networkConnectionLost) }
                return (200, Data("""
                {"id":"m1","channelId":"\(channel)","seq":"1","clientMessageId":"\(id)","author":{"id":"self","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"hello"},"createdAt":"2026-01-01T00:00:00Z"}
                """.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        chat.receiveGatewayState(.connected, error: nil)
        chat.draft = "hello"
        await chat.send()
        XCTAssertNotNil(chat.pendingMessage)
        XCTAssertEqual(sentIDs.count, 1)
        // Staying connected does not resend; coming back after a drop does.
        chat.receiveGatewayState(.connected, error: nil)
        chat.receiveGatewayState(.reconnecting, error: nil)
        chat.receiveGatewayState(.connected, error: nil)
        for _ in 0..<200 where chat.pendingMessage != nil { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertNil(chat.pendingMessage)
        XCTAssertNil(chat.error)
        XCTAssertEqual(sentIDs.count, 2)
        XCTAssertEqual(Set(sentIDs).count, 1, "the retry reuses the first attempt's clientMessageId")
        XCTAssertEqual(chat.messages.map(\.content.text), ["hello"])
        await chat.stop()
    }

    @MainActor
    func testUnconfirmedSendRetriesWhileConnectedThenWaitsForRetry() async throws {
        let channel = "Aaaaaaaaaaaa"
        for succeedsOnAttempt in [3, Int.max] {
            var sentIDs: [String] = []
            MockURLProtocol.handler = { request in
                switch request.url?.path {
                case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
                case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                    return (200, Data(#"{"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\#(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
                case "/api/chat/channels/\(channel)/messages":
                    let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: Any])
                    let id = try XCTUnwrap(body["clientMessageId"] as? String)
                    sentIDs.append(id)
                    if sentIDs.count < succeedsOnAttempt { return (503, Data(#"{"error":"busy"}"#.utf8)) }
                    return (200, Data(#"{"id":"m1","channelId":"\#(channel)","seq":"1","clientMessageId":"\#(id)","author":{"id":"self","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"hello"},"createdAt":"2026-01-01T00:00:00Z"}"#.utf8))
                default: throw URLError(.badURL)
                }
            }
            let chat = ChatModel(api: client())
            // A socket that never opens: the test alone says when the connection is up.
            chat.gateway = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { _ in SilentSocket() }, token: { nil }) { _, _ in }
            chat.autoRetryDelays = [.milliseconds(30), .milliseconds(60), .milliseconds(90)]
            await chat.open(channelID: channel, displayName: "Me")
            chat.receiveGatewayState(.connected, error: nil)
            chat.draft = "hello"
            await chat.send()
            if succeedsOnAttempt == 3 {
                await waitUntil { chat.pendingMessage == nil }
                XCTAssertEqual(sentIDs.count, 3)
                XCTAssertEqual(chat.messages.map(\.content.text), ["hello"])
            } else {
                await waitUntil { sentIDs.count == 4 && !chat.sending }
                try await Task.sleep(for: .milliseconds(300))
                XCTAssertEqual(sentIDs.count, 4, "after three retries it waits for the Retry control")
                XCTAssertNotNil(chat.pendingMessage)
            }
            XCTAssertEqual(Set(sentIDs).count, 1, "every retry is the same command")
            await chat.stop()
        }
    }

    @MainActor
    func testSendingWhileAnEarlierMessageIsInFlightSendsBothInOrder() async throws {
        let channel = "Aaaaaaaaaaaa"
        var texts: [String] = []
        var seq = 0
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                return (200, Data(#"{"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\#(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
            case "/api/chat/channels/\(channel)/messages":
                let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: Any])
                let id = try XCTUnwrap(body["clientMessageId"] as? String), text = try XCTUnwrap(body["text"] as? String)
                texts.append(text); seq += 1
                return (200, Data(#"{"id":"m\#(seq)","channelId":"\#(channel)","seq":"\#(seq)","clientMessageId":"\#(id)","author":{"id":"self","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"\#(text)"},"createdAt":"2026-01-01T00:00:0\#(seq)Z"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        let requested = expectation(description: "first send held")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.httpMethod == "POST", held == nil else { return false }
            held = request; requested.fulfill(); return true
        }
        chat.draft = "first"
        let first = Task { await chat.send() }
        await fulfillment(of: [requested], timeout: 2)
        chat.draft = "second"
        XCTAssertTrue(chat.canPressSend(inThread: false), "Send stays available for the next message")
        await chat.send()
        XCTAssertEqual(chat.draft, "second", "queued, not dropped")
        let firstID = try XCTUnwrap(chat.pendingMessage?.id)
        held?.respond(status: 200, data: Data(#"{"id":"m0","channelId":"\#(channel)","seq":"1","clientMessageId":"\#(firstID)","author":{"id":"self","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"first"},"createdAt":"2026-01-01T00:00:00Z"}"#.utf8))
        seq = 1
        await first.value
        await waitUntil { chat.messages.count == 2 && chat.pendingMessage == nil && !chat.sending }
        XCTAssertEqual(chat.messages.map(\.content.text), ["first", "second"])
        XCTAssertEqual(texts, ["second"], "the held first request is answered by the test, the second follows it")
        XCTAssertEqual(chat.draft, "")
        await chat.stop()
    }

    @MainActor
    func testShellPollsSlowlyWhileTheNotificationsFeedIsLive() async throws {
        let model = AppModel(api: client(), landingDefaults: UserDefaults(suiteName: "caper.tests.\(UUID().uuidString)")!)
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        model.phase = .ready
        model.shellPollInterval = (live: .seconds(30), offline: .milliseconds(100))
        var unread = 0
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/spaces/unread": unread += 1; return (200, Data(#"{"spaces":[],"feedbackWaiting":0}"#.utf8))
            case "/api/dms": return (200, Data(#"{"conversations":[]}"#.utf8))
            default: return (204, Data())
            }
        }
        model.startDirectMessageRefresh()
        await waitUntil { unread >= 3 }
        // Live: one refresh for what happened meanwhile, then only the backstop.
        model.notificationFeedChanged(live: true)
        let atLive = unread
        await waitUntil { unread > atLive }
        let settled = unread
        try await Task.sleep(for: .milliseconds(700))
        XCTAssertEqual(unread, settled, "no 15-second-style polling while the feed is live")
        // Dropping goes back to frequent polls.
        model.notificationFeedChanged(live: false)
        await waitUntil { unread >= settled + 3 }
        await model.logout()
    }

    @MainActor
    func testRefusedSendIsNotRetriedOnReconnect() async throws {
        let channel = "Aaaaaaaaaaaa"
        var sends = 0
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            case "/api/chat/channels/\(channel)/messages":
                sends += 1
                return (422, Data(#"{"error":"too long"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        chat.draft = "hello"
        await chat.send()
        XCTAssertTrue(chat.sendRejected)
        chat.receiveGatewayState(.reconnecting, error: nil)
        chat.receiveGatewayState(.connected, error: nil)
        for _ in 0..<20 { await Task.yield() }
        XCTAssertEqual(sends, 1)
        await chat.stop()
    }

    @MainActor
    func testRejectedSendRemainsEditableOnlyWithEmptyNextDraft() async throws {
        let channel = "Aaaaaaaaaaaa"
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages" where request.httpMethod == "GET":
                return (200, Data("""
                {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            case "/api/chat/channels/\(channel)/messages": return (422, Data(#"{"error":"Invalid content"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        chat.draft = "rejected old text"
        await chat.send()
        let rejected = try XCTUnwrap(chat.pendingMessage)
        XCTAssertTrue(chat.sendRejected)
        XCTAssertEqual(chat.draft, "")
        chat.draft = "unrelated next text"
        XCTAssertFalse(chat.discardRejected(edit: true))
        XCTAssertEqual(chat.pendingMessage, rejected)
        XCTAssertEqual(chat.draft, "unrelated next text")
        XCTAssertTrue(chat.discardRejected())
        XCTAssertNil(chat.pendingMessage)
        XCTAssertEqual(chat.draft, "unrelated next text")
        chat.draft = "corrected text"
        await chat.send()
        XCTAssertNotEqual(chat.pendingMessage?.id, rejected.id, "corrected send must have a new client message ID")
        XCTAssertTrue(chat.sendRejected)
        XCTAssertTrue(chat.discardRejected(edit: true))
        XCTAssertEqual(chat.draft, "corrected text")
        await chat.stop()
    }

    func testVoiceErrorsPreserveMachineCodeAndDistinguishProviderRetryFromRevocation() async throws {
        for (status, code, retry, revoked) in [
            (403, "ice_restart_retry", true, false),
            (403, "forbidden", false, true),
            (404, "track_gone", false, false),
            (404, "channel_missing", false, true),
            (502, "ice_restart_invalid", false, false),
            (503, "unavailable", true, false),
            (409, "ice_restart_pending", true, false),
            (409, "conflict", false, false),
        ] {
            MockURLProtocol.handler = { request in
                XCTAssertEqual(request.url?.path, "/api/channels/Abcdef123456/media/restart-ice")
                XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
                XCTAssertEqual(request.value(forHTTPHeaderField: "x-caper-media-token"), "media-secret")
                XCTAssertFalse(request.url!.absoluteString.contains("secret"))
                return (status, Data("{\"error\":\"controlled failure\",\"code\":\"\(code)\"}".utf8))
            }
            do {
                try await client().media(channelID: "Abcdef123456", operation: "restart-ice", token: "media-secret", body: [String: String]())
                XCTFail("Expected a structured media error")
            } catch let failure as APIError {
                XCTAssertEqual(failure.code, code)
                XCTAssertEqual(failure.retryableVoiceControl, retry)
                XCTAssertEqual(failure.endsVoiceAccess, revoked)
            }
        }
    }

    @MainActor
    func testLateVoiceJoinIsLeftWithoutPublishingOrReplacingNewCall() async throws {
        let voice = VoiceClient(api: client(), requestMicrophonePermission: { true })
        let old = VoiceContext(channelID: "Aaaaaaaaaaaa", channelName: "old", spaceID: "Space1234567", spaceName: "Space")
        let replacement = VoiceContext(channelID: "Bbbbbbbbbbbb", channelName: "new", spaceID: "Space1234567", spaceName: "Space")
        let oldStarted = expectation(description: "old join waiting for response")
        let newStarted = expectation(description: "new join waiting for response")
        var oldRequest: MockURLProtocol?
        var newRequest: MockURLProtocol?
        var leftTokens: [String] = []
        MockURLProtocol.deferred = { request, urlRequest in
            if urlRequest.url?.path == "/api/channels/\(old.channelID)/media/join" {
                oldRequest = request; oldStarted.fulfill(); return true
            }
            if urlRequest.url?.path == "/api/channels/\(replacement.channelID)/media/join" {
                newRequest = request; newStarted.fulfill(); return true
            }
            return false
        }
        MockURLProtocol.handler = { request in
            // Any publish/state request is a failure: neither delayed join
            // may acquire or enable local media after its explicit stop.
            XCTAssertTrue(request.url!.path.hasSuffix("/media/leave"))
            let expected = request.url!.path.contains(old.channelID) ? "old-media" : "new-media"
            XCTAssertEqual(request.value(forHTTPHeaderField: "x-caper-media-token"), expected)
            leftTokens.append(expected)
            return (204, Data())
        }
        let oldJoin = Task { await voice.join(channelID: old.channelID, context: old, name: "Old") }
        await fulfillment(of: [oldStarted], timeout: 2)
        voice.leaveImmediately()
        XCTAssertEqual(voice.phase, .idle)
        let newJoin = Task { await voice.join(channelID: replacement.channelID, context: replacement, name: "New") }
        await fulfillment(of: [newStarted], timeout: 2)
        oldRequest?.respond(status: 200, data: Data(#"{"token":"old-media","id":"old","iceServers":[]}"#.utf8))
        await oldJoin.value
        XCTAssertEqual(voice.phase, .joining)
        XCTAssertEqual(voice.context, replacement)
        XCTAssertNil(voice.error)
        voice.leaveImmediately()
        newRequest?.respond(status: 200, data: Data(#"{"token":"new-media","id":"new","iceServers":[]}"#.utf8))
        await newJoin.value
        XCTAssertEqual(voice.phase, .idle)
        XCTAssertNil(voice.context)
        XCTAssertEqual(leftTokens, ["old-media", "new-media"], "Both late capabilities must be explicitly cleaned up")
    }

    func testAccountAndChatCapabilitiesUseSeparateHeadersAndNeverURLs() async throws {
        var requests: [URLRequest] = []
        MockURLProtocol.handler = { request in
            requests.append(request)
            if request.url!.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat-secret","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            }
            return (200, Data(#"{"id":"m1","channelId":"Abcdef123456","seq":"1","author":{"id":"me","name":"Me","isGuest":false},"content":{"version":1,"type":"text","text":"hi"},"createdAt":"2026-01-01T00:00:00Z","clientMessageId":"client-id"}"#.utf8))
        }
        let api = client()
        let session = try await api.chatSession(name: "Me")
        _ = try await api.send(channelID: "Abcdef123456", sessionToken: session.token, clientMessageID: "client-id", text: "hi")
        XCTAssertEqual(requests.count, 2)
        XCTAssertTrue(requests.allSatisfy { $0.value(forHTTPHeaderField: "authorization") == "Bearer account-secret" })
        XCTAssertNil(requests[0].value(forHTTPHeaderField: "x-caper-chat-token"))
        XCTAssertEqual(requests[1].value(forHTTPHeaderField: "x-caper-chat-token"), "chat-secret")
        XCTAssertTrue(requests.allSatisfy { !($0.url?.absoluteString.contains("secret") ?? true) })
    }

    func testHistoryRejectsWrongChannelAndFutureContent() async {
        MockURLProtocol.handler = { _ in
            (200, Data(#"{"space":{"id":"Space1234567","name":"S"},"channel":{"id":"Other1234567","name":"general"},"messages":[{"id":"m","channelId":"Other1234567","seq":"1","author":{"id":"u","name":"U","isGuest":false},"content":{"version":2,"type":"rich","text":"unsafe"},"createdAt":"now","clientMessageId":"c"}],"cursor":"1","hasMore":false}"#.utf8))
        }
        do {
            _ = try await client().history(channelID: "Abcdef123456")
            XCTFail("wrong-channel/future content must not render")
        } catch let error as APIError { XCTAssertEqual(error.status, 502) }
        catch { XCTFail("unexpected error: \(error)") }
    }

    func testLogoutFencesLateVerificationAndClearsVaultBeforeRemoteFailure() async throws {
        let store = MemoryTokenStore("old-token")
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: store)
        let verifyStarted = expectation(description: "verification started")
        var delayedVerification: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/auth/email/verify" else { return false }
            delayedVerification = request
            verifyStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.url?.path, "/api/auth/logout")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer old-token")
            return (503, Data(#"{"error":"unavailable"}"#.utf8))
        }

        let verification = Task { try await api.verify(challengeId: "challenge", code: "123456") }
        await fulfillment(of: [verifyStarted], timeout: 1)
        do { try await api.logout(); XCTFail("remote revoke should report failure") }
        catch let error as APIError { XCTAssertEqual(error.status, 503) }
        XCTAssertNil(store.token, "logout clears the vault before awaiting remote revoke")
        let tokenAfterLogout = await api.authorizationToken()
        XCTAssertNil(tokenAfterLogout)

        delayedVerification?.respond(status: 200, data: Data(#"{"account":{"id":"u","username":"user","displayName":"User"},"token":"late-token"}"#.utf8))
        do { _ = try await verification.value; XCTFail("late verification must be fenced") }
        catch is CancellationError {}
        catch { XCTFail("unexpected error: \(error)") }
        XCTAssertNil(store.token)
        let tokenAfterVerification = await api.authorizationToken()
        XCTAssertNil(tokenAfterVerification)
    }

    @MainActor
    func testAppLogoutClearsVisibleAccountSelectionBeforeRemoteRevokeCompletes() async {
        let store = MemoryTokenStore("old-token")
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: store)
        let model = AppModel(api: api)
        model.account = Account(id: "user", username: "user", displayName: "User")
        model.phase = .ready
        model.selectedSpaceID = "Space1234567"
        model.selectedChannelID = "Chan12345678"
        model.challengeID = "challenge"
        model.selectedDirectMessageID = "Dm1234567890"
        model.spacesLoaded = true
        model.spacesError = "offline"
        model.configurePush(available: true, enabled: true)
        var locallyDisabled = false
        model.disablePushLocally = { locallyDisabled = true }
        model.setPushEnabled = { _ in
            XCTFail("logout must not await optional push unregister")
            try? await Task.sleep(for: .seconds(2))
        }
        let revokeStarted = expectation(description: "remote revoke started")
        var delayedRevoke: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/auth/logout" else { return false }
            delayedRevoke = request
            revokeStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { _ in (500, Data()) }

        let logout = Task { await model.logout() }
        await fulfillment(of: [revokeStarted], timeout: 1)
        XCTAssertEqual(model.phase, .signedOut)
        XCTAssertNil(model.account)
        XCTAssertNil(model.selectedSpaceID)
        XCTAssertNil(model.selectedChannelID)
        XCTAssertNil(model.challengeID)
        XCTAssertNil(model.selectedDirectMessageID)
        XCTAssertFalse(model.spacesLoaded)
        XCTAssertNil(model.spacesError)
        XCTAssertTrue(locallyDisabled)
        XCTAssertFalse(model.pushEnabled)
        XCTAssertFalse(model.pushAvailable)
        XCTAssertNil(store.token)
        delayedRevoke?.respond(status: 204)
        await logout.value
    }

    @MainActor
    func testWorkspaceCompletionAfterLogoutDoesNotStartServicesForNewAccount() async {
        let model = AppModel(api: client())
        let spacesStarted = expectation(description: "restoration spaces pending")
        let staleServices = expectation(description: "stale workspace started signed-in services")
        staleServices.isInverted = true
        var delayedSpaces: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces" else { return false }
            delayedSpaces = request; spacesStarted.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/account/me":
                return (200, Data(#"{"id":"old","username":"old","displayName":"Old"}"#.utf8))
            case "/api/auth/logout": return (204, Data())
            // Requested beside the account at launch, not a signed-in service.
            case "/api/dms": return (200, Data(#"{"conversations":[]}"#.utf8))
            // Preloaded beside the space list behind the loading screen; logout's
            // draft, schedule, and chat-session epochs drop their answers.
            case "/api/drafts", "/api/scheduled-messages", "/api/assets/usage", "/api/klipy", "/api/chat/session":
                return (503, Data())
            default:
                staleServices.fulfill()
                return (503, Data())
            }
        }
        let start = Task { await model.start() }
        await fulfillment(of: [spacesStarted], timeout: 1)
        // The space list is asked for beside the account, so it can be pending
        // before the account's answer starts restoring the workspace.
        await waitUntil { model.restoringWorkspace }
        await model.logout()
        XCTAssertFalse(model.restoringWorkspace)
        // An account alone is insufficient: only the original generation may
        // start services. Stand in for a subsequent sign-in while the old list waits.
        model.account = Account(id: "new", username: "new", displayName: "New")
        model.phase = .ready
        delayedSpaces?.respond(status: 200, data: Data(#"{"spaces":[],"invitations":[]}"#.utf8))
        await start.value
        await fulfillment(of: [staleServices], timeout: 0.2)
        XCTAssertEqual(model.account?.id, "new")
        XCTAssertFalse(model.restoringWorkspace)
        XCTAssertFalse(model.spacesLoaded)
        await model.logout()
    }

    /// Launch with `/api/account/me` held: the space and DM lists are
    /// requested meanwhile, and the account's answer decides what shows.
    @MainActor
    private func launchWithHeldAccount(answering status: Int) async -> (AppModel, requested: () -> [String]) {
        let accountStarted = expectation(description: "account pending")
        var delayedAccount: MockURLProtocol?
        let paths = RequestedPaths()
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/account/me" else { return false }
            delayedAccount = request; accountStarted.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            let path = request.url?.path ?? ""
            paths.append(path)
            switch path {
            case "/api/spaces": return (200, Data(#"{"spaces":[],"invitations":[],"limits":{"ownedSpaces":2,"totalSpaces":5,"channelsPerSpace":10}}"#.utf8))
            case "/api/dms": return (200, Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"peer","displayName":"Peer"},"lastSeq":"1","readSeq":"1"}]}"#.utf8))
            default: return (503, Data())
            }
        }
        let model = AppModel(api: client())
        let start = Task { await model.start() }
        await fulfillment(of: [accountStarted], timeout: 1)
        await waitUntil { paths.all.contains("/api/spaces") && paths.all.contains("/api/dms") }
        XCTAssertFalse(model.spacesLoaded, "the lists wait for the account before they show")
        XCTAssertTrue(model.directMessages.isEmpty)
        delayedAccount?.respond(status: status, data: Data(#"{"id":"me","username":"me","displayName":"Me"}"#.utf8))
        await start.value
        return (model, { paths.all })
    }

    @MainActor
    func testLaunchUsesSpacesAndDirectMessagesRequestedBesideTheAccount() async {
        let (model, requested) = await launchWithHeldAccount(answering: 200)
        XCTAssertEqual(model.phase, .ready)
        XCTAssertNil(model.spacesError)
        XCTAssertTrue(model.spacesLoaded)
        await waitUntil { !model.directMessages.isEmpty }
        XCTAssertEqual(model.directMessages.map(\.id), ["dm0000000001"])
        let paths = requested()
        XCTAssertEqual(paths.filter { $0 == "/api/spaces" }.count, 1, "launch reuses the prefetched space list")
        XCTAssertEqual(paths.filter { $0 == "/api/dms" }.count, 1, "launch reuses the prefetched DM list")
        await model.logout()
    }

    @MainActor
    func testRefusedSessionIgnoresListsRequestedBesideTheAccount() async {
        let (model, _) = await launchWithHeldAccount(answering: 401)
        XCTAssertEqual(model.phase, .signedOut)
        XCTAssertNil(model.account)
        XCTAssertNil(model.error)
        XCTAssertFalse(model.spacesLoaded)
        XCTAssertTrue(model.directMessages.isEmpty)
    }

    @MainActor
    func testDelayedReconnectRefreshKeepsVisibleHistoryAndDraft() async throws {
        let channel = "Aaaaaaaaaaaa"
        var historyRequests = 0
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" { return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8)) }
            historyRequests += 1
            return (200, chatHistory(channel, sequences: [1, 2, 3, 4], cursor: 4, hasMore: true))
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "User")
        chat.draft = "unfinished reply"

        let refreshStarted = expectation(description: "refresh started")
        var delayedRefresh: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path.hasSuffix("/messages") == true else { return false }
            delayedRefresh = request; refreshStarted.fulfill(); return true
        }
        chat.receive(["type": "resync_required"], generation: 1, channelID: channel)
        await fulfillment(of: [refreshStarted], timeout: 2)
        XCTAssertEqual(chat.messages.map(\.seq), ["1", "2", "3", "4"])
        XCTAssertEqual(chat.draft, "unfinished reply")
        XCTAssertTrue(chat.loading)
        await chat.loadOlder()
        XCTAssertEqual(historyRequests, 1, "pagination must not start while refresh is resetting history")

        delayedRefresh?.respond(status: 200, data: chatHistory(channel, sequences: [3, 4, 5], cursor: 5, hasMore: false, label: "fresh"))
        await waitUntil { !chat.loading }
        XCTAssertEqual(chat.messages.map(\.seq), ["1", "2", "3", "4", "5"])
        XCTAssertEqual(chat.messages.first(where: { $0.seq == "3" })?.content.text, "fresh 3")
        XCTAssertTrue(chat.hasMore, "the retained older prefix keeps its pagination state")
        XCTAssertEqual(chat.draft, "unfinished reply")
        await chat.stop()
    }

    @MainActor
    func testReconnectRefreshRetainsOverlapButReplacesAcrossGap() async throws {
        let channel = "Aaaaaaaaaaaa"
        var response = chatHistory(channel, sequences: [1, 2, 3, 4], cursor: 4, hasMore: true)
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" { return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8)) }
            return (200, response)
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "User")

        response = chatHistory(channel, sequences: [4, 5], cursor: 5, hasMore: false, label: "overlap")
        chat.receive(["type": "resync_required"], generation: 1, channelID: channel)
        await waitUntil { !chat.loading && chat.messages.last?.seq == "5" }
        XCTAssertEqual(chat.messages.map(\.seq), ["1", "2", "3", "4", "5"])
        XCTAssertEqual(chat.messages.first(where: { $0.seq == "4" })?.content.text, "overlap 4")

        response = chatHistory(channel, sequences: [7, 8], cursor: 8, hasMore: false, label: "gap")
        chat.receive(["type": "resync_required"], generation: 2, channelID: channel)
        await waitUntil { !chat.loading && chat.messages.last?.seq == "8" }
        XCTAssertEqual(chat.messages.map(\.seq), ["7", "8"], "a gap after durable cursor 5 must replace unpageable retained history")
        XCTAssertFalse(chat.hasMore)
        await chat.stop()
    }

    @MainActor
    func testReconnectRefreshDropsOlderPagesWhenMissingSequenceMayBeReaction() async throws {
        let channel = "Aaaaaaaaaaaa"
        var response = chatHistory(channel, sequences: [1, 2, 3, 4, 5], cursor: 5, hasMore: true)
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" { return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8)) }
            return (200, response)
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "User")

        response = chatHistory(channel, sequences: [6], cursor: 7, hasMore: false, label: "fresh")
        chat.receive(["type": "resync_required"], generation: 1, channelID: channel)
        await waitUntil { !chat.loading && chat.currentSnapshot()?.cursor == "7" }

        XCTAssertEqual(chat.messages.map(\.seq), ["6"], "missing sequence 7 may be a reaction on an older row, so cached pages are unsafe")
        XCTAssertFalse(chat.hasMore)
        response = chatHistory(channel, sequences: [], cursor: 7, hasMore: false)
        chat.receive(["type": "resync_required"], generation: 2, channelID: channel)
        await waitUntil { !chat.loading && chat.messages.isEmpty }
        XCTAssertFalse(chat.hasMore, "an empty authoritative page must clear cached history even at the same cursor")
        await chat.stop()
    }

    @MainActor
    func testTransientReconnectFailureAndRetryPreserveTimeline() async throws {
        let channel = "Aaaaaaaaaaaa"
        var historyStatus = 200
        var history = chatHistory(channel, sequences: [1, 2, 3], cursor: 3, hasMore: true)
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" { return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8)) }
            return (historyStatus, historyStatus == 200 ? history : Data(#"{"error":"temporarily unavailable"}"#.utf8))
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "User")
        chat.draft = "keep this"
        historyStatus = 503
        chat.receive(["type": "resync_required"], generation: 1, channelID: channel)
        await waitUntil { !chat.loading && chat.error == "Temporarily unavailable." }
        XCTAssertEqual(chat.messages.map(\.seq), ["1", "2", "3"])
        XCTAssertEqual(chat.draft, "keep this")

        historyStatus = 200
        history = chatHistory(channel, sequences: [3, 4], cursor: 4, hasMore: false, label: "retried")
        await chat.retryLoad()
        XCTAssertEqual(chat.messages.map(\.seq), ["1", "2", "3", "4"])
        XCTAssertEqual(chat.draft, "keep this")
        await chat.stop()
    }

    @MainActor
    func testDeniedReconnectRefreshClearsRetainedPrivateData() async throws {
        let channel = "Aaaaaaaaaaaa"
        var denied = false
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" { return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8)) }
            if denied { return (403, Data(#"{"error":"Access ended"}"#.utf8)) }
            return (200, chatHistory(channel, sequences: [1, 2], cursor: 2, hasMore: true))
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "User")
        chat.draft = "private draft"
        let revoked = expectation(description: "access revoked")
        chat.onAccessRevoked = { revokedChannel in
            XCTAssertEqual(revokedChannel, channel)
            revoked.fulfill()
        }
        denied = true
        chat.receive(["type": "resync_required"], generation: 1, channelID: channel)
        await fulfillment(of: [revoked], timeout: 2)
        XCTAssertTrue(chat.messages.isEmpty)
        XCTAssertTrue(chat.draft.isEmpty)
        XCTAssertNil(chat.currentAuthor)
        XCTAssertFalse(chat.hasMore)
        XCTAssertNotNil(chat.error)
    }

    @MainActor
    func testLateChannelOpenCannotReplaceNewerChannelAndStopClearsImmediately() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: MemoryTokenStore())
        let chat = ChatModel(api: api)
        let oldHistoryStarted = expectation(description: "old history started")
        var delayedOldHistory: MockURLProtocol?
        let oldChannel = "Aaaaaaaaaaaa"
        let newChannel = "Bbbbbbbbbbbb"
        func history(channel: String, text: String) -> Data {
            Data("""
            {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"\(text)"},"messages":[{"id":"\(text)","channelId":"\(channel)","seq":"1","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":"\(text)"},"createdAt":"now","clientMessageId":"c-\(text)"}],"cursor":"1","hasMore":false}
            """.utf8)
        }
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/chat/channels/\(oldChannel)/messages" else { return false }
            delayedOldHistory = request
            oldHistoryStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(newChannel)/messages": return (200, history(channel: newChannel, text: "new"))
            case "/api/chat/events": return (503, Data())
            default: throw URLError(.badURL)
            }
        }

        let oldOpen = Task { await chat.open(channelID: oldChannel, displayName: "User") }
        await fulfillment(of: [oldHistoryStarted], timeout: 1)
        await chat.open(channelID: newChannel, displayName: "User")
        XCTAssertEqual(chat.channelName, "new")
        XCTAssertEqual(chat.messages.map(\.content.text), ["new"])

        delayedOldHistory?.respond(status: 200, data: history(channel: oldChannel, text: "old"))
        await oldOpen.value
        XCTAssertEqual(chat.channelName, "new")
        XCTAssertEqual(chat.messages.map(\.content.text), ["new"])

        chat.receiveGatewayState(.connected, error: nil)
        XCTAssertEqual(chat.liveState, .connected)
        chat.error = "A genuine send failure"
        chat.receiveGatewayState(.reconnecting, error: "Live updates disconnected. Reconnecting…")
        XCTAssertEqual(chat.liveState, .reconnecting)
        XCTAssertEqual(chat.error, "A genuine send failure")
        chat.receiveGatewayState(.connected, error: nil)
        XCTAssertEqual(chat.error, "A genuine send failure", "transport recovery must not erase chat failures")
        chat.receiveGatewayState(.connected, error: "Channel access was revoked")
        XCTAssertEqual(chat.error, "Channel access was revoked.", "subscription failures must remain visible")
        chat.receiveGatewayState(.connected, error: "messages unavailable")
        XCTAssertEqual(chat.error, "Messages are unavailable right now. Try again in a moment.", "server text reads as a sentence")
        await chat.stop()
        XCTAssertTrue(chat.messages.isEmpty)
        XCTAssertTrue(chat.draft.isEmpty)
        XCTAssertEqual(chat.liveState, .disconnected)
        for lateState in [GatewayState.connecting, .connected, .reconnecting] {
            chat.receiveGatewayState(lateState, error: "Late gateway failure")
            XCTAssertEqual(chat.liveState, .disconnected)
            XCTAssertNil(chat.error)
        }
    }

    @MainActor
    func testOlderHistorySerializesRetriesAndRevocationClearsPrivateData() async throws {
        let chat = ChatModel(api: client())
        let channel = "Aaaaaaaaaaaa"
        func history(_ sequence: Int, more: Bool) -> Data {
            Data("""
            {"space":{"id":"Space1234567","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[{"id":"m\(sequence)","channelId":"\(channel)","seq":"\(sequence)","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":"Message \(sequence)"},"createdAt":"now","clientMessageId":"c\(sequence)"}],"cursor":"\(sequence)","hasMore":\(more)}
            """.utf8)
        }
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat","author":{"id":"u","name":"User","isGuest":false}}"#.utf8))
            }
            if request.url?.path.hasSuffix("/messages") == true { return (200, history(20, more: true)) }
            throw URLError(.badURL)
        }
        await chat.open(channelID: channel, displayName: "User")
        chat.draft = "Keep my draft"
        let started = expectation(description: "one older request")
        started.assertForOverFulfill = true
        var delayed: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.query?.contains("before=20") == true else { return false }
            delayed = request; started.fulfill(); return true
        }
        let older = Task { await chat.loadOlder() }
        await fulfillment(of: [started], timeout: 2)
        XCTAssertTrue(chat.loadingOlder)
        await chat.loadOlder()
        XCTAssertTrue(chat.loadingOlder, "duplicate call cannot release the original request's gate")
        delayed?.respond(status: 503, data: Data(#"{"error":"History unavailable"}"#.utf8))
        await older.value
        XCTAssertFalse(chat.loadingOlder)
        XCTAssertNotNil(chat.olderError)
        XCTAssertEqual(chat.messages.map(\.seq), ["20"])
        XCTAssertEqual(chat.draft, "Keep my draft")

        MockURLProtocol.deferred = nil
        MockURLProtocol.handler = { _ in (200, history(7, more: true)) }
        await chat.loadOlder()
        XCTAssertNil(chat.olderError)
        XCTAssertEqual(chat.messages.map(\.seq), ["7", "20"])
        XCTAssertEqual(chat.messages.last?.id, "m20", "prepending must not change the bottom-scroll identity")

        var revoked: String?
        chat.onAccessRevoked = { revoked = $0 }
        MockURLProtocol.handler = { _ in (403, Data(#"{"error":"Access ended"}"#.utf8)) }
        await chat.loadOlder()
        XCTAssertEqual(revoked, channel)
        XCTAssertTrue(chat.messages.isEmpty)
        XCTAssertTrue(chat.draft.isEmpty)
        XCTAssertNil(chat.currentAuthor)
        XCTAssertFalse(chat.loadingOlder)
        XCTAssertNotNil(chat.error)
    }

    @MainActor
    func testLateOwnerMutationCannotRepopulateWorkspaceAfterLogout() async {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: MemoryTokenStore("account-token"))
        let model = AppModel(api: api)
        model.account = Account(id: "owner", username: "owner", displayName: "Owner")
        model.phase = .ready
        let createStarted = expectation(description: "create started")
        var delayedCreate: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces", urlRequest.httpMethod == "POST" else { return false }
            delayedCreate = request
            createStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { request in
            switch (request.httpMethod, request.url?.path) {
            case ("POST", "/api/auth/logout"): return (204, Data())
            default: throw URLError(.badURL)
            }
        }

        let mutation = Task { try await model.createSpace(name: "Late Space") }
        await fulfillment(of: [createStarted], timeout: 1)
        await model.logout()
        delayedCreate?.respond(status: 200, data: Data(#"{"id":"space0000009","name":"Late Space","ownerId":"owner"}"#.utf8))
        do { try await mutation.value; XCTFail("superseded mutation must be cancelled") }
        catch is CancellationError {}
        catch { XCTFail("unexpected error: \(error)") }
        XCTAssertNil(model.account)
        XCTAssertFalse(model.spaces.contains { $0.id == "space0000009" })
    }

    @MainActor
    func testBrowsingAnotherSpacePreservesActiveVoiceContext() async {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: MemoryTokenStore("account-token"))
        let model = AppModel(api: api)
        model.voice.phase = .connected
        model.voice.context = VoiceContext(channelID: "chan00000001", channelName: "general", spaceID: "space0000001", spaceName: "First")
        model.selectedSpaceID = "space0000001"
        model.selectedChannelID = "chan00000001"
        let detailStarted = expectation(description: "new space detail started")
        var delayedDetail: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces/space0000002" else { return false }
            delayedDetail = request
            detailStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { _ in throw URLError(.badURL) }

        let selection = Task {
            await model.select(space: Space(id: "space0000002", name: "Next", ownerId: "owner0000001", demo: nil))
        }
        await fulfillment(of: [detailStarted], timeout: 1)
        XCTAssertEqual(model.voice.phase, .connected)
        XCTAssertEqual(model.voice.context, VoiceContext(channelID: "chan00000001", channelName: "general", spaceID: "space0000001", spaceName: "First"))
        XCTAssertEqual(model.selectedSpaceID, "space0000001", "keep the current selection while the target loads")
        XCTAssertEqual(model.openingSpaceID, "space0000002")
        delayedDetail?.respond(status: 200, data: Data(#"{"space":{"id":"space0000002","name":"Next","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
        await selection.value
        XCTAssertEqual(model.selectedSpaceID, "space0000002")
        XCTAssertNil(model.openingSpaceID)
        XCTAssertEqual(model.voice.phase, .connected)
        XCTAssertEqual(model.voice.context?.channelID, "chan00000001")
    }

    @MainActor
    func testFailedNavigationKeepsDraftAndRetryIgnoresSupersededTarget() async {
        let model = AppModel(api: client())
        model.selectedSpaceID = "space0000001"
        model.selectedChannelID = "chan00000001"
        model.chat.draft = "Unsent draft"
        let target = Space(id: "space0000002", name: "Next", ownerId: "owner0000001", demo: nil)
        MockURLProtocol.handler = { _ in (503, Data(#"{"error":"Space temporarily unavailable"}"#.utf8)) }
        await model.select(space: target)
        XCTAssertEqual(model.selectedSpaceID, "space0000001")
        XCTAssertEqual(model.selectedChannelID, "chan00000001")
        XCTAssertEqual(model.chat.draft, "Unsent draft")
        XCTAssertNotNil(model.navigationError)
        XCTAssertNil(model.openingSpaceID)

        let retryStarted = expectation(description: "retry requested the failed target")
        var delayedRetry: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces/space0000002" else { return false }
            delayedRetry = request; retryStarted.fulfill(); return true
        }
        let retry = Task { await model.retryNavigation() }
        await fulfillment(of: [retryStarted], timeout: 2)
        MockURLProtocol.handler = { _ in (200, Data(#"{"space":{"id":"space0000003","name":"Latest","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8)) }
        await model.select(space: Space(id: "space0000003", name: "Latest", ownerId: "owner0000001", demo: nil))
        delayedRetry?.respond(status: 503, data: Data(#"{"error":"Stale failure"}"#.utf8))
        await retry.value
        XCTAssertEqual(model.selectedSpaceID, "space0000003")
        XCTAssertNil(model.navigationError)
        XCTAssertNil(model.openingSpaceID)
    }

    @MainActor
    func testSpaceDenialWhenOpeningAnotherChannelClearsPreviouslyVisibleSpace() async {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "Fixture", ownerId: "owner0000001", demo: nil)
        let current = Channel(id: "chan00000001", spaceId: space.id, name: "general", private: false)
        let target = Channel(id: "chan00000002", spaceId: space.id, name: "private", private: true)
        model.detail = SpaceDetail(space: space, channels: [current, target], members: [])
        model.selectedSpaceID = space.id; model.selectedChannelID = current.id
        model.chat.draft = "Private draft"
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/spaces/space0000001" {
                return (200, Data(#"{"space":{"id":"space0000001","name":"Fixture","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
            }
            throw URLError(.badURL)
        }
        await model.select(channel: target)
        XCTAssertEqual(model.selectedChannelID, current.id, "denial of another private channel must preserve the accessible conversation")
        XCTAssertEqual(model.chat.draft, "Private draft")
        MockURLProtocol.handler = { _ in (403, Data(#"{"error":"Space membership ended"}"#.utf8)) }
        await model.select(channel: target)
        XCTAssertNil(model.selectedSpaceID)
        XCTAssertNil(model.selectedChannelID)
        XCTAssertNil(model.detail)
        XCTAssertTrue(model.chat.draft.isEmpty)
        XCTAssertTrue(model.chat.messages.isEmpty)
    }

    @MainActor
    func testOnlyDeletingOrRevokingActiveVoiceContextStopsCall() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let api = APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: MemoryTokenStore("account-token"))
        let model = AppModel(api: api)
        let active = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let other = Channel(id: "chan00000002", spaceId: "space0000001", name: "design", private: false)
        let space = Space(id: "space0000001", name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [active, other], members: [])
        model.selectedSpaceID = space.id
        model.selectedChannelID = active.id
        model.voice.phase = .connected
        model.voice.context = VoiceContext(channelID: active.id, channelName: active.name, spaceID: space.id, spaceName: space.name)
        MockURLProtocol.handler = { request in
            guard request.httpMethod == "DELETE" else { throw URLError(.badURL) }
            return (204, Data())
        }

        try await model.deleteChannel(other)
        XCTAssertEqual(model.voice.phase, .connected, "deleting a browsed non-active channel must preserve the active call")
        model.chat.onAccessRevoked?(other.id)
        XCTAssertEqual(model.voice.phase, .connected, "revocation from another channel must not tear down voice")

        model.chat.onAccessRevoked?(active.id)
        XCTAssertEqual(model.voice.phase, .idle, "revoking the active voice channel must tear down synchronously")
        XCTAssertNil(model.voice.context)
    }

    @MainActor
    func testDeniedVoiceTargetDoesNotEvictDifferentCallOrChangeSelectedChat() async {
        let model = AppModel(api: client())
        let text = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let target = Channel(id: "chan00000002", spaceId: "space0000001", name: "design", private: true)
        let space = Space(id: "space0000001", name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [text, target], members: [])
        model.selectedSpaceID = space.id
        model.selectedChannelID = text.id
        model.account = Account(id: "member000001", username: "member", displayName: "Member")
        model.voice.phase = .connected
        model.voice.context = VoiceContext(channelID: text.id, channelName: text.name, spaceID: space.id, spaceName: space.name)
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/spaces/\(space.id)" {
                return (200, Data("""
                {"space":{"id":"\(space.id)","name":"Fixture","ownerId":"owner0000001"},"channels":[
                {"id":"\(text.id)","spaceId":"\(space.id)","name":"general","private":false},
                {"id":"\(target.id)","spaceId":"\(space.id)","name":"design","private":true}],"members":[]}
                """.utf8))
            }
            if request.url?.path.contains(target.id) == true { return (403, Data(#"{"error":"Private channel denied"}"#.utf8)) }
            throw URLError(.badURL)
        }
        await model.joinVoice(channel: target)
        XCTAssertEqual(model.selectedChannelID, text.id)
        XCTAssertEqual(model.voice.context?.channelID, text.id)
        XCTAssertEqual(model.voice.phase, .connected)
        XCTAssertTrue(model.voicePresence.roster(for: target.id).isEmpty)
    }

    @MainActor
    func testEachChannelActionUsesItsOwnAvailabilityAndRevocation() async {
        let model = AppModel(api: client())
        let text = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let other = Channel(id: "chan00000002", spaceId: text.spaceId, name: "design", private: true)
        let space = Space(id: text.spaceId, name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [text, other], members: [])
        model.selectedChannelID = text.id
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/channels/\(text.id)/media/status": return (200, Data(#"{"enabled":false}"#.utf8))
            case "/api/channels/\(other.id)/media/status": return (200, Data(#"{"enabled":true}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        await model.refreshVoiceAvailability(channel: text)
        await model.refreshVoiceAvailability(channel: other)
        XCTAssertEqual(model.voiceAvailable(in: text), false)
        XCTAssertEqual(model.voiceAvailable(in: other), true)
        XCTAssertEqual(model.selectedChannelID, text.id)
        model.voicePresence.revoke(channelID: other.id)
        XCTAssertEqual(model.voiceAvailable(in: other), false, "A revoked channel keeps its action disabled")
    }

    @MainActor
    func testLateChannelAvailabilityCannotPublishAfterLogout() async {
        let model = AppModel(api: client())
        let channel = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let space = Space(id: channel.spaceId, name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [channel], members: [])
        model.selectedChannelID = channel.id
        let requested = expectation(description: "channel status request")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/channels/\(channel.id)/media/status" else { return false }
            held = request; requested.fulfill(); return true
        }
        MockURLProtocol.handler = { _ in (204, Data()) }
        let checking = Task { await model.refreshVoiceAvailability(channel: channel) }
        await fulfillment(of: [requested], timeout: 2)
        await model.logout()
        held?.respond(status: 200, data: Data(#"{"enabled":true}"#.utf8))
        await checking.value
        XCTAssertTrue(model.voiceAvailability.isEmpty)
        XCTAssertNil(model.voiceAvailable(in: channel))
    }

    @MainActor
    func testFreshUnjoinedVoiceTargetPreservesExistingCall() async {
        let model = AppModel(api: client())
        let current = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let target = Channel(id: "chan00000002", spaceId: current.spaceId, name: "design", private: false)
        let space = Space(id: current.spaceId, name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [current, target], members: [])
        model.selectedSpaceID = space.id
        model.selectedChannelID = current.id
        model.voice.phase = .connected
        model.voice.context = VoiceContext(channelID: current.id, channelName: current.name, spaceID: space.id, spaceName: space.name)
        var requests: [String] = []
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            requests.append(path)
            if path == "/api/spaces/\(space.id)" {
                return (200, Data("""
                {"space":{"id":"\(space.id)","name":"Fixture","ownerId":"owner0000001"},"channels":[
                {"id":"\(current.id)","spaceId":"\(space.id)","name":"general","private":false,"joined":true},
                {"id":"\(target.id)","spaceId":"\(space.id)","name":"design","private":false,"joined":false}],"members":[]}
                """.utf8))
            }
            if path == "/api/chat/channels/\(target.id)/messages" {
                return (200, Data("""
                {"space":{"id":"\(space.id)","name":"Fixture"},"channel":{"id":"\(target.id)","name":"design"},"messages":[],"cursor":"0","hasMore":false}
                """.utf8))
            }
            throw URLError(.badURL)
        }
        await model.joinVoice(channel: target)
        XCTAssertEqual(model.voice.context?.channelID, current.id)
        XCTAssertEqual(model.voice.phase, .connected)
        XCTAssertEqual(model.selectedChannelID, current.id)
        XCTAssertEqual(requests, ["/api/spaces/\(space.id)"], "Readable history must not authorize an unjoined voice target")
    }

    @MainActor
    func testAcknowledgedChannelLeaveSurvivesFailedDetailRefresh() async {
        for privateChannel in [false, true] {
            let model = AppModel(api: client())
            let channel = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: privateChannel)
            let space = Space(id: channel.spaceId, name: "Fixture", ownerId: "owner0000001", demo: nil)
            model.account = Account(id: "member000001", username: "member", displayName: "Member")
            model.detail = SpaceDetail(space: space, channels: [channel], members: [])
            model.selectedSpaceID = space.id
            model.selectedChannelID = channel.id
            model.chat.draft = "old conversation draft"
            MockURLProtocol.handler = { request in
                if request.httpMethod == "DELETE", request.url?.path == "/api/spaces/\(space.id)/channels/\(channel.id)/membership" { return (204, Data()) }
                return (503, Data(#"{"error":"TEST FIXTURE unavailable"}"#.utf8))
            }
            do {
                try await model.leaveChannel(channel)
                XCTFail("Detail refresh should fail")
            } catch {
                XCTAssertEqual((error as? APIError)?.status, 503)
            }
            XCTAssertFalse(model.detail?.channels.contains { $0.id == channel.id && $0.joined } == true)
            XCTAssertEqual(model.detail?.channels.contains { $0.id == channel.id }, !privateChannel)
            XCTAssertNil(model.selectedChannelID)
            XCTAssertTrue(model.chat.draft.isEmpty)
            XCTAssertTrue(model.chat.messages.isEmpty)
        }
    }

    @MainActor
    func testLeaveCancelsPendingPermissionCheckBeforeVoiceSwitch() async throws {
        let model = AppModel(api: client())
        let current = Channel(id: "chan00000001", spaceId: "space0000001", name: "general", private: false)
        let target = Channel(id: "chan00000002", spaceId: current.spaceId, name: "design", private: false)
        let space = Space(id: current.spaceId, name: "Fixture", ownerId: "owner0000001", demo: nil)
        model.detail = SpaceDetail(space: space, channels: [current, target], members: [])
        model.selectedSpaceID = space.id
        model.selectedChannelID = current.id
        model.voice.phase = .connected
        model.voice.context = VoiceContext(channelID: current.id, channelName: current.name, spaceID: space.id, spaceName: space.name)
        let requested = expectation(description: "target permission request")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard held == nil, urlRequest.url?.path == "/api/spaces/\(space.id)" else { return false }
            held = request; requested.fulfill(); return true
        }
        MockURLProtocol.handler = { _ in throw URLError(.badURL) }
        let beforeClick = Int64(Date().timeIntervalSince1970 * 1_000)
        let joining = Task { await model.joinVoice(channel: target) }
        await fulfillment(of: [requested], timeout: 2)
        XCTAssertEqual(model.pendingVoiceChannelID, target.id)
        let clicked = model.pendingVoiceStartedAt
        XCTAssertGreaterThanOrEqual(clicked, beforeClick)
        XCTAssertLessThanOrEqual(clicked, Int64(Date().timeIntervalSince1970 * 1_000))
        await model.joinVoice(channel: target)
        XCTAssertEqual(model.pendingVoiceChannelID, target.id, "Duplicate taps cannot replace the pending authorization")
        XCTAssertEqual(model.pendingVoiceStartedAt, clicked, "Duplicate taps cannot restart the pending timer")
        XCTAssertNil(model.navigationError)
        model.leaveVoice()
        XCTAssertNil(model.pendingVoiceChannelID)
        held?.respond(status: 200, data: Data("""
        {"space":{"id":"\(space.id)","name":"Fixture","ownerId":"owner0000001"},"channels":[
        {"id":"\(current.id)","spaceId":"\(space.id)","name":"general","private":false},
        {"id":"\(target.id)","spaceId":"\(space.id)","name":"design","private":false}],"members":[]}
        """.utf8))
        await joining.value
        XCTAssertEqual(model.voice.phase, .idle)
        XCTAssertNil(model.voice.context, "The late permission response must not start a new call after Leave")
        XCTAssertEqual(model.selectedChannelID, current.id)
    }

    @MainActor
    func testNavigationPrefetchIsReadOnlyAndBounded() async throws {
        let model = AppModel(api: client())
        let paths = RequestedPaths()
        var channelSpaces: [String: String] = [:]
        let retainedPrefetchesCompleted = expectation(description: "all retained prefetches completed")
        retainedPrefetchesCompleted.expectedFulfillmentCount = 4
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            paths.append(path)
            if path.hasPrefix("/api/spaces/") {
                let id = String(path.split(separator: "/").last!)
                let channel = "chan0000000\(id.last!)"
                channelSpaces[channel] = id
                return (200, Data("{\"space\":{\"id\":\"\(id)\",\"name\":\"Space\",\"ownerId\":\"owner0000001\"},\"channels\":[{\"id\":\"\(channel)\",\"spaceId\":\"\(id)\",\"name\":\"general\",\"private\":false}],\"members\":[]}".utf8))
            }
            let channel = String(path.split(separator: "/")[3])
            let space = try XCTUnwrap(channelSpaces[channel])
            if channel != "chan00000000" { retainedPrefetchesCompleted.fulfill() }
            return (200, Data("{\"space\":{\"id\":\"\(space)\",\"name\":\"Space\"},\"channel\":{\"id\":\"\(channel)\",\"name\":\"general\"},\"messages\":[],\"cursor\":\"7\",\"hasMore\":false}".utf8))
        }
        for index in 0..<5 {
            let id = "space000000\(index)"
            model.prefetch(space: Space(id: id, name: "S", ownerId: "owner0000001", demo: nil))
        }
        await fulfillment(of: [retainedPrefetchesCompleted], timeout: 2)
        XCTAssertEqual(model.navigationCacheCounts.prefetches, 4)
        XCTAssertFalse(paths.all.contains("/api/chat/session"), "speculation must not create capabilities")
        XCTAssertTrue(paths.all.allSatisfy { $0.hasPrefix("/api/spaces/") || $0.contains("/messages") })
    }

    @MainActor
    func testNavigationRevocationDiscardsWarmEntry() async throws {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        let prefetchCompleted = expectation(description: "prefetch completed")
        MockURLProtocol.handler = { request in
            if request.url!.path == "/api/spaces/space0000001" {
                return (200, Data(#"{"space":{"id":"space0000001","name":"S","ownerId":"owner0000001"},"channels":[{"id":"chan00000001","spaceId":"space0000001","name":"general","private":true}],"members":[]}"#.utf8))
            }
            prefetchCompleted.fulfill()
            return (200, Data(#"{"space":{"id":"space0000001","name":"S"},"channel":{"id":"chan00000001","name":"general"},"messages":[],"cursor":"9","hasMore":false}"#.utf8))
        }
        model.prefetch(space: space, channelID: "chan00000001")
        await fulfillment(of: [prefetchCompleted], timeout: 2)
        XCTAssertEqual(model.navigationCacheCounts.prefetches, 1)
        model.chat.onAccessRevoked?("chan00000001")
        XCTAssertEqual(model.navigationCacheCounts.prefetches, 0, "revocation must fence already completed speculative data")
        XCTAssertEqual(model.navigationCacheCounts.visited, 0)
    }

    @MainActor
    func testWarmPrefetchCannotBypassDeniedSpaceRefresh() async {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        let prefetchCompleted = expectation(description: "warm prefetch completed")
        var denyRefresh = false
        MockURLProtocol.handler = { request in
            if request.url!.path == "/api/spaces/space0000001" {
                if denyRefresh { return (403, Data(#"{"error":"Membership ended"}"#.utf8)) }
                return (200, Data(#"{"space":{"id":"space0000001","name":"S","ownerId":"owner0000001"},"channels":[{"id":"chan00000001","spaceId":"space0000001","name":"general","private":true}],"members":[]}"#.utf8))
            }
            prefetchCompleted.fulfill()
            return (200, Data(#"{"space":{"id":"space0000001","name":"S"},"channel":{"id":"chan00000001","name":"general"},"messages":[],"cursor":"9","hasMore":false}"#.utf8))
        }
        model.prefetch(space: space)
        await fulfillment(of: [prefetchCompleted], timeout: 2)
        denyRefresh = true

        await model.select(space: space)

        XCTAssertNil(model.selectedSpaceID)
        XCTAssertNil(model.selectedChannelID)
        XCTAssertNil(model.detail)
        XCTAssertNil(model.chat.currentAuthor, "denied navigation must not create a chat session")
        XCTAssertEqual(model.navigationCacheCounts.prefetches, 0)
        XCTAssertEqual(model.navigationCacheCounts.visited, 0)
    }

    @MainActor
    func testChoosingShownSpaceAgainKeepsIt() async {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        var detailRequests = 0
        MockURLProtocol.handler = { request in
            if request.url!.path == "/api/spaces/space0000001" { detailRequests += 1 }
            return (200, Data(#"{"space":{"id":"space0000001","name":"S","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
        }
        await model.select(space: space)
        XCTAssertEqual(model.selectedSpaceID, "space0000001")
        XCTAssertEqual(detailRequests, 1)

        await model.select(space: space)
        XCTAssertEqual(detailRequests, 1, "re-choosing the shown space must not reload and redraw it")
        XCTAssertEqual(model.detail?.space.id, "space0000001")
    }

    @MainActor
    func testInvalidationFencesBlockedNavigationCompletion() async {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        let detailStarted = expectation(description: "navigation detail started")
        var delayedDetail: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces/space0000001" else { return false }
            delayedDetail = request
            detailStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { _ in throw URLError(.badURL) }
        let navigation = Task { await model.select(space: space) }
        await fulfillment(of: [detailStarted], timeout: 2)

        model.chat.onAccessRevoked?("chan00000001")
        delayedDetail?.respond(status: 200, data: Data(#"{"space":{"id":"space0000001","name":"S","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
        await navigation.value

        XCTAssertNil(model.selectedSpaceID)
        XCTAssertNil(model.detail)
        XCTAssertNil(model.openingSpaceID, "defer must clear opening state")
        XCTAssertNil(model.chat.currentAuthor)
    }

    @MainActor
    func testUnrelatedSpaceInvalidationDoesNotAbortOpeningAnotherSpace() async {
        let model = AppModel(api: client())
        let first = Space(id: "space0000001", name: "First", ownerId: "owner0000001", demo: nil)
        let second = Space(id: "space0000002", name: "Second", ownerId: "owner0000002", demo: nil)
        model.spaces = [first, second]
        let detailStarted = expectation(description: "second space detail started")
        var delayedDetail: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces/space0000002" else { return false }
            delayedDetail = request
            detailStarted.fulfill()
            return true
        }
        MockURLProtocol.handler = { _ in (200, Data(#"{"spaces":[],"invitations":[]}"#.utf8)) }
        let navigation = Task { await model.select(space: second) }
        await fulfillment(of: [detailStarted], timeout: 2)

        model.applySpacePermissions(first.id)
        delayedDetail?.respond(status: 200, data: Data(#"{"space":{"id":"space0000002","name":"Second","ownerId":"owner0000002"},"channels":[],"members":[]}"#.utf8))
        await navigation.value

        XCTAssertEqual(model.selectedSpaceID, second.id)
        XCTAssertEqual(model.detail?.space.id, second.id)
        XCTAssertNil(model.openingSpaceID)
    }

    @MainActor
    func testMissingSpaceLeavesTheShownSpaceWithAPassingNotice() async {
        let model = AppModel(api: client())
        let shown = Space(id: "space0000001", name: "Shown", ownerId: "owner0000001", demo: nil)
        let gone = Space(id: "space0000002", name: "Gone", ownerId: "owner0000002", demo: nil)
        model.spaces = [shown, gone]
        MockURLProtocol.handler = { request in
            if request.url!.path == "/api/spaces/space0000001" {
                return (200, Data(#"{"space":{"id":"space0000001","name":"Shown","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
            }
            return (404, Data(#"{"error":"resource not found"}"#.utf8))
        }
        await model.select(space: shown)
        await model.select(space: gone)

        XCTAssertEqual(model.detail?.space.id, shown.id, "the space shown meanwhile stays open")
        XCTAssertEqual(model.spaces.map(\.id), [shown.id])
        XCTAssertNil(model.navigationError, "no lasting error under another space's conversation")
        XCTAssertEqual(model.spaceNotice, "This space is no longer available.")
    }

    @MainActor
    func testFailedHoverPrefetchDoesNotBlockSelectingSpace() async {
        let model = AppModel(api: client())
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        var attempts = 0
        MockURLProtocol.handler = { request in
            if request.url!.path == "/api/spaces/space0000001" {
                attempts += 1
                if attempts == 1 { return (503, Data(#"{"error":"temporary"}"#.utf8)) }
                return (200, Data(#"{"space":{"id":"space0000001","name":"S","ownerId":"owner0000001"},"channels":[],"members":[]}"#.utf8))
            }
            return (404, Data(#"{"error":"not found"}"#.utf8))
        }
        model.prefetch(space: space)
        // Select requests the space beside the prefetch, so the click must
        // come after the prefetch's request takes the failure.
        for _ in 0..<500 where attempts == 0 { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(attempts, 1, "the prefetch's request failed first")
        await model.select(space: space)

        XCTAssertEqual(model.selectedSpaceID, space.id)
        XCTAssertEqual(model.detail?.space.id, space.id)
        XCTAssertNil(model.navigationError)
    }

    @MainActor
    func testNavigationReturnReusesRetainedCursorInsteadOfFirstPage() async throws {
        let model = AppModel(api: client())
        let first = Channel(id: "chan00000001", spaceId: "space0000001", name: "one", private: false)
        let second = Channel(id: "chan00000002", spaceId: "space0000001", name: "two", private: false)
        let space = Space(id: "space0000001", name: "S", ownerId: "owner0000001", demo: nil)
        let detail = SpaceDetail(space: space, channels: [first, second], members: [])
        var firstHistoryReads = 0
        MockURLProtocol.handler = { request in
            switch request.url!.path {
            case "/api/spaces/space0000001":
                return (200, try JSONEncoder().encode(detail))
            case "/api/chat/channels/chan00000001/messages":
                firstHistoryReads += 1
                return (200, Data(#"{"space":{"id":"space0000001","name":"S"},"channel":{"id":"chan00000001","name":"one"},"messages":[],"cursor":"41","hasMore":false}"#.utf8))
            case "/api/chat/channels/chan00000002/messages":
                return (200, Data(#"{"space":{"id":"space0000001","name":"S"},"channel":{"id":"chan00000002","name":"two"},"messages":[],"cursor":"52","hasMore":false}"#.utf8))
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        model.detail = detail
        await model.select(channel: first)
        await model.select(channel: second)
        await model.select(channel: first)
        XCTAssertEqual(firstHistoryReads, 1, "returning should resume from the retained cursor, not refetch page one")
        XCTAssertEqual(model.chat.currentSnapshot()?.cursor, "41")
    }

    @MainActor
    func testChannelOpenRequestsUnreadSnapshotBesideHistory() async throws {
        let model = AppModel(api: client(), landingDefaults: UserDefaults(suiteName: "caper.tests.\(UUID().uuidString)")!)
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let space = Space(id: "Space1234567", name: "S", ownerId: "owner0000001", demo: nil)
        let first = Channel(id: "chan00000001", spaceId: space.id, name: "one", private: false)
        let second = Channel(id: "chan00000002", spaceId: space.id, name: "two", private: false)
        let detail = SpaceDetail(space: space, channels: [first, second], members: [])
        model.detail = detail
        let historyStarted = expectation(description: "history pending")
        var heldHistory: MockURLProtocol?
        let paths = RequestedPaths()
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/chat/channels/chan00000002/messages" else { return false }
            heldHistory = request; historyStarted.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            paths.append(path)
            switch path {
            case "/api/spaces/Space1234567": return (200, try JSONEncoder().encode(detail))
            case "/api/spaces/unread":
                return (200, Data(#"{"spaces":[{"id":"Space1234567","channels":[{"id":"chan00000002","lastSeq":"3","readSeq":"1"}]}],"feedbackWaiting":0}"#.utf8))
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"owner0000001","name":"Owner","isGuest":false}}"#.utf8))
            default: return (204, Data())
            }
        }
        let opening = Task { await model.select(channel: second) }
        await fulfillment(of: [historyStarted], timeout: 2)
        await waitUntil { paths.all.contains("/api/spaces/unread") }
        heldHistory?.respond(status: 200, data: chatHistory(second.id, sequences: [1, 2, 3], cursor: 3, hasMore: false))
        await opening.value
        await waitUntil { model.channelNewMessagesDividerID() != nil }
        XCTAssertEqual(model.channelNewMessagesDividerID(), "m2", "the snapshot taken beside the history places the divider")
        XCTAssertEqual(paths.all.filter { $0 == "/api/spaces/unread" }.count, 1, "the visit uses the snapshot navigation started")
        await model.logout()
    }

    @MainActor
    func testChannelEventsSendEachReadOnceAndLeaveTheDirectMessageListAlone() async throws {
        let model = AppModel(api: client(), landingDefaults: UserDefaults(suiteName: "caper.tests.\(UUID().uuidString)")!)
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let space = Space(id: "Space1234567", name: "S", ownerId: "owner0000001", demo: nil)
        let channel = Channel(id: "chan00000001", spaceId: space.id, name: "one", private: false)
        let detail = SpaceDetail(space: space, channels: [channel], members: [])
        model.detail = detail
        let read = "/api/spaces/Space1234567/channels/chan00000001/read"
        let paths = RequestedPaths()
        let readSent = expectation(description: "read sent")
        var heldRead: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == read, heldRead == nil else { return false }
            paths.append(read)
            heldRead = request; readSent.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            paths.append(path)
            switch path {
            case "/api/spaces/Space1234567": return (200, try JSONEncoder().encode(detail))
            case "/api/spaces/unread":
                return (200, Data(#"{"spaces":[{"id":"Space1234567","channels":[{"id":"chan00000001","lastSeq":"3","readSeq":"1"}]}],"feedbackWaiting":0}"#.utf8))
            case "/api/chat/channels/chan00000001/messages":
                return (200, chatHistory(channel.id, sequences: [1, 2, 3], cursor: 3, hasMore: false))
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"owner0000001","name":"Owner","isGuest":false}}"#.utf8))
            default: return (204, Data())
            }
        }
        await model.select(channel: channel)
        await waitUntil { model.channelNewMessagesDividerID() != nil }
        let unread = { paths.all.filter { $0 == "/api/spaces/unread" }.count }
        let opened = unread()
        // Coming to the front reads through message 3 and refreshes once.
        model.applicationActivityChanged(active: true)
        await fulfillment(of: [readSent], timeout: 2)
        // More events in the open channel while that read is on its way, and
        // the front refresh tries the same read again: nothing new to send.
        model.chat.onReadCursor?()
        model.chat.onReadCursor?()
        await waitUntil { unread() == opened + 1 }
        heldRead?.respond(status: 204)
        // The read's own refresh, about a second later.
        for _ in 0..<300 where unread() < opened + 2 { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(unread(), opened + 2)
        XCTAssertEqual(paths.all.filter { $0 == read }.count, 1, "each cursor is sent once")
        XCTAssertEqual(paths.all.filter { $0 == "/api/dms" }.count, 1, "only coming to the front refetches the DM list")
        await model.logout()
    }

    @MainActor
    func testRepeatChannelSelectionPreservesDraftAndCancelsPendingNavigation() async throws {
        let model = AppModel(api: client())
        let first = Channel(id: "chan00000001", spaceId: "space0000001", name: "one", private: false)
        let second = Channel(id: "chan00000002", spaceId: first.spaceId, name: "two", private: false)
        let space = Space(id: first.spaceId, name: "S", ownerId: "owner0000001", demo: nil)
        let detail = SpaceDetail(space: space, channels: [first, second], members: [])
        let paths = RequestedPaths()
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            paths.append(path)
            switch path {
            case "/api/spaces/space0000001": return (200, try JSONEncoder().encode(detail))
            case "/api/chat/channels/chan00000001/messages":
                return (200, Data(#"{"space":{"id":"space0000001","name":"S"},"channel":{"id":"chan00000001","name":"one"},"messages":[],"cursor":"41","hasMore":false}"#.utf8))
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        model.detail = detail
        await model.select(channel: first)
        model.chat.draft = "Keep this draft"
        let count = paths.all.count
        await model.select(channel: first)
        model.prefetch(space: space, channelID: first.id)
        XCTAssertEqual(paths.all.count, count)
        XCTAssertEqual(model.navigationCacheCounts.prefetches, 0)
        XCTAssertEqual(model.chat.draft, "Keep this draft")
        XCTAssertEqual(model.chat.currentSnapshot()?.cursor, "41")

        let started = expectation(description: "second channel navigation started")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/spaces/space0000001" else { return false }
            XCTAssertNil(held, "duplicate selection must share the pending navigation")
            held = request; started.fulfill(); return true
        }
        let opening = Task { await model.select(channel: second) }
        await fulfillment(of: [started], timeout: 2)
        await model.select(channel: second)
        await model.select(channel: first)
        XCTAssertNil(model.openingChannelID)
        held?.respond(status: 200, data: try JSONEncoder().encode(detail))
        await opening.value
        XCTAssertEqual(model.selectedChannelID, first.id)
        XCTAssertEqual(model.chat.draft, "Keep this draft")
        XCTAssertEqual(model.chat.currentSnapshot()?.cursor, "41")
    }

    @MainActor
    func testPreparedHistoryIsVisibleWhileSessionLoadsIncludingEmptyChannels() async throws {
        for sequences in [[], [5]] {
            let chat = ChatModel(api: client())
            let page = try JSONDecoder().decode(ChatHistory.self, from: chatHistory("Channel12345", sequences: sequences, cursor: 5, hasMore: !sequences.isEmpty))
            let history = ChatHistory(space: HistoryIdentity(id: "Space1234567", name: "Prepared space"),
                                      channel: HistoryIdentity(id: "Channel12345", name: "planning"),
                                      messages: page.messages, cursor: "5", hasMore: !sequences.isEmpty)
            let started = expectation(description: "chat session started")
            var held: MockURLProtocol?
            MockURLProtocol.deferred = { request, urlRequest in
                guard urlRequest.url?.path == "/api/chat/session" else { return false }
                held = request; started.fulfill(); return true
            }
            MockURLProtocol.handler = { request in
                XCTAssertTrue(request.url!.query?.contains("before=5") == true, "prepared history must not fetch the first page again")
                return (200, chatHistory("Channel12345", sequences: [2], cursor: 5, hasMore: false))
            }
            let opening = Task { await chat.open(history: history, displayName: "Me") }
            await fulfillment(of: [started], timeout: 2)
            XCTAssertFalse(chat.loading, "a pending sending capability is not a history load")
            XCTAssertEqual(chat.messages.map(\.seq), sequences.map(String.init))
            XCTAssertEqual(chat.spaceName, "Prepared space")
            XCTAssertEqual(chat.channelName, "planning")
            if !sequences.isEmpty {
                await chat.loadOlder()
                XCTAssertEqual(chat.messages.map(\.seq), ["2", "5"])
            }
            held?.respond(status: 200, data: Data(#"{"token":"chat-secret","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            await opening.value
            XCTAssertEqual(chat.messages.map(\.seq), sequences.isEmpty ? [] : ["2", "5"], "session completion must not overwrite history loaded in the meantime")
            XCTAssertFalse(chat.hasMore)
            await chat.stop()
        }
    }

    @MainActor
    func testSequencedReactionAdvancesDirectMessageReadCursorButHTTPSnapshotDoesNot() async throws {
        let channel = "dm0000000001"
        let messageID = "Message00000001"
        MockURLProtocol.handler = { request in
            switch request.url?.path {
            case "/api/chat/session":
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case "/api/chat/channels/\(channel)/messages/\(messageID)/reactions":
                return (200, Data("""
                {"type":"message.reactions","schemaVersion":1,"channelId":"\(channel)","seq":"3","messageId":"\(messageID)","reactions":[{"emoji":"👍","authorIds":["self"]}]}
                """.utf8))
            default: throw URLError(.badURL)
            }
        }
        let message = ChatMessage(id: messageID, channelId: channel, seq: "1",
                                  author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                  content: ChatContent(version: 1, type: "text", text: "Hello"), createdAt: "now",
                                  clientMessageId: "client", reactions: [], reactionSeq: "1")
        let history = ChatHistory(space: HistoryIdentity(id: "", name: "Direct messages"),
                                  channel: HistoryIdentity(id: channel, name: "Other"), messages: [message], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")
        var readUpdates = 0
        chat.onReadCursor = { readUpdates += 1 }

        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "2",
                      "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["other"]]]],
                     generation: 1, channelID: channel)
        XCTAssertEqual(chat.currentSnapshot()?.cursor, "2")
        XCTAssertEqual(readUpdates, 1, "a sequenced reaction in an open DM must update its read sequence")

        await chat.setReaction(messageID: messageID, emoji: "👍", active: true)
        XCTAssertEqual(chat.currentSnapshot()?.cursor, "2", "an HTTP reaction snapshot must not move the WebSocket replay cursor")
        XCTAssertEqual(readUpdates, 1)
        await chat.stop()
    }

    @MainActor
    func testPinnedReactionsStayCurrentOutsideHistoryAndAcrossDelayedPinSnapshots() async throws {
        let channel = "Channel12345"
        let messageID = "Message00000001"
        MockURLProtocol.handler = { request in
            guard request.url?.path == "/api/chat/session" else { throw URLError(.badURL) }
            return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
        }
        for loaded in [false, true] {
            let author = ChatAuthor(id: "other", name: "Other", isGuest: false)
            var original = ChatMessage(id: messageID, channelId: channel, seq: "1", author: author,
                                       content: ChatContent(version: 1, type: "text", text: "Pinned"), createdAt: "now",
                                       clientMessageId: "client", reactions: [], reactionSeq: "1",
                                       pin: MessagePin(author: author, createdAt: "now"), pinSeq: "2")
            let chat = ChatModel(api: client())
            await chat.open(history: ChatHistory(space: HistoryIdentity(id: "Space1234567", name: "Space"),
                                                channel: HistoryIdentity(id: channel, name: "general"),
                                                messages: loaded ? [original] : [], pinnedMessages: [original],
                                                cursor: "10", hasMore: false), displayName: "Me")
            chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "11",
                          "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["alice", "bob"]]]],
                         generation: 1, channelID: channel)
            XCTAssertEqual(chat.pinnedMessages.first?.reactions, [MessageReaction(emoji: "👍", authorIds: ["alice", "bob"])])
            original.pinSeq = "12"
            chat.receive(["type": "message.pin", "schemaVersion": 1, "channelId": channel, "seq": "12",
                          "message": try JSONSerialization.jsonObject(with: JSONEncoder().encode(original))],
                         generation: 1, channelID: channel)
            XCTAssertEqual(chat.pinnedMessages.first?.reactionSeq, "11")
            chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "13",
                          "messageId": messageID, "reactions": []], generation: 1, channelID: channel)
            original.pinSeq = "14"
            original.reactionSeq = "11"
            original.reactions = [MessageReaction(emoji: "👍", authorIds: ["alice", "bob"])]
            chat.receive(["type": "message.pin", "schemaVersion": 1, "channelId": channel, "seq": "14",
                          "message": try JSONSerialization.jsonObject(with: JSONEncoder().encode(original))],
                         generation: 1, channelID: channel)
            XCTAssertEqual(chat.pinnedMessages.first?.reactions, [])
            XCTAssertEqual(chat.currentSnapshot()?.pinnedMessages.first?.reactionSeq, "13")
            XCTAssertEqual(chat.messages.count, loaded ? 1 : 0, "pins must not create timeline rows")
            XCTAssertEqual(chat.currentSnapshot()?.cursor, "14")
            await chat.stop()
        }
    }

    #if os(macOS)
    @MainActor
    func testNativePinActionsResolveCurrentSnapshotsOutsideLoadedHistory() async throws {
        let channel = "Channel12345", messageID = "Message00000001"
        MockURLProtocol.handler = { request in
            guard request.url?.path == "/api/chat/session" else { throw URLError(.badURL) }
            return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
        }
        let model = AppModel(api: client()), author = ChatAuthor(id: "other", name: "Other", isGuest: false)
        let original = ChatMessage(id: messageID, channelId: channel, seq: "1", author: author,
            content: ChatContent(version: 1, type: "text", text: "Older pinned message"), createdAt: "now",
            clientMessageId: "client", reactions: [], reactionSeq: "1", pin: MessagePin(author: author, createdAt: "now"), pinSeq: "2")
        let chat = model.chat, presenter = AppKitWorkspacePresenter(model: model)
        await chat.open(history: ChatHistory(space: HistoryIdentity(id: "Space1234567", name: "Space"),
            channel: HistoryIdentity(id: channel, name: "general"), messages: [], pinnedMessages: [original],
            cursor: "10", hasMore: false), displayName: "Me")
        XCTAssertTrue(chat.displayedMessages.isEmpty)
        XCTAssertEqual(presenter.currentMessage(original)?.content.text, "Older pinned message")
        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "11",
                      "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["other"]]]],
                     generation: 1, channelID: channel)
        XCTAssertEqual(presenter.currentMessage(original)?.reactions, [MessageReaction(emoji: "👍", authorIds: ["other"])],
                       "Actions use the live pin, not the snapshot that opened the popover")
        await chat.open(history: ChatHistory(space: nil, channel: HistoryIdentity(id: "Channel67890", name: "other"),
            messages: [], cursor: "0", hasMore: false), displayName: "Me")
        XCTAssertNil(presenter.currentMessage(original), "A pin action cannot survive navigation to another channel")
        await chat.stop()
    }
    #endif

    @MainActor
    func testReactionIsOptimisticAndGatewaySnapshotsPreservePendingOwnIntent() async throws {
        let channel = "chan00000001"
        let messageID = "Message00000001"
        let requestStarted = expectation(description: "reaction request started")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path.hasSuffix("/reactions") == true else { return false }
            held = request; requestStarted.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            guard request.url?.path == "/api/chat/session" else { throw URLError(.badURL) }
            return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
        }
        let message = ChatMessage(id: messageID, channelId: channel, seq: "1",
                                  author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                  content: ChatContent(version: 1, type: "text", text: "Hello"), createdAt: "now",
                                  clientMessageId: "client", reactions: [], reactionSeq: "1")
        let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [message], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")

        let saving = Task { await chat.setReaction(messageID: messageID, emoji: "👍", active: true) }
        await fulfillment(of: [requestStarted], timeout: 2)
        XCTAssertEqual(chat.messages[0].reactions, [MessageReaction(emoji: "👍", authorIds: ["self"])], "own reaction must appear before acknowledgement")
        XCTAssertEqual(chat.currentSnapshot()?.messages[0].reactions, [], "cached history must not retain optimistic membership")

        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "2",
                      "messageId": messageID, "reactions": [["emoji": "🎉", "authorIds": ["other"]]]],
                     generation: 1, channelID: channel)
        XCTAssertEqual(chat.messages[0].reactions, [MessageReaction(emoji: "🎉", authorIds: ["other"]),
                                                    MessageReaction(emoji: "👍", authorIds: ["self"])])
        held?.respond(status: 200, data: Data("""
        {"type":"message.reactions","schemaVersion":1,"channelId":"\(channel)","seq":"3","messageId":"\(messageID)","reactions":[{"emoji":"🎉","authorIds":["other"]},{"emoji":"👍","authorIds":["self"]}]}
        """.utf8))
        await saving.value
        XCTAssertNil(chat.reactionErrors[messageID])
        await chat.stop()
    }

    @MainActor
    func testPinnedReactionsProjectAndRollbackWithoutInsertingUnloadedHistory() async throws {
        for loaded in [false, true] {
            let channel = "chan00000001", messageID = "Message00000001"
            let started = expectation(description: "pinned reaction started")
            var held: MockURLProtocol?
            MockURLProtocol.deferred = { request, urlRequest in
                guard urlRequest.url?.path.hasSuffix("/reactions") == true else { return false }
                held = request; started.fulfill(); return true
            }
            MockURLProtocol.handler = { request in
                guard request.url?.path == "/api/chat/session" else { throw URLError(.badURL) }
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            let author = ChatAuthor(id: "other", name: "Other", isGuest: false)
            var pinned = ChatMessage(id: messageID, channelId: channel, seq: "1", author: author,
                content: ChatContent(version: 1, type: "text", text: "Pinned"), createdAt: "now",
                clientMessageId: "client", reactions: [], reactionSeq: "1")
            pinned.pin = MessagePin(author: author, createdAt: "now"); pinned.pinSeq = "2"
            let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                channel: HistoryIdentity(id: channel, name: "general"), messages: loaded ? [pinned] : [],
                pinnedMessages: [pinned], cursor: "2", hasMore: true)
            let chat = ChatModel(api: client())
            await chat.open(history: history, displayName: "Me")
            let saving = Task { await chat.setReaction(messageID: messageID, emoji: "👍", active: true) }
            await fulfillment(of: [started], timeout: 2)
            XCTAssertEqual(chat.pinnedMessages[0].reactions, [MessageReaction(emoji: "👍", authorIds: ["self"])])
            XCTAssertEqual(chat.currentSnapshot()?.pinnedMessages[0].reactions, [], "cached pins exclude pending intents")
            chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "3",
                "messageId": messageID, "reactions": [["emoji": "🎉", "authorIds": ["other"]]]],
                generation: 1, channelID: channel)
            XCTAssertEqual(chat.pinnedMessages[0].reactions, [MessageReaction(emoji: "🎉", authorIds: ["other"]),
                MessageReaction(emoji: "👍", authorIds: ["self"])])
            held?.respond(status: 503)
            await saving.value
            XCTAssertEqual(chat.pinnedMessages[0].reactions, [MessageReaction(emoji: "🎉", authorIds: ["other"])])
            XCTAssertEqual(chat.messages.count, loaded ? 1 : 0)
            XCTAssertEqual(chat.currentSnapshot()?.cursor, "3")
            XCTAssertEqual(chat.pinnedMessages[0].pinSeq, "2")
            await chat.stop()
        }
    }

    @MainActor
    func testReactionFailureRollsBackAndRapidSupersedingIntentWins() async throws {
        let channel = "chan00000001"
        let messageID = "Message00000001"
        var held: [MockURLProtocol] = []
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path.hasSuffix("/reactions") == true else { return false }
            held.append(request); return true
        }
        MockURLProtocol.handler = { request in
            guard request.url?.path == "/api/chat/session" else { throw URLError(.badURL) }
            return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
        }
        let message = ChatMessage(id: messageID, channelId: channel, seq: "1",
                                  author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                  content: ChatContent(version: 1, type: "text", text: "Hello"), createdAt: "now",
                                  clientMessageId: "client", reactions: [], reactionSeq: "1")
        let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [message], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")

        let add = Task { await chat.setReaction(messageID: messageID, emoji: "👍", active: true) }
        await waitUntil { held.count == 1 }
        let remove = Task { await chat.setReaction(messageID: messageID, emoji: "👍", active: false) }
        await waitUntil { chat.messages[0].reactions?.isEmpty == true }
        XCTAssertTrue(chat.messages[0].reactions?.isEmpty == true, "latest remove must be visible while add is in flight")
        held[0].respond(status: 500)
        await waitUntil { held.count == 2 }
        XCTAssertNil(chat.reactionErrors[messageID], "superseded failure must not surface")
        chat.receive(["type": "message.reactions", "schemaVersion": 1, "channelId": channel, "seq": "2",
                      "messageId": messageID, "reactions": [["emoji": "👍", "authorIds": ["other", "self"]]]],
                     generation: 1, channelID: channel)
        XCTAssertEqual(chat.messages[0].reactions, [MessageReaction(emoji: "👍", authorIds: ["other"])])
        held[1].respond(status: 500)
        await add.value; await remove.value
        XCTAssertEqual(chat.messages[0].reactions, [MessageReaction(emoji: "👍", authorIds: ["other", "self"])], "failed removal restores the latest server state")
        XCTAssertEqual(chat.reactionErrors[messageID], "Couldn’t save reaction. Retry.")

        let retry = Task { await chat.retryReaction(messageID: messageID) }
        await waitUntil { held.count == 3 }
        XCTAssertNil(chat.reactionErrors[messageID], "a new attempt clears the previous error immediately")
        XCTAssertEqual(chat.messages[0].reactions, [MessageReaction(emoji: "👍", authorIds: ["other"])])
        held[2].respond(status: 200, data: Data("""
        {"type":"message.reactions","schemaVersion":1,"channelId":"\(channel)","seq":"3","messageId":"\(messageID)","reactions":[{"emoji":"👍","authorIds":["other"]}]}
        """.utf8))
        await retry.value
        await chat.stop()
    }

    @MainActor
    func testJoinedConversationBecomesReadOnlyPreviewWithoutRetainingSession() async throws {
        let channel = "chan00000001"
        var sessionRequests = 0
        var reactionRequests = 0
        MockURLProtocol.handler = { request in
            if request.url?.path == "/api/chat/session" {
                sessionRequests += 1
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            }
            if request.url?.path.hasSuffix("/reactions") == true { reactionRequests += 1 }
            throw URLError(.badURL)
        }
        let message = ChatMessage(id: "Message00000001", channelId: channel, seq: "1",
                                  author: ChatAuthor(id: "other", name: "Other", isGuest: false),
                                  content: ChatContent(version: 1, type: "text", text: "Hello"), createdAt: "now",
                                  clientMessageId: "client", reactions: [MessageReaction(emoji: "👍", authorIds: ["other"])], reactionSeq: "1")
        let history = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [message], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.open(history: history, displayName: "Me")
        XCTAssertNotNil(chat.currentAuthor)

        await chat.preview(history: history)
        XCTAssertTrue(chat.isPreview)
        XCTAssertNil(chat.currentAuthor)
        XCTAssertEqual(chat.messages.first?.reactions?.first?.emoji, "👍")
        await chat.setReaction(messageID: message.id, emoji: "👍", active: false)
        XCTAssertEqual(sessionRequests, 1, "preview must not create or retain a chat session")
        XCTAssertEqual(reactionRequests, 0, "preview reaction attempts must not write")
        await chat.stop()
    }

    @MainActor
    func testReactionDrivenPreviewResyncReadsHistoryWithoutSessionOrWrite() async throws {
        let channel = "chan00000001"
        let paths = RequestedPaths()
        let refreshed = expectation(description: "preview history refreshed")
        MockURLProtocol.handler = { request in
            paths.append(request.url!.path)
            guard request.url?.path == "/api/chat/channels/\(channel)/messages" else { throw URLError(.badURL) }
            refreshed.fulfill()
            return (200, Data("""
            {"space":{"id":"space0000001","name":"Space"},"channel":{"id":"\(channel)","name":"general"},"messages":[{"id":"Message00000001","channelId":"\(channel)","seq":"1","author":{"id":"other","name":"Other","isGuest":false},"content":{"version":1,"type":"text","text":"Refreshed"},"createdAt":"now","clientMessageId":"client","reactions":[{"emoji":"🎉","authorIds":["other"]}],"reactionSeq":"2"}],"cursor":"2","hasMore":false}
            """.utf8))
        }
        let initial = ChatHistory(space: HistoryIdentity(id: "space0000001", name: "Space"),
                                  channel: HistoryIdentity(id: channel, name: "general"), messages: [], cursor: "1", hasMore: false)
        let chat = ChatModel(api: client())
        await chat.preview(history: initial)
        chat.receive(["type": "message.reactions", "channelId": channel, "seq": "3"], generation: 1, channelID: channel)
        await fulfillment(of: [refreshed], timeout: 2)
        await waitUntil { !chat.messages.isEmpty }
        XCTAssertTrue(chat.isPreview)
        XCTAssertNil(chat.currentAuthor)
        XCTAssertEqual(chat.messages.first?.content.text, "Refreshed")
        XCTAssertEqual(chat.messages.first?.reactions?.first?.emoji, "🎉")
        await chat.setReaction(messageID: "Message00000001", emoji: "🎉", active: false)
        XCTAssertFalse(paths.all.contains("/api/chat/session"))
        XCTAssertFalse(paths.all.contains { $0.hasSuffix("/reactions") })
        await chat.stop()
    }

    func testDirectMessageContractsAndReadRequest() async throws {
        let api = client()
        var requests: [(String, String, Data?)] = []
        MockURLProtocol.handler = { request in
            requests.append((request.httpMethod ?? "", request.url!.path, try requestBodyData(request)))
            switch (request.httpMethod, request.url!.path) {
            case ("GET", "/api/dms"):
                return (200, Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"exact_name","displayName":"Exact Name"},"lastSeq":"12","readSeq":"9"}]}"#.utf8))
            case ("POST", "/api/dms"):
                return (200, Data(#"{"id":"dm0000000001","peer":{"id":"peer","username":"exact_name","displayName":"Exact Name"},"lastSeq":"12","readSeq":"9"}"#.utf8))
            case ("POST", "/api/dms/dm0000000001/read"): return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        let listed = try await api.directMessages()
        XCTAssertTrue(listed[0].unread)
        let created = try await api.createDirectMessage(username: "exact_name")
        XCTAssertEqual(created.peer?.displayName, "Exact Name")
        try await api.markDirectMessageRead(id: created.id, seq: "12")
        XCTAssertEqual(requests.map { "\($0.0) \($0.1)" }, ["GET /api/dms", "POST /api/dms", "POST /api/dms/dm0000000001/read"])
        XCTAssertEqual(try JSONSerialization.jsonObject(with: XCTUnwrap(requests[1].2)) as? [String: String], ["username": "exact_name"])
        XCTAssertEqual(try JSONSerialization.jsonObject(with: XCTUnwrap(requests[2].2)) as? [String: String], ["seq": "12"])
    }

    @MainActor
    func testDirectMessageRefreshClearsRecoveredDNSErrorWithoutClearingOtherErrors() async {
        let model = AppModel(api: client())
        model.account = Account(id: "me", username: "me", displayName: "Me")
        let previous = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "peer", username: "peer", displayName: "Peer"), lastSeq: "1", readSeq: "0")
        model.directMessages = [previous]
        model.error = "Your profile could not be saved."
        var failure = true
        var empty = false
        MockURLProtocol.handler = { request in
            XCTAssertEqual(request.url?.path, "/api/dms")
            if failure { throw URLError(.cannotFindHost) }
            if empty { return (200, Data(#"{"conversations":[]}"#.utf8)) }
            return (200, Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"peer","displayName":"Peer"},"lastSeq":"12","readSeq":"9"}]}"#.utf8))
        }

        await model.refreshDirectMessages()
        XCTAssertEqual(model.directMessages, [previous], "a failed refresh keeps the last list")
        XCTAssertEqual(model.directMessagesError, "Couldn’t reach Caper. Check your connection.", "network failures read as web's sentence")
        XCTAssertEqual(model.error, "Your profile could not be saved.", "DM failures must not replace operation errors")

        failure = false
        await model.refreshDirectMessages()
        XCTAssertNil(model.directMessagesError, "network recovery clears the stale DM error")
        XCTAssertEqual(model.directMessages.map(\.id), ["dm0000000001"])
        XCTAssertEqual(model.directMessages.first?.lastSeq, "12")
        XCTAssertEqual(model.directMessages.first?.readSeq, "9")
        XCTAssertEqual(model.error, "Your profile could not be saved.", "background success must not hide another failure")

        failure = true
        await model.refreshDirectMessages()
        XCTAssertNotNil(model.directMessagesError)
        failure = false; empty = true
        await model.refreshDirectMessages()
        XCTAssertTrue(model.directMessages.isEmpty)
        XCTAssertNil(model.directMessagesError, "an empty successful list also clears the error")
        XCTAssertEqual(model.error, "Your profile could not be saved.")
    }

    /// Web's `requestsOpen ?? viewingRequest`: the section follows the open
    /// request until the person toggles it, and their choice wins.
    @MainActor
    func testMessageRequestsFollowTheOpenRequestUntilToggled() {
        let model = AppModel(api: client())
        let request = DirectMessageConversation(id: "dm0000000003", peer: DirectMessagePeer(id: "peer", username: "jordan", displayName: "Jordan"),
                                                lastSeq: "1", readSeq: "0", status: .incoming)
        let accepted = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "maya", username: "maya", displayName: "Maya"),
                                                 lastSeq: "1", readSeq: "0")
        model.directMessages = [request, accepted]
        XCTAssertFalse(model.showingMessageRequests, "closed by default")
        model.selectedDirectMessageID = accepted.id
        XCTAssertFalse(model.showingMessageRequests, "an accepted conversation leaves it closed")
        model.selectedDirectMessageID = request.id
        XCTAssertTrue(model.showingMessageRequests, "viewing a request opens it")
        model.showingMessageRequests.toggle()
        XCTAssertFalse(model.showingMessageRequests, "the toggle closes it while the request stays open")
        XCTAssertEqual(model.selectedDirectMessageID, request.id)
        model.selectedDirectMessageID = nil
        model.showingMessageRequests.toggle()
        XCTAssertTrue(model.showingMessageRequests, "an explicit choice wins over the view")
    }

    @MainActor
    func testLogoutClearsDMRefreshErrorAndFencesLateRefreshResults() async {
        for status in [200, 503] {
            let model = AppModel(api: client())
            model.account = Account(id: "me", username: "me", displayName: "Me")
            MockURLProtocol.handler = { request in
                if request.url?.path == "/api/auth/logout" { return (204, Data()) }
                XCTAssertEqual(request.url?.path, "/api/dms")
                throw URLError(.cannotFindHost)
            }
            await model.refreshDirectMessages()
            XCTAssertNotNil(model.directMessagesError)
            XCTAssertNil(model.error, "a background refresh uses its own error state")

            let refreshStarted = expectation(description: "DM refresh started before logout (\(status))")
            var delayedRefresh: MockURLProtocol?
            MockURLProtocol.deferred = { request, urlRequest in
                guard urlRequest.url?.path == "/api/dms" else { return false }
                delayedRefresh = request
                refreshStarted.fulfill()
                return true
            }
            let refresh = Task { await model.refreshDirectMessages() }
            await fulfillment(of: [refreshStarted], timeout: 1)
            await model.logout()
            XCTAssertNil(model.directMessagesError, "logout clears the previous account's error immediately")
            let data = status == 200
                ? Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"peer","displayName":"Peer"},"lastSeq":"12","readSeq":"9"}]}"#.utf8)
                : Data(#"{"error":"Late DM refresh failure."}"#.utf8)
            delayedRefresh?.respond(status: status, data: data)
            await refresh.value
            MockURLProtocol.deferred = nil
            XCTAssertNil(model.account)
            XCTAssertTrue(model.directMessages.isEmpty, "an old request cannot restore signed-out data")
            XCTAssertNil(model.directMessagesError, "an old failure cannot restore the banner")
            XCTAssertNil(model.error)
        }
    }

    func testPeopleGETUsesAccountAuthorizationAndDecodesNullAvatar() async throws {
        var routes: [String] = []
        MockURLProtocol.handler = { request in
            routes.append("\(request.httpMethod ?? "") \(request.url?.path ?? "")")
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            return (200, Data(#"{"people":[{"id":"alex00000001","username":"alex","displayName":"Alex","avatarId":799},{"id":"sam000000001","username":"sam","displayName":"Sam","avatarId":null}]}"#.utf8))
        }
        let people = try await client().people()
        XCTAssertEqual(routes, ["GET /api/people"])
        XCTAssertEqual(people.map(\.username), ["alex", "sam"])
        XCTAssertEqual(people.map(\.avatarId), [799, nil])
    }

    @MainActor
    func testPeopleRefreshKeepsLastListOnFailureAndClearsOnLogout() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "me0000000001", username: "me", displayName: "Me")
        var fail = false
        MockURLProtocol.handler = { request in
            switch request.url!.path {
            case "/api/people":
                if fail { return (500, Data(#"{"error":"unavailable"}"#.utf8)) }
                return (200, Data(#"{"people":[{"id":"alex00000001","username":"alex","displayName":"Alex","avatarId":null}]}"#.utf8))
            case "/api/auth/logout": return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        XCTAssertNil(model.people, "DM suggestions fall back to the peer until people load")
        await model.refreshPeople()
        XCTAssertEqual(model.people?.map(\.username), ["alex"])
        fail = true
        await model.refreshPeople()
        XCTAssertEqual(model.people?.map(\.username), ["alex"], "a failed refresh keeps the previous list")
        XCTAssertNil(model.error, "people failures are silent")
        await model.logout()
        XCTAssertNil(model.people)
    }

    func testMessageRequestBlockAndPrivacyEndpoints() async throws {
        let api = client()
        var requests: [(String, String, Data?)] = []
        MockURLProtocol.handler = { request in
            requests.append((request.httpMethod ?? "", request.url!.path, try requestBodyData(request)))
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            switch (request.httpMethod, request.url!.path) {
            case ("POST", "/api/dms/dm0000000003/accept"):
                return (200, Data(#"{"id":"dm0000000003","peer":{"id":"stranger0001","username":"jordan","displayName":"Jordan","avatarId":412},"lastSeq":"1","readSeq":"0","status":"accepted","blocked":false}"#.utf8))
            case ("POST", "/api/dms/dm0000000003/decline"), ("PUT", "/api/blocks/member000001"), ("DELETE", "/api/blocks/member000001"):
                return (204, Data())
            case ("GET", "/api/blocks"):
                return (200, Data(#"{"blocks":[{"id":"member000001","username":"maya","displayName":"Maya","avatarId":31}]}"#.utf8))
            case ("GET", "/api/account/privacy"), ("PUT", "/api/account/privacy"):
                return (200, Data(#"{"directMessages":"spaces"}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let accepted = try await api.acceptDirectMessage(id: "dm0000000003")
        XCTAssertEqual(accepted.status, .accepted)
        XCTAssertEqual(accepted.peer?.avatarId, 412)
        try await api.declineDirectMessage(id: "dm0000000003")
        try await api.block(accountID: "member000001")
        let blocked = try await api.blocks()
        XCTAssertEqual(blocked.map(\.username), ["maya"])
        try await api.unblock(accountID: "member000001")
        let privacy = try await api.privacy()
        XCTAssertEqual(privacy.directMessages, .spaces)
        let saved = try await api.updatePrivacy(.spaces)
        XCTAssertEqual(saved.directMessages, .spaces)
        XCTAssertEqual(requests.map { "\($0.0) \($0.1)" }, [
            "POST /api/dms/dm0000000003/accept", "POST /api/dms/dm0000000003/decline", "PUT /api/blocks/member000001",
            "GET /api/blocks", "DELETE /api/blocks/member000001", "GET /api/account/privacy", "PUT /api/account/privacy",
        ])
        XCTAssertEqual(try JSONSerialization.jsonObject(with: XCTUnwrap(requests[6].2)) as? [String: String], ["directMessages": "spaces"])
        do {
            try await api.block(accountID: "not-an-id")
            XCTFail("Expected local account ID rejection")
        } catch let error as APIError { XCTAssertEqual(error.status, 400) }
    }

    func testDirectMessageRefusalsUseClientWording() async throws {
        let api = client()
        var code = "dm_not_accepted"
        MockURLProtocol.handler = { _ in (403, Data(#"{"error":"server wording","code":"\#(code)"}"#.utf8)) }
        do {
            _ = try await api.createDirectMessage(username: "jordan")
            XCTFail("Expected a refusal")
        } catch let error as APIError {
            XCTAssertEqual(error.code, "dm_not_accepted")
            XCTAssertEqual(error.localizedDescription, "This person isn't accepting direct messages.")
        }
        code = "dm_blocked"
        do {
            _ = try await api.createDirectMessage(username: "jordan")
            XCTFail("Expected a refusal")
        } catch let error as APIError {
            XCTAssertEqual(error.localizedDescription, "You blocked this person. Unblock them to message them.")
        }
        MockURLProtocol.handler = { _ in (403, Data(#"{"error":"Forbidden."}"#.utf8)) }
        do {
            _ = try await api.createDirectMessage(username: "jordan")
            XCTFail("Expected a refusal")
        } catch let error as APIError { XCTAssertEqual(error.localizedDescription, "Forbidden.", "other errors keep the server's text") }
    }

    @MainActor
    func testActivityRepliesQuoteOrUseExistingThreadWithoutNavigationOrReadAndRetryExactly() async throws {
        for thread in [nil, "Thread000000001"] as [String?] {
            let model = AppModel(api: client())
            model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
            model.chat.draft = "Keep the active draft"
            let item = ActivityItem(id: "opaque:inbox", kind: "mention", actorId: "actor0000001", actorName: "actor",
                avatarId: nil, body: "Original", createdAt: "2026-11-04T12:00:00Z", unread: true,
                spaceId: "space0000001", spaceName: "Space", channelId: "channel00001", channelName: "general",
                conversationId: nil, messageId: "Message00000001", threadRootId: thread, emoji: nil)
            let original = ChatMessage(id: item.messageId!, channelId: item.channelId!, seq: "1",
                author: ChatAuthor(id: item.actorId, name: "actor", isGuest: false), content: ChatContent(version: 1, type: "text", text: "Original"),
                createdAt: item.createdAt, clientMessageId: UUID().uuidString.lowercased())
            var bodies: [Data] = []
            MockURLProtocol.handler = { request in
                let path = request.url!.path
                if path == "/api/chat/session" {
                    return (200, Data(#"{"token":"chat","author":{"id":"owner0000001","name":"Owner","isGuest":false}}"#.utf8))
                }
                XCTAssertEqual(path, "/api/chat/channels/channel00001/messages", "No DM creation, navigation, or read acknowledgement")
                if request.httpMethod == "GET" {
                    XCTAssertNil(thread)
                    return (200, try JSONEncoder().encode(ChatHistory(space: nil, channel: HistoryIdentity(id: item.channelId!, name: "general"),
                        messages: [original], cursor: "1", hasMore: false)))
                }
                let data = try XCTUnwrap(requestBodyData(request))
                bodies.append(data)
                let body = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
                XCTAssertEqual(body["threadRootId"] as? String, thread)
                XCTAssertEqual(body["replyToId"] as? String, thread == nil ? item.messageId : nil)
                if bodies.count == 1 { return (503, Data(#"{"error":"Try again"}"#.utf8)) }
                var sent = ChatMessage(id: "Message00000002", channelId: item.channelId!, seq: "2",
                    author: ChatAuthor(id: "owner0000001", name: "Owner", isGuest: false), content: ChatContent(version: 1, type: "text", text: "Reply"),
                    createdAt: item.createdAt, clientMessageId: try XCTUnwrap(body["clientMessageId"] as? String))
                sent.threadRootId = thread
                sent.replyTo = thread == nil ? MessageReply(message: original) : nil
                return (200, try JSONEncoder().encode(sent))
            }
            let draft = model.activityDraft(item)
            draft.text = "Reply"
            model.activityExpanded[item.id] = item
            model.activityItems = []
            XCTAssertEqual(model.activityVisibleItems.map(\.id), [item.id], "Polling/filtering cannot unmount the drafting row")
            XCTAssertFalse(draft === model.profileMessageDraft(personID: item.actorId))
            let first = await model.sendActivityReply(item)
            XCTAssertFalse(first)
            XCTAssertNotNil(draft.pending)
            let second = await model.sendActivityReply(item)
            XCTAssertTrue(second)
            XCTAssertEqual(bodies.count, 2)
            XCTAssertEqual(try JSONSerialization.jsonObject(with: XCTUnwrap(bodies.first)) as? NSDictionary,
                           try JSONSerialization.jsonObject(with: XCTUnwrap(bodies.last)) as? NSDictionary)
            XCTAssertEqual(model.chat.draft, "Keep the active draft")
            XCTAssertNil(model.selectedDirectMessageID)
            XCTAssertTrue(model.activityExpanded[item.id]?.unread == true)
        }
    }

    @MainActor
    func testProfileCompositionStaysLocalAndRetriesSameMessageBeforeOpeningDM() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let source = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "source", username: "source", displayName: "Source"), lastSeq: "0", readSeq: "0")
        let destination = DirectMessageConversation(id: "dm0000000002", peer: DirectMessagePeer(id: "peer00000001", username: "jordan", displayName: "Jordan"), lastSeq: "0", readSeq: "0", status: .outgoing)
        let person = MentionCardPerson(id: try XCTUnwrap(destination.peer).id, username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        model.directMessages = [source]
        var creates = 0
        var bodies: [[String: String]] = []
        var sent: ChatMessage?
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            if path == "/api/chat/session" {
                return (200, Data(#"{"token":"chat","author":{"id":"owner0000001","name":"Owner","isGuest":false}}"#.utf8))
            }
            if path == "/api/dms", request.httpMethod == "GET" {
                return (200, try JSONEncoder().encode(DirectMessagesResponse(conversations: [source])))
            }
            if path == "/api/dms", request.httpMethod == "POST" {
                creates += 1
                return (200, try JSONEncoder().encode(destination))
            }
            if path == "/api/chat/channels/\(destination.id)/messages", request.httpMethod == "POST" {
                let data = try XCTUnwrap(requestBodyData(request))
                let body = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: String])
                bodies.append(body)
                if bodies.count == 1 { throw URLError(.timedOut) }
                sent = ChatMessage(id: "Message00000001", channelId: destination.id, seq: "1",
                                   author: ChatAuthor(id: "owner0000001", name: "Owner", isGuest: false),
                                   content: ChatContent(version: 1, type: "text", text: try XCTUnwrap(body["text"])),
                                   createdAt: "now", clientMessageId: try XCTUnwrap(body["clientMessageId"]))
                return (200, try JSONEncoder().encode(sent!))
            }
            if path.hasSuffix("/messages"), request.httpMethod == "GET" {
                let id = String(path.split(separator: "/")[3])
                return (200, try JSONEncoder().encode(ChatHistory(space: HistoryIdentity(id: "", name: "Direct messages"),
                    channel: HistoryIdentity(id: id, name: id, direct: true), messages: id == destination.id ? [sent].compactMap { $0 } : [],
                    cursor: id == destination.id ? "1" : "0", hasMore: false)))
            }
            if path.hasSuffix("/read") || path == "/api/auth/logout" { return (204, Data()) }
            throw URLError(.badURL)
        }
        await model.select(directMessage: source)
        model.chat.draft = "Keep the active conversation's draft"
        let draft = model.profileMessageDraft(personID: person.id)
        draft.text = "Hello Jordan 👋"
        let other = model.profileMessageDraft(personID: "other0000001")
        other.text = "For someone else"
        XCTAssertTrue(draft === model.profileMessageDraft(personID: person.id), "reopening reuses the person's draft")
        XCTAssertEqual(creates, 0, "typing never resolves or creates a DM")
        XCTAssertEqual(model.selectedDirectMessageID, source.id)
        let first = await model.sendProfileMessage(to: person)
        XCTAssertFalse(first)
        XCTAssertEqual(draft.text, "Hello Jordan 👋")
        XCTAssertFalse(draft.editable, "uncertain payloads are frozen until confirmed")
        XCTAssertTrue(draft.error?.contains("Your message may not have sent") == true)
        XCTAssertEqual(model.selectedDirectMessageID, source.id, "a failed send never navigates")
        XCTAssertEqual(model.chat.draft, "Keep the active conversation's draft")
        let retry = await model.sendProfileMessage(to: person)
        XCTAssertTrue(retry)
        XCTAssertEqual(bodies.count, 2)
        XCTAssertEqual(bodies.first, bodies.last, "retry must keep the exact clientMessageId and payload")
        XCTAssertEqual(creates, 1)
        XCTAssertEqual(model.selectedDirectMessageID, destination.id)
        XCTAssertEqual(model.chat.messages.last?.content.text, "Hello Jordan 👋")
        XCTAssertEqual(draft.text, "")
        XCTAssertNil(draft.pending)
        XCTAssertEqual(other.text, "For someone else")
        await model.select(directMessage: source)
        XCTAssertEqual(model.chat.draft, "Keep the active conversation's draft")
        await model.logout()
        XCTAssertEqual(other.text, "")
        XCTAssertFalse(other === model.profileMessageDraft(personID: "other0000001"), "logout removes account drafts")
    }

    @MainActor
    func testProfileSendRefusalsAndRenamedRecipientKeepDraftAndWorkspace() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        model.selectedChannelID = "chan00000001"
        model.chat.draft = "Unrelated draft"
        let person = MentionCardPerson(id: "peer00000001", username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        let draft = model.profileMessageDraft(personID: person.id)
        draft.text = "Don't lose this"
        for code in ["dm_not_accepted", "dm_blocked"] {
            MockURLProtocol.handler = { request in
                // Selecting the retained channel reads its unread entry snapshot, independently of Send.
                if request.httpMethod == "GET", request.url?.path == "/api/spaces/unread" {
                    return (200, Data(#"{"spaces":[],"feedbackWaiting":0}"#.utf8))
                }
                if request.url?.path == "/api/blocks" { return (200, Data(#"{"blocks":[]}"#.utf8)) }
                if request.url?.path == "/api/drafts" {
                    return request.httpMethod == "GET"
                        ? (200, Data(#"{"drafts":[]}"#.utf8))
                        : (200, Data(#"{"channelId":"chan00000001","threadRootId":null,"text":"Unrelated draft","updatedAt":"2026-11-27T18:00:01.000000Z"}"#.utf8))
                }
                if request.httpMethod == "GET", request.url?.path == "/api/dms" { return (200, Data(#"{"conversations":[]}"#.utf8)) }
                XCTAssertEqual(request.url?.path, "/api/dms", "privacy refusal must happen before upload or send")
                return (403, Data(#"{"error":"server wording","code":"\#(code)"}"#.utf8))
            }
            let success = await model.sendProfileMessage(to: person)
            XCTAssertFalse(success)
            XCTAssertEqual(draft.error, DirectMessageErrors.message(code: code))
            XCTAssertEqual(draft.text, "Don't lose this")
            XCTAssertTrue(draft.editable)
            XCTAssertEqual(model.selectedChannelID, "chan00000001")
            XCTAssertEqual(model.chat.draft, "Unrelated draft")
        }
        MockURLProtocol.handler = { request in
            if request.httpMethod == "GET", request.url?.path == "/api/spaces/unread" {
                return (200, Data(#"{"spaces":[],"feedbackWaiting":0}"#.utf8))
            }
            if request.url?.path == "/api/blocks" { return (200, Data(#"{"blocks":[]}"#.utf8)) }
            if request.url?.path == "/api/drafts" {
                return request.httpMethod == "GET"
                    ? (200, Data(#"{"drafts":[]}"#.utf8))
                    : (200, Data(#"{"channelId":"chan00000001","threadRootId":null,"text":"Unrelated draft","updatedAt":"2026-11-27T18:00:01.000000Z"}"#.utf8))
            }
            if request.httpMethod == "GET" { return (200, Data(#"{"conversations":[]}"#.utf8)) }
            return (200, Data(#"{"id":"dm0000000002","peer":{"id":"new000000001","username":"jordan","displayName":"Someone else"},"lastSeq":"0","readSeq":"0"}"#.utf8))
        }
        let renamed = await model.sendProfileMessage(to: person)
        XCTAssertFalse(renamed)
        XCTAssertTrue(draft.error?.contains("no longer belongs") == true, "never send a stale profile's draft to a new username owner")
        XCTAssertEqual(draft.text, "Don't lose this")
        XCTAssertEqual(model.selectedChannelID, "chan00000001")
        MockURLProtocol.handler = { _ in (204, Data()) }
        await model.logout()
    }

    @MainActor
    func testProfileSendRequiresIncomingRequestAcceptanceInConversation() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        model.selectedChannelID = "chan00000001"
        let incoming = DirectMessageConversation(id: "dm0000000002", peer: DirectMessagePeer(id: "peer00000001", username: "jordan", displayName: "Jordan"), lastSeq: "1", readSeq: "0", status: .incoming)
        let person = MentionCardPerson(id: try XCTUnwrap(incoming.peer).id, username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        let draft = model.profileMessageDraft(personID: person.id)
        draft.text = "Keep this request reply"
        let file = try AttachmentStaging.stage(data: Data([4, 5]), filename: "reply.txt")
        draft.add([file])
        // Check both a loaded request and one discovered just before DM creation.
        for loaded in [true, false] {
            model.directMessages = loaded ? [incoming] : []
            MockURLProtocol.handler = { request in
                XCTAssertEqual(request.httpMethod, "GET", "must not create, accept, upload or send")
                // The retained channel's unread snapshot is also read-only; no writes are permitted.
                if request.url?.path == "/api/spaces/unread" {
                    return (200, Data(#"{"spaces":[],"feedbackWaiting":0}"#.utf8))
                }
                XCTAssertEqual(request.url?.path, "/api/dms")
                return (200, try JSONEncoder().encode(DirectMessagesResponse(conversations: [incoming])))
            }
            _ = model.profileMessageDraft(person: person)
            draft.startUploads()
            try? await draft.awaitUploads()
            XCTAssertEqual(draft.error, "Open conversation and accept this message request before sending.")
            let success = await model.sendProfileMessage(to: person)
            XCTAssertFalse(success)
            XCTAssertEqual(draft.error, "Open conversation and accept this message request before sending.")
            XCTAssertEqual(draft.text, "Keep this request reply")
            XCTAssertEqual(draft.files.first?.local, file)
            XCTAssertTrue(FileManager.default.fileExists(atPath: file.url.path))
            XCTAssertTrue(draft.editable)
            XCTAssertEqual(model.selectedChannelID, "chan00000001")
            XCTAssertNil(model.selectedDirectMessageID)
        }
        MockURLProtocol.handler = { _ in (204, Data()) }
        await model.logout()
    }

    @MainActor
    func testLogoutWhileProfileSendWaitsDiscardsDraftAndPreventsLateNavigation() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let person = MentionCardPerson(id: "peer00000001", username: "jordan", displayName: "Jordan", avatarId: nil, isSelf: false)
        let draft = model.profileMessageDraft(personID: person.id)
        draft.text = "Private draft"
        let file = try AttachmentStaging.stage(data: Data([1, 2, 3]), filename: "private.txt")
        draft.add([file])
        let started = expectation(description: "DM resolution started")
        var held: MockURLProtocol?
        MockURLProtocol.deferred = { request, urlRequest in
            guard urlRequest.url?.path == "/api/dms", urlRequest.httpMethod == "POST" else { return false }
            held = request; started.fulfill(); return true
        }
        MockURLProtocol.handler = { request in
            if request.httpMethod == "GET" { return (200, Data(#"{"conversations":[]}"#.utf8)) }
            return (204, Data())
        }
        let sending = Task { await model.sendProfileMessage(to: person) }
        await fulfillment(of: [started], timeout: 2)
        XCTAssertTrue(draft.sending)
        XCTAssertFalse(draft.editable)
        XCTAssertFalse(draft.canSend, "a second send is disabled")
        await model.logout()
        held?.respond(status: 200, data: Data(#"{"id":"dm0000000002","peer":{"id":"peer00000001","username":"jordan","displayName":"Jordan"},"lastSeq":"0","readSeq":"0"}"#.utf8))
        let result = await sending.value
        XCTAssertFalse(result)
        XCTAssertEqual(draft.text, "")
        XCTAssertTrue(draft.files.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.url.path))
        XCTAssertNil(model.selectedDirectMessageID)
        XCTAssertTrue(model.directMessages.isEmpty)
    }

    @MainActor
    func testDirectMessageCreationRefusalBelongsToCallerAndKeepsWorkspace() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let existing = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "maya", username: "maya", displayName: "Maya"), lastSeq: "9", readSeq: "7")
        model.directMessages = [existing]
        model.selectedDirectMessageID = existing.id
        model.error = "An unrelated workspace error."
        for (code, message) in [
            ("dm_not_accepted", "This person isn't accepting direct messages."),
            ("dm_blocked", "You blocked this person. Unblock them to message them."),
        ] {
            MockURLProtocol.handler = { request in
                // Voice status for the selected DM can arrive here too; only the create is under test.
                guard request.url?.path == "/api/dms" else { return (200, Data(#"{"enabled":false}"#.utf8)) }
                return (403, Data(#"{"error":"server wording","code":"\#(code)"}"#.utf8))
            }
            do {
                _ = try await model.createDirectMessage(username: "jordan")
                XCTFail("The dialog must receive the refusal")
            } catch {
                XCTAssertEqual(FriendlyError.message(for: error), message)
            }
            XCTAssertFalse(model.busy)
            XCTAssertEqual(model.error, "An unrelated workspace error.", "The failure must never pass through sidebar state")
            XCTAssertEqual(model.directMessages, [existing])
            XCTAssertEqual(model.selectedDirectMessageID, existing.id)
        }
    }

    @MainActor
    func testRequestsDeclineAndBlocksUpdateListsAndTimelines() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let alex = DirectMessagePeer(id: "member000002", username: "alex", displayName: "Alex")
        let jordan = DirectMessagePeer(id: "stranger0001", username: "jordan", displayName: "Jordan", avatarId: 412)
        model.directMessages = [
            DirectMessageConversation(id: "dm0000000001", peer: alex, lastSeq: "2", readSeq: "1"),
            DirectMessageConversation(id: "dm0000000003", peer: jordan, lastSeq: "1", readSeq: "0", status: .incoming),
        ]
        var blocks: [String] = []
        MockURLProtocol.handler = { request in
            switch (request.httpMethod, request.url!.path) {
            case ("POST", "/api/dms/dm0000000003/decline"): return (204, Data())
            case ("PUT", "/api/blocks/member000002"): blocks = ["member000002"]; return (204, Data())
            case ("DELETE", "/api/blocks/member000002"): blocks = []; return (204, Data())
            case ("GET", "/api/blocks"):
                let rows = blocks.map { #"{"id":"\#($0)","username":"alex","displayName":"Alex"}"# }.joined(separator: ",")
                return (200, Data(#"{"blocks":[\#(rows)]}"#.utf8))
            case ("POST", "/api/auth/logout"): return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        XCTAssertEqual(model.visibleDirectMessages.map(\.id), ["dm0000000001"])
        XCTAssertEqual(model.messageRequests.map(\.id), ["dm0000000003"])
        try await model.declineRequest(model.messageRequests[0])
        XCTAssertTrue(model.messageRequests.isEmpty)

        try await model.block(BlockTarget(peer: alex))
        XCTAssertEqual(model.blockedIDs, ["member000002"])
        XCTAssertEqual(model.chat.blockedAuthorIDs, ["member000002"], "timelines collapse their messages at once")
        XCTAssertEqual(model.directMessages.first?.blocked, true)
        try await model.unblock(accountID: "member000002")
        XCTAssertTrue(model.blockedIDs.isEmpty)
        XCTAssertTrue(model.chat.blockedAuthorIDs.isEmpty)
        XCTAssertEqual(model.directMessages.first?.blocked, false)
        do {
            try await model.block(BlockTarget(id: "owner0000001", username: "owner", displayName: "Owner"))
            XCTFail("You can't block yourself")
        } catch {}
        await model.logout()
        XCTAssertTrue(model.blockedAccounts.isEmpty)
        XCTAssertNil(model.directMessagePrivacy)
    }

    @MainActor
    func testSelfNotesCreateWithOwnUsernameAndReuseWithoutSpace() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "self00000001", username: "notes_owner", displayName: "Notes Owner")
        model.directMessages = [DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "other", username: "other", displayName: "Other"), lastSeq: "0", readSeq: "0")]
        var creates = 0
        MockURLProtocol.handler = { request in
            switch (request.httpMethod, request.url!.path) {
            case ("POST", "/api/dms"):
                creates += 1
                let body = try JSONSerialization.jsonObject(with: XCTUnwrap(requestBodyData(request))) as? [String: String]
                XCTAssertEqual(body, ["username": "notes_owner"])
                return (200, Data(#"{"id":"dm0000000002","peer":{"id":"self00000001","username":"notes_owner","displayName":"Notes Owner"},"lastSeq":"0","readSeq":"0"}"#.utf8))
            case ("GET", "/api/chat/channels/dm0000000002/messages"):
                return (200, Data(#"{"space":{"id":"","name":"Direct messages"},"channel":{"id":"dm0000000002","name":"Notes Owner","direct":true},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
            case ("POST", "/api/chat/session"):
                return (200, Data(#"{"token":"fixture-chat","author":{"id":"self00000001","name":"Notes Owner","isGuest":false}}"#.utf8))
            case ("POST", "/api/dms/dm0000000002/read"), ("POST", "/api/auth/logout"): return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        await model.openSelfDirectMessage()
        XCTAssertEqual(creates, 1)
        XCTAssertFalse(model.busy)
        XCTAssertEqual(model.selectedDirectMessageID, "dm0000000002")
        XCTAssertEqual(model.chat.channelName, "Notes Owner")
        await model.openSelfDirectMessage()
        XCTAssertEqual(creates, 1, "reopening must not create another notes conversation")
        XCTAssertEqual(model.directMessages.count, 2, "the peer conversation stays alongside notes")
        XCTAssertNil(model.selectedSpaceID)
        await model.logout()
    }

    @MainActor
    func testDirectMessagesSharePrefetchAndRestoreSeparateSnapshots() async throws {
        let model = AppModel(api: client())
        let account = Account(id: "me", username: "me", displayName: "Me", avatarId: 7,
                              avatarAsset: "Pic0000000000000self", avatarUrl: "https://cdn.caper.chat/assets/self?sig=picture")
        model.account = account
        model.receiveProfileConnection(.connected)
        let first = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "a", username: "alpha", displayName: "Alpha"), lastSeq: "9007199254740993", readSeq: "0")
        let second = DirectMessageConversation(id: "dm0000000002", peer: DirectMessagePeer(id: "b", username: "beta", displayName: "Beta"), lastSeq: "7", readSeq: "0")
        model.directMessages = [first, second]
        let prefetched = expectation(description: "read-only history fetched")
        var reads: [String: Int] = [:]
        var sessions = 0
        MockURLProtocol.handler = { request in
            let path = request.url!.path
            if path.hasSuffix("/messages") {
                let id = String(path.split(separator: "/")[3])
                reads[id, default: 0] += 1
                let cursor = id == first.id ? "9007199254740993" : "7"
                if id == first.id && reads[id] == 1 { prefetched.fulfill() }
                return (200, Data("""
                {"space":{"id":"","name":"Direct messages"},"channel":{"id":"\(id)","name":"\(id)","direct":true},"messages":[{"id":"message-\(id)","channelId":"\(id)","seq":"\(cursor)","author":{"id":"other","name":"Other","isGuest":false},"content":{"version":1,"type":"text","text":"Only in \(id)"},"createdAt":"now","clientMessageId":"client-\(id)"}],"cursor":"\(cursor)","hasMore":false}
                """.utf8))
            }
            if path == "/api/chat/session" {
                sessions += 1
                return (200, Data(#"{"token":"chat","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            }
            if path.hasSuffix("/read") || path == "/api/auth/logout" { return (204, Data()) }
            throw URLError(.badURL)
        }
        model.prefetch(directMessage: first)
        await fulfillment(of: [prefetched], timeout: 2)
        XCTAssertEqual(sessions, 0, "hover never creates a sending capability")
        await model.select(directMessage: first)
        XCTAssertEqual(model.ownPresence, .online, "opening a DM does not disconnect the account")
        model.chat.draft = "private Alpha draft"
        await model.select(directMessage: second)
        XCTAssertEqual(model.ownPresence, .online, "replacing the chat subscription must not flash unavailable")
        XCTAssertEqual(model.account?.avatarPicture, account.avatarPicture)
        XCTAssertEqual(model.chat.currentSnapshot()?.cursor, "7")
        XCTAssertEqual(model.chat.messages.map(\.content.text), ["Only in dm0000000002"])
        XCTAssertEqual(model.chat.draft, "")
        await model.select(directMessage: first)
        XCTAssertEqual(model.ownPresence, .online)
        XCTAssertEqual(model.account?.avatarPicture, account.avatarPicture)
        XCTAssertEqual(model.chat.currentSnapshot()?.cursor, "9007199254740993")
        XCTAssertEqual(model.chat.messages.map(\.content.text), ["Only in dm0000000001"])
        XCTAssertEqual(model.chat.currentSnapshot()?.channel?.direct, true)
        XCTAssertEqual(model.chat.draft, "private Alpha draft")
        XCTAssertEqual(reads, [first.id: 1, second.id: 1], "visited DMs never reload the first page")
        let openSessions = sessions
        await model.select(directMessage: first)
        XCTAssertEqual(sessions, openSessions, "repeat clicks preserve the live chat")
        await model.logout()
        XCTAssertNil(model.ownPresence, "logout still clears account presence")
        XCTAssertEqual(model.navigationCacheCounts.visited, 0)
    }

    @MainActor
    func testDirectMessageNavigationWorksWithoutSpaceAndClearsOnLogout() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "me", username: "me", displayName: "Me")
        let dm = DirectMessageConversation(id: "dm0000000001", peer: DirectMessagePeer(id: "peer", username: "peer", displayName: "Peer"), lastSeq: "1", readSeq: "0")
        MockURLProtocol.handler = { request in
            switch request.url!.path {
            case "/api/chat/channels/dm0000000001/messages":
                return (200, Data(#"{"space":{"id":"","name":"Direct messages"},"channel":{"id":"dm0000000001","name":"Peer","direct":true},"messages":[],"cursor":"1","hasMore":false}"#.utf8))
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            case "/api/dms/dm0000000001/read": return (204, Data())
            case "/api/dms": return (200, Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"peer","displayName":"Peer"},"lastSeq":"1","readSeq":"1"}]}"#.utf8))
            case "/api/auth/logout": return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        await model.select(directMessage: dm)
        XCTAssertNil(model.selectedSpaceID)
        XCTAssertEqual(model.selectedDirectMessageID, dm.id)
        XCTAssertEqual(model.chat.spaceName, "Direct messages")
        XCTAssertEqual(model.chat.channelName, "Peer")
        await model.logout()
        XCTAssertTrue(model.directMessages.isEmpty)
        XCTAssertNil(model.selectedDirectMessageID)
    }

    @MainActor
    func testARefreshedPeerProfileRenamesTheOpenDirectMessage() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "me", username: "me", displayName: "Me")
        var peerName = "Peer"
        MockURLProtocol.handler = { request in
            switch request.url!.path {
            case "/api/chat/channels/dm0000000001/messages":
                return (200, Data(#"{"space":{"id":"","name":"Direct messages"},"channel":{"id":"dm0000000001","name":"Peer","direct":true},"messages":[],"cursor":"1","hasMore":false}"#.utf8))
            case "/api/chat/session": return (200, Data(#"{"token":"chat","author":{"id":"me","name":"Me","isGuest":false}}"#.utf8))
            case "/api/dms/dm0000000001/read": return (204, Data())
            case "/api/dms": return (200, Data(#"{"conversations":[{"id":"dm0000000001","peer":{"id":"peer","username":"peer","displayName":"\#(peerName)"},"lastSeq":"1","readSeq":"1"}]}"#.utf8))
            case "/api/auth/logout": return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        await model.refreshDirectMessages()
        let dm = try XCTUnwrap(model.directMessages.first)
        await model.select(directMessage: dm)
        XCTAssertEqual(model.chat.channelName, "Peer")
        // A rename whose live event was missed: the next list refresh repairs the header too.
        peerName = "Peer Renamed"
        await model.refreshDirectMessages()
        XCTAssertEqual(model.directMessages.first?.peer?.displayName, "Peer Renamed")
        XCTAssertEqual(model.chat.channelName, "Peer Renamed")
        await model.logout()
    }

    /// Web's typing row: one typist shows their own word and emoji; two or
    /// more keep the plain wording and the dots.
    func testTypingIndicatorShowsOnlyALoneTypistsStatus() throws {
        let json = #"{"id":"member000001","name":"Rose","isGuest":false,"typingStatus":{"emojis":["🦆","💯","🦆"],"verb":"yapping"}}"#
        let rose = try JSONDecoder().decode(ChatAuthor.self, from: Data(json.utf8))
        let maya = ChatAuthor(id: "member000002", name: "Maya", isGuest: false)
        XCTAssertEqual(TypingIndicator([rose]).label, "Rose is yapping…")
        XCTAssertEqual(TypingIndicator([rose]).emojis, ["🦆", "💯", "🦆"])
        XCTAssertEqual(TypingIndicator([maya]).label, "Maya is typing…")
        XCTAssertEqual(TypingIndicator(names: ["Rose"], status: TypingStatus(emojis: ["🔥"], verb: "  ")).label, "Rose is typing…")
        XCTAssertEqual(TypingIndicator([rose, maya]).label, "Rose and Maya are typing…")
        XCTAssertEqual(TypingIndicator([rose, maya]).emojis, [])
        XCTAssertEqual(TypingIndicator([rose, maya, maya]).label, "Several people are typing…")
        XCTAssertTrue(TypingIndicator([]).isEmpty)
        // The plain status goes out with a null word.
        let body = try JSONSerialization.jsonObject(with: JSONEncoder().encode(TypingStatus.plain)) as? [String: Any]
        XCTAssertEqual(body?["emojis"] as? [String], [])
        XCTAssertTrue(body?["verb"] is NSNull)
    }
}
