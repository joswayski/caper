import Foundation
import Observation

// Group DMs (docs/media.md, "Group DMs"): New message with several people,
// Group settings and Leave group. The AppKit and UIKit dialogs draw these
// states; AppModel stays the authority for every request.

/// Group DM wording shared by every host, as on web.
public enum GroupDirect {
    public static let newMessageTitle = "New message"
    public static let newMessageDetail = "Message one person, or add more to start a group of up to 10."
    /// The New message field's label; everyone chosen shows in it as a pill.
    public static let toLabel = "To"
    public static let usernamePlaceholder = "@username"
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

/// New message: everyone chosen shows as a pill in the To field. One person
/// (or only you) opens a DM; two or more others start a group of up to ten,
/// or offer the existing group with exactly these people.
@MainActor @Observable public final class NativeNewMessage {
    public let model: AppModel
    private let epoch: Int
    /// The text after the pills: the next username being typed.
    public var username = "" { didSet { if username != oldValue { error = nil; existing = nil } } }
    /// The pills, in the order they were added. You may be one of them (a note to self).
    public private(set) var chosen: [Person] = []
    /// A group you're in with exactly these people: open it, or start another.
    public private(set) var existing: DirectMessageConversation?
    public private(set) var error: String?
    public private(set) var pending = false
    /// True while the typed username is looked up ("Finding…"), not while opening.
    public private(set) var lookingUp = false

    public init(model: AppModel) { self.model = model; epoch = model.accountEpoch }

    private var current: Bool { epoch == model.accountEpoch }
    private var accountID: String? { model.account?.id }
    /// The pills other than you.
    private var others: [Person] { chosen.filter { $0.id != accountID } }

    /// Suggestions: people you know, never yourself or anyone already chosen.
    public var candidates: [MentionCandidate] {
        PeopleSuggestions.directMessage(people: model.people, accountID: accountID)
            .filter { candidate in !chosen.contains { $0.id == candidate.id } }
    }
    public var validUsername: Bool { username.range(of: "^[a-z0-9_]{3,32}$", options: .regularExpression) != nil }
    /// A typed username that would join the pills when the button is pressed.
    private var typedOther: Bool {
        validUsername && username != model.account?.username && !chosen.contains { $0.username == username }
    }
    /// Two or more people other than you, counting a typed username.
    public var isGroup: Bool { others.count + (typedOther ? 1 : 0) > 1 }
    /// Ten including you, so nine others.
    public var full: Bool { others.count >= DirectMessageGroup.memberLimit - 1 }
    /// Pills, or a typed username; with pills, unfinished text is checked on the press.
    public var canSubmit: Bool { !pending && (!chosen.isEmpty || validUsername) }
    public var submitLabel: String {
        pending ? (lookingUp ? "Finding…" : "Opening…") : isGroup ? "Start group" : "Open conversation"
    }
    public var fieldPlaceholder: String {
        full ? GroupDirect.fullPlaceholder : chosen.isEmpty ? GroupDirect.usernamePlaceholder : GroupDirect.addSomeoneElse
    }
    /// Who the conversation is with: the others, or only you for a note to self.
    private var recipients: [Person] { others.isEmpty ? chosen : others }

    /// A suggestion becomes a pill at once and the text clears for the next name.
    public func choose(_ candidate: MentionCandidate) {
        guard current, !pending else { return }
        if let person = (model.people ?? []).first(where: { $0.id == candidate.id }) { add(person) }
        else { username = candidate.username; resolveTyped(then: nil) }
    }

    /// Return in the field: an empty field opens the conversation, typed text
    /// becomes a pill (someone you know, or found by exact username).
    public func commit(close: @escaping () -> Void) {
        if username.isEmpty { submit(close: close) } else { resolveTyped(then: nil) }
    }

    public func remove(_ person: Person) {
        guard !pending else { return }
        chosen.removeAll { $0.id == person.id }; existing = nil
    }

    /// Backspace in an empty field.
    public func removeLast() {
        guard username.isEmpty, let last = chosen.last else { return }
        remove(last)
    }

    /// The button: a typed username joins the pills first, then the DM or group opens.
    public func submit(close: @escaping () -> Void) {
        guard current, canSubmit else { return }
        if username.isEmpty { open(close: close) }
        else { resolveTyped { [weak self] in self?.open(close: close) } }
    }

    /// "Start a new group" beside an existing match.
    public func startSeparate(close: @escaping () -> Void) {
        guard current, !pending, existing != nil else { return }
        start(recipients, separate: true, close: close)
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

    /// No duplicates and no more than the group holds; the text clears either way.
    private func add(_ person: Person) {
        if !chosen.contains(where: { $0.id == person.id }), person.id == accountID || !full { chosen.append(person) }
        username = ""; existing = nil
    }

    /// The typed username as a pill: already chosen, someone you know, or
    /// found by exact username; `then` runs once it is a pill.
    private func resolveTyped(then: (() -> Void)?) {
        guard current, !pending, !username.isEmpty else { return }
        let submitted = username
        if let invalid = WorkspaceValidation.usernameError(submitted) { error = invalid; return }
        if let person = chosen.first(where: { $0.username == submitted })
            ?? (model.people ?? []).first(where: { $0.username == submitted }) {
            add(person); then?(); return
        }
        pending = true; lookingUp = true; error = nil
        Task {
            var found: Person?
            do { found = try await model.lookupDirectPerson(username: submitted) }
            catch { if current, username == submitted { self.error = FriendlyError.message(for: error) } }
            pending = false; lookingUp = false
            guard current, username == submitted, let found else { return }
            add(found); then?()
        }
    }

    private func open(close: @escaping () -> Void) {
        let people = recipients
        guard current, !pending, !people.isEmpty else { return }
        if people.count > 1, let match = model.existingGroup(with: people.map(\.id)) { existing = match; return }
        start(people, separate: false, close: close)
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
