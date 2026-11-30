#if os(iOS)
import UIKit

/// Username suggestions stay in the dialog's layout, never in a detached
/// presentation. Return picks a suggestion; forms decide what an empty list does.
@MainActor final class UIKitPeopleField: UIStackView, UITextFieldDelegate {
    let field = UIKitPeopleInput()
    private let list = UIStackView(), scroll = UIScrollView()
    private var listHeight: NSLayoutConstraint!
    private var state = PeopleSuggestionState()
    private var choices: [MentionCandidate] = []
    private var buttons: [UIButton] = []
    private let normalize: (String) -> String
    private(set) var text = ""
    var candidates: [MentionCandidate] = [] { didSet { refresh() } }
    var editable = true { didSet { refresh() } }
    var changed: ((String) -> Void)?
    var submit: (() -> Void)?
    var heightChanged: (() -> Void)?
    init(identifier: String, listIdentifier: String, normalize: @escaping (String) -> String) {
        self.normalize = normalize; super.init(frame: .zero); axis = .vertical; spacing = 6
        field.placeholder = "Exact username"; field.accessibilityLabel = "Exact username"; field.accessibilityIdentifier = identifier
        field.font = UIFont(name: "Figtree-Regular", size: 14); field.borderStyle = .roundedRect
        field.autocapitalizationType = .none; field.autocorrectionType = .no; field.delegate = self
        field.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        field.addAction(UIAction { [weak self] _ in self?.edited() }, for: .editingChanged)
        field.handleKey = { [weak self] input in self?.key(input) }
        list.axis = .vertical; list.spacing = 0; list.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(list); scroll.accessibilityIdentifier = listIdentifier; scroll.backgroundColor = UIColor(CaperTheme.surface)
        scroll.layer.cornerRadius = CaperTheme.Radius.control; scroll.layer.borderWidth = 1; scroll.layer.borderColor = UIColor(CaperTheme.border).cgColor
        listHeight = scroll.heightAnchor.constraint(equalToConstant: 0)
        NSLayoutConstraint.activate([list.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            list.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor), list.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            list.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor), list.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor), listHeight])
        addArrangedSubview(field); addArrangedSubview(scroll); scroll.isHidden = true
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func setText(_ value: String) { text = value; field.text = value; state.textChanged(to: value); refresh() }
    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool { editable }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        if let candidate = state.highlightedChoice(in: choices) { pick(candidate) } else if editable { submit?() }; return false
    }
    private func edited() {
        guard editable else { field.text = text; return }
        // Let marked text finish before normalization changes its range.
        guard field.markedTextRange == nil else { return }
        let next = normalize(field.text ?? "")
        if field.text != next { field.text = next }
        guard text != next else { return }; text = next; state.textChanged(to: next); refresh(); changed?(next)
    }
    private func key(_ key: String) {
        guard !choices.isEmpty else { return }
        if key == UIKeyCommand.inputEscape { state.close(for: text); refresh() }
        else { state.move(down: key == UIKeyCommand.inputDownArrow, count: choices.count); highlight() }
    }
    private func pick(_ candidate: MentionCandidate) {
        guard editable else { return }
        text = candidate.username; field.text = text; state.close(for: text); refresh(); changed?(text)
    }
    private func refresh() {
        let next = state.choices(text: text, candidates: candidates, enabled: editable)
        field.hasChoices = !next.isEmpty
        guard choices != next else { highlight(); return }; choices = next
        list.arrangedSubviews.forEach { list.removeArrangedSubview($0); $0.removeFromSuperview() }; buttons = []
        for candidate in choices {
            var config = UIButton.Configuration.plain(); config.title = candidate.displayName
            config.subtitle = "@\(candidate.username)\(candidate.invited ? " · Already invited" : "")"
            config.titleAlignment = .leading; config.baseForegroundColor = UIColor(CaperTheme.text)
            config.contentInsets = NSDirectionalEdgeInsets(top: 7, leading: 48, bottom: 7, trailing: 8)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { value in
                var value = value; value.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Medium", size: 12) ?? .systemFont(ofSize: 12)); return value
            }
            config.subtitleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { value in
                var value = value; value.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(for: UIFont(name: "Figtree-Regular", size: 11) ?? .systemFont(ofSize: 11)); return value
            }
            let button = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in self?.pick(candidate) })
            let avatar = UIKitAvatar(side: 30); avatar.show(name: candidate.displayName, avatarID: candidate.avatarId, picture: candidate.picture)
            avatar.isUserInteractionEnabled = false; button.addSubview(avatar)
            NSLayoutConstraint.activate([avatar.leadingAnchor.constraint(equalTo: button.leadingAnchor, constant: 8), avatar.centerYAnchor.constraint(equalTo: button.centerYAnchor)])
            button.contentHorizontalAlignment = .fill; button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
            button.accessibilityLabel = candidate.accessibilityLabel; button.accessibilityIdentifier = "person-suggestion-\(candidate.username.lowercased())"
            buttons.append(button); list.addArrangedSubview(button)
        }
        listHeight.constant = min(CGFloat(choices.count) * 44, 176); scroll.isHidden = choices.isEmpty
        highlight(); heightChanged?()
    }
    private func highlight() {
        let index = state.highlightedIndex(count: choices.count)
        for (offset, button) in buttons.enumerated() {
            button.configuration?.background.backgroundColor = offset == index ? UIColor(CaperTheme.terracotta).withAlphaComponent(0.32) : .clear
            if offset == index { button.accessibilityTraits.insert(.selected) } else { button.accessibilityTraits.remove(.selected) }
        }
        if buttons.indices.contains(index) { scroll.scrollRectToVisible(buttons[index].convert(buttons[index].bounds, to: scroll), animated: false) }
    }
}

@MainActor final class UIKitPeopleInput: UITextField {
    var hasChoices = false
    var handleKey: ((String) -> Void)?
    override var keyCommands: [UIKeyCommand]? {
        guard hasChoices else { return super.keyCommands }
        return [UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow, UIKeyCommand.inputEscape].map {
            let command = UIKeyCommand(input: $0, modifierFlags: [], action: #selector(moveChoice(_:))); command.wantsPriorityOverSystemBehavior = true; return command
        }
    }
    @objc private func moveChoice(_ command: UIKeyCommand) { if let input = command.input { handleKey?(input) } }
}

/// New message: one person opens a DM; Add someone else collects more for a
/// group of up to ten, and an existing group with exactly those people is
/// offered before another starts.
@MainActor final class UIKitNewDirectMessage: UIKitMessageDialog {
    private let state: NativeNewMessage
    private let people = UIKitPeopleField(identifier: "dm-username", listIdentifier: "dm-username-suggestions", normalize: ProfileValidation.normalizeUsername)
    private let chosen = UIStackView()
    private let status = UIKitMessageDialog.label("")
    /// The found person's face, beside their name in `status`.
    private let recipientAvatar = UIKitAvatar(side: 20)
    private let existingBox = UIStackView()
    private var button: UIButton!, addAnother: UIButton!, openExisting: UIButton!, startNew: UIButton!
    private var shownChosen: [String]?
    override var dismissDisabled: Bool { state.pending }
    init(model: AppModel, close: @escaping () -> Void) { state = NativeNewMessage(model: model); super.init(title: GroupDirect.newMessageTitle, close: close) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); body.addArrangedSubview(Self.label(GroupDirect.newMessageDetail))
        chosen.axis = .vertical; chosen.spacing = 6; chosen.accessibilityIdentifier = "dm-chosen-people"
        body.addArrangedSubview(chosen); body.addArrangedSubview(people)
        recipientAvatar.isAccessibilityElement = false
        let statusRow = UIStackView(arrangedSubviews: [recipientAvatar, status]); statusRow.spacing = 8; statusRow.alignment = .center
        statusRow.heightAnchor.constraint(greaterThanOrEqualToConstant: 24).isActive = true; body.addArrangedSubview(statusRow)
        addAnother = Self.button(GroupDirect.addSomeoneElse, icon: "plus") { [weak self] in self?.state.addRecipient() }
        addAnother.accessibilityIdentifier = "dm-add-someone"; body.addArrangedSubview(addAnother)
        openExisting = Self.button("Open") { [weak self] in guard let self else { return }; self.state.openExisting(close: self.close) }
        openExisting.accessibilityIdentifier = "dm-open-existing-group"
        startNew = Self.button(GroupDirect.startNew) { [weak self] in guard let self else { return }; self.state.startSeparate(close: self.close) }
        startNew.accessibilityIdentifier = "dm-start-new-group"
        existingBox.axis = .vertical; existingBox.spacing = 8; existingBox.accessibilityIdentifier = "dm-existing-group"
        [Self.label(GroupDirect.existing), openExisting!, startNew!].forEach(existingBox.addArrangedSubview)
        body.addArrangedSubview(existingBox)
        button = Self.button("Find person", primary: true) { [weak self] in self?.submit() }; button.accessibilityIdentifier = "dm-create-submit"; body.addArrangedSubview(button)
        people.changed = { [weak self] in self?.state.username = $0 }
        people.submit = { [weak self] in self?.submit() }
        people.heightChanged = { [weak self] in self?.parent?.view.setNeedsLayout() }
        observe(); Task { [model = state.model] in await model.refreshPeople() }
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); people.field.becomeFirstResponder() }
    private func submit() { state.submit(close: close) }
    override func render() {
        let state = self.state
        people.candidates = state.candidates; people.editable = !state.pending && !state.full
        if people.text != state.username { people.setText(state.username) }
        people.field.placeholder = state.fieldPlaceholder; people.field.accessibilityLabel = state.fieldPlaceholder
        button.configuration?.title = state.submitLabel; button.accessibilityLabel = state.submitLabel; button.isEnabled = state.canSubmit
        addAnother.isHidden = !state.canAddAnother
        status.text = state.error ?? state.recipientLine
        status.textColor = UIColor(state.error == nil ? CaperTheme.muted : CaperTheme.error)
        status.accessibilityIdentifier = state.error == nil ? nil : "dm-create-error"
        status.isAccessibilityElement = status.text != nil
        if let person = state.recipient, state.error == nil {
            recipientAvatar.show(name: person.displayName, avatarID: person.avatarId, picture: person.avatarPicture)
            recipientAvatar.isHidden = false
        } else { recipientAvatar.isHidden = true }
        existingBox.isHidden = state.existing == nil
        if let existing = state.existing { openExisting.configuration?.title = "Open \(existing.title)"; openExisting.accessibilityLabel = "Open \(existing.title)" }
        openExisting.isEnabled = !state.pending; startNew.isEnabled = !state.pending
        updateDismissGuard()
        let ids = state.chosen.map(\.id) + [state.pending ? "pending" : ""]
        guard shownChosen != ids else { return }
        shownChosen = ids
        chosen.arrangedSubviews.forEach { chosen.removeArrangedSubview($0); $0.removeFromSuperview() }
        chosen.isHidden = state.chosen.isEmpty
        for person in state.chosen {
            let avatar = UIKitAvatar(side: 24); avatar.show(name: person.displayName, avatarID: person.avatarId, picture: person.avatarPicture)
            let name = Self.label(person.displayName, size: 13, bold: true)
            let remove = Self.button("×") { [weak self] in self?.state.remove(person) }
            remove.accessibilityLabel = "Remove \(person.displayName)"; remove.accessibilityIdentifier = "dm-remove-\(person.username)"
            remove.widthAnchor.constraint(equalToConstant: 44).isActive = true; remove.isEnabled = !state.pending
            let row = UIStackView(arrangedSubviews: [avatar, name, remove]); row.spacing = 10; row.alignment = .center
            chosen.addArrangedSubview(row)
        }
    }
}

/// Group settings: the group's name, its members (N of 10) and who joins.
/// Any member renames and adds people; only the owner removes them.
@MainActor final class UIKitGroupSettings: UIKitMessageDialog {
    private let state: NativeGroupSettings
    private let leaveGroup: () -> Void
    private let name = UIKitMessageDialog.workspaceField("", label: "Group name")
    private let people = UIKitPeopleField(identifier: "group-add-username", listIdentifier: "group-add-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let membersHeading = UIKitMessageDialog.label("Members", size: 14, bold: true)
    private let members = UIStackView()
    private let failure = UIKitMessageDialog.label("", error: true)
    private var save: UIButton!, add: UIButton!, leave: UIButton!
    private var shownKey: String?
    override var dismissDisabled: Bool { state.pending != nil }
    init(model: AppModel, id: String, close: @escaping () -> Void, leave: @escaping () -> Void) {
        state = NativeGroupSettings(model: model, id: id); leaveGroup = leave
        super.init(title: GroupDirect.settingsTitle, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad()
        name.text = state.name; name.accessibilityIdentifier = "group-name"
        name.addAction(UIAction { [weak self] _ in guard let self else { return }; self.state.name = self.name.text ?? "" }, for: .editingChanged)
        save = Self.button("Save name") { [weak self] in self?.state.save() }; save.accessibilityIdentifier = "group-name-save"
        add = Self.button("Add") { [weak self] in self?.state.add() }; add.accessibilityIdentifier = "group-add-submit"
        leave = Self.button("Leave group") { [weak self] in
            guard let self, self.state.pending == nil else { return }; self.leaveGroup()
        }
        leave.accessibilityIdentifier = "group-leave"
        people.field.placeholder = "Add by username"; people.field.accessibilityLabel = "Add by username"
        people.changed = { [weak self] in self?.state.username = $0 }
        people.submit = { [weak self] in self?.state.add() }
        people.heightChanged = { [weak self] in self?.parent?.view.setNeedsLayout() }
        members.axis = .vertical; members.spacing = 8; members.accessibilityIdentifier = "group-members"
        [Self.label("Group name", bold: true), name, Self.label(GroupDirect.nameGuidance), save!, membersHeading, people, add!,
         Self.label(GroupDirect.addGuidance), failure, members, leave!].forEach(body.addArrangedSubview)
        observe(); Task { [model = state.model] in await model.refreshPeople() }
    }
    override func render() {
        let state = self.state
        // Left, removed elsewhere, or signed out: nothing left to manage.
        guard state.current else { close(); return }
        name.placeholder = state.namePlaceholder; name.isEnabled = state.pending == nil
        save.isEnabled = state.canSave; save.configuration?.title = state.pending == "name" ? "Saving…" : "Save name"
        people.candidates = state.candidates; people.editable = state.pending == nil && !state.full
        if people.text != state.username { people.setText(state.username) }
        people.field.placeholder = state.full ? GroupDirect.fullPlaceholder : "Add by username"
        add.isEnabled = state.canAdd; add.configuration?.title = state.pending == "add" ? "Adding…" : "Add"
        membersHeading.text = "Members  \(state.memberCount)"; membersHeading.accessibilityLabel = "Members \(state.memberCount)"
        failure.text = state.error; failure.isHidden = state.error == nil
        leave.isEnabled = state.pending == nil
        if state.pending == nil, state.refocusMember { state.refocusMember = false; people.field.becomeFirstResponder() }
        let list = state.group?.members ?? []
        let key = list.map { "\($0.id)|\($0.displayName)|\($0.username)|\($0.avatarAsset ?? "")" }.joined(separator: ",")
            + "#\(state.pending ?? "")#\(state.isOwner)"
        guard shownKey != key else { return }
        shownKey = key
        members.arrangedSubviews.forEach { members.removeArrangedSubview($0); $0.removeFromSuperview() }
        for member in list {
            let avatar = UIKitAvatar(side: 30); avatar.show(name: member.displayName, avatarID: member.avatarId, picture: member.avatarPicture)
            let detail = state.group.map { GroupDirect.memberDetail(member, group: $0, accountID: state.model.account?.id) } ?? "@\(member.username)"
            let names = UIStackView(arrangedSubviews: [Self.label(member.displayName, size: 12, bold: true), Self.label(detail, size: 11)])
            names.axis = .vertical; names.spacing = 1
            let row = UIStackView(arrangedSubviews: [avatar, names]); row.spacing = 10; row.alignment = .center
            if state.canRemove(member) {
                let remove = Self.button(state.pending == member.id ? "Removing…" : "Remove") { [weak self] in self?.state.remove(member) }
                remove.accessibilityLabel = "Remove \(member.displayName) from the group"
                remove.accessibilityIdentifier = "group-remove-\(member.username)"
                remove.isEnabled = state.pending == nil; remove.setContentHuggingPriority(.required, for: .horizontal)
                row.addArrangedSubview(remove)
            }
            members.addArrangedSubview(row)
        }
    }
}
#endif
