#if os(macOS)
import AppKit

/// An exact-username field with its suggestion list inline below it, so the
/// dialog never clips the list. As in the composer: at most six people, four
/// rows visible, Up and Down move the highlight, Return picks it, and Escape
/// closes the list (without closing the dialog). The list stays closed for a
/// picked username until the text changes.
@MainActor final class AppKitPeopleField: NSView, NSTextFieldDelegate {
    let field = AppKitKitField()
    private let list = NSStackView()
    private let listScroll = NSScrollView()
    private var listHeight: NSLayoutConstraint!
    private var rows: [AppKitPeopleRow] = []
    private var state = PeopleSuggestionState()
    private var choices: [MentionCandidate] = []
    private let normalize: (String) -> String
    /// The text the field shows; edits pass through `normalize`.
    private(set) var text = ""
    var candidates: [MentionCandidate] = [] { didSet { refreshList() } }
    /// Pending forms keep focus in the field but ignore edits and hide the list.
    var editable = true { didSet { refreshList() } }
    var changed: ((String) -> Void)?
    /// Return while no list is open.
    var submit: (() -> Void)?

    init(placeholder: String, identifier: String, listIdentifier: String, normalize: @escaping (String) -> String) {
        self.normalize = normalize
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        field.translatesAutoresizingMaskIntoConstraints = false
        field.placeholderString = placeholder
        field.isAutomaticTextCompletionEnabled = false
        field.delegate = self
        field.setAccessibilityIdentifier(identifier)
        field.setAccessibilityLabel(placeholder)

        list.orientation = .vertical; list.spacing = 0; list.alignment = .leading
        list.translatesAutoresizingMaskIntoConstraints = false
        listScroll.drawsBackground = true
        listScroll.backgroundColor = AppKitKit.surface
        listScroll.hasVerticalScroller = true; listScroll.autohidesScrollers = true
        listScroll.translatesAutoresizingMaskIntoConstraints = false
        listScroll.wantsLayer = true
        listScroll.layer?.cornerRadius = CaperTheme.Radius.control; listScroll.layer?.borderWidth = 1
        listScroll.layer?.borderColor = AppKitKit.border.cgColor
        let document = AppKitKitFlippedView(); document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(list)
        listScroll.documentView = document
        listScroll.setAccessibilityIdentifier(listIdentifier)
        listScroll.isHidden = true
        addSubview(field); addSubview(listScroll)
        listHeight = listScroll.heightAnchor.constraint(equalToConstant: 0)
        let listTop = listScroll.topAnchor.constraint(equalTo: field.bottomAnchor, constant: 6)
        NSLayoutConstraint.activate([
            field.leadingAnchor.constraint(equalTo: leadingAnchor), field.trailingAnchor.constraint(equalTo: trailingAnchor),
            field.topAnchor.constraint(equalTo: topAnchor),
            listScroll.leadingAnchor.constraint(equalTo: leadingAnchor), listScroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            listTop, listHeight, listScroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            document.leadingAnchor.constraint(equalTo: listScroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: listScroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: listScroll.contentView.topAnchor),
            list.leadingAnchor.constraint(equalTo: document.leadingAnchor), list.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            list.topAnchor.constraint(equalTo: document.topAnchor), list.bottomAnchor.constraint(equalTo: document.bottomAnchor),
        ])
        self.listTop = listTop
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    private var listTop: NSLayoutConstraint!

    /// Sets the text without treating it as an edit, e.g. a fresh form.
    func setText(_ value: String) {
        text = value; field.stringValue = value
        state.textChanged(to: value); refreshList()
    }

    func controlTextDidChange(_ notification: Notification) {
        guard editable else { field.stringValue = text; return }
        let normalized = normalize(field.stringValue)
        if field.stringValue != normalized { field.stringValue = normalized }
        guard normalized != text else { return }
        text = normalized
        state.textChanged(to: normalized)
        refreshList()
        changed?(normalized)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.moveUp(_:)), #selector(NSResponder.moveDown(_:)):
            guard !choices.isEmpty else { return false }
            state.move(down: selector == #selector(NSResponder.moveDown(_:)), count: choices.count)
            showHighlight(); return true
        case #selector(NSResponder.cancelOperation(_:)):
            guard !choices.isEmpty else { return false }
            state.close(for: text); refreshList(); return true
        case #selector(NSResponder.insertNewline(_:)):
            // Return only picks a suggestion; the dialog's button acts.
            if let choice = state.highlightedChoice(in: choices) { pick(choice) } else { submit?() }
            return true
        default: return false
        }
    }

    private func pick(_ candidate: MentionCandidate) {
        guard editable else { return }
        text = candidate.username; field.stringValue = text
        state.close(for: text)
        refreshList()
        changed?(text)
    }

    private func refreshList() {
        let next = state.choices(text: text, candidates: candidates, enabled: editable)
        guard next != choices || rows.count != next.count else { showHighlight(); return }
        choices = next
        rows.forEach { $0.removeFromSuperview() }
        rows = next.map { candidate in AppKitPeopleRow(candidate: candidate) { [weak self] in self?.pick(candidate) } }
        for row in rows { list.addArrangedSubview(row); row.widthAnchor.constraint(equalTo: list.widthAnchor).isActive = true }
        listScroll.isHidden = rows.isEmpty
        listHeight.constant = rows.isEmpty ? 0 : min(CGFloat(rows.count) * 44, 176)
        listTop.constant = rows.isEmpty ? 0 : 6
        showHighlight()
    }

    private func showHighlight() {
        let index = state.highlightedIndex(count: rows.count)
        for (offset, row) in rows.enumerated() { row.current = offset == index }
        if rows.indices.contains(index) { rows[index].scrollToVisible(rows[index].bounds) }
    }
}

/// A person in the suggestion list: avatar, display name and @username.
@MainActor private final class AppKitPeopleRow: NSButton {
    private let handler: () -> Void
    var current = false { didSet { layer?.backgroundColor = (current ? AppKitKit.terracotta.withAlphaComponent(0.32) : .clear).cgColor } }

    init(candidate: MentionCandidate, action: @escaping () -> Void) {
        handler = action
        super.init(frame: .zero)
        title = ""; isBordered = false; bezelStyle = .regularSquare
        wantsLayer = true; focusRingType = .none
        target = self; self.action = #selector(fire)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityLabel(candidate.accessibilityLabel)
        setAccessibilityIdentifier("person-suggestion-\(candidate.username.lowercased())")
        let avatar = AppKitAvatar(); avatar.update(candidate)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        let name = AppKitKit.label(candidate.displayName, size: 13, weight: .medium, wraps: false)
        let username = AppKitKit.label("@\(candidate.username)\(candidate.invited ? " · Already invited" : "")", size: 11,
                                       color: AppKitKit.muted, wraps: false)
        let text = AppKitKit.stack([name, username], spacing: 1)
        for view in [avatar, name, username, text] as [NSView] { view.setAccessibilityElement(false) }
        addSubview(avatar); addSubview(text)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 44),
            avatar.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10), avatar.centerYAnchor.constraint(equalTo: centerYAnchor),
            avatar.widthAnchor.constraint(equalToConstant: 28), avatar.heightAnchor.constraint(equalToConstant: 28),
            text.leadingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 10),
            text.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -10),
            text.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func fire() { handler() }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .pointingHand) }
}

/// New message: an exact username, found on the first press when it isn't
/// someone you know. One person opens a DM; Add someone else collects more
/// for a group of up to ten, and an existing group with exactly those people
/// is offered before another starts. Picking a suggestion only fills the field.
@MainActor final class AppKitNewDirectMessageDialog: AppKitSettingsDialog {
    private let state: NativeNewMessage
    private let dismiss: () -> Void
    private let people = AppKitPeopleField(placeholder: "Exact username", identifier: "dm-username",
                                           listIdentifier: "dm-username-suggestions", normalize: ProfileValidation.normalizeUsername)
    private let chosen = AppKitKit.stack([], spacing: 6)
    private let status = AppKitKit.label("", size: 12)
    /// The found person's face, beside their name in `status`.
    private let recipientAvatar = AppKitAvatar()
    private let existingNote = AppKitKit.label(GroupDirect.existing, size: 12)
    private var existingBox: NSStackView!
    private var openExisting: AppKitKitButton!, startNew: AppKitKitButton!, addAnother: AppKitKitButton!, submitButton: AppKitKitButton!
    private var shownChosen: [String]?
    private var started = false
    override var dismissDisabled: Bool { state.pending }
    override var initialFocus: NSView? { people.field }

    init(model: AppModel, close: @escaping () -> Void) {
        state = NativeNewMessage(model: model); dismiss = close
        super.init(title: GroupDirect.newMessageTitle, detail: GroupDirect.newMessageDetail, closeLabel: "Close", identifier: "new-message-dialog", close: close)
        people.changed = { [weak self] in self?.state.username = $0 }
        people.submit = { [weak self] in self?.submit() }
        submitButton = AppKitKitButton("Find person", kind: .primary) { [weak self] in self?.submit() }
        submitButton.setAccessibilityIdentifier("dm-create-submit")
        addAnother = AppKitKitButton(GroupDirect.addSomeoneElse, icon: "plus") { [weak self] in self?.state.addRecipient() }
        addAnother.setAccessibilityIdentifier("dm-add-someone")
        openExisting = AppKitKitButton("Open") { [weak self] in
            guard let self else { return }; self.state.openExisting(close: self.dismiss)
        }
        openExisting.setAccessibilityIdentifier("dm-open-existing-group")
        startNew = AppKitKitButton(GroupDirect.startNew) { [weak self] in
            guard let self else { return }; self.state.startSeparate(close: self.dismiss)
        }
        startNew.setAccessibilityIdentifier("dm-start-new-group")
        let choices = NSStackView(views: [openExisting, startNew]); choices.orientation = .horizontal; choices.spacing = 8
        existingBox = AppKitKit.stack([existingNote, choices], spacing: 8)
        existingBox.setAccessibilityIdentifier("dm-existing-group")
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let actions = NSStackView(views: [addAnother, spacer, submitButton]); actions.orientation = .horizontal; actions.spacing = 8
        chosen.setAccessibilityIdentifier("dm-chosen-people")
        recipientAvatar.translatesAutoresizingMaskIntoConstraints = false
        recipientAvatar.widthAnchor.constraint(equalToConstant: 20).isActive = true; recipientAvatar.heightAnchor.constraint(equalToConstant: 20).isActive = true
        recipientAvatar.setAccessibilityElement(false)
        let statusRow = NSStackView(views: [recipientAvatar, status]); statusRow.orientation = .horizontal; statusRow.spacing = 8
        setRows([chosen, people, statusRow, existingBox, actions])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            Task { [model = state.model] in await model.refreshPeople() }
            DispatchQueue.main.async { [weak self] in
                guard let self, let window = self.window else { return }
                window.makeFirstResponder(self.people.field)
            }
        } else if window == nil, started { observation.stop() }
    }

    private func submit() { state.submit(close: dismiss) }

    private func render() {
        let state = self.state
        people.candidates = state.candidates
        if people.text != state.username { people.setText(state.username) }
        people.editable = !state.pending && !state.full
        people.field.placeholderString = state.fieldPlaceholder
        people.field.setAccessibilityLabel(state.fieldPlaceholder)
        header.close.isEnabled = !state.pending
        submitButton.title = state.submitLabel
        submitButton.setAccessibilityLabel(state.submitLabel)
        submitButton.isEnabled = state.canSubmit
        addAnother.isHidden = !state.canAddAnother
        if let error = state.error {
            status.stringValue = error; status.textColor = AppKitKit.error
            status.setAccessibilityIdentifier("dm-create-error"); status.isHidden = false
        } else if let line = state.recipientLine {
            status.stringValue = line; status.textColor = AppKitKit.muted
            status.setAccessibilityIdentifier(nil); status.isHidden = false
        } else { status.isHidden = true }
        if let person = state.recipient, state.error == nil {
            recipientAvatar.update(name: person.displayName, avatarId: person.avatarId, picture: person.avatarPicture)
            recipientAvatar.isHidden = false
        } else { recipientAvatar.isHidden = true }
        existingBox.isHidden = state.existing == nil
        if let existing = state.existing { openExisting.title = "Open \(existing.title)"; openExisting.setAccessibilityLabel(openExisting.title) }
        openExisting.isEnabled = !state.pending; startNew.isEnabled = !state.pending
        let ids = state.chosen.map(\.id) + [state.pending ? "pending" : ""]
        guard shownChosen != ids else { return }
        shownChosen = ids
        chosen.arrangedSubviews.forEach { $0.removeFromSuperview() }
        chosen.isHidden = state.chosen.isEmpty
        for person in state.chosen {
            let row = chip(person); chosen.addArrangedSubview(row); AppKitKit.fillWidth(row, of: chosen)
        }
    }

    /// Someone already added: their face and name, and Remove.
    private func chip(_ person: Person) -> NSView {
        let avatar = AppKitAvatar(); avatar.update(name: person.displayName, avatarId: person.avatarId, picture: person.avatarPicture)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        avatar.widthAnchor.constraint(equalToConstant: 24).isActive = true; avatar.heightAnchor.constraint(equalToConstant: 24).isActive = true
        let name = AppKitKit.label(person.displayName, size: 13, weight: .medium, wraps: false)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let remove = AppKitKitButton("✕", kind: .plain) { [weak self] in self?.state.remove(person) }
        remove.setAccessibilityLabel("Remove \(person.displayName)")
        remove.setAccessibilityIdentifier("dm-remove-\(person.username)")
        remove.isEnabled = !state.pending
        let row = NSStackView(views: [avatar, name, spacer, remove]); row.orientation = .horizontal; row.spacing = 8
        return row
    }
}

/// Group settings: the group's name, its members (N of 10) and who joins.
/// Any member renames and adds people; only the owner removes them.
@MainActor final class AppKitGroupSettings: AppKitSettingsDialog, NSTextFieldDelegate {
    private let state: NativeGroupSettings
    private let dismiss: () -> Void
    private let name = AppKitKitField()
    private let people = AppKitPeopleField(placeholder: "Add by username", identifier: "group-add-username",
                                           listIdentifier: "group-add-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let membersHeading = AppKitSettingsDialog.heading("Members")
    private let members = AppKitKit.stack([], spacing: 8)
    private let failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var save: AppKitKitButton!, add: AppKitKitButton!, leave: AppKitKitButton!
    private var shownKey: String?
    private var started = false
    override var dismissDisabled: Bool { state.pending != nil }
    override var initialFocus: NSView? { name }

    init(model: AppModel, id: String, close: @escaping () -> Void, leave leaveGroup: @escaping () -> Void) {
        state = NativeGroupSettings(model: model, id: id); dismiss = close
        super.init(title: GroupDirect.settingsTitle, detail: "", closeLabel: "Close", identifier: "group-settings", close: close)
        name.stringValue = state.name; name.delegate = self
        name.setAccessibilityLabel("Group name"); name.setAccessibilityIdentifier("group-name")
        save = AppKitKitButton("Save name") { [weak self] in self?.state.save() }
        save.setAccessibilityIdentifier("group-name-save")
        add = AppKitKitButton("Add") { [weak self] in self?.state.add() }
        add.setAccessibilityIdentifier("group-add-submit")
        people.changed = { [weak self] in self?.state.username = $0 }
        people.submit = { [weak self] in self?.state.add() }
        leave = AppKitKitButton("Leave group", kind: .destructive) { [weak self] in
            guard let self, self.state.pending == nil else { return }; leaveGroup()
        }
        leave.setAccessibilityIdentifier("group-leave")
        members.setAccessibilityIdentifier("group-members")
        setRows([Self.heading("Group name"), name, Self.note(GroupDirect.nameGuidance), save, AppKitKit.divider(),
                 membersHeading, people, add, Self.note(GroupDirect.addGuidance), failure, members, AppKitKit.divider(), leave])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            Task { [model = state.model] in await model.refreshPeople() }
        } else if window == nil, started { observation.stop() }
    }

    func controlTextDidChange(_ notification: Notification) {
        guard (notification.object as? NSTextField) === name else { return }
        state.name = name.stringValue
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard control === name, selector == #selector(NSResponder.insertNewline(_:)) else { return false }
        state.save(); return true
    }

    private func render() {
        let state = self.state
        // Left, removed elsewhere, or signed out: nothing left to manage.
        guard state.current else { dismiss(); return }
        header.close.isEnabled = state.pending == nil
        name.placeholderString = state.namePlaceholder; name.isEnabled = state.pending == nil
        save.isEnabled = state.canSave; save.title = state.pending == "name" ? "Saving…" : "Save name"
        people.candidates = state.candidates
        if people.text != state.username { people.setText(state.username) }
        people.editable = state.pending == nil && !state.full
        people.field.placeholderString = state.full ? GroupDirect.fullPlaceholder : "Add by username"
        add.isEnabled = state.canAdd; add.title = state.pending == "add" ? "Adding…" : "Add"
        membersHeading.stringValue = "Members  \(state.memberCount)"
        membersHeading.setAccessibilityLabel("Members \(state.memberCount)")
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
        leave.isEnabled = state.pending == nil
        if state.pending == nil, state.refocusMember { state.refocusMember = false; window?.makeFirstResponder(people.field) }
        let list = state.group?.members ?? []
        let key = list.map { "\($0.id)|\($0.displayName)|\($0.username)|\($0.avatarAsset ?? "")" }.joined(separator: ",")
            + "#\(state.pending ?? "")#\(state.isOwner)"
        guard shownKey != key else { return }
        shownKey = key
        members.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for member in list {
            let row = memberRow(member); members.addArrangedSubview(row); AppKitKit.fillWidth(row, of: members)
        }
    }

    private func memberRow(_ member: Person) -> NSView {
        let avatar = AppKitAvatar(); avatar.update(name: member.displayName, avatarId: member.avatarId, picture: member.avatarPicture)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        avatar.widthAnchor.constraint(equalToConstant: 30).isActive = true; avatar.heightAnchor.constraint(equalToConstant: 30).isActive = true
        let detail = state.group.map { GroupDirect.memberDetail(member, group: $0, accountID: state.model.account?.id) } ?? "@\(member.username)"
        let names = AppKitKit.stack([AppKitKit.label(member.displayName, size: 12, weight: .bold),
                                     AppKitKit.label(detail, size: 11, color: AppKitKit.muted)], spacing: 1)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let row = NSStackView(views: [avatar, names, spacer]); row.orientation = .horizontal; row.spacing = 10
        if state.canRemove(member) {
            let remove = AppKitKitButton(state.pending == member.id ? "Removing…" : "Remove") { [weak self] in self?.state.remove(member) }
            remove.setAccessibilityLabel("Remove \(member.displayName) from the group")
            remove.setAccessibilityIdentifier("group-remove-\(member.username)")
            remove.isEnabled = state.pending == nil
            row.addArrangedSubview(remove)
        }
        return row
    }
}
#endif
