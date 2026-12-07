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
    /// Takes a picked suggestion instead of filling the field, e.g. as a pill.
    var picked: ((MentionCandidate) -> Void)?
    /// Backspace while the field is empty, e.g. removing the last pill.
    var deleteBackwardWhenEmpty: (() -> Void)? { didSet { field.deleteBackwardWhenEmpty = deleteBackwardWhenEmpty } }
    /// The box holding pills ahead of the field, when made with `tokens`.
    private(set) var tokens: UIKitTokenBox?
    /// `tokens`: the field sits in a box after pills (New message's To field).
    init(identifier: String, listIdentifier: String, normalize: @escaping (String) -> String, tokens: Bool = false) {
        self.normalize = normalize; super.init(frame: .zero); axis = .vertical; spacing = 6
        field.placeholder = "Exact username"; field.accessibilityLabel = "Exact username"; field.accessibilityIdentifier = identifier
        field.font = UIFont(name: "Figtree-Regular", size: 14); field.borderStyle = tokens ? .none : .roundedRect
        field.autocapitalizationType = .none; field.autocorrectionType = .no; field.delegate = self
        if !tokens { field.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true }
        field.addAction(UIAction { [weak self] _ in self?.edited() }, for: .editingChanged)
        field.handleKey = { [weak self] input in self?.key(input) }
        list.axis = .vertical; list.spacing = 0; list.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(list); scroll.accessibilityIdentifier = listIdentifier; scroll.backgroundColor = UIColor(CaperTheme.surface)
        scroll.layer.cornerRadius = CaperTheme.Radius.control; scroll.layer.borderWidth = 1; scroll.layer.borderColor = UIColor(CaperTheme.border).cgColor
        listHeight = scroll.heightAnchor.constraint(equalToConstant: 0)
        NSLayoutConstraint.activate([list.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            list.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor), list.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            list.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor), list.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor), listHeight])
        if tokens {
            let box = UIKitTokenBox(field: field); self.tokens = box
            box.heightChanged = { [weak self] in self?.heightChanged?() }
            addArrangedSubview(box)
        } else { addArrangedSubview(field) }
        addArrangedSubview(scroll); scroll.isHidden = true
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func setText(_ value: String) { text = value; field.text = value; state.textChanged(to: value); refresh() }
    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool { editable }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        // The To field's Return still opens the conversation when the group is full.
        if let candidate = state.highlightedChoice(in: choices) { pick(candidate) } else if editable || tokens != nil { submit?() }; return false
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
        if let picked { state.close(for: text); refresh(); picked(candidate); return }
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
    var deleteBackwardWhenEmpty: (() -> Void)?
    /// The keyboard's delete key still arrives with nothing left to delete.
    override func deleteBackward() {
        if (text ?? "").isEmpty, markedTextRange == nil, let deleteBackwardWhenEmpty { deleteBackwardWhenEmpty(); return }
        super.deleteBackward()
    }
}

/// New message's To box: everyone chosen as a pill, then the text field in
/// the rest of the line, wrapping onto more lines as pills are added. It
/// draws the field's fill and borders, as Caper's Mac fields.
@MainActor final class UIKitTokenBox: UIView {
    private let field: UIKitPeopleInput
    private var pills: [UIKitTokenPill] = []
    private var height: NSLayoutConstraint!
    /// A pill's ×.
    var remove: ((Person) -> Void)?
    var heightChanged: (() -> Void)?

    private static let inset: CGFloat = 8, gap: CGFloat = 6, lineGap: CGFloat = 6, pillHeight: CGFloat = 28, fieldHeight: CGFloat = 44

    init(field: UIKitPeopleInput) {
        self.field = field
        super.init(frame: .zero)
        backgroundColor = UIColor(CaperTheme.composer)
        layer.cornerRadius = CaperTheme.Radius.control; layer.cornerCurve = .continuous; layer.borderWidth = 1
        field.translatesAutoresizingMaskIntoConstraints = true
        addSubview(field)
        height = heightAnchor.constraint(equalToConstant: Self.fieldHeight); height.isActive = true
        field.addAction(UIAction { [weak self] _ in self?.applyBorder() }, for: [.editingDidBegin, .editingDidEnd])
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (box: UIKitTokenBox, _) in box.applyBorder() }
        accessibilityIdentifier = "dm-recipients"
        applyBorder()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// Keeps the pills of people still chosen; new ones arrive, removed ones go at once.
    func show(_ people: [Person], removable: Bool) {
        let kept = Dictionary(pills.map { ($0.person.id, $0) }, uniquingKeysWith: { first, _ in first })
        let next = people.map { person in
            kept[person.id] ?? UIKitTokenPill(person: person) { [weak self] in self?.remove?(person) }
        }
        for pill in pills where !next.contains(where: { $0 === pill }) { pill.removeFromSuperview() }
        let arriving = next.filter { $0.superview == nil }
        for pill in arriving { addSubview(pill) }
        pills = next
        for pill in pills { pill.removable = removable }
        setNeedsLayout()
        guard !arriving.isEmpty else { return }
        layoutIfNeeded()
        for pill in arriving { pill.arrive() }
    }

    /// A tap between or on pills (not their ×) edits the field; the field
    /// and the × handle their own touches.
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesEnded(touches, with: event)
        if !field.isFirstResponder { field.becomeFirstResponder() }
    }

    /// Terracotta while the field is edited, as Caper's other fields.
    private func applyBorder() {
        layer.borderColor = UIColor(field.isFirstResponder ? CaperTheme.terracotta : CaperTheme.border).cgColor
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = bounds.width
        guard width > 0 else { return }
        var x = Self.inset, y = Self.inset
        for pill in pills {
            let fitting = pill.systemLayoutSizeFitting(CGSize(width: 0, height: Self.pillHeight),
                                                       withHorizontalFittingPriority: .fittingSizeLevel, verticalFittingPriority: .required)
            let pillWidth = min(ceil(fitting.width), width - 2 * Self.inset)
            if x > Self.inset, x + pillWidth > width - Self.inset { x = Self.inset; y += Self.pillHeight + Self.lineGap }
            // Bounds and centre, so an arriving pill's transform stays its own.
            pill.bounds = CGRect(x: 0, y: 0, width: pillWidth, height: Self.pillHeight)
            pill.center = CGPoint(x: x + pillWidth / 2, y: y + Self.pillHeight / 2)
            x += pillWidth + Self.gap
        }
        let total: CGFloat
        if pills.isEmpty {
            field.frame = CGRect(x: 12, y: 0, width: max(0, width - 24), height: Self.fieldHeight); total = Self.fieldHeight
        } else {
            // The field keeps the rest of the line while its placeholder fits.
            let placeholder = (field.placeholder ?? "") as NSString
            let needed = ceil(placeholder.size(withAttributes: [.font: field.font ?? UIFont.systemFont(ofSize: 14)]).width) + 12
            if width - Self.inset - x < needed { x = Self.inset; y += Self.pillHeight + Self.lineGap }
            field.frame = CGRect(x: x, y: y, width: max(0, width - Self.inset - x), height: Self.pillHeight)
            total = y + Self.pillHeight + Self.inset
        }
        guard height.constant != total else { return }
        height.constant = total
        heightChanged?()
    }
}

/// Someone chosen in the To box: face, name and ×, on a raised neutral pill.
@MainActor private final class UIKitTokenPill: UIView {
    let person: Person
    private let close = UIKitTokenRemove()
    var removable = true { didSet { close.isEnabled = removable } }

    init(person: Person, remove: @escaping () -> Void) {
        self.person = person
        super.init(frame: .zero)
        backgroundColor = UIColor(CaperTheme.raised)
        layer.cornerRadius = 14; layer.borderWidth = 1
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (pill: UIKitTokenPill, _) in pill.applyBorder() }
        applyBorder()
        let avatar = UIKitAvatar(side: 20); avatar.show(name: person.displayName, avatarID: person.avatarId, picture: person.avatarPicture)
        let name = UILabel(); name.text = person.displayName
        name.font = UIFont(name: "Figtree-Medium", size: 13) ?? .systemFont(ofSize: 13, weight: .medium)
        name.textColor = UIColor(CaperTheme.text); name.lineBreakMode = .byTruncatingTail
        name.translatesAutoresizingMaskIntoConstraints = false
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        close.setImage(UIImage(systemName: "xmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 9, weight: .bold)), for: .normal)
        close.tintColor = UIColor(CaperTheme.muted)
        close.layer.cornerRadius = 10
        close.isPointerInteractionEnabled = true
        close.addAction(UIAction { _ in remove() }, for: .primaryActionTriggered)
        close.accessibilityLabel = "Remove \(person.displayName)"; close.accessibilityIdentifier = "dm-remove-\(person.username)"
        close.translatesAutoresizingMaskIntoConstraints = false
        addSubview(avatar); addSubview(name); addSubview(close)
        NSLayoutConstraint.activate([
            avatar.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4), avatar.centerYAnchor.constraint(equalTo: centerYAnchor),
            name.leadingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 6), name.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.leadingAnchor.constraint(equalTo: name.trailingAnchor, constant: 2), close.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            close.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.widthAnchor.constraint(equalToConstant: 20), close.heightAnchor.constraint(equalToConstant: 20),
        ])
        accessibilityIdentifier = "dm-recipient-\(person.username)"
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func applyBorder() { layer.borderColor = UIColor(CaperTheme.border).cgColor }

    /// Rises 4 points into place and fades in (--motion-fast, --ease-out).
    func arrive() {
        guard !CaperAccessibility.reduceMotion else { return }
        alpha = 0; transform = CGAffineTransform(translationX: 0, y: 4)
        let animator = UIViewPropertyAnimator(duration: CaperMotion.fast, controlPoint1: CGPoint(x: 0.16, y: 1), controlPoint2: CGPoint(x: 0.3, y: 1)) {
            self.alpha = 1; self.transform = .identity
        }
        animator.isUserInteractionEnabled = true
        animator.startAnimation()
    }
}

/// A pill's ×: drawn small, touched within 44 points.
@MainActor private final class UIKitTokenRemove: UIButton {
    override var isHighlighted: Bool { didSet { backgroundColor = isHighlighted ? UIColor(CaperTheme.text).withAlphaComponent(0.12) : .clear } }
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: -12, dy: -12).contains(point)
    }
}

/// New message: a To field of pills. Picking a suggestion, or Return on a
/// username (someone you know, or found by exact username), adds a pill;
/// the keyboard's delete in the empty field removes the last. One person
/// opens a DM; two or more others start a group of up to ten, and an
/// existing group with exactly those people is offered before another starts.
@MainActor final class UIKitNewDirectMessage: UIKitMessageDialog {
    private let state: NativeNewMessage
    private let people = UIKitPeopleField(identifier: "dm-username", listIdentifier: "dm-username-suggestions",
                                          normalize: ProfileValidation.normalizeUsername, tokens: true)
    private let status = UIKitMessageDialog.label("", error: true)
    private let existingBox = UIStackView()
    private var button: UIButton!, openExisting: UIButton!, startNew: UIButton!
    override var dismissDisabled: Bool { state.pending }
    init(model: AppModel, close: @escaping () -> Void) { state = NativeNewMessage(model: model); super.init(title: GroupDirect.newMessageTitle, close: close) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); body.addArrangedSubview(Self.label(GroupDirect.newMessageDetail))
        let to = UIStackView(arrangedSubviews: [Self.label(GroupDirect.toLabel, size: 13, bold: true), people]); to.axis = .vertical; to.spacing = 6
        body.addArrangedSubview(to)
        // Keeps the error's line, so an error doesn't move the actions.
        status.accessibilityIdentifier = "dm-create-error"
        status.heightAnchor.constraint(greaterThanOrEqualToConstant: 24).isActive = true; body.addArrangedSubview(status)
        openExisting = Self.button("Open") { [weak self] in guard let self else { return }; self.state.openExisting(close: self.close) }
        openExisting.accessibilityIdentifier = "dm-open-existing-group"
        startNew = Self.button(GroupDirect.startNew) { [weak self] in guard let self else { return }; self.state.startSeparate(close: self.close) }
        startNew.accessibilityIdentifier = "dm-start-new-group"
        existingBox.axis = .vertical; existingBox.spacing = 8; existingBox.accessibilityIdentifier = "dm-existing-group"
        [Self.label(GroupDirect.existing), openExisting!, startNew!].forEach(existingBox.addArrangedSubview)
        body.addArrangedSubview(existingBox)
        button = Self.button("Open conversation", primary: true) { [weak self] in self?.submit() }; button.accessibilityIdentifier = "dm-create-submit"; body.addArrangedSubview(button)
        people.field.accessibilityLabel = GroupDirect.toLabel
        people.changed = { [weak self] in self?.state.username = $0 }
        people.picked = { [weak self] in self?.state.choose($0) }
        people.deleteBackwardWhenEmpty = { [weak self] in self?.state.removeLast() }
        people.submit = { [weak self] in guard let self else { return }; self.state.commit(close: self.close) }
        people.tokens?.remove = { [weak self] in self?.state.remove($0) }
        people.heightChanged = { [weak self] in self?.parent?.view.setNeedsLayout() }
        observe(); Task { [model = state.model] in await model.refreshPeople() }
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); people.field.becomeFirstResponder() }
    private func submit() { state.submit(close: close) }
    override func render() {
        let state = self.state
        people.candidates = state.candidates; people.editable = !state.pending && !state.full
        if people.text != state.username { people.setText(state.username) }
        people.field.placeholder = state.fieldPlaceholder
        people.tokens?.show(state.chosen, removable: !state.pending)
        button.configuration?.title = state.submitLabel; button.accessibilityLabel = state.submitLabel; button.isEnabled = state.canSubmit
        status.text = state.error; status.isAccessibilityElement = state.error != nil
        existingBox.isHidden = state.existing == nil
        if let existing = state.existing { openExisting.configuration?.title = "Open \(existing.title)"; openExisting.accessibilityLabel = "Open \(existing.title)" }
        openExisting.isEnabled = !state.pending; startNew.isEnabled = !state.pending
        updateDismissGuard()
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
