#if os(iOS)
import UIKit

/// Settings choices retain their native controls while server state updates,
/// so VoiceOver and keyboard focus stay on the option the person changed.
@MainActor final class UIKitSettingsChoice: UIButton {
    init(title: String, detail: String? = nil, action: @escaping () -> Void) {
        super.init(frame: .zero)
        var config = UIButton.Configuration.plain(); config.title = title; config.subtitle = detail
        config.titleAlignment = .leading; config.imagePlacement = .leading; config.imagePadding = 10
        config.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { value in
            var value = value; value.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 14) ?? .systemFont(ofSize: 14)); return value
        }
        config.subtitleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { value in
            var value = value; value.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 12) ?? .systemFont(ofSize: 12)); return value
        }
        // Radio and text sit together at the leading edge; the radio alone marks the choice.
        config.background.backgroundColor = .clear
        configuration = config; contentHorizontalAlignment = .leading
        titleLabel?.numberOfLines = 0
        heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        addAction(UIAction { _ in action() }, for: .primaryActionTriggered)
        configurationUpdateHandler = { button in
            var config = button.configuration
            config?.image = UIImage(systemName: button.isSelected ? "largecircle.fill.circle" : "circle", withConfiguration: UIImage.SymbolConfiguration(pointSize: 15))
            config?.baseForegroundColor = UIColor(button.isSelected ? CaperTheme.terracottaBright : CaperTheme.text)
            button.configuration = config
        }
        accessibilityLabel = title; accessibilityHint = detail
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}

/// A theme to choose, as web's and the Mac's Appearance cards: a miniature
/// Caper (sidebar, conversation lines and a send pill) in the preset's own
/// colors over its name and Dark or Light. The selected card wears the green
/// ring.
@MainActor final class UIKitThemeCard: UIControl {
    private let preset: CaperThemeDocument

    init(preset: CaperThemeDocument, action: @escaping () -> Void) {
        self.preset = preset
        super.init(frame: .zero)
        isOpaque = false; contentMode = .redraw
        heightAnchor.constraint(equalToConstant: 102).isActive = true
        isAccessibilityElement = true
        accessibilityLabel = "\(preset.name) (\(preset.isLight ? "Light" : "Dark"))"
        accessibilityTraits = .button
        accessibilityIdentifier = "appearance-\(preset.id)"
        addAction(UIAction { _ in action() }, for: .touchUpInside)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var isSelected: Bool {
        didSet {
            accessibilityTraits = isSelected ? [.button, .selected] : .button
            setNeedsDisplay()
        }
    }
    override var isHighlighted: Bool {
        didSet {
            setNeedsDisplay()
            let pressed = isHighlighted && !CaperAccessibility.reduceMotion
            UIView.animate(withDuration: 0.12) { self.transform = pressed ? CGAffineTransform(scaleX: 0.985, y: 0.985) : .identity }
        }
    }

    private static func color(_ hex: String) -> UIColor {
        guard hex.hasPrefix("#"), hex.count == 7, let value = UInt32(hex.dropFirst(), radix: 16) else { return .gray }
        return UIColor(red: CGFloat((value >> 16) & 0xFF) / 255, green: CGFloat((value >> 8) & 0xFF) / 255,
                       blue: CGFloat(value & 0xFF) / 255, alpha: 1)
    }

    override func draw(_ rect: CGRect) {
        let card = bounds.insetBy(dx: 2, dy: 2)
        let outline = UIBezierPath(roundedRect: card, cornerRadius: CaperTheme.Radius.card)
        UIColor(isHighlighted ? CaperTheme.composer : CaperTheme.raised).setFill(); outline.fill()
        if isSelected {
            let halo = UIBezierPath(roundedRect: bounds.insetBy(dx: 0.75, dy: 0.75), cornerRadius: CaperTheme.Radius.card + 1)
            UIColor(CaperTheme.terracottaBright).withAlphaComponent(0.26).setStroke(); halo.lineWidth = 3; halo.stroke()
        }
        UIColor(isSelected ? CaperTheme.terracottaBright : CaperTheme.border).setStroke()
        outline.lineWidth = isSelected ? 1.5 : 1; outline.stroke()

        // The miniature, in the preset's colors whichever theme is active.
        let swatch = CGRect(x: card.minX + 10, y: card.minY + 10, width: card.width - 20, height: 54)
        let frame = UIBezierPath(roundedRect: swatch, cornerRadius: CaperTheme.Radius.item)
        Self.color(preset.surfaces.frame).setFill(); frame.fill()
        UIColor(white: 0.5, alpha: 0.24).setStroke(); frame.lineWidth = 1; frame.stroke()
        let inner = swatch.insetBy(dx: 6, dy: 6)
        let sidebarWidth = floor(inner.width * 0.28)
        let sidebar = CGRect(x: inner.minX, y: inner.minY, width: sidebarWidth, height: inner.height)
        let conversation = CGRect(x: sidebar.maxX + 5, y: inner.minY, width: inner.width - sidebarWidth - 5, height: inner.height)
        Self.color(preset.surfaces.sidebar).setFill(); UIBezierPath(roundedRect: sidebar, cornerRadius: CaperTheme.Radius.small).fill()
        Self.color(preset.surfaces.conversation).setFill(); UIBezierPath(roundedRect: conversation, cornerRadius: CaperTheme.Radius.small).fill()
        func bar(_ rect: CGRect, _ hex: String, _ alpha: CGFloat = 0.72) {
            Self.color(hex).withAlphaComponent(alpha).setFill()
            UIBezierPath(roundedRect: rect, cornerRadius: rect.height / 2).fill()
        }
        let side = max(6, sidebar.width - 10)
        bar(CGRect(x: sidebar.minX + 5, y: sidebar.minY + 6, width: side * 0.78, height: 4.5), preset.brand.caper, 0.9)
        bar(CGRect(x: sidebar.minX + 5, y: sidebar.minY + 15, width: side * 0.56, height: 4.5), preset.text.muted)
        bar(CGRect(x: sidebar.minX + 5, y: sidebar.minY + 24, width: side * 0.66, height: 4.5), preset.text.muted)
        let lines = max(12, conversation.width - 12)
        bar(CGRect(x: conversation.minX + 6, y: conversation.minY + 6, width: lines * 0.68, height: 4.5), preset.text.primary, 0.78)
        bar(CGRect(x: conversation.minX + 6, y: conversation.minY + 14.5, width: lines * 0.48, height: 4.5), preset.text.muted, 0.68)
        bar(CGRect(x: conversation.maxX - 32, y: conversation.maxY - 14.5, width: 26, height: 8.5), preset.action.primary, 1)

        // Name on the leading edge, Dark or Light on the trailing one.
        let font = { (name: String, size: CGFloat) -> UIFont in UIFont(name: name, size: size) ?? .systemFont(ofSize: size) }
        let title = NSAttributedString(string: preset.name, attributes: [.font: font("Figtree-Bold", 14), .foregroundColor: UIColor(CaperTheme.text)])
        let tag = NSAttributedString(string: preset.isLight ? "Light" : "Dark",
                                     attributes: [.font: font("Figtree-Medium", 12), .foregroundColor: UIColor(CaperTheme.muted)])
        let metaY = swatch.maxY + 9
        title.draw(at: CGPoint(x: card.minX + 12, y: metaY))
        tag.draw(at: CGPoint(x: card.maxX - 12 - tag.size().width, y: metaY + 1.5))
    }
}

@MainActor final class UIKitPrivacyDialog: UIKitMessageDialog {
    private let model: AppModel
    private let accounts = UIStackView()
    private let error = UIKitMessageDialog.label("", error: true)
    private let unblockError = UIKitMessageDialog.label("", error: true)
    private let loading = UIKitMessageDialog.label("Loading…")
    private var choices: [DirectMessagePrivacy: UIKitSettingsChoice] = [:]
    private var unblocking: Set<String> = []
    private var shownAccounts: [BlockedAccount] = []
    private var shownPending: Set<String> = []
    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model; super.init(title: "Privacy", closeLabel: "Close privacy settings", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); view.accessibilityIdentifier = "privacy-settings"
        body.addArrangedSubview(Self.label("Control who can message you and manage blocked accounts."))
        body.addArrangedSubview(Self.label("Who can message you", size: 13, bold: true))
        for option in DirectMessagePrivacy.allCases {
            let choice = UIKitSettingsChoice(title: option.title, detail: option.detail) { [model] in Task { await model.setDirectMessagePrivacy(option) } }
            choice.accessibilityIdentifier = "dm-privacy-\(option.rawValue)"; choices[option] = choice; body.addArrangedSubview(choice)
        }
        error.accessibilityIdentifier = "dm-privacy-error"
        [loading, error, Self.label("Blocked accounts", size: 13, bold: true)].forEach(body.addArrangedSubview)
        accounts.axis = .vertical; accounts.spacing = 8; body.addArrangedSubview(accounts); body.addArrangedSubview(unblockError)
        let delete = Self.button("Delete account") { UIApplication.shared.open(PrivacySettings.deleteAccountURL) }
        delete.accessibilityIdentifier = "delete-account-link"; body.addArrangedSubview(delete)
        observe(); Task { [model] in await model.loadPrivacy(); await model.refreshBlocks() }
    }
    override func render() {
        for option in DirectMessagePrivacy.allCases { choices[option]?.isSelected = model.directMessagePrivacy == option; choices[option]?.isEnabled = model.directMessagePrivacy != nil }
        loading.isHidden = model.directMessagePrivacy != nil || model.privacyError != nil
        error.text = model.privacyError; error.isHidden = model.privacyError == nil; unblockError.isHidden = unblockError.text?.isEmpty != false
        if model.blockedAccounts.isEmpty {
            accounts.arrangedSubviews.forEach { accounts.removeArrangedSubview($0); $0.removeFromSuperview() }
            let empty = Self.label(model.blocksLoaded ? "You haven’t blocked anyone." : model.blocksError ?? "Loading…")
            empty.accessibilityIdentifier = "blocked-accounts-empty"; accounts.addArrangedSubview(empty)
            shownAccounts = []; shownPending = unblocking
        } else if shownAccounts != model.blockedAccounts || shownPending != unblocking {
            shownAccounts = model.blockedAccounts; shownPending = unblocking
            accounts.arrangedSubviews.forEach { accounts.removeArrangedSubview($0); $0.removeFromSuperview() }
            for account in model.blockedAccounts {
                let avatar = UIKitAvatar(side: 30); avatar.show(name: account.displayName, avatarID: account.avatarId, picture: account.avatarPicture)
                let names = UIStackView(arrangedSubviews: [Self.label(account.displayName, size: 13, bold: true), Self.label("@\(account.username)", size: 11)])
                names.axis = .vertical; names.spacing = 1
                let unblock = Self.button(unblocking.contains(account.id) ? "Unblocking…" : "Unblock") { [weak self] in self?.unblock(account.id) }
                unblock.isEnabled = !unblocking.contains(account.id); unblock.accessibilityLabel = "Unblock \(account.displayName)"
                unblock.accessibilityIdentifier = "unblock-\(account.id)"; unblock.setContentHuggingPriority(.required, for: .horizontal)
                let row = UIStackView(arrangedSubviews: [avatar, names, unblock]); row.spacing = 10; row.alignment = .center
                row.accessibilityIdentifier = "blocked-account-\(account.id)"; accounts.addArrangedSubview(row)
            }
        }
    }
    private func unblock(_ id: String) {
        guard !unblocking.contains(id) else { return }; unblocking.insert(id); unblockError.text = nil; render()
        Task { [weak self, model] in
            do { try await model.unblock(accountID: id) } catch { self?.unblockError.text = FriendlyError.message(for: error) }
            self?.unblocking.remove(id); self?.render()
        }
    }
}

@MainActor final class UIKitNotificationsDialog: UIKitMessageDialog {
    private let model: AppModel
    private var levels: [NotificationLevel: UIKitSettingsChoice] = [:]
    private var policies: [MobilePushPolicy: UIKitSettingsChoice] = [:]
    private let voice = UISwitch(), push = UISwitch(), pauseSwitch = UISwitch()
    private let phone = UIStackView()
    private let status = UIKitMessageDialog.label("")
    private let pauseStatus = UIKitMessageDialog.label("")
    private let pauseError = UIKitMessageDialog.label("", error: true)
    private var presets: [UIButton] = []
    /// `DoNotDisturbLabels.pausedNote` under "Notify me about" and the voice-start switch.
    private let pausedNotes = [UIKitMessageDialog.label(DoNotDisturbLabels.pausedNote), UIKitMessageDialog.label(DoNotDisturbLabels.pausedNote)]
    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model; super.init(title: NotificationLabels.notifications, closeLabel: "Close notification settings", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); view.accessibilityIdentifier = "notification-settings"
        body.addArrangedSubview(Self.label("Choose when and how Caper notifies you."))
        // Do Not Disturb: toggle switch (on until turned off, or off), status, and timed presets only while off.
        body.addArrangedSubview(toggle(pauseSwitch, label: DoNotDisturbLabels.title, id: "do-not-disturb-toggle") { [model] on in
            await model.setDoNotDisturb(on ? .forever : nil)
        })
        pauseStatus.accessibilityIdentifier = "do-not-disturb-status"; body.addArrangedSubview(pauseStatus)
        let pause = UIStackView(); pause.axis = .vertical; pause.spacing = 8
        for preset in DoNotDisturbPreset.allCases where preset != .forever {
            let button = Self.button(preset.title) { [model] in Task { await model.setDoNotDisturb(preset.until(from: Date())) } }
            button.accessibilityIdentifier = "do-not-disturb-\(preset.key)"; presets.append(button); pause.addArrangedSubview(button)
        }
        pauseError.accessibilityIdentifier = "do-not-disturb-error"
        [pause, pauseError].forEach(body.addArrangedSubview)
        body.addArrangedSubview(Self.label(NotificationLabels.notifyMeAbout, size: 13, bold: true))
        body.addArrangedSubview(pausedNotes[0])
        for level in NotificationLevel.allCases {
            let choice = UIKitSettingsChoice(title: level.accountTitle) { [model] in Task { await model.setAccountNotificationLevel(level) } }
            choice.accessibilityIdentifier = "notify-level-\(level.rawValue)"; levels[level] = choice; body.addArrangedSubview(choice)
        }
        body.addArrangedSubview(toggle(voice, label: "When a voice call starts in a space", id: "notify-voice-started") { [model] in await model.setVoiceStartedNotifications($0) })
        body.addArrangedSubview(pausedNotes[1])
        phone.axis = .vertical; phone.spacing = 6; phone.addArrangedSubview(Self.label(NotificationLabels.sendToThisPhone, size: 13, bold: true))
        for policy in MobilePushPolicy.allCases {
            let choice = UIKitSettingsChoice(title: policy.title) { [model] in Task { await model.setMobilePushPolicy(policy) } }
            choice.accessibilityIdentifier = "notify-mobile-\(policy.rawValue)"; policies[policy] = choice; phone.addArrangedSubview(choice)
        }
        phone.addArrangedSubview(toggle(push, label: "Notifications on this phone", id: "push-opt-in") { [model] in await model.changePushEnabled($0) })
        body.addArrangedSubview(phone); body.addArrangedSubview(status); observe()
        Task { [model] in await model.loadNotificationSettings() }
    }
    override func render() {
        // Not disabled while saving: a change then waits its turn (`AppModel`),
        // and dimming the group on every tap flashes it.
        let settings = model.notificationSettings
        for level in NotificationLevel.allCases { levels[level]?.isSelected = settings?.level == level; levels[level]?.isEnabled = settings != nil }
        for policy in MobilePushPolicy.allCases { policies[policy]?.isSelected = settings?.mobile == policy; policies[policy]?.isEnabled = settings != nil }
        voice.isOn = settings?.voiceStarted ?? true; voice.isEnabled = settings != nil
        phone.isHidden = !model.pushAvailable; push.isOn = model.pushEnabled
        let pause = model.doNotDisturb, pausing = settings == nil
        pauseSwitch.isOn = pause != nil; pauseSwitch.isEnabled = !pausing
        pauseStatus.text = DoNotDisturbLabels.status(pause)
        presets.forEach { $0.isEnabled = !pausing; $0.isHidden = pause != nil }
        pausedNotes.forEach { $0.isHidden = pause == nil }
        // A failed Do Not Disturb change shows under its group.
        let pauseFailed = model.notificationError == DoNotDisturbLabels.saveFailed
        pauseError.text = pauseFailed ? model.notificationError : nil; pauseError.isHidden = !pauseFailed
        let error = (pauseFailed ? nil : model.notificationError) ?? model.notificationsLoadError
        status.text = error ?? (settings == nil ? "Loading…" : nil); status.isHidden = status.text == nil
        status.textColor = UIColor(error == nil ? CaperTheme.muted : CaperTheme.error)
        status.accessibilityIdentifier = error == nil ? nil : "notification-settings-error"
    }
    private func toggle(_ control: UISwitch, label: String, id: String, change: @escaping (Bool) async -> Void) -> UIView {
        control.accessibilityLabel = label; control.accessibilityIdentifier = id; control.onTintColor = UIColor(CaperTheme.terracottaBright)
        control.addAction(UIAction { [weak control] _ in guard let value = control?.isOn else { return }; Task { await change(value) } }, for: .valueChanged)
        let row = UIStackView(arrangedSubviews: [Self.label(label, size: 14), control]); row.spacing = 10; row.alignment = .center
        row.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true; return row
    }
}

/// Confirmation and invitation answers keep the dialog open until the API
/// confirms them. Failures preserve the action and allow retrying it.
@MainActor final class UIKitConfirmationDialog: UIKitMessageDialog {
    private let detail: String
    private let action: String
    private let pendingLabel: String
    private let perform: () async throws -> Void
    private let decline: (() async throws -> Void)?
    private let invitationArt: Bool
    private let status = UIKitMessageDialog.label("", error: true)
    private var confirm: UIButton!, cancel: UIButton!
    private var pending: String?
    override var dismissDisabled: Bool { pending != nil }
    init(title: String, detail: String, action: String, pendingLabel: String, invitationArt: Bool = false,
         close: @escaping () -> Void, decline: (() async throws -> Void)? = nil, perform: @escaping () async throws -> Void) {
        self.detail = detail; self.action = action; self.pendingLabel = pendingLabel; self.perform = perform
        self.decline = decline; self.invitationArt = invitationArt; super.init(title: title, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad()
        if invitationArt {
            let image = UIImageView(image: UIImage(named: "IncomingEnvelope", in: caperResourceBundle, compatibleWith: nil)); image.contentMode = .scaleAspectFit
            image.heightAnchor.constraint(equalToConstant: 32).isActive = true; image.isAccessibilityElement = false; body.addArrangedSubview(image)
        }
        body.addArrangedSubview(Self.label(detail)); body.addArrangedSubview(status)
        confirm = Self.button(action, primary: true) { [weak self] in self?.run(declining: false) }
        confirm.accessibilityIdentifier = "confirm-destructive-action"
        cancel = Self.button(decline == nil ? "Cancel" : "Decline") { [weak self] in
            guard let self, self.pending == nil else { return }
            if self.decline == nil { self.close() } else { self.run(declining: true) }
        }
        let actions = UIStackView(arrangedSubviews: [cancel, confirm]); actions.spacing = 8; body.addArrangedSubview(actions); render()
    }
    /// As on web, a destructive confirmation starts on Cancel: Return or Space
    /// presses the focused button, so Return alone never confirms. Escape cancels.
    override var preferredFocusEnvironments: [UIFocusEnvironment] {
        if decline == nil, let cancel { return [cancel] }
        return super.preferredFocusEnvironments
    }
    override var keyCommands: [UIKeyCommand]? {
        guard decline == nil else { return super.keyCommands }
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancelConfirmation))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape]
    }
    @objc private func cancelConfirmation() { if pending == nil { close() } }
    override func render() {
        confirm.configuration?.title = pending == "confirm" ? pendingLabel : action
        cancel.configuration?.title = pending == "decline" ? "Declining…" : decline == nil ? "Cancel" : "Decline"
        confirm.isEnabled = pending == nil; cancel.isEnabled = pending == nil; status.isHidden = status.text?.isEmpty != false
        updateDismissGuard(); parent?.view.setNeedsLayout()
    }
    private func run(declining: Bool) {
        guard pending == nil else { return }; pending = declining ? "decline" : "confirm"; status.text = nil; render()
        let operation = declining ? decline : perform
        Task { [weak self] in
            do { try await operation?(); self?.pending = nil; self?.close() }
            catch { self?.pending = nil; self?.status.text = FriendlyError.message(for: error); self?.render() }
        }
    }
}
#endif
