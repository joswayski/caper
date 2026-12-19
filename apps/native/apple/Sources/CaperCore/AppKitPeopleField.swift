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
    /// Takes a picked suggestion instead of filling the field, e.g. as a pill.
    var picked: ((MentionCandidate) -> Void)?
    /// Backspace while the field is empty, e.g. removing the last pill.
    var deleteBackwardWhenEmpty: (() -> Void)?
    /// The box holding pills ahead of the field, when made with `tokens`.
    private(set) var tokens: AppKitTokenBox?

    /// `tokens`: the field sits in a box after pills (New message's To field).
    init(placeholder: String, identifier: String, listIdentifier: String, normalize: @escaping (String) -> String, tokens: Bool = false) {
        self.normalize = normalize
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        field.translatesAutoresizingMaskIntoConstraints = false
        let top: NSView
        if tokens { let box = AppKitTokenBox(field: field); self.tokens = box; top = box } else { top = field }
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
        addSubview(top); addSubview(listScroll)
        listHeight = listScroll.heightAnchor.constraint(equalToConstant: 0)
        let listTop = listScroll.topAnchor.constraint(equalTo: top.bottomAnchor, constant: 6)
        NSLayoutConstraint.activate([
            top.leadingAnchor.constraint(equalTo: leadingAnchor), top.trailingAnchor.constraint(equalTo: trailingAnchor),
            top.topAnchor.constraint(equalTo: topAnchor),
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
        case #selector(NSResponder.deleteBackward(_:)):
            guard text.isEmpty, textView.selectedRange().length == 0, let deleteBackwardWhenEmpty else { return false }
            deleteBackwardWhenEmpty(); return true
        default: return false
        }
    }

    private func pick(_ candidate: MentionCandidate) {
        guard editable else { return }
        if let picked { state.close(for: text); refreshList(); picked(candidate); return }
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
    /// A Tab stop, but a click leaves focus in the To field so typing and
    /// Backspace keep working there with Full Keyboard Access on.
    override var acceptsFirstResponder: Bool { isEnabled && KeyboardTabOrder.keyboardFocusAllowed }
}

/// New message's To box: everyone chosen as a pill, then the text field in
/// the rest of the line, wrapping onto more lines as pills are added. It
/// draws the field's fill and borders (`AppKitKitField.outline`).
@MainActor final class AppKitTokenBox: NSView {
    private let field: AppKitKitField
    private var pills: [AppKitTokenPill] = []
    private var height: NSLayoutConstraint!
    /// A pill's ×.
    var remove: ((Person) -> Void)?
    override var isFlipped: Bool { true }

    private static let inset: CGFloat = 7, gap: CGFloat = 6, lineGap: CGFloat = 4, pillHeight: CGFloat = 28, fieldHeight: CGFloat = 42

    init(field: AppKitKitField) {
        self.field = field
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control; layer?.borderWidth = 1
        field.translatesAutoresizingMaskIntoConstraints = true
        addSubview(field)
        field.outline = self
        height = heightAnchor.constraint(equalToConstant: Self.fieldHeight); height.isActive = true
        setAccessibilityIdentifier("dm-recipients")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// Keeps the pills of people still chosen; new ones arrive, removed ones go at once.
    func show(_ people: [Person], removable: Bool) {
        let kept = Dictionary(pills.map { ($0.person.id, $0) }, uniquingKeysWith: { first, _ in first })
        let next = people.map { person in
            kept[person.id] ?? AppKitTokenPill(person: person) { [weak self] in self?.remove?(person) }
        }
        for pill in pills where !next.contains(where: { $0 === pill }) { pill.removeFromSuperview() }
        for pill in next where pill.superview == nil { addSubview(pill); pill.arrive() }
        pills = next
        for pill in pills { pill.removable = removable }
        needsLayout = true
    }

    /// Clicking the box between pills edits the field.
    override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(field) }

    override func layout() {
        super.layout()
        let width = bounds.width
        guard width > 0 else { return }
        var x = Self.inset, y = Self.inset
        for pill in pills {
            let pillWidth = min(pill.fittingSize.width, width - 2 * Self.inset)
            if x > Self.inset, x + pillWidth > width - Self.inset { x = Self.inset; y += Self.pillHeight + Self.lineGap }
            pill.frame = NSRect(x: x, y: y, width: pillWidth, height: Self.pillHeight)
            x += pillWidth + Self.gap
        }
        let fieldFrame: NSRect, total: CGFloat
        if pills.isEmpty {
            fieldFrame = NSRect(x: 0, y: 0, width: width, height: Self.fieldHeight); total = Self.fieldHeight
        } else {
            // The field keeps the rest of the line while its placeholder fits.
            let placeholder = (field.placeholderString ?? "") as NSString
            let needed = ceil(placeholder.size(withAttributes: [.font: field.font ?? AppKitKit.font(14)]).width) + 24
            if width - Self.inset - x < needed { x = Self.inset; y += Self.pillHeight + Self.lineGap }
            // The field's cell insets its text 11 points; start it 6 after the last pill.
            let left = max(0, x - 11)
            fieldFrame = NSRect(x: left, y: y, width: width - left, height: Self.pillHeight)
            total = y + Self.pillHeight + Self.inset
        }
        if height.constant != total { height.constant = total }
        guard field.frame != fieldFrame else { return }
        field.frame = fieldFrame
        reseatEditor()
    }

    /// The field editor keeps the frame it started editing in; start again in
    /// the field's new frame, keeping the caret.
    private func reseatEditor() {
        guard let editor = field.currentEditor() else { return }
        let selection = editor.selectedRange
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = self.window, self.field.currentEditor() != nil else { return }
            window.makeFirstResponder(nil)
            window.makeFirstResponder(self.field)
            let length = self.field.stringValue.utf16.count
            self.field.currentEditor()?.selectedRange = NSRange(location: min(selection.location, length), length: 0)
        }
    }
}

/// Someone chosen in the To box: face, name and ×, on a raised neutral pill.
@MainActor private final class AppKitTokenPill: NSView {
    let person: Person
    private let close: AppKitKitButton
    var removable = true { didSet { close.isEnabled = removable } }

    init(person: Person, remove: @escaping () -> Void) {
        self.person = person
        close = AppKitKitButton("✕", kind: .plain, action: remove)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 14; layer?.borderWidth = 1
        applyTheme()
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: CaperThemeStore.didChangeNotification, object: nil)
        let avatar = AppKitAvatar(); avatar.update(name: person.displayName, avatarId: person.avatarId, picture: person.avatarPicture)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        let name = AppKitKit.label(person.displayName, size: 13, weight: .medium, wraps: false)
        name.translatesAutoresizingMaskIntoConstraints = false
        name.setAccessibilityElement(false)
        close.setAccessibilityLabel("Remove \(person.displayName)")
        close.setAccessibilityIdentifier("dm-remove-\(person.username)")
        close.toolTip = "Remove"
        addSubview(avatar); addSubview(name); addSubview(close)
        NSLayoutConstraint.activate([
            avatar.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4), avatar.centerYAnchor.constraint(equalTo: centerYAnchor),
            avatar.widthAnchor.constraint(equalToConstant: 20), avatar.heightAnchor.constraint(equalToConstant: 20),
            name.leadingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 6), name.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.leadingAnchor.constraint(equalTo: name.trailingAnchor, constant: 2), close.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            close.centerYAnchor.constraint(equalTo: centerYAnchor),
            close.widthAnchor.constraint(equalToConstant: 20), close.heightAnchor.constraint(equalToConstant: 20),
        ])
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityLabel(person.displayName); setAccessibilityIdentifier("dm-recipient-\(person.username)")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func applyTheme() {
        layer?.backgroundColor = AppKitKit.raised.cgColor; layer?.borderColor = AppKitKit.border.cgColor
    }

    /// Rises 4 points into place and fades in (--motion-fast), as Caper's menus.
    func arrive() {
        guard !CaperAccessibility.reduceMotion, let layer else { return }
        let fade = CABasicAnimation(keyPath: "opacity"); fade.fromValue = 0; fade.toValue = 1
        let slide = CABasicAnimation(keyPath: "transform.translation.y"); slide.fromValue = -4; slide.toValue = 0
        let group = CAAnimationGroup()
        group.animations = [fade, slide]
        group.duration = CaperMotion.fast
        group.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(group, forKey: "arrive")
    }
}

/// New message: a To field of pills. Picking a suggestion, or Return on a
/// username (someone you know, or found by exact username), adds a pill;
/// Backspace in the empty field removes the last. One person opens a DM;
/// two or more others start a group of up to ten, and an existing group with
/// exactly those people is offered before another starts.
@MainActor final class AppKitNewDirectMessageDialog: AppKitSettingsDialog {
    private let state: NativeNewMessage
    private let dismiss: () -> Void
    private let people = AppKitPeopleField(placeholder: GroupDirect.usernamePlaceholder, identifier: "dm-username",
                                           listIdentifier: "dm-username-suggestions", normalize: ProfileValidation.normalizeUsername, tokens: true)
    private let status = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let existingNote = AppKitKit.label(GroupDirect.existing, size: 12)
    private var existingBox: NSStackView!
    private var openExisting: AppKitKitButton!, startNew: AppKitKitButton!, submitButton: AppKitKitButton!
    private var started = false
    override var dismissDisabled: Bool { state.pending }
    override var initialFocus: NSView? { people.field }

    init(model: AppModel, close: @escaping () -> Void) {
        state = NativeNewMessage(model: model); dismiss = close
        super.init(title: GroupDirect.newMessageTitle, detail: GroupDirect.newMessageDetail, closeLabel: "Close", identifier: "new-message-dialog", close: close)
        people.changed = { [weak self] in self?.state.username = $0 }
        people.picked = { [weak self] in self?.state.choose($0) }
        people.deleteBackwardWhenEmpty = { [weak self] in self?.state.removeLast() }
        people.submit = { [weak self] in guard let self else { return }; self.state.commit(close: self.dismiss) }
        people.tokens?.remove = { [weak self] in self?.state.remove($0) }
        people.field.setAccessibilityLabel(GroupDirect.toLabel)
        submitButton = AppKitKitButton("Open conversation", kind: .primary) { [weak self] in self?.submit() }
        submitButton.setAccessibilityIdentifier("dm-create-submit")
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
        let actions = NSStackView(views: [spacer, submitButton]); actions.orientation = .horizontal; actions.spacing = 8
        status.setAccessibilityIdentifier("dm-create-error")
        let to = AppKitKit.stack([Self.heading(GroupDirect.toLabel), people], spacing: 6)
        AppKitKit.fillWidth(people, of: to)
        setRows([to, status, existingBox, actions])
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
        people.tokens?.show(state.chosen, removable: !state.pending)
        header.close.isEnabled = !state.pending
        submitButton.title = state.submitLabel
        submitButton.setAccessibilityLabel(state.submitLabel)
        submitButton.isEnabled = state.canSubmit
        status.stringValue = state.error ?? ""; status.isHidden = state.error == nil
        existingBox.isHidden = state.existing == nil
        if let existing = state.existing { openExisting.title = "Open \(existing.title)"; openExisting.setAccessibilityLabel(openExisting.title) }
        openExisting.isEnabled = !state.pending; startNew.isEnabled = !state.pending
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
