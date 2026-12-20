import Foundation

public struct APIError: LocalizedError, Equatable {
    public let status: Int
    public let message: String
    public let code: String?
    public let attemptsRemaining: Int?
    /// Seconds until a refused request may be tried again (a 429's body or `Retry-After`).
    public let retryAfterSeconds: Int?
    public var errorDescription: String? { message }

    public init(status: Int, message: String, code: String? = nil, attemptsRemaining: Int? = nil, retryAfterSeconds: Int? = nil) {
        self.status = status; self.message = message; self.code = code; self.attemptsRemaining = attemptsRemaining
        self.retryAfterSeconds = retryAfterSeconds
    }

    var endsVoiceAccess: Bool {
        code != "ice_restart_retry" && code != "track_gone" && [401, 403, 404].contains(status)
    }

    var isApiDraining: Bool {
        status == 503 && code == "api_draining"
    }

    var retryableVoiceControl: Bool {
        if code == "ice_restart_invalid" { return false }
        if code == "ice_restart_retry" { return true }
        return status == 408 || status == 429 || status >= 500
            || (status == 409 && code == "ice_restart_pending")
    }
}

private struct ErrorBody: Decodable { let error: String?; let attemptsRemaining: Int?; let code: String?; let retryAfterSeconds: Int? }
public struct EmailChallenge: Decodable, Sendable, Equatable {
    public let challengeId: String
    /// Seconds until another code may be requested: the cooldown between
    /// codes, or with `resendsRemaining` 0 the wait until the limit lifts.
    public let resendAfterSeconds: Int?
    public let resendsRemaining: Int?
    public let reused: Bool?
}
private struct Verification: Decodable { let account: Account; let token: String }
private struct SessionInput: Encodable { let name: String }
private struct EmailInput: Encodable { let email: String }
private struct VerifyInput: Encodable { let challengeId: String; let code: String; let tokenTransport = "bearer" }
private struct ProfileInput: Encodable { let username: String; let displayName: String; let avatar: ProfileAvatarInput? }
private struct SendInput: Encodable {
    let clientMessageId: String
    let text: String
    /// Omitted (nil) unless files are attached.
    let attachmentIds: [String]?
    let spoilerAttachmentIds: [String]?
    let threadRootId: String?
    let broadcast: Bool?
    let replyToId: String?
    /// Omitted (nil) unless a KLIPY GIF is sent; never with `attachmentIds`.
    let gif: ChatGif?
    /// Only `true` (the composer's preview was removed); otherwise omitted.
    let suppressEmbeds: Bool?
}
private struct EmbedPreviewInput: Encodable { let url: String }
/// `{embed}`; a card this client cannot draw reads as none.
private struct EmbedPreviewBody: Decodable {
    let embed: ChatEmbed?
    private enum CodingKeys: String, CodingKey { case embed }
    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        embed = try? values.decode(ChatEmbed.self, forKey: .embed)
    }
}
private struct AttachmentURLsInput: Encodable { let ids: [String] }
/// A completed profile picture: the account it now belongs to, already applied.
private struct AvatarCompletion: Decodable { let account: Account }
/// A completed space icon: the space it now belongs to, already applied.
private struct SpaceIconCompletion: Decodable { let space: Space }
private struct ReactionInput: Encodable { let emoji: String; let active: Bool }
private struct PinInput: Encodable { let active: Bool }
public struct EditAttachmentInput: Encodable, Sendable, Equatable {
    public let id: String
    public let spoiler: Bool
    public init(id: String, spoiler: Bool) { self.id = id; self.spoiler = spoiler }
}
public enum EditGifChange: Equatable, Sendable {
    case keep
    case remove
    case set(ChatGif)
}
private struct EditInput: Encodable {
    let text: String
    let expectedRevision: Int
    let attachments: [EditAttachmentInput]?
    let gif: EditGifChange
    enum CodingKeys: String, CodingKey { case text, expectedRevision, attachments, gif }
    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(text, forKey: .text)
        try container.encode(expectedRevision, forKey: .expectedRevision)
        try container.encodeIfPresent(attachments, forKey: .attachments)
        switch gif {
        case .keep: break
        case .remove: try container.encodeNil(forKey: .gif)
        case .set(let value): try container.encode(value, forKey: .gif)
        }
    }
}
private struct SpaceInput: Encodable { let name: String }
private struct SpaceOrderInput: Encodable { let spaces: [String] }
private struct ChannelInput: Encodable {
    let name: String
    let privateChannel: Bool
    /// Only creation sends it; nil is left out (the channel PATCH rejects it).
    var category: String? = nil
    enum CodingKeys: String, CodingKey { case name; case privateChannel = "private"; case category }
}
/// `{"emoji": null}` clears a category's emoji, so nil is sent rather than omitted.
private struct CategoryInput: Encodable {
    let name: String
    let emoji: String?
    private enum CodingKeys: String, CodingKey { case name, emoji }
    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(name, forKey: .name)
        try values.encode(emoji, forKey: .emoji)
    }
}
/// `{"category": null}` lists a channel without a category.
private struct ChannelCategoryInput: Encodable {
    let category: String?
    private enum CodingKeys: String, CodingKey { case category }
    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(category, forKey: .category)
    }
}
private struct UsernameInput: Encodable { let username: String }
/// `{"name": null}` clears a group's name, so nil is sent rather than omitted.
private struct GroupNameInput: Encodable {
    let name: String?
    private enum CodingKeys: String, CodingKey { case name }
    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(name, forKey: .name)
    }
}
/// nil fields are omitted, which the API reads as null: default channel,
/// never expires, no use limit.
private struct InviteLinkInput: Encodable { let channelId: String?; let maxAge: Int?; let maxUses: Int? }
private struct VanityLink: Codable { let code: String? }
/// `{"channelId": null}` turns join messages off, so nil is sent rather than omitted.
private struct JoinChannel: Codable {
    let channelId: String?
    private enum CodingKeys: String, CodingKey { case channelId }
    init(channelId: String?) { self.channelId = channelId }
    init(from decoder: Decoder) throws {
        channelId = try decoder.container(keyedBy: CodingKeys.self).decodeIfPresent(String.self, forKey: .channelId)
    }
    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(channelId, forKey: .channelId)
    }
}
/// `markUnread` moves the read position back to `seq` (Mark unread); left
/// out, reads only ever advance.
private struct ReadInput: Encodable {
    let seq: String
    var markUnread: Bool? = nil
}
/// A new role: nil fields are left out (`template` fills bits and an empty name).
private struct RoleInput: Encodable { let name: String; let color: Int?; let permissions: String?; let template: String? }
/// A role change: absent fields stay; `color: .some(nil)` sends null, which clears it.
private struct RoleChange: Encodable {
    let name: String?
    let color: Int??
    let permissions: String?
    private enum CodingKeys: String, CodingKey { case name, color, permissions }
    func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encodeIfPresent(name, forKey: .name)
        if let color { try values.encode(color, forKey: .color) }
        try values.encodeIfPresent(permissions, forKey: .permissions)
    }
}
private struct RoleOrderInput: Encodable { let roles: [String] }
private struct MemberRolesInput: Encodable { let roleIds: [String] }
private struct OverwriteInput: Encodable { let allow: String; let deny: String }
/// `appId` is the bundle ID the server sends to (APNs topic); nil is left out.
private struct PushDeviceInput: Encodable { let platform: String; let token: String; let appId: String? }
public struct MembersResponse: Decodable, Sendable {
    public let members: [Member]
    public let invitations: [Member]
    private enum CodingKeys: String, CodingKey { case members, invitations }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        members = try values.decode([Member].self, forKey: .members)
        invitations = try values.decodeIfPresent([Member].self, forKey: .invitations) ?? []
    }
}

/// One page of a space's members (`GET /api/spaces/{id}/members?after=&q=`):
/// `next` is the following page's `after`, nil once everyone is listed.
public struct MemberPage: Decodable, Sendable {
    public let members: [Member]
    public let next: String?
    public let memberCount: Int?
    public init(members: [Member], next: String? = nil, memberCount: Int? = nil) {
        self.members = members; self.next = next; self.memberCount = memberCount
    }
    private enum CodingKeys: String, CodingKey { case members, next, memberCount }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        members = try values.decode([Member].self, forKey: .members)
        next = try values.decodeIfPresent(String.self, forKey: .next)
        memberCount = try values.decodeIfPresent(Int.self, forKey: .memberCount)
    }
}

public actor APIClient {
    public nonisolated let baseURL: URL
    private let session: URLSession
    private let tokenStore: TokenStore
    private var token: String?
    public var isSignedIn: Bool { token != nil }
    private var authGeneration: UInt64 = 0
    /// The signed-in chat capability and the account token that minted it. It is
    /// bound to the account session, not a conversation, so opening channels
    /// reuses it (like web, Android and desktop) until the server refuses it.
    private var cachedChatSession: (account: String, session: ChatSession)?
    private var inFlightChatSession: (id: UInt64, account: String, task: Task<ChatSession, Error>)?
    private var nextChatSessionID: UInt64 = 0
    private let decoder = JSONDecoder()
    private let encoder = JSONEncoder()

    public init(baseURL: URL = URL(string: "https://caper.chat")!, session: URLSession? = nil, tokenStore: TokenStore? = nil) {
        self.baseURL = baseURL
        self.session = session ?? SecureSession.make()
        let resolvedStore = tokenStore ?? KeychainTokenStore(service: Self.sessionService(for: baseURL))
        self.tokenStore = resolvedStore
        token = try? resolvedStore.load()
    }

    public nonisolated static func sessionService(for baseURL: URL) -> String {
        let scheme = baseURL.scheme?.lowercased() ?? "invalid"
        let host = baseURL.host?.lowercased() ?? "invalid"
        let port = baseURL.port ?? (scheme == "https" ? 443 : scheme == "http" ? 80 : 0)
        if scheme == "https", host == "caper.chat", port == 443 { return "chat.caper.session" }
        return "chat.caper.session.\(scheme).\(host).\(port)"
    }

    public func authorizationToken() -> String? { token }

    /// Which app and release sends API requests, as `x-caper-client` for the
    /// API's request logs: `ios/2026.11.19.3` or `macos/2026.11.19.3`.
    static let clientLabel: String = {
        #if os(iOS)
        let platform = "ios"
        #else
        let platform = "macos"
        #endif
        return "\(platform)/\(Bundle.main.caperVersion ?? "dev")"
    }()

    /// Public immutable release snapshot. Never send account tokens or cookies.
    public func whatsNew(platform: String, revision: String) async throws -> WhatsNewSnapshot {
        guard ["ios", "macos"].contains(platform), WhatsNewSnapshot.validRevision(revision),
              var url = URLComponents(url: baseURL, resolvingAgainstBaseURL: true) else { throw URLError(.badURL) }
        url.path = "/api/whats-new"
        url.queryItems = [URLQueryItem(name: "platform", value: platform), URLQueryItem(name: "revision", value: revision)]
        url.fragment = nil
        guard let endpoint = url.url else { throw URLError(.badURL) }
        var request = URLRequest(url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 25)
        request.httpShouldHandleCookies = false
        let (bytes, response) = try await session.bytes(for: request)
        defer { bytes.task.cancel() }
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            throw APIError(status: (response as? HTTPURLResponse)?.statusCode ?? 502, message: "Release notes are not available yet.")
        }
        guard response.expectedContentLength <= Int64(WhatsNewSnapshot.maximumBytes) else { throw URLError(.dataLengthExceedsMaximum) }
        var data = Data()
        for try await byte in bytes {
            guard data.count < WhatsNewSnapshot.maximumBytes else { throw URLError(.dataLengthExceedsMaximum) }
            data.append(byte)
        }
        return try decoder.decode(WhatsNewSnapshot.self, from: data).validated(platform: platform, revision: revision)
    }

    /// The newest phone build its store hands to every tester
    /// (`/api/updates/ios`), and on iOS the newest one internal testers have,
    /// for "Update available". Public; never sends account tokens or cookies.
    public func newestPhoneBuild(platform: String) async throws -> (build: Int64, internalBuild: Int64?) {
        guard ["ios", "android"].contains(platform),
              var url = URLComponents(url: baseURL, resolvingAgainstBaseURL: true) else { throw URLError(.badURL) }
        url.path = "/api/updates/\(platform)"
        url.query = nil; url.fragment = nil
        guard let endpoint = url.url else { throw URLError(.badURL) }
        var request = URLRequest(url: endpoint, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 25)
        request.httpShouldHandleCookies = false
        let (data, response) = try await session.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 1024 else { throw URLError(.badServerResponse) }
        struct Release: Decodable {
            let build: Int64; let internalBuild: Int64?
            enum CodingKeys: String, CodingKey { case build, internalBuild = "internal" }
        }
        let release = try JSONDecoder().decode(Release.self, from: data)
        guard release.build > 0 else { throw URLError(.cannotParseResponse) }
        return (release.build, release.internalBuild.flatMap { $0 >= release.build ? $0 : nil })
    }

    public func account() async throws -> Account? {
        do { return try await request("api/account/me") }
        catch let error as APIError where error.status == 401 { return nil }
    }

    private struct SquishBatchInput: Encodable {
        let squishes: Int
        let flings: Int
        let client: String
    }

    /// Fire-and-forget batch of loader caper squishes and dizzy flings.
    public func reportSquishes(squishes: Int, flings: Int, client: String) async {
        var remainingSquishes = max(0, squishes)
        var remainingFlings = max(0, flings)
        while remainingSquishes > 0 || remainingFlings > 0 {
            let batchSquishes = min(remainingSquishes, 200)
            let batchFlings = min(remainingFlings, 200)
            remainingSquishes -= batchSquishes
            remainingFlings -= batchFlings
            let body = SquishBatchInput(squishes: batchSquishes, flings: batchFlings, client: client)
            _ = try? await request("api/squishes", method: "POST", body: body) as Empty
        }
    }

    public func requestCode(email: String) async throws -> EmailChallenge {
        try await request("api/auth/email/request", method: "POST", body: EmailInput(email: email))
    }

    public func verify(challengeId: String, code: String) async throws -> Account {
        authGeneration &+= 1
        let generation = authGeneration
        let result: Verification = try await request("api/auth/email/verify", method: "POST", body: VerifyInput(challengeId: challengeId, code: code))
        guard generation == authGeneration else { throw CancellationError() }
        try tokenStore.save(result.token)
        token = result.token
        cachedChatSession = nil
        inFlightChatSession = nil
        return result.account
    }

    public func updateProfile(username: String, displayName: String, avatar: ProfileAvatarInput? = nil) async throws -> Account {
        let account: Account = try await request("api/account/profile", method: "POST", body: ProfileInput(username: username, displayName: displayName, avatar: avatar))
        // The next conversation mints a session carrying the new author name.
        cachedChatSession = nil
        inFlightChatSession = nil
        return account
    }

    public func logout() async throws {
        authGeneration &+= 1
        let revokedToken = token
        token = nil
        cachedChatSession = nil
        inFlightChatSession = nil
        try tokenStore.clear()
        guard let revokedToken else { return }
        let _: Empty = try await request("api/auth/logout", method: "POST", extraHeaders: ["authorization": "Bearer \(revokedToken)"])
    }

    public func spaces() async throws -> SpacesResponse { try await request("api/spaces") }
    public func spaceVoiceActivity() async throws -> SpaceVoiceActivityResponse { try await request("api/spaces/voice-activity") }
    public func unreadThreads(channelID: String) async throws -> [UnreadThread] {
        let response: UnreadThreadsResponse = try await request("api/chat/channels/\(try pathID(channelID))/threads/unread")
        guard response.threads.allSatisfy({ !$0.rootId.isEmpty && (try? Sequence.compare($0.seq, "0")) != nil }) else {
            throw APIError(status: 502, message: "Couldn’t load unread threads. Try again.")
        }
        return response.threads
    }
    public func markThreadRead(channelID: String, rootID: String, seq: String, markUnread: Bool = false) async throws {
        _ = try Sequence.compare(seq, "0")
        let _: Empty = try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(rootID))/thread/read", method: "PUT", body: ReadInput(seq: seq, markUnread: markUnread ? true : nil))
    }
    public func unreadSpaces() async throws -> UnreadSpacesResponse {
        let response: UnreadSpacesResponse = try await request("api/spaces/unread")
        return response
    }
    public func markChannelRead(spaceID: String, channelID: String, seq: String, markUnread: Bool = false) async throws {
        _ = try Sequence.compare(seq, "0")
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/read", method: "POST", body: ReadInput(seq: seq, markUnread: markUnread ? true : nil))
    }
    public struct SpaceReadChannel: Codable, Sendable {
        public let id: String
        public let seq: String
    }
    public struct SpaceReadResponse: Codable, Sendable {
        public let channels: [SpaceReadChannel]
    }
    public func markSpaceRead(spaceID: String) async throws -> [SpaceReadChannel] {
        let response: SpaceReadResponse = try await request("api/spaces/\(try pathID(spaceID))/read", method: "POST")
        return response.channels
    }
    public struct ThreadSubscription: Codable, Sendable, Equatable {
        public let state: String
        public let participating: Bool
        public var isFollowing: Bool { state == "following" || (state == "default" && participating) }
    }
    private struct ThreadSubscriptionInput: Encodable { let state: String }
    public func threadSubscription(channelID: String, rootID: String) async throws -> ThreadSubscription {
        try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(rootID))/thread/subscription")
    }
    public func setThreadSubscription(channelID: String, rootID: String, state: String) async throws -> ThreadSubscription {
        try await request(
            "api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(rootID))/thread/subscription",
            method: "PUT",
            body: ThreadSubscriptionInput(state: state)
        )
    }
    /// A message link's original and its space (nil for a DM), or nil when
    /// this account can't see it: the API answers no access and no message alike.
    public func messageLink(_ link: MessageLinkTarget) async throws -> ForwardSource? {
        do {
            let source: ForwardSource = try await request("api/chat/message-links/\(try pathID(link.channelID))/\(try messagePathID(link.messageID))")
            guard source.message.id == link.messageID, source.message.channelId == link.channelID else {
                throw APIError(status: 502, message: "Message is unavailable.")
            }
            return source
        } catch let error as APIError where error.status == 404 { return nil }
    }
    /// Pair DMs and groups together, by latest activity. Without `groups=1` the
    /// server omits groups, which carry `group` instead of `peer`.
    public func directMessages() async throws -> [DirectMessageConversation] {
        let response: DirectMessagesResponse = try await request("api/dms?groups=1")
        guard response.conversations.allSatisfy({
            (try? Sequence.compare($0.lastSeq, "0")) != nil && (try? Sequence.compare($0.readSeq, "0")) != nil
                && (try? Sequence.compare($0.readSeq, $0.lastSeq)) != .orderedDescending
        }) else { throw APIError(status: 502, message: "Couldn’t load your direct messages. Try again.") }
        return response.conversations
    }
    /// Everyone you can `@` in a DM: accounts sharing an active space or a DM with you.
    public func people() async throws -> [Person] {
        let response: PeopleResponse = try await request("api/people")
        return response.people
    }
    public func createDirectMessage(username: String) async throws -> DirectMessageConversation {
        try await request("api/dms", method: "POST", body: UsernameInput(username: username))
    }
    public func lookupDirectPerson(username: String) async throws -> Person {
        try await request("api/dms/lookup", method: "POST", body: UsernameInput(username: username))
    }
    /// Accepts an incoming request (idempotent); the conversation comes back `accepted`.
    public func acceptDirectMessage(id: String) async throws -> DirectMessageConversation {
        let conversation: DirectMessageConversation = try await request("api/dms/\(try pathID(id))/accept", method: "POST")
        guard conversation.id == id else { throw APIError(status: 502, message: "Couldn’t open this conversation.") }
        return conversation
    }
    /// Hides an incoming request from you only; the sender is not told.
    public func declineDirectMessage(id: String) async throws {
        let _: Empty = try await request("api/dms/\(try pathID(id))/decline", method: "POST")
    }
    /// Starts a group with two or more other people, or reopens the most
    /// recently active one with exactly them unless `separate`.
    public func createGroupDirectMessage(usernames: [String], separate: Bool = false) async throws -> DirectMessageConversation {
        struct Input: Encodable { let usernames: [String]; let new: Bool }
        let conversation: DirectMessageConversation = try await request("api/dms/groups", method: "POST", body: Input(usernames: usernames, new: separate))
        guard conversation.group != nil else { throw APIError(status: 502, message: "Couldn’t open this conversation.") }
        return conversation
    }
    /// Nil or empty clears the name, so the group shows its members' names.
    public func renameGroup(id: String, name: String?) async throws -> DirectMessageConversation {
        let conversation: DirectMessageConversation = try await request("api/dms/\(try pathID(id))/group", method: "PATCH", body: GroupNameInput(name: name))
        guard conversation.id == id, conversation.group != nil else { throw APIError(status: 502, message: "Couldn’t rename the group. Try again.") }
        return conversation
    }
    /// Any member adds people (already present ones are ignored), up to ten in all.
    public func addGroupMembers(id: String, usernames: [String]) async throws -> DirectMessageConversation {
        struct Input: Encodable { let usernames: [String] }
        let conversation: DirectMessageConversation = try await request("api/dms/\(try pathID(id))/members", method: "POST", body: Input(usernames: usernames))
        guard conversation.id == id, conversation.group != nil else { throw APIError(status: 502, message: "Couldn’t add people. Try again.") }
        return conversation
    }
    /// Your own account ID leaves the group; only its owner removes anyone else.
    public func removeGroupMember(id: String, accountID: String) async throws {
        let _: Empty = try await request("api/dms/\(try pathID(id))/members/\(try pathID(accountID))", method: "DELETE")
    }
    public func blocks() async throws -> [BlockedAccount] {
        let response: BlocksResponse = try await request("api/blocks")
        return response.blocks
    }
    /// Idempotent. Also declines any pending request from them.
    public func block(accountID: String) async throws {
        let _: Empty = try await request("api/blocks/\(try pathID(accountID))", method: "PUT")
    }
    public func unblock(accountID: String) async throws {
        let _: Empty = try await request("api/blocks/\(try pathID(accountID))", method: "DELETE")
    }
    public func privacy() async throws -> PrivacySettings { try await request("api/account/privacy") }
    public func updatePrivacy(_ directMessages: DirectMessagePrivacy) async throws -> PrivacySettings {
        try await request("api/account/privacy", method: "PUT", body: PrivacySettings(directMessages: directMessages))
    }
    public func typingStatus() async throws -> TypingStatus { try await request("api/account/typing-status") }
    /// Returns the saved status; a 400 means an unsupported emoji or too long a word.
    public func updateTypingStatus(_ status: TypingStatus) async throws -> TypingStatus {
        try await request("api/account/typing-status", method: "PUT", body: status)
    }
    public func markDirectMessageRead(id: String, seq: String, markUnread: Bool = false) async throws {
        let _: Empty = try await request("api/dms/\(try pathID(id))/read", method: "POST", body: ReadInput(seq: seq, markUnread: markUnread ? true : nil))
    }
    /// Account-wide activity; listing never acknowledges unread entries.
    func activityInbox(filter: ActivityFilter, unread: Bool, cursor: String?) async throws -> ActivityPage {
        var query = URLComponents()
        query.queryItems = [URLQueryItem(name: "filter", value: filter.rawValue), URLQueryItem(name: "unread", value: String(unread))]
        if let cursor { query.queryItems?.append(URLQueryItem(name: "cursor", value: cursor)) }
        // '+' is legal in URL query syntax but form parsers decode it as a space.
        return try await request("api/notifications/inbox?" + (query.percentEncodedQuery ?? "").replacingOccurrences(of: "+", with: "%2B"))
    }

    /// Mark as read from a system notification: the conversation (or thread) up to the message.
    func readFromNotification(messageID: String) async throws -> NotificationActionResult {
        try await request("api/notifications/messages/\(try messagePathID(messageID))/read", method: "POST", body: [String: String]())
    }

    /// Reply from a system notification, where the in-app inbox would: in the thread, or as a reply.
    func replyFromNotification(messageID: String, clientMessageID: String, text: String) async throws -> NotificationActionResult {
        try await request("api/notifications/messages/\(try messagePathID(messageID))/reply", method: "POST",
                          body: ["clientMessageId": clientMessageID, "text": text])
    }

    func readActivity(ids: [String]) async throws -> ActivityRead {
        struct Input: Encodable { let ids: [String] }
        return try await request("api/notifications/inbox/read", method: "POST", body: Input(ids: ids))
    }

    /// The account's synced drafts, most recently changed first; cleared ones
    /// have empty text (docs/media.md, "Draft sync").
    func drafts() async throws -> [ServerDraft] {
        let response: ServerDrafts = try await request("api/drafts")
        return response.drafts
    }

    /// Saves one draft for the account's other devices; empty text and no files
    /// clear it. `attachmentIds` (ready staged files, in order) replaces its
    /// files; nil leaves them as they are.
    func saveDraft(channelID: String, threadRootID: String?, text: String,
                   attachmentIDs: [String]? = nil, spoilerAttachmentIDs: [String]? = nil) async throws -> ServerDraft {
        struct Input: Encodable {
            let channelId: String; let threadRootId: String?; let text: String
            let attachmentIds: [String]?; let spoilerAttachmentIds: [String]?
        }
        return try await request("api/drafts", method: "PUT", body: Input(channelId: channelID, threadRootId: threadRootID, text: text,
                                                                          attachmentIds: attachmentIDs, spoilerAttachmentIds: spoilerAttachmentIDs))
    }

    /// Reports this device's IANA zone (docs/media.md, "Scheduled messages").
    func setTimeZone(_ timeZone: String) async throws {
        struct Input: Encodable { let timeZone: String }
        struct Output: Decodable { let timeZone: String }
        let _: Output = try await request("api/account/time-zone", method: "PUT", body: Input(timeZone: timeZone))
    }

    /// Who a message in this conversation reaches, by time zone, not counting you.
    func conversationTimeZones(channelID: String) async throws -> ConversationTimeZones {
        try await request("api/conversations/\(try pathID(channelID))/time-zones")
    }

    /// The account's pending and failed scheduled messages, soonest first.
    func scheduledMessages() async throws -> [ScheduledMessage] {
        let response: ScheduledMessageList = try await request("api/scheduled-messages")
        return response.scheduled
    }

    /// Schedules the composer's message (or, with `source`, a forward of it
    /// with `text` as its note) with the conversation's chat token, like a
    /// send. Retrying with the same `clientMessageID` returns the first.
    func scheduleMessage(channelID: String, sessionToken: String, clientMessageID: String, text: String, attachmentIDs: [String],
                         spoilerAttachmentIDs: [String], suppressEmbeds: Bool, replyToID: String? = nil, forwarding source: ChatMessage? = nil,
                         sendAt: Date, timeZone: String) async throws -> ScheduledMessage {
        struct Forward: Encodable { let sourceChannelId: String; let sourceMessageId: String }
        struct Input: Encodable {
            let clientMessageId: String; let text: String
            let attachmentIds: [String]?; let spoilerAttachmentIds: [String]?; let suppressEmbeds: Bool?
            let replyToId: String?; let forward: Forward?
            let sendAt: String; let timeZone: String
        }
        let spoilers = attachmentIDs.filter { spoilerAttachmentIDs.contains($0) }
        let body = Input(clientMessageId: clientMessageID, text: text, attachmentIds: attachmentIDs.isEmpty ? nil : attachmentIDs,
                         spoilerAttachmentIds: spoilers.isEmpty ? nil : spoilers, suppressEmbeds: suppressEmbeds ? true : nil,
                         replyToId: replyToID, forward: source.map { Forward(sourceChannelId: $0.channelId, sourceMessageId: $0.id) },
                         sendAt: ScheduleTime.format(sendAt), timeZone: timeZone)
        return try await request("api/chat/channels/\(try pathID(channelID))/scheduled", method: "POST", body: body,
                                 extraHeaders: ["x-caper-chat-token": sessionToken])
    }

    /// Moves a scheduled message; the current time sends it now.
    func rescheduleMessage(id: String, sendAt: Date, timeZone: String) async throws -> ScheduledMessage {
        struct Input: Encodable { let sendAt: String; let timeZone: String }
        return try await request("api/scheduled-messages/\(try messagePathID(id))", method: "PATCH",
                                 body: Input(sendAt: ScheduleTime.format(sendAt), timeZone: timeZone))
    }

    /// New text for a scheduled message; its time and status stay. Checked
    /// like a send, with a send's errors.
    func editScheduledMessage(id: String, text: String) async throws -> ScheduledMessage {
        struct Input: Encodable { let text: String }
        return try await request("api/scheduled-messages/\(try messagePathID(id))", method: "PATCH", body: Input(text: text))
    }

    /// Cancels a scheduled message; its files stay staged for a while.
    func cancelScheduledMessage(id: String) async throws -> ScheduledMessage {
        try await request("api/scheduled-messages/\(try messagePathID(id))", method: "DELETE")
    }

    /// The feedback team's inbox (or its archived threads), newest first; 404
    /// for everyone else.
    public func feedbackReports(before: String? = nil, archived: Bool = false) async throws -> FeedbackReportsPage {
        var query: [String] = archived ? ["archived=true"] : []
        if let before {
            guard (try? Sequence.compare(before, "0")) != nil else { throw APIError(status: 400, message: "Invalid cursor.") }
            query.append("before=\(before)")
        }
        return try await request("api/feedback" + (query.isEmpty ? "" : "?" + query.joined(separator: "&")))
    }
    /// Archives or restores every report in a thread, for the whole team.
    public func setFeedbackArchived(channelID: String, threadRootID: String, archived: Bool) async throws {
        struct Input: Encodable { let channelId: String; let threadRootId: String; let archived: Bool }
        let _: Empty = try await request("api/feedback/archive", method: "PUT",
                                         body: Input(channelId: channelID, threadRootId: threadRootID, archived: archived))
    }
    public func pushConfiguration() async throws -> PushConfiguration { try await request("api/push/config") }
    /// KLIPY's client key and this account's customer id; 404 while GIFs are off.
    public func klipyConfiguration() async throws -> KlipyConfiguration { try await request("api/klipy") }
    public func registerPushDevice(platform: String, token: String, appID: String? = nil) async throws {
        let _: Empty = try await request("api/push/devices", method: "POST", body: PushDeviceInput(platform: platform, token: token, appId: appID))
    }
    public func unregisterPushDevice(platform: String, token: String, appID: String? = nil) async throws {
        let _: Empty = try await request("api/push/devices", method: "DELETE", body: PushDeviceInput(platform: platform, token: token, appId: appID))
    }
    public func notificationSettings() async throws -> NotificationSettings { try await request("api/notifications/settings") }
    public func updateNotificationSettings(_ change: NotificationAccountChange) async throws -> NotificationSettings {
        try await request("api/notifications/settings", method: "PUT", body: change)
    }
    /// A space, channel or DM override. Returns the scope's saved override.
    public func updateNotificationOverride(_ scope: NotificationScope, change: NotificationOverrideChange) async throws -> NotificationOverride {
        let path: String
        switch scope {
        case let .space(spaceID):
            path = "api/spaces/\(try pathID(spaceID))/notifications"
        case let .channel(spaceID, channelID):
            path = "api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/notifications"
        case let .direct(conversationID):
            path = "api/dms/\(try pathID(conversationID))/notifications"
        }
        let saved: NotificationOverride = try await request(path, method: "PUT", body: change)
        guard saved.scope == scope else { throw APIError(status: 502, message: "Couldn’t save your notification settings. Try again.") }
        return saved
    }
    public func space(_ id: String) async throws -> SpaceDetail { try await request("api/spaces/\(try pathID(id))") }

    public func createSpace(name: String) async throws -> Space {
        try await request("api/spaces", method: "POST", body: SpaceInput(name: WorkspaceValidation.spaceName(name)))
    }

    public func updateSpace(id: String, name: String) async throws -> Space {
        try await request("api/spaces/\(try pathID(id))", method: "PATCH", body: SpaceInput(name: WorkspaceValidation.spaceName(name)))
    }

    public func deleteSpace(id: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(id))", method: "DELETE")
    }

    /// Saves the rail's order for this account: every space ID, top to bottom.
    public func orderSpaces(_ ids: [String]) async throws {
        let _: Empty = try await request("api/spaces/order", method: "PUT", body: SpaceOrderInput(spaces: try ids.map { try pathID($0) }))
    }

    public func createChannel(spaceID: String, name: String, privateChannel: Bool, categoryID: String? = nil) async throws -> Channel {
        try await request("api/spaces/\(try pathID(spaceID))/channels", method: "POST", body: ChannelInput(name: name, privateChannel: privateChannel, category: categoryID))
    }

    /// Lists a channel under a category, or under none (owner only).
    public func setChannelCategory(spaceID: String, channelID: String, categoryID: String?) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/category", method: "PUT", body: ChannelCategoryInput(category: categoryID))
    }

    public func createCategory(spaceID: String, name: String, emoji: String?) async throws -> ChannelCategory {
        try await request("api/spaces/\(try pathID(spaceID))/categories", method: "POST", body: CategoryInput(name: name, emoji: emoji))
    }

    public func updateCategory(spaceID: String, categoryID: String, name: String, emoji: String?) async throws -> ChannelCategory {
        try await request("api/spaces/\(try pathID(spaceID))/categories/\(try pathID(categoryID))", method: "PATCH", body: CategoryInput(name: name, emoji: emoji))
    }

    /// Its channels stay, listed without a category.
    public func deleteCategory(spaceID: String, categoryID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/categories/\(try pathID(categoryID))", method: "DELETE")
    }

    public func updateChannel(spaceID: String, channelID: String, name: String, privateChannel: Bool) async throws -> Channel {
        try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))", method: "PATCH", body: ChannelInput(name: name, privateChannel: privateChannel))
    }

    public func deleteChannel(spaceID: String, channelID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))", method: "DELETE")
    }

    public func spaceMembers(spaceID: String) async throws -> [Member] {
        let response: MembersResponse = try await request("api/spaces/\(try pathID(spaceID))/members")
        return response.members
    }

    /// A large space's members past the space payload's first page (`after`,
    /// the previous page's `next`), or a server-side search (`query`).
    public func spaceMemberPage(spaceID: String, after: String? = nil, query: String? = nil) async throws -> MemberPage {
        var components = URLComponents()
        var items: [URLQueryItem] = []
        if let after, !after.isEmpty { items.append(URLQueryItem(name: "after", value: after)) }
        if let query, !query.isEmpty { items.append(URLQueryItem(name: "q", value: query)) }
        components.queryItems = items
        // '+' is legal in URL query syntax but form parsers decode it as a space.
        let search = items.isEmpty ? "" : "?" + (components.percentEncodedQuery ?? "").replacingOccurrences(of: "+", with: "%2B")
        return try await request("api/spaces/\(try pathID(spaceID))/members" + search)
    }

    public func addSpaceMember(spaceID: String, username: String) async throws -> Member {
        try await request("api/spaces/\(try pathID(spaceID))/members", method: "POST", body: UsernameInput(username: username))
    }

    public func spaceInvitations(spaceID: String) async throws -> [Member] {
        let response: MembersResponse = try await request("api/spaces/\(try pathID(spaceID))/invitations")
        return response.members
    }

    public func cancelSpaceInvitation(spaceID: String, userID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/invitations/\(try pathID(userID))", method: "DELETE")
    }

    public func acceptSpaceInvitation(spaceID: String) async throws -> Space {
        try await request("api/spaces/\(try pathID(spaceID))/invitation", method: "POST")
    }

    public func declineSpaceInvitation(spaceID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/invitation", method: "DELETE")
    }

    // MARK: Invite links

    /// Works signed out; 404 when the link is invalid, expired or used up.
    public func invitePreview(code: String) async throws -> InvitePreview {
        let preview: InvitePreview = try await request("api/invites/\(try inviteCodePath(code))")
        guard preview.code == code else { throw APIError(status: 502, message: "Couldn’t open this invite. Try again.") }
        return preview
    }

    public func joinInvite(code: String) async throws -> InviteJoin {
        try await request("api/invites/\(try inviteCodePath(code))/join", method: "POST")
    }

    /// The space's live links, newest first (owner only).
    public func inviteLinks(spaceID: String) async throws -> [InviteLink] {
        let response: InviteLinksResponse = try await request("api/spaces/\(try pathID(spaceID))/invite-links")
        return response.links
    }

    public func createInviteLink(spaceID: String, channelID: String?, maxAge: Int?, maxUses: Int?) async throws -> InviteLink {
        try await request("api/spaces/\(try pathID(spaceID))/invite-links", method: "POST",
                          body: InviteLinkInput(channelId: try channelID.map { try pathID($0) }, maxAge: maxAge, maxUses: maxUses))
    }

    public func defaultInviteLink(spaceID: String, channelID: String? = nil) async throws -> InviteLink {
        let query = try channelID.map { "?channelId=\(try pathID($0))" } ?? ""
        return try await request("api/spaces/\(try pathID(spaceID))/invite-links/default\(query)", method: "POST")
    }

    public func regenerateInviteLink(spaceID: String, code: String) async throws -> InviteLink {
        try await request("api/spaces/\(try pathID(spaceID))/invite-links/\(try inviteCodePath(code))/regenerate", method: "POST")
    }

    public func revokeInviteLink(spaceID: String, code: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/invite-links/\(try inviteCodePath(code))", method: "DELETE")
    }

    /// The space's vanity link name, nil without one (owner only).
    public func vanityLink(spaceID: String) async throws -> String? {
        let response: VanityLink = try await request("api/spaces/\(try pathID(spaceID))/vanity-link")
        return response.code
    }

    /// Claims `code` as the vanity link, replacing the current one.
    public func setVanityLink(spaceID: String, code: String) async throws -> String? {
        let response: VanityLink = try await request("api/spaces/\(try pathID(spaceID))/vanity-link", method: "PUT", body: VanityLink(code: code))
        return response.code
    }

    public func removeVanityLink(spaceID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/vanity-link", method: "DELETE")
    }

    /// Where "joined the space" messages go (owner only): a public channel,
    /// or nil to turn them off. Returns the channel in effect.
    public func setJoinChannel(spaceID: String, channelID: String?) async throws -> String? {
        let response: JoinChannel = try await request("api/spaces/\(try pathID(spaceID))/join-channel", method: "PUT",
                                                      body: JoinChannel(channelId: try channelID.map { try pathID($0) }))
        return response.channelId
    }

    // MARK: The official Caper space

    /// The official space and whether to offer it once; `space` is nil when there is none.
    public func officialSpace() async throws -> OfficialSpaceOffer { try await request("api/official-space") }

    /// Joins the official space (or finds it joined), which also answers the offer.
    public func joinOfficialSpace() async throws -> InviteJoin {
        try await request("api/official-space/join", method: "POST")
    }

    /// "Not now": the offer doesn't come back on any device.
    public func dismissOfficialSpace() async throws {
        let _: Empty = try await request("api/official-space/dismiss", method: "POST")
    }

    public func removeSpaceMember(spaceID: String, memberID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/members/\(try pathID(memberID))", method: "DELETE")
    }

    // MARK: Roles and permissions (docs/media.md, "Roles API")

    public func createRole(spaceID: String, name: String, color: Int?, permissions: Int64?, template: String?) async throws -> SpaceRole {
        try await request("api/spaces/\(try pathID(spaceID))/roles", method: "POST",
                          body: RoleInput(name: name, color: color, permissions: permissions.map(SpacePermissions.string), template: template))
    }

    /// `color`: nil leaves it, `.some(nil)` clears it.
    public func updateRole(spaceID: String, roleID: String, name: String?, color: Int??, permissions: Int64?) async throws -> SpaceRole {
        try await request("api/spaces/\(try pathID(spaceID))/roles/\(try pathID(roleID))", method: "PATCH",
                          body: RoleChange(name: name, color: color, permissions: permissions.map(SpacePermissions.string)))
    }

    public func deleteRole(spaceID: String, roleID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/roles/\(try pathID(roleID))", method: "DELETE")
    }

    /// Every role except `@everyone`, highest first.
    public func reorderRoles(spaceID: String, roleIDs: [String]) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/roles/order", method: "PUT",
                                         body: RoleOrderInput(roles: try roleIDs.map { try pathID($0) }))
    }

    /// Answers the member's roles as saved (those at or above your rank stay).
    public func setMemberRoles(spaceID: String, userID: String, roleIDs: [String]) async throws -> [String] {
        let response: MemberRolesResponse = try await request("api/spaces/\(try pathID(spaceID))/members/\(try pathID(userID))/roles", method: "PUT",
                                                              body: MemberRolesInput(roleIds: try roleIDs.map { try pathID($0) }))
        return response.roleIds
    }

    /// `@everyone` first, then roles, then members.
    public func channelOverwrites(spaceID: String, channelID: String) async throws -> [ChannelOverwrite] {
        let response: ChannelOverwritesResponse = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/overwrites")
        return response.overwrites
    }

    public func setChannelOverwrite(spaceID: String, channelID: String, overwrite: ChannelOverwrite) async throws -> ChannelOverwrite {
        let path = "api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/overwrites/\(overwrite.type.rawValue)/\(try pathID(overwrite.targetId))"
        return try await request(path, method: "PUT", body: OverwriteInput(allow: overwrite.allow, deny: overwrite.deny))
    }

    public func deleteChannelOverwrite(spaceID: String, channelID: String, kind: ChannelOverwrite.Kind, targetID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/overwrites/\(kind.rawValue)/\(try pathID(targetID))", method: "DELETE")
    }

    /// Newest first, 50 per page; `before` is the previous page's `next`.
    public func auditLog(spaceID: String, before: String? = nil, action: String? = nil, channelID: String? = nil) async throws -> AuditLogPage {
        var path = "api/spaces/\(try pathID(spaceID))/audit-log"
        var query: [String] = []
        if let before, !before.isEmpty {
            guard before.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }) else { throw APIError(status: 400, message: "Invalid cursor.") }
            query.append("before=\(before)")
        }
        if let action, !action.isEmpty {
            guard action.allSatisfy({ $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "." || $0 == "_") }) else { throw APIError(status: 400, message: "Invalid action filter.") }
            query.append("action=\(action)")
        }
        if let channelID, !channelID.isEmpty {
            query.append("channelId=\(try pathID(channelID))")
        }
        if !query.isEmpty {
            path += "?" + query.joined(separator: "&")
        }
        return try await request(path)
    }

    public func channelMembers(spaceID: String, channelID: String) async throws -> [Member] {
        let response: MembersResponse = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/members")
        return response.members
    }

    public func channelInvitations(spaceID: String, channelID: String) async throws -> [Member] {
        let response: MembersResponse = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/members")
        return response.invitations
    }

    public func addChannelMember(spaceID: String, channelID: String, username: String) async throws -> Member {
        try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/members", method: "POST", body: UsernameInput(username: username))
    }

    public func removeChannelMember(spaceID: String, channelID: String, memberID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/members/\(try pathID(memberID))", method: "DELETE")
    }

    public func joinChannel(spaceID: String, channelID: String) async throws -> Channel {
        try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/membership", method: "POST")
    }

    public func leaveChannel(spaceID: String, channelID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/membership", method: "DELETE")
    }

    public func acceptChannelInvitation(spaceID: String, channelID: String) async throws -> Channel {
        try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/invitation", method: "POST")
    }

    public func declineChannelInvitation(spaceID: String, channelID: String) async throws {
        let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/channels/\(try pathID(channelID))/invitation", method: "DELETE")
    }

    public func history(channelID: String? = nil, before: String? = nil, after: String? = nil, around: String? = nil) async throws -> ChatHistory {
        var path = channelID.map { "api/chat/channels/\($0)/messages" } ?? "api/chat/general"
        if let before { path += "?before=\(before.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? before)" }
        else if let after { path += "?after=\(after.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? after)" }
        else if let around { path += "?around=\(try messagePathID(around))" }
        let history: ChatHistory = try await request(path)
        guard history.cursor == "0" || (try? Sequence.compare(history.cursor, "0")) != nil,
              channelID == nil || history.channel?.id == channelID,
              history.messages.allSatisfy({
                  ($0.channelId == history.channel?.id || history.channel == nil)
                      && $0.content.version == 1 && $0.content.type == "text"
                      && (try? Sequence.compare($0.seq, "0")) != nil
              }), history.pinnedMessages.count <= 100,
              history.pinnedMessages.allSatisfy({
                  ($0.channelId == history.channel?.id || history.channel == nil) && $0.pin != nil
                      && (try? Sequence.compare($0.pinSeq ?? "", "0")) != nil
              }) else {
            throw APIError(status: 502, message: "Couldn’t load messages. Try again.")
        }
        return history
    }

    public func chatSession(name: String) async throws -> ChatSession {
        if let token, let cached = cachedChatSession, cached.account == token { return cached.session }
        if let token, let inFlight = inFlightChatSession, inFlight.account == token {
            return try await inFlight.task.value
        }
        guard let account = token else {
            return try await request("api/chat/session", method: "POST", body: SessionInput(name: name))
        }
        nextChatSessionID &+= 1
        let id = nextChatSessionID
        let task = Task<ChatSession, Error> {
            try await self.request("api/chat/session", method: "POST", body: SessionInput(name: name))
        }
        inFlightChatSession = (id, account, task)
        do {
            let minted = try await task.value
            let stillCurrent = inFlightChatSession?.id == id
            if stillCurrent { inFlightChatSession = nil }
            // The actor may have signed out, signed in, or updated the profile while this request was in flight.
            if stillCurrent, account == token, !minted.author.isGuest { cachedChatSession = (account, minted) }
            return minted
        } catch {
            if inFlightChatSession?.id == id { inFlightChatSession = nil }
            throw error
        }
    }

    public func thread(channelID: String, rootID: String, before: String? = nil, after: String? = nil, around: String? = nil) async throws -> ThreadHistory {
        var path = "api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(rootID))/thread"
        if let before { path += "?before=\(before)" }
        else if let after { path += "?after=\(after)" }
        else if let around { path += "?around=\(try messagePathID(around))" }
        let page: ThreadHistory = try await request(path)
        guard page.root.id == rootID, page.root.channelId == channelID, page.root.threadRootId == nil,
              page.messages.allSatisfy({ $0.channelId == channelID && $0.threadRootId == rootID && $0.content.version == 1 && $0.content.type == "text" && (try? Sequence.compare($0.seq, "0")) != nil }) else {
            throw APIError(status: 502, message: "Couldn’t load this thread. Try again.")
        }
        return page
    }

    public func forwardDestinations() async throws -> [ForwardDestination] {
        let result: ForwardDestinations = try await request("api/chat/forward-destinations")
        return result.destinations
    }

    public func forward(source: ChatMessage, destinationID: String, sessionToken: String, clientMessageID: String, text: String) async throws -> ChatMessage {
        struct Input: Encodable { let sourceChannelId: String; let sourceMessageId: String; let clientMessageId: String; let text: String }
        let message: ChatMessage = try await request("api/chat/channels/\(try pathID(destinationID))/forwards", method: "POST",
            body: Input(sourceChannelId: source.channelId, sourceMessageId: source.id, clientMessageId: clientMessageID, text: text), extraHeaders: ["x-caper-chat-token": sessionToken])
        guard message.channelId == destinationID, message.clientMessageId == clientMessageID.lowercased(), message.forward != nil, message.isValidForward else {
            // Empty: the picker already says the forward may not have sent.
            throw APIError(status: 502, message: "")
        }
        return message
    }

    public func forwardedConversation(message: ChatMessage, before: String? = nil) async throws -> ForwardConversationHistory {
        var path = "api/chat/channels/\(try pathID(message.channelId))/forwards/\(try messagePathID(message.id))/thread"
        if let before {
            guard (try? Sequence.compare(before, "0")) != nil else { throw APIError(status: 400, message: "Invalid cursor.") }
            path += "?before=\(before)"
        }
        let history: ForwardConversationHistory = try await request(path)
        guard (try? Sequence.compare(history.cursor, "0")) != nil,
              (history.root.map { $0.content.version == 1 && $0.content.type == "text" && $0.isValidForward } ?? true),
              history.messages.allSatisfy({ $0.content.version == 1 && $0.content.type == "text" && $0.isValidForward && (try? Sequence.compare($0.seq, "0")) != nil }) else {
            throw APIError(status: 502, message: "Couldn’t load messages. Try again.")
        }
        return history
    }

    public func send(channelID: String, sessionToken: String, clientMessageID: String, text: String, attachmentIDs: [String] = [],
                     spoilerAttachmentIDs: [String] = [], threadRootId: String? = nil, broadcast: Bool = false, replyToId: String? = nil,
                     gif: ChatGif? = nil, suppressEmbeds: Bool = false) async throws -> ChatMessage {
        guard gif == nil || gif!.isValid else { throw APIError(status: 400, message: "invalid gif") }
        let spoilers = attachmentIDs.filter { spoilerAttachmentIDs.contains($0) }
        let body = SendInput(clientMessageId: clientMessageID, text: text, attachmentIds: attachmentIDs.isEmpty ? nil : attachmentIDs,
                             spoilerAttachmentIds: spoilers.isEmpty ? nil : spoilers,
                             threadRootId: threadRootId, broadcast: threadRootId == nil ? nil : broadcast, replyToId: replyToId, gif: gif,
                             suppressEmbeds: suppressEmbeds ? true : nil)
        return try await request("api/chat/channels/\(try pathID(channelID))/messages", method: "POST", body: body, extraHeaders: ["x-caper-chat-token": sessionToken])
    }

    /// The card one link will get, for the composer (`POST /api/embeds/preview`,
    /// signed-in accounts). Nil when it has none; errors mean no preview.
    public func embedPreview(url: String) async throws -> ChatEmbed? {
        let body: EmbedPreviewBody = try await request("api/embeds/preview", method: "POST", body: EmbedPreviewInput(url: url))
        return body.embed
    }

    public func editMessage(channelID: String, messageID: String, sessionToken: String, text: String, expectedRevision: Int, attachments: [EditAttachmentInput]? = nil, keptAttachmentCount: Int? = nil, gif: EditGifChange = .keep, hasGif: Bool = false) async throws -> ChatMessage {
        let count = keptAttachmentCount ?? attachments?.count ?? 0
        let finalHasGif: Bool = switch gif {
        case .keep: hasGif
        case .remove: false
        case .set: true
        }
        guard expectedRevision > 0, MessageValidation.error(for: text, attachmentCount: count, hasGif: finalHasGif) == nil else { throw APIError(status: 400, message: "Invalid message edit.") }
        let message: ChatMessage = try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))",
            method: "PUT", body: EditInput(text: text, expectedRevision: expectedRevision, attachments: attachments, gif: gif), extraHeaders: ["x-caper-chat-token": sessionToken])
        return try validateSnapshot(message, channelID: channelID, messageID: messageID, failure: "Couldn’t save your edit. Try again.")
    }

    /// Returns the tombstone; repeating it on a deleted message returns the same one.
    public func deleteMessage(channelID: String, messageID: String, sessionToken: String) async throws -> ChatMessage {
        let message: ChatMessage = try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))",
            method: "DELETE", extraHeaders: ["x-caper-chat-token": sessionToken])
        guard message.deletedAt != nil else { throw APIError(status: 502, message: MessageDeletion.failure) }
        return try validateSnapshot(message, channelID: channelID, messageID: messageID, failure: MessageDeletion.failure)
    }

    public func loadMessage(channelID: String, messageID: String) async throws -> ChatMessage {
        let message: ChatMessage = try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))")
        return try validateSnapshot(message, channelID: channelID, messageID: messageID, failure: "Couldn’t load this message. Try again.")
    }

    public func messageVersions(channelID: String, messageID: String, before: Int? = nil) async throws -> MessageVersions {
        guard before == nil || before! > 0 else { throw APIError(status: 400, message: "Invalid version cursor.") }
        let page: MessageVersions = try await request("api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))/versions" + (before.map { "?before=\($0)" } ?? ""))
        guard page.isValid(messageID: messageID, before: before) else { throw APIError(status: 502, message: "Couldn’t load the edit history. Try again.") }
        return page
    }

    private func validateSnapshot(_ message: ChatMessage, channelID: String, messageID: String, failure: String) throws -> ChatMessage {
        guard message.id == messageID, message.channelId == channelID, (message.revision ?? 1) >= 1,
              message.content.version == 1, message.content.type == "text",
              // A deleted message's tombstone has empty content.
              message.deletedAt != nil || MessageValidation.error(for: message.content.text, attachmentCount: message.content.attachments?.count ?? 0,
                                                                  hasGif: message.content.gif != nil) == nil,
              (try? Sequence.compare(message.seq, "0")) != nil else { throw APIError(status: 502, message: failure) }
        if (message.revision ?? 1) > 1 {
            let raw = try JSONSerialization.jsonObject(with: JSONEncoder().encode(message))
            guard EditEvent.message(["type": "message.edited", "schemaVersion": 1, "channelId": channelID,
                                     "seq": message.editSeq ?? "", "message": raw], channelID: channelID) != nil else {
                throw APIError(status: 502, message: failure)
            }
        }
        return message
    }

    // MARK: Attachments

    /// Uploads are optional server configuration: any failure means "hide the
    /// attach control" (503 when storage is not configured).
    public func assetUsage() async throws -> AssetUsage { try await request("api/assets/usage") }

    /// Speech to text for the draft; the server keeps neither the audio nor the text.
    public func dictate(audio: Data, contentType: String) async throws -> String {
        struct Dictation: Decodable { let text: String }
        let result: Dictation = try await perform("api/dictation", method: "POST", body: audio,
                                                  extraHeaders: ["content-type": contentType], timeout: 180)
        return result.text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Live dictation's WebSocket (`/api/dictation/live`), signed in like any
    /// API call (ws:// for an http origin); not yet resumed. Nil when signed out.
    func liveDictationSocket() -> (any GatewaySocket)? {
        guard let token, var components = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else { return nil }
        components.scheme = components.scheme == "http" ? "ws" : "wss"
        components.path = "/api/dictation/live"
        components.query = nil; components.fragment = nil
        guard let url = components.url else { return nil }
        // Silence sends nothing back for a while: allow a whole 10-minute dictation.
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 660)
        request.setValue(Self.clientLabel, forHTTPHeaderField: "x-caper-client")
        request.setValue("Bearer \(token)", forHTTPHeaderField: "authorization")
        return URLSessionGatewaySocket(session.webSocketTask(with: request))
    }

    public func createAsset(_ input: AssetCreateInput) async throws -> AssetReservation {
        let reservation: AssetReservation = try await request("api/assets", method: "POST", body: input)
        guard Self.validAssetID(reservation.id) else { throw APIError(status: 502, message: "Couldn’t upload this file. Try again.") }
        return reservation
    }

    /// Presigned PUTs for some `parts` (numbered from 1) of a multipart upload,
    /// by part number; parts the server didn't return are left out.
    public func assetParts(id: String, parts: [Int]) async throws -> [Int: PresignedUpload] {
        struct Input: Encodable { let parts: [Int] }
        struct Part: Decodable { let number: Int; let method: String?; let url: String; let headers: [String: String]? }
        struct Response: Decodable { let parts: [Part] }
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        let response: Response = try await request("api/assets/\(id)/parts", method: "POST", body: Input(parts: parts))
        var urls: [Int: PresignedUpload] = [:]
        for part in response.parts where parts.contains(part.number) {
            urls[part.number] = PresignedUpload(method: part.method ?? "PUT", url: part.url, headers: part.headers ?? [:])
        }
        return urls
    }

    public func completeAsset(id: String) async throws -> ChatAttachment {
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        return try await request("api/assets/\(id)/complete", method: "POST")
    }

    /// Best effort in an independent task, even when the uploading task was cancelled.
    /// Abandonment cleanup is the fallback if offline or signed out.
    public func cancelAsset(id: String) async {
        guard Self.validAssetID(id) else { return }
        await Task {
            let _: Empty? = try? await request("api/assets/\(id)/cancel", method: "POST")
        }.value
    }

    // MARK: Profile pictures and space icons

    /// Reserves a picture upload (`docs/media.md`); the same presigned PUT
    /// and completion as attachments follow.
    public func createPicture(_ input: PictureCreateInput) async throws -> AssetReservation {
        let reservation: AssetReservation = try await request("api/assets", method: "POST", body: input)
        guard Self.validAssetID(reservation.id) else { throw APIError(status: 502, message: "Couldn’t upload this file. Try again.") }
        return reservation
    }

    /// Completing a profile picture applies it; the server returns the
    /// updated account (`GET /api/account/me`'s shape).
    public func completeAvatar(id: String) async throws -> Account {
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        let completed: AvatarCompletion = try await request("api/assets/\(id)/complete", method: "POST")
        return completed.account
    }

    /// Verifies the uploaded asset without applying or broadcasting a picture.
    public func completeDraftAvatar(id: String) async throws {
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        let _: AvatarCompletion = try await request("api/assets/\(id)/complete?draft=true", method: "POST")
    }

    /// Completing a space icon applies it; the server returns the space.
    public func completeSpaceIcon(id: String) async throws -> Space {
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        let completed: SpaceIconCompletion = try await request("api/assets/\(id)/complete", method: "POST")
        return completed.space
    }

    /// Back to the same saved mascot (`avatarId` never changes).
    public func removeAvatar() async throws -> Account {
        try await request("api/account/avatar", method: "DELETE")
    }

    public func regenerateAvatar() async throws -> Account {
        try await request("api/account/avatar/regenerate", method: "POST")
    }

    public func avatarHistory(cursor: String? = nil) async throws -> AvatarHistory {
        if let cursor, !Self.validAssetID(cursor) { throw APIError(status: 400, message: "Invalid file ID.") }
        return try await request("api/account/avatar/history" + (cursor.map { "?cursor=\($0)" } ?? ""))
    }

    public func selectAvatar(avatarAsset: String, expectedAvatarAsset: String?) async throws -> Account {
        guard Self.validAssetID(avatarAsset) else { throw APIError(status: 400, message: "Invalid file ID.") }
        struct Input: Encodable {
            let avatarAsset: String
            let expectedAvatarAsset: String?
            enum CodingKeys: String, CodingKey { case avatarAsset, expectedAvatarAsset }
            func encode(to encoder: Encoder) throws {
                var values = encoder.container(keyedBy: CodingKeys.self)
                try values.encode(avatarAsset, forKey: .avatarAsset)
                if let expectedAvatarAsset { try values.encode(expectedAvatarAsset, forKey: .expectedAvatarAsset) }
                else { try values.encodeNil(forKey: .expectedAvatarAsset) }
            }
        }
        return try await request("api/account/avatar/select", method: "POST", body: Input(avatarAsset: avatarAsset, expectedAvatarAsset: expectedAvatarAsset))
    }

    /// Back to the space's initial. Owner only (404 otherwise).
    public func removeSpaceIcon(spaceID: String) async throws -> Space {
        try await request("api/spaces/\(try pathID(spaceID))/icon", method: "DELETE")
    }

    // MARK: Custom emoji

    /// Your spaces in rail order, each with its active emoji and whether you may add more.
    public func emojiCatalog() async throws -> [EmojiSpace] {
        let response: EmojiCatalogResponse = try await request("api/emojis")
        return response.spaces
    }

    /// A space's emoji with who added each (members only).
    public func spaceEmojis(spaceID: String) async throws -> SpaceEmojiList {
        try await request("api/spaces/\(try pathID(spaceID))/emojis")
    }

    /// Verifies an uploaded emoji picture; nothing is applied until it is named.
    public func completeEmojiUpload(id: String) async throws {
        guard Self.validAssetID(id) else { throw APIError(status: 400, message: "Invalid file ID.") }
        let _: Empty = try await request("api/assets/\(id)/complete", method: "POST")
    }

    /// Names an uploaded picture, adding it to the space. Retrying with the
    /// same upload and name returns the same emoji.
    public func createEmoji(spaceID: String, asset: String, name: String) async throws -> CustomEmoji {
        guard Self.validAssetID(asset) else { throw APIError(status: 400, message: "Invalid file ID.") }
        struct Input: Encodable { let asset: String; let name: String }
        return try await request("api/spaces/\(try pathID(spaceID))/emojis", method: "POST", body: Input(asset: asset, name: name))
    }

    public func renameEmoji(spaceID: String, emojiID: String, name: String) async throws -> CustomEmoji {
        struct Input: Encodable { let name: String }
        return try await request("api/spaces/\(try pathID(spaceID))/emojis/\(try pathID(emojiID))", method: "PATCH", body: Input(name: name))
    }

    /// Already gone (404) counts as removed.
    public func removeEmoji(spaceID: String, emojiID: String) async throws {
        do {
            let _: Empty = try await request("api/spaces/\(try pathID(spaceID))/emojis/\(try pathID(emojiID))", method: "DELETE")
        } catch let error as APIError where error.status == 404 {}
    }

    /// Controls whether members can start reactions with this space's emoji in other spaces and DMs.
    public func setEmojiSharing(spaceID: String, enabled: Bool) async throws -> Bool {
        struct Input: Encodable { let emojiSharing: Bool }
        struct Response: Decodable { let emojiSharing: Bool }
        let response: Response = try await request(
            "api/spaces/\(try pathID(spaceID))/emoji-sharing",
            method: "PUT",
            body: Input(emojiSharing: enabled)
        )
        return response.emojiSharing
    }

    /// Fresh signed URLs for up to 100 attachments; ids the account can no
    /// longer see are omitted. `url` is present only for ready files, so a
    /// processing file may return just `previewUrl`.
    public func refreshAttachmentURLs(ids: [String]) async throws -> [String: AttachmentURLs] {
        let ids = Array(ids.filter(Self.validAssetID).prefix(100))
        guard !ids.isEmpty else { return [:] }
        let response: AttachmentURLsResponse = try await request("api/assets/urls", method: "POST", body: AttachmentURLsInput(ids: ids))
        return response.urls.filter { entry in
            let urls = [entry.value.url, entry.value.previewUrl].compactMap { $0 }
            return ids.contains(entry.key) && !urls.isEmpty && urls.allSatisfy(ChatAttachment.isWebURL)
        }
    }

    public enum UploadBody: Sendable { case file(URL), data(Data) }

    /// PUTs bytes straight to storage (a file is streamed from disk) with
    /// exactly the presigned headers. No account credential or cookie is
    /// attached; URLSession sets Content-Length, which the URL signs.
    public func putToStorage(_ upload: PresignedUpload, body: UploadBody, progress: (@Sendable (Double) -> Void)? = nil) async throws {
        guard upload.method.uppercased() == "PUT", ChatAttachment.isWebURL(upload.url), let url = URL(string: upload.url) else {
            throw APIError(status: 502, message: "Couldn’t upload this file. Try again.")
        }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 120)
        request.httpMethod = "PUT"
        for (name, value) in upload.headers where !["authorization", "cookie"].contains(name.lowercased()) {
            request.setValue(value, forHTTPHeaderField: name)
        }
        let delegate = UploadProgressDelegate(progress: progress)
        let result: (Data, URLResponse)
        switch body {
        case .file(let file): result = try await session.upload(for: request, fromFile: file, delegate: delegate)
        case .data(let data): result = try await session.upload(for: request, from: data, delegate: delegate)
        }
        guard let http = result.1 as? HTTPURLResponse else { throw URLError(.badServerResponse) }
        guard (200..<300).contains(http.statusCode) else { throw StorageUploadError(status: http.statusCode) }
    }

    nonisolated static func validAssetID(_ id: String) -> Bool {
        (1...64).contains(id.count) && id.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) }
    }

    public func setReaction(channelID: String, messageID: String, sessionToken: String, emoji: String, active: Bool) async throws -> MessageReactionsEvent {
        let event: MessageReactionsEvent = try await request(
            "api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))/reactions",
            method: "PUT", body: ReactionInput(emoji: emoji, active: active),
            extraHeaders: ["x-caper-chat-token": sessionToken]
        )
        guard event.isValid, event.channelId == channelID, event.messageId == messageID else {
            throw APIError(status: 502, message: "Couldn’t save your reaction. Try again.")
        }
        return event
    }

    /// Who reacted to a message. Same account authorization as history, so
    /// read-only previews and DMs work; no chat session token is needed.
    public func reactors(channelID: String, messageID: String) async throws -> ReactorList {
        let list: ReactorList = try await request(
            "api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))/reactions"
        )
        guard list.isValid(messageID: messageID) else {
            throw APIError(status: 502, message: "Couldn’t load reactions.")
        }
        return list
    }

    public func setPin(channelID: String, messageID: String, sessionToken: String, active: Bool) async throws -> MessagePinEvent {
        let event: MessagePinEvent = try await request(
            "api/chat/channels/\(try pathID(channelID))/messages/\(try messagePathID(messageID))/pin",
            method: "PUT", body: PinInput(active: active), extraHeaders: ["x-caper-chat-token": sessionToken]
        )
        guard event.isValid, event.channelId == channelID, event.message.id == messageID else {
            throw APIError(status: 502, message: "Couldn’t update the pin. Try again.")
        }
        return event
    }

    public func search(_ query: SearchQuery) async throws -> SearchPage {
        try await request(query.requestPath)
    }

    public func searchCustomEmojis(query: String, spaceId: String? = nil, limit: Int = 24) async throws -> [String] {
        struct Hit: Decodable { let id: String }
        struct Page: Decodable { let items: [Hit] }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return [] }
        var items = [
            URLQueryItem(name: "q", value: trimmed),
            URLQueryItem(name: "limit", value: String(min(max(limit, 1), 60))),
        ]
        if let spaceId, !spaceId.isEmpty {
            items.append(URLQueryItem(name: "spaceId", value: spaceId))
        }
        var components = URLComponents()
        components.path = "api/emojis/search"
        components.queryItems = items
        let page: Page = try await request(components.string ?? "api/emojis/search")
        return page.items.map(\.id)
    }

    public func searchHistory(scope: SearchScope, spaceId: String? = nil) async throws -> [SearchHistoryItem] {
        var items = [URLQueryItem(name: "scope", value: scope.rawValue)]
        if scope == .space, let spaceId, !spaceId.isEmpty {
            items.append(URLQueryItem(name: "spaceId", value: spaceId))
        }
        var components = URLComponents()
        components.path = "api/search/history"
        components.queryItems = items
        let page: SearchHistoryPage = try await request(components.string ?? "api/search/history")
        return page.items
    }

    public func recordSearchHistory(
        scope: SearchScope,
        spaceId: String?,
        query: String,
        filters: SearchFilters,
        sort: SearchSort
    ) async throws -> SearchHistoryItem {
        struct Body: Encodable {
            let scope: String
            let spaceId: String?
            let query: String
            let filters: SearchFilters
            let sort: String
        }
        return try await request(
            "api/search/history",
            method: "POST",
            body: Body(
                scope: scope.rawValue,
                spaceId: scope == .space ? spaceId : nil,
                query: query.trimmingCharacters(in: .whitespacesAndNewlines),
                filters: filters,
                sort: sort.rawValue
            )
        )
    }

    public func deleteSearchHistoryItem(id: String) async throws {
        let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
        let _: Empty = try await request("api/search/history/\(encoded)", method: "DELETE")
    }

    public func clearSearchHistory(spaceId: String? = nil) async throws {
        let path: String
        if let spaceId, !spaceId.isEmpty {
            var components = URLComponents()
            components.path = "api/search/history"
            components.queryItems = [URLQueryItem(name: "spaceId", value: spaceId)]
            path = components.string ?? "api/search/history"
        } else {
            path = "api/search/history"
        }
        let _: Empty = try await request(path, method: "DELETE")
    }

    public func media<T: Decodable, B: Encodable>(channelID: String?, operation: String, token mediaToken: String? = nil, body: B) async throws -> T {
        let root = channelID.map { "api/channels/\($0)/media" } ?? "api/media"
        return try await request("\(root)/\(operation)", method: "POST", body: body, extraHeaders: mediaToken.map { ["x-caper-media-token": $0] } ?? [:])
    }

    /// Whether voice can be joined through this media root (web's `${mediaRoot}/status`).
    public func mediaStatus(channelID: String?) async throws -> Bool {
        struct Status: Decodable { let enabled: Bool }
        let root = try channelID.map { "api/channels/\(try pathID($0))/media" } ?? "api/media"
        let status: Status = try await request("\(root)/status")
        return status.enabled
    }

    public func media<B: Encodable>(channelID: String?, operation: String, token mediaToken: String? = nil, body: B) async throws {
        let _: Empty = try await media(channelID: channelID, operation: operation, token: mediaToken, body: body)
    }

    private func pathID(_ id: String) throws -> String {
        guard id.count == 12, id.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else { throw APIError(status: 400, message: "Invalid resource ID.") }
        return id
    }

    private func inviteCodePath(_ code: String) throws -> String {
        guard InviteLinks.isCode(Substring(code)) else { throw APIError(status: 404, message: "invite link is invalid or has expired") }
        return code
    }

    private func messagePathID(_ id: String) throws -> String {
        guard id.count == 15, id.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else {
            throw APIError(status: 400, message: "Invalid message ID.")
        }
        return id
    }

    private func request<T: Decodable>(_ path: String, method: String = "GET", extraHeaders: [String: String] = [:]) async throws -> T {
        try await perform(path, method: method, body: nil, extraHeaders: extraHeaders)
    }

    private func request<T: Decodable, B: Encodable>(_ path: String, method: String, body: B, extraHeaders: [String: String] = [:]) async throws -> T {
        try await perform(path, method: method, body: try encoder.encode(body), extraHeaders: extraHeaders)
    }

    private func perform<T: Decodable>(_ path: String, method: String, body: Data?, extraHeaders: [String: String],
                                       timeout: TimeInterval = 25) async throws -> T {
        guard let url = URL(string: path, relativeTo: baseURL)?.absoluteURL else { throw URLError(.badURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
        request.httpMethod = method
        request.httpBody = body
        if body != nil { request.setValue("application/json", forHTTPHeaderField: "content-type") }
        request.setValue(Self.clientLabel, forHTTPHeaderField: "x-caper-client")
        if let token { request.setValue("Bearer \(token)", forHTTPHeaderField: "authorization") }
        extraHeaders.forEach { request.setValue($1, forHTTPHeaderField: $0) }
        for attempt in 0...3 {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
            guard (200..<300).contains(http.statusCode) else {
                // Only 401 means the chat capability itself is invalid; a 403 is a
                // refusal (such as a block) that a new session would not change.
                if http.statusCode == 401, let chatToken = extraHeaders["x-caper-chat-token"],
                   cachedChatSession?.session.token == chatToken {
                    cachedChatSession = nil
                }
                let detail = try? decoder.decode(ErrorBody.self, from: data)
                // Explicit admission rejection before any server mutation: safe
                // to retry across a rolling API deploy with bounded backoff.
                if http.statusCode == 503, detail?.code == "api_draining", attempt < 3 {
                    try await Task.sleep(for: .milliseconds(250 * (1 << attempt)))
                    continue
                }
                let retryAfter = detail?.retryAfterSeconds
                    ?? http.value(forHTTPHeaderField: "retry-after").flatMap { Int($0.trimmingCharacters(in: .whitespaces)) }
                // DM privacy and block refusals use the client's own wording.
                throw APIError(status: http.statusCode,
                               message: DirectMessageErrors.message(code: detail?.code) ?? detail?.error ?? "That request did not work.",
                               code: detail?.code, attemptsRemaining: detail?.attemptsRemaining,
                               retryAfterSeconds: retryAfter)
            }
            if T.self == Empty.self { return Empty() as! T }
            do { return try decoder.decode(T.self, from: data) }
            catch { throw APIError(status: 502, message: "That didn’t work. Try again.") }
        }
        throw APIError(status: 503, message: "API is draining", code: "api_draining")
    }
}

public struct Empty: Codable, Sendable { public init() {} }

/// Reports a storage upload's sent-byte fraction.
final class UploadProgressDelegate: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    private let progress: (@Sendable (Double) -> Void)?
    init(progress: (@Sendable (Double) -> Void)?) { self.progress = progress }

    func urlSession(_ session: URLSession, task: URLSessionTask, didSendBodyData bytesSent: Int64, totalBytesSent: Int64, totalBytesExpectedToSend: Int64) {
        guard totalBytesExpectedToSend > 0 else { return }
        progress?(min(1, Double(totalBytesSent) / Double(totalBytesExpectedToSend)))
    }
}
