import Foundation
import Observation

// Group DMs (docs/media.md, "Group DMs"): New message with several people,
// Group settings and Leave group. The AppKit and UIKit dialogs draw these
// states; AppModel stays the authority for every request.

/// Group DM wording shared by every host, as on web.
public enum GroupDirect {
    public static let newMessageTitle = "New message"
    public static let newMessageDetail = "Message one person, or add more to start a group of up to 10."
    public static let addSomeoneElse = "Add someone else"
    public static let fullPlaceholder = "Groups hold up to 10 people"
    public static let existing = "You already have a group with these people."
    public static let startNew = "Start a new group"
    public static let settingsTitle = "Group settings"
    public static let nameGuidance = "Leave it empty to show members’ names. Everyone in the group sees it."
    public static let addGuidance = "You can add people you share a space or a DM with."
    public static let leaveDetail = "You’ll stop getting its messages and it leaves your list. Your messages stay, and anyone in the group can add you back."

    public static func leaveTitle(_ conversation: DirectMessageConversation?) -> String {
        "Leave \(conversation?.title ?? "group")?"
    }

    /// "@maya · Owner · You" under a member's name.
    public static func memberDetail(_ member: Person, group: DirectMessageGroup, accountID: String?) -> String {
        "@\(member.username)" + (member.id == group.ownerId ? " · Owner" : "") + (member.id == accountID ? " · You" : "")
    }
}

/// New message: one person opens a DM; adding more starts a group of up to ten,
/// or offers the existing group with exactly these people.
@MainActor @Observable public final class NativeNewMessage {
    public let model: AppModel
    private let epoch: Int
    /// The exact-username field.
    public var username = "" { didSet { if username != oldValue { resolved = nil; error = nil; existing = nil } } }
    /// The person an exact-username lookup found for the field.
    public private(set) var resolved: Person?
    /// People added so far; the field may name one more.
    public private(set) var chosen: [Person] = []
    /// A group you're in with exactly these people: open it, or start another.
    public private(set) var existing: DirectMessageConversation?
    public private(set) var error: String?
    public private(set) var pending = false

    public init(model: AppModel) { self.model = model; epoch = model.accountEpoch }

    private var current: Bool { epoch == model.accountEpoch }

    /// Suggestions: people you know, never yourself or anyone already added.
    public var candidates: [MentionCandidate] {
        PeopleSuggestions.directMessage(people: model.people, accountID: model.account?.id)
            .filter { candidate in !chosen.contains { $0.id == candidate.id } }
    }
    /// The person the field names: looked up, or someone you know by exact username.
    public var recipient: Person? {
        resolved ?? (model.people ?? []).first { $0.username == username && $0.id != model.account?.id }
    }
    public var everyone: [Person] {
        guard let recipient, !chosen.contains(where: { $0.id == recipient.id }) else { return chosen }
        return chosen + [recipient]
    }
    public var isGroup: Bool { everyone.count > 1 }
    /// Ten including you.
    public var full: Bool { chosen.count >= DirectMessageGroup.memberLimit - 1 }
    public var validUsername: Bool { username.range(of: "^[a-z0-9_]{3,32}$", options: .regularExpression) != nil }
    /// The next press looks the field's username up rather than opening anything.
    public var finding: Bool { !username.isEmpty && recipient == nil }
    public var canSubmit: Bool { !pending && (username.isEmpty ? !everyone.isEmpty : validUsername) }
    public var submitLabel: String {
        pending ? (finding ? "Finding…" : "Opening…") : finding ? "Find person" : isGroup ? "Start group" : "Open conversation"
    }
    public var canAddAnother: Bool { !pending && !full && recipient.map { $0.id != model.account?.id } == true }
    public var fieldPlaceholder: String { full ? GroupDirect.fullPlaceholder : chosen.isEmpty ? "Exact username" : GroupDirect.addSomeoneElse }
    /// "Maya (@maya)" for the person the field names.
    public var recipientLine: String? { recipient.map { "\($0.displayName) (@\($0.username))" } }

    /// Moves the field's person into the list, leaving the field for another.
    public func addRecipient() {
        guard canAddAnother else { return }
        chosen = everyone; username = ""
    }

    public func remove(_ person: Person) {
        guard !pending else { return }
        chosen.removeAll { $0.id == person.id }; existing = nil
    }

    /// Finds the field's person, or opens the DM or group.
    public func submit(close: @escaping () -> Void) {
        guard current, canSubmit else { return }
        if finding {
            let submitted = username
            pending = true; error = nil
            Task {
                defer { pending = false }
                do {
                    let person = try await model.lookupDirectPerson(username: submitted)
                    if current, username == submitted { resolved = person }
                } catch { if current, username == submitted { self.error = FriendlyError.message(for: error) } }
            }
            return
        }
        let people = everyone
        guard !people.isEmpty else { return }
        if people.count > 1, let match = model.existingGroup(with: people.map(\.id)) { existing = match; return }
        start(people, separate: false, close: close)
    }

    /// "Start a new group" beside an existing match.
    public func startSeparate(close: @escaping () -> Void) {
        guard current, !pending, existing != nil else { return }
        start(everyone, separate: true, close: close)
    }

    /// "Open <title>" beside an existing match.
    public func openExisting(close: @escaping () -> Void) {
        guard current, !pending, let existing else { return }
        pending = true
        Task {
            await model.select(directMessage: existing)
            pending = false
            close()
        }
    }

    private func start(_ people: [Person], separate: Bool, close: @escaping () -> Void) {
        pending = true; error = nil
        Task {
            var opened = false
            do {
                if people.count == 1 { opened = try await model.createDirectMessage(username: people[0].username) }
                else { opened = try await model.createGroupDirectMessage(usernames: people.map(\.username), separate: separate) }
                if !opened, current { error = "Couldn’t open that conversation." }
            } catch { if current { self.error = FriendlyError.message(for: error) } }
            pending = false
            if opened { close() }
        }
    }
}

/// Group settings: any member renames the group and adds people; only its
/// owner removes them; anyone leaves.
@MainActor @Observable public final class NativeGroupSettings {
    public let model: AppModel
    public let id: String
    private let epoch: Int
    public var name: String
    public var username = "" { didSet { if username != oldValue { error = nil } } }
    /// "name", "add", or the ID of the member being removed.
    public private(set) var pending: String?
    public private(set) var error: String?
    public var refocusMember = false

    public init(model: AppModel, id: String) {
        self.model = model; self.id = id; epoch = model.accountEpoch
        name = model.directMessages.first { $0.id == id }?.group?.name ?? ""
    }

    public var conversation: DirectMessageConversation? { model.directMessages.first { $0.id == id } }
    public var group: DirectMessageGroup? { conversation?.group }
    /// False once the account changes or you are no longer in the group.
    public var current: Bool { epoch == model.accountEpoch && group != nil }
    public var isOwner: Bool { group.map { $0.ownerId == model.account?.id } ?? false }
    public var full: Bool { (group?.members.count ?? 0) >= DirectMessageGroup.memberLimit }
    public var memberCount: String { "\(group?.members.count ?? 0) of \(DirectMessageGroup.memberLimit)" }
    public var namePlaceholder: String { group?.name == nil ? group?.title ?? "" : "" }
    public var canSave: Bool {
        current && pending == nil && name.trimmingCharacters(in: .whitespacesAndNewlines) != (group?.name ?? "")
    }
    public var canAdd: Bool { current && pending == nil && !full && WorkspaceValidation.usernameError(username) == nil }
    public var candidates: [MentionCandidate] {
        let excluded = Set((group?.members ?? []).map(\.id) + [model.account?.id].compactMap { $0 })
        return (model.people ?? []).filter { !excluded.contains($0.id) }.map { MentionCandidate($0) }
    }
    /// The owner removes anyone but themselves (who leaves instead).
    public func canRemove(_ member: Person) -> Bool { isOwner && member.id != model.account?.id }

    public func save() {
        guard canSave else { return }
        let name = name
        run("name") { [model, id] in try await model.renameGroup(id: id, name: name) }
    }

    public func add() {
        guard current, pending == nil, !full else { return }
        if let invalid = WorkspaceValidation.usernameError(username) { error = invalid; return }
        let submitted = username
        refocusMember = true
        run("add") { [weak self, model, id] in
            try await model.addGroupMembers(id: id, usernames: [submitted])
            if let self, self.username == submitted { self.username = "" }
        }
    }

    public func remove(_ member: Person) {
        guard canRemove(member) else { return }
        run(member.id) { [model, id] in try await model.removeGroupMember(id: id, accountID: member.id) }
    }

    private func run(_ key: String, _ perform: @escaping @MainActor () async throws -> Void) {
        guard current, pending == nil else { return }
        pending = key; error = nil
        Task {
            defer { pending = nil }
            do { try await perform() } catch { if epoch == model.accountEpoch { self.error = FriendlyError.message(for: error) } }
        }
    }
}
