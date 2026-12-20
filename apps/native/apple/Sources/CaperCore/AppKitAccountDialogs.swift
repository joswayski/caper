#if os(macOS)
import AppKit

/// One radio choice in a settings dialog, such as a DM privacy option: the
/// whole row selects, with a terracotta mark on the selected choice.
@MainActor final class AppKitKitChoiceRow: NSControl {
    private let handler: () -> Void
    private let mark = NSImageView()
    private let title: String
    private let detailLabel: NSTextField?

    init(title: String, detail: String? = nil, action: @escaping () -> Void) {
        self.title = title; handler = action
        let titleLabel = AppKitKit.label(title, size: 14)
        let detailLabel = detail.map { AppKitKit.label($0, size: 12, color: AppKitKit.muted) }
        self.detailLabel = detailLabel
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        mark.translatesAutoresizingMaskIntoConstraints = false
        mark.setAccessibilityElement(false)
        var lines: [NSView] = [titleLabel]
        if let detailLabel { lines.append(detailLabel) }
        let text = AppKitKit.stack(lines, spacing: 3)
        for line in lines {
            line.setAccessibilityElement(false)
            AppKitKit.fillWidth(line, of: text)
        }
        addSubview(mark); addSubview(text)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(greaterThanOrEqualToConstant: 30),
            mark.leadingAnchor.constraint(equalTo: leadingAnchor),
            mark.centerYAnchor.constraint(equalTo: titleLabel.centerYAnchor),
            mark.widthAnchor.constraint(equalToConstant: 17), mark.heightAnchor.constraint(equalToConstant: 17),
            text.leadingAnchor.constraint(equalTo: mark.trailingAnchor, constant: 10),
            text.trailingAnchor.constraint(equalTo: trailingAnchor),
            text.topAnchor.constraint(equalTo: topAnchor, constant: 6),
            text.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.radioButton)
        setAccessibilityLabel(title)
        if let detail { setAccessibilityHelp(detail) }
        refresh()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func layout() {
        super.layout()
        if let detailLabel {
            let width = max(1, bounds.width - 27)
            if abs(detailLabel.preferredMaxLayoutWidth - width) > 0.5 {
                detailLabel.preferredMaxLayoutWidth = width
                detailLabel.invalidateIntrinsicContentSize()
            }
        }
    }

    var isSelected = false { didSet { if isSelected != oldValue { refresh() } } }
    override var isEnabled: Bool { didSet { refresh() } }
    override var acceptsFirstResponder: Bool { isEnabled }
    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() { NSBezierPath(roundedRect: bounds, xRadius: CaperTheme.Radius.control, yRadius: CaperTheme.Radius.control).fill() }

    private func refresh() {
        let symbol = NSImage(systemSymbolName: isSelected ? "largecircle.fill.circle" : "circle", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 15, weight: .regular))
        mark.image = symbol
        mark.contentTintColor = isSelected ? AppKitKit.terracottaBright : AppKitKit.muted
        alphaValue = isEnabled ? 1 : 0.6
        setAccessibilityValue(isSelected ? 1 : 0)
        window?.invalidateCursorRects(for: self)
    }

    private func fire() { if isEnabled { handler() } }
    override func mouseDown(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {
        if bounds.contains(convert(event.locationInWindow, from: nil)) { fire() }
    }
    override func keyDown(with event: NSEvent) {
        if event.charactersIgnoringModifiers == " " { fire() } else { super.keyDown(with: event) }
    }
    override func accessibilityPerformPress() -> Bool { fire(); return isEnabled }
    override func resetCursorRects() { if isEnabled { addCursorRect(bounds, cursor: .pointingHand) } }
}

/// A settings dialog: the header, then a scrolling body as tall as its
/// content up to the dialog's limit.
@MainActor class AppKitSettingsDialog: NSView, AppKitDialogContent {
    let body = AppKitKit.stack([], spacing: 14)
    let observation = AppKitObservation()
    let header: AppKitDialogHeader
    var dismissDisabled: Bool { false }
    /// Subclasses name the control that starts focused (the protocol's default is the frame).
    var initialFocus: NSView? { nil }
    private var fitsContent: NSLayoutConstraint!
    private var scrollBottom: NSLayoutConstraint!
    private var scroll: NSScrollView!

    init(title: String, detail: String, closeLabel: String, identifier: String, close: @escaping () -> Void) {
        header = AppKitDialogHeader(title: title, detail: detail, closeLabel: closeLabel, close: close)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = AppKitKit.surface.cgColor
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityIdentifier(identifier)
        // Rows keep their own heights: a dialog taller than its rows (a page
        // in the Settings window) leaves the spare height below them instead
        // of stretching one row, such as "All messages", to fill it.
        body.setHuggingPriority(.init(NSLayoutConstraint.Priority.defaultHigh.rawValue + 1), for: .vertical)
        let scroll = appKitKitScroll(body, insets: NSEdgeInsets(top: 22, left: 22, bottom: 22, right: 22))
        self.scroll = scroll
        addSubview(header); addSubview(scroll)
        scrollBottom = scroll.bottomAnchor.constraint(equalTo: bottomAnchor)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: leadingAnchor), header.trailingAnchor.constraint(equalTo: trailingAnchor),
            header.topAnchor.constraint(equalTo: topAnchor),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor), scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.topAnchor.constraint(equalTo: header.bottomAnchor), scrollBottom,
        ])
        fitsContent = scroll.heightAnchor.constraint(equalTo: scroll.documentView!.heightAnchor).withPriority(.defaultHigh)
        fitsContent.isActive = true
    }

    /// Keeps SwiftUI's ideal height whatever the body holds: a short body
    /// leaves the spare height below its rows instead of stretching the
    /// header or spacing the rows apart.
    func preferHeight(_ height: CGFloat) {
        fitsContent.priority = .init(NSLayoutConstraint.Priority.defaultLow.rawValue - 1)
        heightAnchor.constraint(equalToConstant: height).withPriority(.defaultHigh).isActive = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// A reserved action row stays reachable while the body scrolls.
    func setFooter(_ footer: NSView) {
        scrollBottom.isActive = false
        footer.translatesAutoresizingMaskIntoConstraints = false; addSubview(footer)
        NSLayoutConstraint.activate([
            scroll.bottomAnchor.constraint(equalTo: footer.topAnchor),
            footer.leadingAnchor.constraint(equalTo: leadingAnchor), footer.trailingAnchor.constraint(equalTo: trailingAnchor),
            footer.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    /// Replaces the body's rows, each filling the dialog's width.
    /// What the rows last set showed (`setRows(_:shape:)`).
    private var shape: String?

    /// Replaces the rows only when `shape` (what they show) changed: a
    /// render for a toggle or a save in flight keeps the same views, so the
    /// dialog doesn't reflow and a quick second click lands on its control.
    func setRows(_ rows: @autoclosure () -> [NSView], shape: String) {
        guard shape != self.shape else { return }
        self.shape = shape
        setRows(rows())
    }

    func setRows(_ rows: [NSView]) {
        body.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for row in rows { body.addArrangedSubview(row); AppKitKit.fillWidth(row, of: body) }
    }

    static func heading(_ text: String) -> NSTextField { AppKitKit.label(text, size: 13, weight: .bold, selectable: true) }
    static func note(_ text: String, error: Bool = false, identifier: String? = nil) -> NSTextField {
        let label = AppKitKit.label(text, size: 12, color: error ? AppKitKit.error : AppKitKit.muted, selectable: true)
        if let identifier { label.setAccessibilityIdentifier(identifier) }
        return label
    }
    /// A group of controls VoiceOver reads under one name, e.g. the DM choices.
    static func group(_ views: [NSView], label: String, spacing: CGFloat = 0) -> NSStackView {
        let stack = AppKitKit.stack(views, spacing: spacing)
        for view in views { AppKitKit.fillWidth(view, of: stack) }
        stack.setAccessibilityElement(true); stack.setAccessibilityRole(.group); stack.setAccessibilityLabel(label)
        return stack
    }
}

/// Who can start a DM, blocked accounts and account deletion.
@MainActor final class AppKitPrivacyDialog: AppKitSettingsDialog {
    private let model: AppModel
    private var unblocking: Set<String> = []
    private var unblockError: String?
    private lazy var choices: [DirectMessagePrivacy: AppKitKitChoiceRow] = Dictionary(uniqueKeysWithValues: DirectMessagePrivacy.allCases.map { option in
        let row = AppKitKitChoiceRow(title: option.title, detail: option.detail) { [weak self] in
            guard let self else { return }
            Task { await self.model.setDirectMessagePrivacy(option) }
        }
        row.setAccessibilityIdentifier("dm-privacy-\(option.rawValue)")
        return (option, row)
    })
    private lazy var deleteLink: AppKitKitLink = {
        let link = AppKitKitLink("Delete account", url: PrivacySettings.deleteAccountURL, color: AppKitKit.error, help: nil)
        link.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        link.setAccessibilityIdentifier("delete-account-link")
        return link
    }()

    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model
        super.init(title: "Privacy", detail: "Control who can message you and manage blocked accounts.", closeLabel: "Close privacy settings",
                   identifier: "privacy-settings", close: close)
        observation.start(reading: { [model] in
            (model.directMessagePrivacy, model.privacyError, model.blockedAccounts, model.blocksLoaded, model.blocksError)
        }) { [weak self] _ in self?.render() }
        Task { [model] in
            await model.loadPrivacy()
            await model.refreshBlocks()
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func render() {
        for option in DirectMessagePrivacy.allCases {
            choices[option]?.isSelected = model.directMessagePrivacy == option
            choices[option]?.isEnabled = model.directMessagePrivacy != nil
        }
        let shape = [String(model.directMessagePrivacy == nil), model.privacyError ?? "", String(model.blocksLoaded),
                     model.blocksError ?? "", unblockError ?? "", unblocking.sorted().joined(separator: ","),
                     model.blockedAccounts.map { "\($0.id) \($0.displayName) \(String(describing: $0.avatarId))" }.joined(separator: ",")]
        setRows(rows(), shape: shape.joined(separator: "|"))
    }

    private func rows() -> [NSView] {
        var rows: [NSView] = [Self.heading("Who can message you")]
        rows.append(Self.group(DirectMessagePrivacy.allCases.compactMap { choices[$0] }, label: "Who can message you"))
        if model.directMessagePrivacy == nil && model.privacyError == nil { rows.append(Self.note("Loading…")) }
        if let error = model.privacyError { rows.append(Self.note(error, error: true, identifier: "dm-privacy-error")) }
        rows += [AppKitKit.divider(), Self.heading("Blocked accounts")]
        if model.blockedAccounts.isEmpty {
            rows.append(Self.note(model.blocksLoaded ? "You haven’t blocked anyone." : model.blocksError ?? "Loading…",
                                  identifier: "blocked-accounts-empty"))
        }
        rows += model.blockedAccounts.map(row)
        if let unblockError { rows.append(Self.note(unblockError, error: true)) }
        rows += [AppKitKit.divider(), deleteLink]
        return rows
    }

    private func row(_ account: BlockedAccount) -> NSView {
        let avatar = AppKitAvatar()
        avatar.update(name: account.displayName, avatarId: account.avatarId, picture: account.avatarPicture)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        avatar.widthAnchor.constraint(equalToConstant: 30).isActive = true
        avatar.heightAnchor.constraint(equalToConstant: 30).isActive = true
        var names: [NSView] = [AppKitKit.label(account.displayName, size: 13, weight: .medium, wraps: false)]
        if !account.username.isEmpty { names.append(AppKitKit.label("@\(account.username)", size: 11, color: AppKitKit.muted, wraps: false)) }
        let pending = unblocking.contains(account.id)
        let unblock = AppKitKitButton(pending ? "Unblocking…" : "Unblock") { [weak self] in self?.unblock(account.id) }
        unblock.isEnabled = !pending
        unblock.setAccessibilityLabel("Unblock \(account.displayName)")
        unblock.setAccessibilityIdentifier("unblock-\(account.id)")
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let row = NSStackView(views: [avatar, AppKitKit.stack(names, spacing: 1), spacer, unblock])
        row.orientation = .horizontal; row.spacing = 10
        row.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        row.setAccessibilityElement(true); row.setAccessibilityRole(.group)
        row.setAccessibilityIdentifier("blocked-account-\(account.id)")
        return row
    }

    private func unblock(_ id: String) {
        unblocking.insert(id); unblockError = nil; render()
        Task { [weak self, model] in
            var failure: String?
            do { try await model.unblock(accountID: id) } catch { failure = FriendlyError.message(for: error) }
            guard let self else { return }
            self.unblockError = failure
            self.unblocking.remove(id); self.render()
        }
    }
}

/// What notifies you, and on an iPhone with push available, that phone's
/// delivery and its on/off switch.
@MainActor final class AppKitNotificationsDialog: AppKitSettingsDialog {
    private let model: AppModel
    private lazy var levels: [NotificationLevel: AppKitKitChoiceRow] = Dictionary(uniqueKeysWithValues: NotificationLevel.allCases.map { level in
        let row = AppKitKitChoiceRow(title: level.accountTitle) { [weak self] in
            guard let self else { return }
            Task { await self.model.setAccountNotificationLevel(level) }
        }
        row.setAccessibilityIdentifier("notify-level-\(level.rawValue)")
        return (level, row)
    })
    private lazy var voiceStarted = AppKitKitSwitchRow(title: "When a voice call starts in a space", detail: nil,
                                                       identifier: "notify-voice-started") { [weak self] enabled in
        guard let self else { return }
        Task { await self.model.setVoiceStartedNotifications(enabled) }
    }

    private lazy var dndToggle = AppKitKitSwitchRow(title: DoNotDisturbLabels.title, detail: nil,
                                                    identifier: "do-not-disturb-toggle") { [weak self] enabled in
        guard let self else { return }
        Task { await self.model.setDoNotDisturb(enabled ? .forever : nil) }
    }
    private lazy var pausePresets: [AppKitKitButton] = DoNotDisturbPreset.allCases
        .filter { $0 != .forever }
        .map { preset in
            let button = AppKitKitButton(preset.title) { [weak self] in
                guard let self else { return }
                Task { await self.model.setDoNotDisturb(preset.until(from: Date())) }
            }
            button.setAccessibilityIdentifier("do-not-disturb-\(preset.key)")
            return button
        }

    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model
        super.init(title: NotificationLabels.notifications, detail: "Choose when and how Caper notifies you.",
                   closeLabel: "Close notification settings", identifier: "notification-settings", close: close)
        observation.start(reading: { [model] in
            (model.notificationSettings, model.accountNotificationsSaving, model.notificationError, model.notificationsLoadError,
             model.doNotDisturb)
        }) { [weak self] _ in self?.render() }
        Task { [model] in await model.loadNotificationSettings() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func render() {
        // Not disabled while saving: a change then waits its turn (`AppModel`),
        // and dimming the group on every click flashes it.
        let settings = model.notificationSettings
        for level in NotificationLevel.allCases {
            levels[level]?.isSelected = settings?.level == level
            levels[level]?.isEnabled = settings != nil
        }
        voiceStarted.isOn = settings?.voiceStarted ?? true
        voiceStarted.isEnabled = settings != nil
        // Do Not Disturb first: toggle switch, status, and timed presets only while off.
        let pause = model.doNotDisturb
        dndToggle.isOn = pause != nil
        dndToggle.isEnabled = settings != nil
        for button in pausePresets { button.isEnabled = settings != nil }
        let pauseFailed = model.notificationError == DoNotDisturbLabels.saveFailed
        // Push delivery is per phone; the Mac has no phone section.
        let error = (pauseFailed ? nil : model.notificationError) ?? model.notificationsLoadError
        let shape = [DoNotDisturbLabels.status(pause), String(pause == nil), String(pauseFailed), error ?? "",
                     String(settings == nil)].joined(separator: "|")
        setRows({
            func line(_ buttons: [NSView]) -> NSStackView {
                let row = NSStackView(views: buttons); row.orientation = .horizontal; row.spacing = 8; return row
            }
            var pauseRows: [NSView] = [dndToggle,
                                       Self.note(DoNotDisturbLabels.status(pause), identifier: "do-not-disturb-status")]
            if pause == nil {
                pauseRows.append(line(pausePresets.prefix(3).map { $0 as NSView }))
                pauseRows.append(line(pausePresets.dropFirst(3).map { $0 as NSView }))
            }
            if pauseFailed { pauseRows.append(Self.note(DoNotDisturbLabels.saveFailed, error: true, identifier: "do-not-disturb-error")) }
            // Do Not Disturb overrides these while on; they still save for when it ends.
            let paused: [NSView] = pause == nil ? [] : [Self.note(DoNotDisturbLabels.pausedNote)]
            var rows: [NSView] = [AppKitKit.stack(pauseRows, spacing: 8), AppKitKit.divider(),
                                  Self.group([Self.heading(NotificationLabels.notifyMeAbout)] + paused
                                                + NotificationLevel.allCases.compactMap { levels[$0] },
                                             label: NotificationLabels.notifyMeAbout),
                                  voiceStarted]
            if pause != nil { rows.append(Self.note(DoNotDisturbLabels.pausedNote)) }
            if let error {
                rows.append(Self.note(error, error: true, identifier: "notification-settings-error"))
            } else if settings == nil { rows.append(Self.note("Loading…")) }
            return rows
        }(), shape: shape)
    }
}
/// Embedded Notifications pane for Settings → Notifications: Do Not Disturb card
/// (switch + timed presets while off), Notify me about radios, and voice-call toggle.
@MainActor final class AppKitNotificationsPane: NSView {
    private let model: AppModel
    private let observation = AppKitObservation()
    private let body = AppKitKit.stack([], spacing: 14)
    private var shape: String?

    private lazy var levels: [NotificationLevel: AppKitKitChoiceRow] = Dictionary(uniqueKeysWithValues: NotificationLevel.allCases.map { level in
        let row = AppKitKitChoiceRow(title: level.accountTitle) { [weak self] in
            guard let self else { return }
            Task { await self.model.setAccountNotificationLevel(level) }
        }
        row.setAccessibilityIdentifier("notify-level-\(level.rawValue)")
        return (level, row)
    })
    private lazy var voiceStarted = AppKitKitSwitchRow(
        title: "When a voice call starts in a space",
        detail: "Get notified when someone starts a voice call in one of your spaces.",
        identifier: "notify-voice-started"
    ) { [weak self] enabled in
        guard let self else { return }
        Task { await self.model.setVoiceStartedNotifications(enabled) }
    }
    private lazy var dndToggle = AppKitKitSwitchRow(
        title: DoNotDisturbLabels.title,
        detail: "Pause notifications across all your devices. Unread counts still update.",
        identifier: "do-not-disturb-toggle"
    ) { [weak self] enabled in
        guard let self else { return }
        Task { await self.model.setDoNotDisturb(enabled ? .forever : nil) }
    }
    private lazy var pausePresets: [AppKitKitButton] = DoNotDisturbPreset.allCases
        .filter { $0 != .forever }
        .map { preset in
            let button = AppKitKitButton(preset.title) { [weak self] in
                guard let self else { return }
                Task { await self.model.setDoNotDisturb(preset.until(from: Date())) }
            }
            button.setAccessibilityIdentifier("do-not-disturb-\(preset.key)")
            return button
        }

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityIdentifier("notification-settings")
        addSubview(body)
        NSLayoutConstraint.activate([
            body.leadingAnchor.constraint(equalTo: leadingAnchor),
            body.trailingAnchor.constraint(equalTo: trailingAnchor),
            body.topAnchor.constraint(equalTo: topAnchor),
            body.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        observation.start(reading: { [model] in
            (model.notificationSettings, model.accountNotificationsSaving, model.notificationError, model.notificationsLoadError,
             model.doNotDisturb)
        }) { [weak self] _ in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { observation.stop() }

    private func render() {
        let settings = model.notificationSettings
        for level in NotificationLevel.allCases {
            levels[level]?.isSelected = settings?.level == level
            levels[level]?.isEnabled = settings != nil
        }
        voiceStarted.isOn = settings?.voiceStarted ?? true
        voiceStarted.isEnabled = settings != nil
        let pause = model.doNotDisturb
        dndToggle.isOn = pause != nil
        dndToggle.isEnabled = settings != nil
        for button in pausePresets { button.isEnabled = settings != nil }
        let pauseFailed = model.notificationError == DoNotDisturbLabels.saveFailed
        let error = (pauseFailed ? nil : model.notificationError) ?? model.notificationsLoadError
        let nextShape = [DoNotDisturbLabels.status(pause), String(pause == nil), String(pauseFailed), error ?? "",
                         String(settings == nil)].joined(separator: "|")
        guard nextShape != shape else { return }
        shape = nextShape

        var dndRows: [NSView] = [dndToggle]
        if pause != nil {
            let status = AppKitSettingsDialog.note("On · \(DoNotDisturbLabels.status(pause))", identifier: "do-not-disturb-status")
            let info = AppKitSettingsDialog.note("Notifications are paused across your devices.")
            dndRows += [status, info]
        } else {
            let presetRow = NSStackView(views: pausePresets)
            presetRow.orientation = .horizontal
            presetRow.spacing = 6
            presetRow.alignment = .centerY
            dndRows.append(presetRow)
        }
        if pauseFailed {
            dndRows.append(AppKitSettingsDialog.note(DoNotDisturbLabels.saveFailed, error: true, identifier: "do-not-disturb-error"))
        }
        let dndInner = AppKitKit.stack(dndRows, spacing: 10)
        for child in dndInner.arrangedSubviews where !(child is NSStackView) {
            AppKitKit.fillWidth(child, of: dndInner)
        }
        let dndCard = AppKitSettingsCard(content: dndInner)

        let pausedNotes: [NSView] = pause == nil ? [] : [AppKitSettingsDialog.note(DoNotDisturbLabels.pausedNote)]
        let notifyHeading = AppKitSettingsDialog.heading(NotificationLabels.notifyMeAbout)
        let notifyGroup = AppKitSettingsDialog.group(
            [notifyHeading] + pausedNotes + NotificationLevel.allCases.compactMap { levels[$0] },
            label: NotificationLabels.notifyMeAbout,
            spacing: 2
        )
        notifyGroup.setCustomSpacing(6, after: pausedNotes.last ?? notifyHeading)
        var rows: [NSView] = [
            AppKitKit.label(NotificationLabels.notifications, size: 12, weight: .bold, color: AppKitKit.muted, selectable: true),
            dndCard,
            notifyGroup,
            voiceStarted,
        ]
        if pause != nil { rows.append(AppKitSettingsDialog.note(DoNotDisturbLabels.pausedNote)) }
        if let error {
            rows.append(AppKitSettingsDialog.note(error, error: true, identifier: "notification-settings-error"))
        } else if settings == nil {
            rows.append(AppKitSettingsDialog.note("Loading…"))
        }
        body.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for row in rows {
            body.addArrangedSubview(row)
            AppKitKit.fillWidth(row, of: body)
        }
    }
}

/// Embedded Privacy pane for Settings → Privacy: Who can message you, Blocked accounts, Delete account.
@MainActor final class AppKitPrivacyPane: NSView {
    private let model: AppModel
    private let observation = AppKitObservation()
    private let body = AppKitKit.stack([], spacing: 14)
    private var shape: String?
    private var unblocking: Set<String> = []
    private var unblockError: String?

    private lazy var choices: [DirectMessagePrivacy: AppKitKitChoiceRow] = Dictionary(uniqueKeysWithValues: DirectMessagePrivacy.allCases.map { option in
        let row = AppKitKitChoiceRow(title: option.title, detail: option.detail) { [weak self] in
            guard let self else { return }
            Task { await self.model.setDirectMessagePrivacy(option) }
        }
        row.setAccessibilityIdentifier("dm-privacy-\(option.rawValue)")
        return (option, row)
    })
    private lazy var deleteLink: AppKitKitLink = {
        let link = AppKitKitLink("Delete account", url: PrivacySettings.deleteAccountURL, color: AppKitKit.error, help: nil)
        link.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        link.setAccessibilityIdentifier("delete-account-link")
        return link
    }()

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityIdentifier("privacy-settings")
        addSubview(body)
        NSLayoutConstraint.activate([
            body.leadingAnchor.constraint(equalTo: leadingAnchor),
            body.trailingAnchor.constraint(equalTo: trailingAnchor),
            body.topAnchor.constraint(equalTo: topAnchor),
            body.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        observation.start(reading: { [model] in
            (model.directMessagePrivacy, model.privacyError, model.blockedAccounts, model.blocksLoaded, model.blocksError)
        }) { [weak self] _ in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { observation.stop() }

    private func render() {
        for option in DirectMessagePrivacy.allCases {
            choices[option]?.isSelected = model.directMessagePrivacy == option
            choices[option]?.isEnabled = model.directMessagePrivacy != nil
        }
        let nextShape = [
            String(model.directMessagePrivacy == nil), model.privacyError ?? "", String(model.blocksLoaded),
            model.blocksError ?? "", unblockError ?? "", unblocking.sorted().joined(separator: ","),
            model.blockedAccounts.map { "\($0.id) \($0.displayName) \(String(describing: $0.avatarId))" }.joined(separator: ","),
        ].joined(separator: "|")
        guard nextShape != shape else { return }
        shape = nextShape

        let dmHeading = AppKitSettingsDialog.heading("Who can message you")
        let dmGroup = AppKitSettingsDialog.group(
            [dmHeading] + DirectMessagePrivacy.allCases.compactMap { choices[$0] },
            label: "Who can message you",
            spacing: 2
        )
        dmGroup.setCustomSpacing(6, after: dmHeading)
        var rows: [NSView] = [
            AppKitKit.label("Privacy & blocked accounts", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true),
            dmGroup,
        ]
        if model.directMessagePrivacy == nil && model.privacyError == nil { rows.append(AppKitSettingsDialog.note("Loading…")) }
        if let error = model.privacyError { rows.append(AppKitSettingsDialog.note(error, error: true, identifier: "dm-privacy-error")) }
        rows += [AppKitKit.divider(), AppKitSettingsDialog.heading("Blocked accounts")]
        if model.blockedAccounts.isEmpty {
            rows.append(AppKitSettingsDialog.note(model.blocksLoaded ? "You haven’t blocked anyone." : model.blocksError ?? "Loading…",
                                                  identifier: "blocked-accounts-empty"))
        }
        rows += model.blockedAccounts.map(row)
        if let unblockError { rows.append(AppKitSettingsDialog.note(unblockError, error: true)) }
        rows += [AppKitKit.divider(), deleteLink]
        body.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for r in rows {
            body.addArrangedSubview(r)
            AppKitKit.fillWidth(r, of: body)
        }
    }

    private func row(_ account: BlockedAccount) -> NSView {
        let avatar = AppKitAvatar()
        avatar.update(name: account.displayName, avatarId: account.avatarId, picture: account.avatarPicture)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        avatar.widthAnchor.constraint(equalToConstant: 30).isActive = true
        avatar.heightAnchor.constraint(equalToConstant: 30).isActive = true
        var names: [NSView] = [AppKitKit.label(account.displayName, size: 13, weight: .medium, wraps: false)]
        if !account.username.isEmpty { names.append(AppKitKit.label("@\(account.username)", size: 11, color: AppKitKit.muted, wraps: false)) }
        let pending = unblocking.contains(account.id)
        let unblock = AppKitKitButton(pending ? "Unblocking…" : "Unblock") { [weak self] in self?.unblock(account.id) }
        unblock.isEnabled = !pending
        unblock.setAccessibilityLabel("Unblock \(account.displayName)")
        unblock.setAccessibilityIdentifier("unblock-\(account.id)")
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let row = NSStackView(views: [avatar, AppKitKit.stack(names, spacing: 1), spacer, unblock])
        row.orientation = .horizontal; row.spacing = 10
        row.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        row.setAccessibilityElement(true); row.setAccessibilityRole(.group)
        row.setAccessibilityIdentifier("blocked-account-\(account.id)")
        return row
    }

    private func unblock(_ id: String) {
        unblocking.insert(id); unblockError = nil; render()
        Task { [weak self, model] in
            var failure: String?
            do { try await model.unblock(accountID: id) } catch { failure = FriendlyError.message(for: error) }
            guard let self else { return }
            self.unblockError = failure
            self.unblocking.remove(id); self.render()
        }
    }
}
#endif
