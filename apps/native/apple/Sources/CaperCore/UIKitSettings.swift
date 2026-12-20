#if os(iOS)
import SwiftUI
import UIKit

/// iPhone Settings, opened from the account gear: vertical drill-down menu into
/// Account, Appearance, Notifications, Voice & audio, Privacy, and About, with
/// Notifications and Privacy embedded directly in their sections (no extra nested
/// button) and clean bordered cards matching desktop/web/Android.
@MainActor final class UIKitSettings: UIKitMessageDialog {
    private enum Category: Int, CaseIterable {
        case account, appearance, notifications, voice, privacy, about

        var title: String {
            switch self {
            case .account: return "Account"
            case .appearance: return "Appearance"
            case .notifications: return NotificationLabels.notifications
            case .voice: return "Voice & audio"
            case .privacy: return "Privacy"
            case .about: return "About"
            }
        }

        var icon: String {
            switch self {
            case .account: return "person"
            case .appearance: return "paintpalette"
            case .notifications: return "bell"
            case .voice: return "mic"
            case .privacy: return "shield"
            case .about: return "info.circle"
            }
        }
    }

    private let model: AppModel
    private var activeCategory: Category?
    private let menuStack = UIStackView()
    private var backButton: UIButton!
    private var categoryStacks: [Category: UIStackView] = [:]
    /// Privacy and Terms, pinned under the scrolling About content.
    private let aboutLegal = UIView()
    private let avatar = UIKitAvatar(side: 44)
    private let name = UIKitMessageDialog.label("", size: 15, bold: true)
    private let username = UIKitMessageDialog.label("", size: 12)
    private let sendOnStop = UISwitch()
    private var audioTest: UIButton!
    private var connection: UIButton!
    private var diagnostics: UIButton!
    private let version = UIKitVersionControl()
    private var dateChoices: [UIKitSettingsChoice] = []
    private var timeChoices: [UIKitSettingsChoice] = []
    // Embedded Notifications controls
    private var notifyLevels: [NotificationLevel: UIKitSettingsChoice] = [:]
    private var mobilePolicies: [MobilePushPolicy: UIKitSettingsChoice] = [:]
    private let notifyVoice = UISwitch(), notifyPush = UISwitch(), dndSwitch = UISwitch()
    private let notifyPhone = UIStackView()
    private let notifyStatus = UIKitMessageDialog.label("")
    private let dndStatus = UIKitMessageDialog.label("")
    private let dndError = UIKitMessageDialog.label("", error: true)
    private var dndPresets: [UIButton] = []
    private let dndPausedNotes = [UIKitMessageDialog.label(DoNotDisturbLabels.pausedNote), UIKitMessageDialog.label(DoNotDisturbLabels.pausedNote)]
    // Embedded Privacy controls
    private var privacyChoices: [DirectMessagePrivacy: UIKitSettingsChoice] = [:]
    private let privacyLoading = UIKitMessageDialog.label("Loading…")
    private let privacyError = UIKitMessageDialog.label("", error: true)
    private let blockedAccountsStack = UIStackView()
    private let unblockError = UIKitMessageDialog.label("", error: true)
    private var unblocking: Set<String> = []
    private var shownBlockedAccounts: [BlockedAccount] = []
    private var shownUnblocking: Set<String> = []
    private var leaving = false
    private lazy var aboutCaper: UIKitSquishyCaperView = {
        let view = UIKitSquishyCaperView()
        view.translatesAutoresizingMaskIntoConstraints = false
        view.isActive = false
        view.onReportSquishes = { [weak model] squishes, flings in
            model?.reportSquishes(squishes: squishes, flings: flings)
        }
        return view
    }()
    // Typing status: the draft beside the saved one.
    private let typingPreviewArt = UIStackView()
    private let typingPreviewLabel = UIKitMessageDialog.label("", size: 12)
    private let typingPreview = UIStackView()
    private let typingChips = UIStackView()
    private var typingAdd: UIButton!
    private let typingVerb = UIKitMessageDialog.workspaceField("typing", label: "Custom word")
    private var typingSave: UIButton!
    private var typingReset: UIButton!
    private let typingNotice = UIKitMessageDialog.label("Saved.", size: 12)
    private let typingError = UIKitMessageDialog.label("", size: 12, error: true)
    private var typingRetry: UIButton!
    private var typingEmojis: [String] = []
    private var shownTypingSaved: TypingStatus?
    private var shownTypingChips: ([String], Bool)?
    private var typingJustSaved = false

    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model
        super.init(title: "Settings", closeLabel: "Close settings", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad(); view.accessibilityIdentifier = "settings"
        body.spacing = 14

        // Vertical Settings menu (drills into each category, with Back returning here)
        backButton = Self.button("Settings", icon: "chevron.left") { [weak self] in
            self?.showCategory(nil)
        }
        backButton.contentHorizontalAlignment = .leading
        backButton.accessibilityIdentifier = "settings-back-to-menu"
        backButton.isHidden = true
        body.addArrangedSubview(backButton)

        menuStack.axis = .vertical
        menuStack.spacing = 6
        for cat in Category.allCases {
            var config = UIButton.Configuration.filled()
            config.title = cat.title
            config.image = UIImage(systemName: cat.icon, withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .medium))
            config.imagePlacement = .leading
            config.imagePadding = 10
            config.baseBackgroundColor = UIColor(CaperTheme.raised)
            config.baseForegroundColor = UIColor(CaperTheme.text)
            config.cornerStyle = .medium
            config.contentInsets = NSDirectionalEdgeInsets(top: 13, leading: 14, bottom: 13, trailing: 14)
            let btn = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in
                self?.showCategory(cat)
            })
            btn.contentHorizontalAlignment = .leading
            let chevron = UIImageView(image: UIImage(systemName: "chevron.right", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)))
            chevron.tintColor = UIColor(CaperTheme.muted)
            chevron.isUserInteractionEnabled = false
            chevron.translatesAutoresizingMaskIntoConstraints = false
            btn.addSubview(chevron)
            NSLayoutConstraint.activate([
                chevron.trailingAnchor.constraint(equalTo: btn.trailingAnchor, constant: -14),
                chevron.centerYAnchor.constraint(equalTo: btn.centerYAnchor),
            ])
            btn.layer.borderWidth = 1
            btn.layer.borderColor = UIColor(CaperTheme.border).cgColor
            btn.layer.cornerRadius = CaperTheme.Radius.control
            btn.heightAnchor.constraint(greaterThanOrEqualToConstant: 48).isActive = true
            btn.accessibilityIdentifier = "settings-tab-\(cat.title.lowercased().replacingOccurrences(of: " ", with: "-"))"
            menuStack.addArrangedSubview(btn)
        }
        body.addArrangedSubview(menuStack)

        func makeCategoryStack(_ category: Category) -> UIStackView {
            let stack = UIStackView()
            stack.axis = .vertical
            stack.spacing = 18
            categoryStacks[category] = stack
            body.addArrangedSubview(stack)
            return stack
        }
        let accountStack = makeCategoryStack(.account)
        let appearanceStack = makeCategoryStack(.appearance)
        let notificationsStack = makeCategoryStack(.notifications)
        let voiceStack = makeCategoryStack(.voice)
        let privacyStack = makeCategoryStack(.privacy)
        let aboutStackOuter = makeCategoryStack(.about)

        // Profile: bordered card with avatar, Name/@username, and Edit profile on the right.
        username.textColor = UIColor(CaperTheme.muted)
        let names = UIStackView(arrangedSubviews: [name, username]); names.axis = .vertical; names.spacing = 2
        let edit = Self.button("Edit profile") { [weak self] in self?.open(.profile) }
        edit.accessibilityIdentifier = "settings-edit-profile"
        edit.setContentHuggingPriority(.required, for: .horizontal)
        edit.setContentCompressionResistancePriority(.required, for: .horizontal)
        let identity = UIStackView(arrangedSubviews: [avatar, names, edit]); identity.spacing = 12; identity.alignment = .center
        identity.accessibilityIdentifier = "settings-profile"
        addSection("Profile", [Self.card(identity)], to: accountStack)

        // Typing status: bordered card with live preview pill and editor.
        let typingHint = Self.label("Add up to 3 emoji or replace “typing” with your own word.")
        typingHint.textColor = UIColor(CaperTheme.muted)
        typingPreviewArt.spacing = 2; typingPreviewArt.alignment = .center
        typingPreviewArt.setContentHuggingPriority(.required, for: .horizontal)
        typingPreviewLabel.textColor = UIColor(CaperTheme.muted)
        [typingPreviewArt, typingPreviewLabel, UIView()].forEach(typingPreview.addArrangedSubview)
        typingPreview.spacing = 7; typingPreview.alignment = .center
        typingPreview.isAccessibilityElement = true; typingPreview.accessibilityIdentifier = "typing-status-preview"
        let typingPreviewBox = Self.card(typingPreview, insets: NSDirectionalEdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12),
                                         radius: CaperTheme.Radius.item, background: UIColor(CaperTheme.surface))
        typingChips.spacing = 6; typingChips.alignment = .center
        typingAdd = Self.button("Add emoji", icon: "plus") { [weak self] in self?.chooseTypingEmoji() }
        typingAdd.accessibilityLabel = "Add a typing emoji"; typingAdd.accessibilityIdentifier = "typing-status-add"
        let emojiHeading = Self.label("Emoji (up to \(TypingStatus.emojiMax))", size: 12, bold: true)
        emojiHeading.textColor = UIColor(CaperTheme.muted)
        let chipRow = UIStackView(arrangedSubviews: [typingChips, UIView()]); chipRow.alignment = .center
        let verbHeading = Self.label("Custom word", size: 12, bold: true)
        verbHeading.textColor = UIColor(CaperTheme.muted)
        typingVerb.accessibilityIdentifier = "typing-status-verb"
        typingVerb.autocorrectionType = .no; typingVerb.returnKeyType = .done
        typingVerb.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            if self.typingVerb.markedTextRange == nil {
                let text = TypingStatus.limitVerb(self.typingVerb.text ?? "")
                if self.typingVerb.text != text { self.typingVerb.text = text }
            }
            self.renderTypingStatus()
        }, for: .editingChanged)
        typingVerb.addAction(UIAction { [weak self] _ in self?.typingVerb.resignFirstResponder() }, for: .editingDidEndOnExit)
        typingSave = Self.button("Save", primary: true) { [weak self] in
            guard let self else { return }; self.commitTypingStatus(self.typingDraft)
        }
        typingSave.accessibilityIdentifier = "typing-status-save"
        typingReset = Self.button("Reset") { [weak self] in self?.commitTypingStatus(.plain) }
        typingReset.accessibilityIdentifier = "typing-status-reset"
        typingNotice.textColor = UIColor(CaperTheme.muted)
        let typingActions = UIStackView(arrangedSubviews: [typingSave, typingReset, typingNotice, UIView()])
        typingActions.spacing = 8; typingActions.alignment = .center
        typingError.accessibilityIdentifier = "typing-status-error"
        typingRetry = Self.button("Try again") { [weak self] in
            guard let self else { return }; Task { [model = self.model] in await model.loadTypingStatus() }
        }
        let typingInner = UIStackView(arrangedSubviews: [typingHint, typingPreviewBox, emojiHeading, chipRow, verbHeading, typingVerb,
                                                         typingActions, typingError, typingRetry])
        typingInner.axis = .vertical; typingInner.spacing = 10
        addSection("Typing status", [Self.card(typingInner)], to: accountStack)

        // Log out at the bottom of the vertical menu: Settings closes first, so it never stays over sign-in.
        let logOut = Self.button("Log out") { [weak self] in self?.logOut() }
        logOut.configurationUpdateHandler = { button in
            var config = button.configuration
            config?.baseBackgroundColor = UIColor(CaperTheme.surface)
            config?.baseForegroundColor = UIColor(CaperTheme.error)
            button.configuration = config
        }
        logOut.accessibilityIdentifier = "log-out"
        menuStack.setCustomSpacing(16, after: menuStack.arrangedSubviews.last!)
        menuStack.addArrangedSubview(logOut)

        // Appearance: web's and macOS's two presets. Switching rebuilds the
        // window's views in the new theme.
        let active = CaperThemeStore.shared.active.id
        let cards = [CaperThemeDocument.obsidian, .paper].map { preset in
            let card = UIKitThemeCard(preset: preset) {
                guard CaperThemeStore.shared.active.id != preset.id else { return }
                CaperThemeStore.shared.selectPreset(preset.id)
            }
            card.isSelected = active == preset.id
            return card
        }
        let themes = UIStackView(arrangedSubviews: cards); themes.distribution = .fillEqually; themes.spacing = 10
        let note = Self.label("Choose how Caper looks on this device.")
        note.textColor = UIColor(CaperTheme.muted)
        addSection("Appearance", [note, themes], to: appearanceStack)

        // Date format
        dateChoices = CaperDateFormat.allCases.map { format in
            let choice = UIKitSettingsChoice(title: format.title, detail: format.settingsDetail()) {
                CaperDateFormatStore.shared.select(format)
            }
            choice.accessibilityIdentifier = "date-format-\(format.rawValue)"
            return choice
        }
        addSection("Date format", dateChoices, to: appearanceStack)

        // Time format
        timeChoices = CaperTimeFormat.allCases.map { format in
            let choice = UIKitSettingsChoice(title: format.title, detail: format.settingsDetail()) {
                CaperDateFormatStore.shared.selectTime(format)
            }
            choice.accessibilityIdentifier = "time-format-\(format.rawValue)"
            return choice
        }
        let timeNote = Self.label(CaperTimeFormat.settingsNote)
        timeNote.textColor = UIColor(CaperTheme.muted)
        addSection("Time format", [timeNote] + timeChoices, to: appearanceStack)

        // Notifications (embedded directly: bordered Do Not Disturb card, Notify me about, voice call toggle, phone push)
        let dndToggleRow = Self.toggleRow(dndSwitch, title: DoNotDisturbLabels.title, id: "do-not-disturb-toggle") { [model] on in
            await model.setDoNotDisturb(on ? .forever : nil)
        }
        dndStatus.textColor = UIColor(CaperTheme.muted); dndStatus.accessibilityIdentifier = "do-not-disturb-status"
        let presetStack = UIStackView(); presetStack.axis = .vertical; presetStack.spacing = 8
        for preset in DoNotDisturbPreset.allCases where preset != .forever {
            let button = Self.button(preset.title) { [model] in Task { await model.setDoNotDisturb(preset.until(from: Date())) } }
            button.accessibilityIdentifier = "do-not-disturb-\(preset.key)"; dndPresets.append(button); presetStack.addArrangedSubview(button)
        }
        dndError.accessibilityIdentifier = "do-not-disturb-error"
        let dndInner = UIStackView(arrangedSubviews: [dndToggleRow, dndStatus, presetStack, dndError])
        dndInner.axis = .vertical; dndInner.spacing = 8
        let dndCard = Self.card(dndInner)
        var notifyRows: [UIView] = [dndCard, Self.label(NotificationLabels.notifyMeAbout, size: 13, bold: true), dndPausedNotes[0]]
        for level in NotificationLevel.allCases {
            let choice = UIKitSettingsChoice(title: level.accountTitle) { [model] in Task { await model.setAccountNotificationLevel(level) } }
            choice.accessibilityIdentifier = "notify-level-\(level.rawValue)"; notifyLevels[level] = choice; notifyRows.append(choice)
        }
        notifyRows.append(Self.toggleRow(notifyVoice, title: "When a voice call starts in a space", id: "notify-voice-started") { [model] in
            await model.setVoiceStartedNotifications($0)
        })
        notifyRows.append(dndPausedNotes[1])
        notifyPhone.axis = .vertical; notifyPhone.spacing = 6
        notifyPhone.addArrangedSubview(Self.label(NotificationLabels.sendToThisPhone, size: 13, bold: true))
        for policy in MobilePushPolicy.allCases {
            let choice = UIKitSettingsChoice(title: policy.title) { [model] in Task { await model.setMobilePushPolicy(policy) } }
            choice.accessibilityIdentifier = "notify-mobile-\(policy.rawValue)"; mobilePolicies[policy] = choice; notifyPhone.addArrangedSubview(choice)
        }
        notifyPhone.addArrangedSubview(Self.toggleRow(notifyPush, title: "Notifications on this phone", id: "push-opt-in") { [model] in
            await model.changePushEnabled($0)
        })
        notifyRows += [notifyPhone, notifyStatus]
        notificationsStack.accessibilityIdentifier = "notification-settings"
        addSection(NotificationLabels.notifications, notifyRows, to: notificationsStack)

        // Voice & audio (routes, volumes, speaker test, and unified mic studio live in Audio test without duplicate sliders)
        sendOnStop.accessibilityLabel = VoiceMessage.sendOnStopTitle; sendOnStop.accessibilityIdentifier = "voice-messages-send-on-stop"
        sendOnStop.onTintColor = UIColor(CaperTheme.terracottaBright)
        sendOnStop.addAction(UIAction { [weak self] _ in
            guard let value = self?.sendOnStop.isOn else { return }; VoiceMessageSettings.shared.sendOnStop = value
        }, for: .valueChanged)
        let sendLabel = Self.label(VoiceMessage.sendOnStopTitle, size: 14)
        sendLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        sendOnStop.setContentHuggingPriority(.required, for: .horizontal)
        sendOnStop.setContentCompressionResistancePriority(.required, for: .horizontal)
        let sendRow = UIStackView(arrangedSubviews: [sendLabel, sendOnStop]); sendRow.spacing = 10; sendRow.alignment = .center
        sendRow.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        let sendDetail = Self.label(VoiceMessage.sendOnStopDetail); sendDetail.textColor = UIColor(CaperTheme.muted)
        audioTest = Self.button("Audio & microphone settings", primary: true) { [weak self] in self?.open(.audio) }
        audioTest.accessibilityLabel = "Audio test"
        connection = Self.button("Connection details") { [weak self] in self?.open(.connection) }
        diagnostics = Self.button("Audio diagnostics") { [weak self] in self?.open(.diagnostics) }
        addSection("Voice & audio", [audioTest, connection, diagnostics], to: voiceStack)
        addSection("Voice messages", [sendRow, sendDetail], to: voiceStack)

        // Privacy & blocked accounts (embedded directly: Who can message you, Blocked accounts, Delete account)
        var privacyRows: [UIView] = [Self.label("Who can message you", size: 13, bold: true)]
        for option in DirectMessagePrivacy.allCases {
            let choice = UIKitSettingsChoice(title: option.title, detail: option.detail) { [model] in
                Task { await model.setDirectMessagePrivacy(option) }
            }
            choice.accessibilityIdentifier = "dm-privacy-\(option.rawValue)"; privacyChoices[option] = choice; privacyRows.append(choice)
        }
        privacyError.accessibilityIdentifier = "dm-privacy-error"
        blockedAccountsStack.axis = .vertical; blockedAccountsStack.spacing = 8
        let deleteAccount = Self.button("Delete account") { UIApplication.shared.open(PrivacySettings.deleteAccountURL) }
        deleteAccount.configurationUpdateHandler = { button in
            var config = button.configuration
            config?.baseForegroundColor = UIColor(CaperTheme.error)
            button.configuration = config
        }
        deleteAccount.accessibilityIdentifier = "delete-account-link"
        privacyRows += [privacyLoading, privacyError, Self.label("Blocked accounts", size: 13, bold: true),
                        blockedAccountsStack, unblockError, deleteAccount]
        privacyStack.accessibilityIdentifier = "privacy-settings"
        addSection("Privacy & blocked accounts", privacyRows, to: privacyStack)

        // About
        let whatsNew = Self.button("What’s new") { [weak self] in self?.model.whatsNew.open() }
        whatsNew.accessibilityIdentifier = "open-whats-new"
        var wnConfig = UIButton.Configuration.plain()
        wnConfig.title = "What’s new"
        wnConfig.baseForegroundColor = UIColor(CaperTheme.text)
        wnConfig.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)
        whatsNew.configuration = wnConfig
        whatsNew.contentHorizontalAlignment = .leading
        // Privacy and Terms are quiet text links centered at the bottom of About, apart from the app actions.
        func legalLink(_ title: String, _ url: URL) -> UIButton {
            var config = UIButton.Configuration.plain()
            config.title = title
            config.baseForegroundColor = UIColor(CaperTheme.muted)
            config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
                var attributes = incoming
                attributes.font = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: UIFont(name: "Figtree-Medium", size: 13) ?? .systemFont(ofSize: 13))
                return attributes
            }
            let button = UIButton(configuration: config, primaryAction: UIAction { _ in UIApplication.shared.open(url) })
            button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
            return button
        }
        let privacyLink = legalLink("Privacy", PrivacySettings.privacyURL)
        privacyLink.accessibilityIdentifier = "about-privacy-link"
        let termsLink = legalLink("Terms", PrivacySettings.termsURL)
        termsLink.accessibilityIdentifier = "about-terms-link"
        let legalRow = UIStackView(arrangedSubviews: [privacyLink, termsLink])
        legalRow.axis = .horizontal; legalRow.spacing = 24
        legalRow.translatesAutoresizingMaskIntoConstraints = false
        aboutLegal.addSubview(legalRow)
        NSLayoutConstraint.activate([
            legalRow.centerXAnchor.constraint(equalTo: aboutLegal.centerXAnchor),
            legalRow.topAnchor.constraint(equalTo: aboutLegal.topAnchor, constant: 4),
            legalRow.bottomAnchor.constraint(equalTo: aboutLegal.bottomAnchor, constant: -4),
        ])
        // The footer stack collapses to nothing while About's links are hidden.
        let legalFooter = UIStackView(arrangedSubviews: [aboutLegal])
        legalFooter.axis = .vertical
        setFooter(legalFooter)
        let aboutHeading = Self.label("About", size: 12, bold: true)
        aboutHeading.textColor = UIColor(CaperTheme.muted); aboutHeading.accessibilityTraits = .header
        let aboutCaperWrap = UIView()
        aboutCaperWrap.translatesAutoresizingMaskIntoConstraints = false
        aboutCaperWrap.addSubview(aboutCaper)
        NSLayoutConstraint.activate([
            aboutCaper.centerXAnchor.constraint(equalTo: aboutCaperWrap.centerXAnchor),
            aboutCaper.topAnchor.constraint(equalTo: aboutCaperWrap.topAnchor, constant: 24),
            aboutCaper.bottomAnchor.constraint(equalTo: aboutCaperWrap.bottomAnchor, constant: -12),
            aboutCaper.widthAnchor.constraint(equalToConstant: 120),
            aboutCaper.heightAnchor.constraint(equalToConstant: 120),
        ])
        let aboutStack = UIStackView(arrangedSubviews: [aboutHeading, version, whatsNew, aboutCaperWrap])
        aboutStack.axis = .vertical; aboutStack.spacing = 8
        aboutStackOuter.addArrangedSubview(aboutStack)

        showCategory(nil)
        observe()
        Task { [model] in await model.loadNotificationSettings() }
        Task { [model] in await model.loadTypingStatus() }
        Task { [model] in
            await model.loadPrivacy()
            await model.refreshBlocks()
        }
    }

    private func showCategory(_ next: Category?) {
        activeCategory = next
        menuStack.isHidden = next != nil
        backButton.isHidden = next == nil
        for cat in Category.allCases {
            categoryStacks[cat]?.isHidden = cat != next
        }
        aboutLegal.isHidden = next != .about
        aboutCaper.isActive = next == .about && view.window != nil
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        aboutCaper.isActive = activeCategory == .about
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        aboutCaper.isActive = false
    }

    override func render() {
        // Signed out elsewhere (an expired session): leave with the account.
        guard model.account != nil, model.phase == .ready else { leave(); return }
        let account = model.account
        let display = account?.displayName ?? account?.username ?? ""
        avatar.show(name: display, avatarID: account?.avatarId, picture: account?.avatarPicture)
        name.text = display
        username.text = account?.username.map { "@\($0)" }; username.isHidden = account?.username == nil
        sendOnStop.isOn = VoiceMessageSettings.shared.sendOnStop
        let dateFormat = CaperDateFormatStore.shared.format
        for (format, choice) in zip(CaperDateFormat.allCases, dateChoices) {
            choice.isSelected = format == dateFormat
            choice.isHidden = !format.isListed(selected: dateFormat)
        }
        let timeFormat = CaperDateFormatStore.shared.timeFormat
        for (format, choice) in zip(CaperTimeFormat.allCases, timeChoices) {
            choice.isSelected = format == timeFormat
            choice.isHidden = !format.isListed(selected: timeFormat)
        }
        audioTest.isEnabled = model.voice.phase != .leaving
        connection.isHidden = model.voice.phase != .connected
        diagnostics.isHidden = account?.debugEnabled != true || model.voice.phase != .connected
        renderNotifications()
        renderPrivacy()
        renderTypingStatus()
    }

    private func renderNotifications() {
        let settings = model.notificationSettings
        for level in NotificationLevel.allCases {
            notifyLevels[level]?.isSelected = settings?.level == level
            notifyLevels[level]?.isEnabled = settings != nil
        }
        for policy in MobilePushPolicy.allCases {
            mobilePolicies[policy]?.isSelected = settings?.mobile == policy
            mobilePolicies[policy]?.isEnabled = settings != nil
        }
        notifyVoice.isOn = settings?.voiceStarted ?? true; notifyVoice.isEnabled = settings != nil
        notifyPhone.isHidden = !model.pushAvailable; notifyPush.isOn = model.pushEnabled
        let pause = model.doNotDisturb, pausing = settings == nil
        dndSwitch.isOn = pause != nil; dndSwitch.isEnabled = !pausing
        dndStatus.text = pause == nil
            ? "Pause notifications across all your devices. Unread counts still update."
            : "On · \(DoNotDisturbLabels.status(pause))"
        dndPresets.forEach { $0.isEnabled = !pausing; $0.isHidden = pause != nil }
        dndPausedNotes.forEach { $0.isHidden = pause == nil }
        let pauseFailed = model.notificationError == DoNotDisturbLabels.saveFailed
        dndError.text = pauseFailed ? model.notificationError : nil; dndError.isHidden = !pauseFailed
        let error = (pauseFailed ? nil : model.notificationError) ?? model.notificationsLoadError
        notifyStatus.text = error ?? (settings == nil ? "Loading…" : nil); notifyStatus.isHidden = notifyStatus.text == nil
        notifyStatus.textColor = UIColor(error == nil ? CaperTheme.muted : CaperTheme.error)
        notifyStatus.accessibilityIdentifier = error == nil ? nil : "notification-settings-error"
    }

    private func renderPrivacy() {
        for option in DirectMessagePrivacy.allCases {
            privacyChoices[option]?.isSelected = model.directMessagePrivacy == option
            privacyChoices[option]?.isEnabled = model.directMessagePrivacy != nil
        }
        privacyLoading.isHidden = model.directMessagePrivacy != nil || model.privacyError != nil
        privacyError.text = model.privacyError; privacyError.isHidden = model.privacyError == nil
        unblockError.isHidden = unblockError.text?.isEmpty != false
        if model.blockedAccounts.isEmpty {
            blockedAccountsStack.arrangedSubviews.forEach { blockedAccountsStack.removeArrangedSubview($0); $0.removeFromSuperview() }
            let empty = Self.label(model.blocksLoaded ? "You haven’t blocked anyone." : model.blocksError ?? "Loading…")
            empty.textColor = UIColor(CaperTheme.muted)
            empty.accessibilityIdentifier = "blocked-accounts-empty"; blockedAccountsStack.addArrangedSubview(empty)
            shownBlockedAccounts = []; shownUnblocking = unblocking
        } else if shownBlockedAccounts != model.blockedAccounts || shownUnblocking != unblocking {
            shownBlockedAccounts = model.blockedAccounts; shownUnblocking = unblocking
            blockedAccountsStack.arrangedSubviews.forEach { blockedAccountsStack.removeArrangedSubview($0); $0.removeFromSuperview() }
            for account in model.blockedAccounts {
                let pic = UIKitAvatar(side: 30); pic.show(name: account.displayName, avatarID: account.avatarId, picture: account.avatarPicture)
                let handle = Self.label("@\(account.username)", size: 11); handle.textColor = UIColor(CaperTheme.muted)
                let labels = UIStackView(arrangedSubviews: [Self.label(account.displayName, size: 13, bold: true), handle])
                labels.axis = .vertical; labels.spacing = 1
                let unblock = Self.button(unblocking.contains(account.id) ? "Unblocking…" : "Unblock") { [weak self] in self?.unblock(account.id) }
                unblock.isEnabled = !unblocking.contains(account.id); unblock.accessibilityLabel = "Unblock \(account.displayName)"
                unblock.accessibilityIdentifier = "unblock-\(account.id)"; unblock.setContentHuggingPriority(.required, for: .horizontal)
                let row = UIStackView(arrangedSubviews: [pic, labels, unblock]); row.spacing = 10; row.alignment = .center
                row.accessibilityIdentifier = "blocked-account-\(account.id)"; blockedAccountsStack.addArrangedSubview(row)
            }
        }
    }

    private func unblock(_ id: String) {
        guard !unblocking.contains(id) else { return }; unblocking.insert(id); unblockError.text = nil; renderPrivacy()
        Task { [weak self, model] in
            do { try await model.unblock(accountID: id) } catch { self?.unblockError.text = FriendlyError.message(for: error) }
            self?.unblocking.remove(id); self?.renderPrivacy()
        }
    }

    private static func card(_ content: UIView,
                             insets: NSDirectionalEdgeInsets = NSDirectionalEdgeInsets(top: 14, leading: 14, bottom: 14, trailing: 14),
                             radius: CGFloat = CaperTheme.Radius.card,
                             background: UIColor = UIColor(CaperTheme.raised)) -> UIView {
        let box = UIView()
        box.backgroundColor = background
        box.layer.cornerRadius = radius
        box.layer.borderWidth = 1
        box.layer.borderColor = UIColor(CaperTheme.border).cgColor
        content.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: insets.leading),
            content.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -insets.trailing),
            content.topAnchor.constraint(equalTo: box.topAnchor, constant: insets.top),
            content.bottomAnchor.constraint(equalTo: box.bottomAnchor, constant: -insets.bottom),
        ])
        return box
    }

    private static func toggleRow(_ control: UISwitch, title: String, id: String, change: @escaping (Bool) async -> Void) -> UIView {
        control.accessibilityLabel = title; control.accessibilityIdentifier = id; control.onTintColor = UIColor(CaperTheme.terracottaBright)
        control.addAction(UIAction { [weak control] _ in guard let value = control?.isOn else { return }; Task { await change(value) } }, for: .valueChanged)
        let row = UIStackView(arrangedSubviews: [Self.label(title, size: 14), control]); row.spacing = 10; row.alignment = .center
        row.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true; return row
    }

    // MARK: Typing status

    private var typingDraft: TypingStatus { TypingStatus.draft(emojis: typingEmojis, verb: typingVerb.text ?? "") }

    private func chooseTypingEmoji() {
        guard typingEmojis.count < TypingStatus.emojiMax, let navigation = navigationController,
              navigation.presentedViewController == nil else { return }
        let close: () -> Void = { [weak navigation] in navigation?.presentedViewController?.dismiss(animated: false) }
        // Unicode emoji only: the status shows in every space.
        let picker = UIKitReactionPicker(title: "Add a typing emoji", close: close) { [weak self] emoji in
            close()
            guard let self, self.typingEmojis.count < TypingStatus.emojiMax else { return }
            self.typingEmojis.append(emoji); self.renderTypingStatus()
        }
        UIKitHosting.sheet(picker, background: CaperTheme.surface)
        navigation.present(picker, animated: !CaperAccessibility.reduceMotion)
    }

    private func commitTypingStatus(_ status: TypingStatus) {
        typingJustSaved = false
        Task { [weak self, model] in
            guard await model.saveTypingStatus(status), let self, let saved = model.typingStatus else { return }
            self.takeTypingStatus(saved); self.typingJustSaved = true; self.renderTypingStatus()
        }
    }

    /// The draft takes up the saved status.
    private func takeTypingStatus(_ saved: TypingStatus) {
        shownTypingSaved = saved; typingEmojis = saved.emojis
        if typingVerb.text != (saved.verb ?? "") { typingVerb.text = saved.verb ?? "" }
    }

    private func renderTypingStatus() {
        let saved = model.typingStatus, saving = model.typingStatusSaving, error = model.typingStatusError
        if saved != shownTypingSaved {
            if let saved { takeTypingStatus(saved) } else { shownTypingSaved = nil }
        }
        let busy = saved == nil || saving
        let draft = typingDraft
        let changed = saved != nil && draft != saved
        let indicator = TypingIndicator(names: [model.account?.displayName ?? model.account?.username ?? "You"], status: draft)
        typingPreviewArt.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if indicator.emojis.isEmpty {
            let dots = Self.label("•••", size: 10); dots.textColor = UIColor(CaperTheme.muted)
            typingPreviewArt.addArrangedSubview(dots)
        } else {
            for emoji in indicator.emojis {
                let art = UIImageView(image: UIKitReactions.artwork(emoji).map { UIImage(cgImage: $0) })
                art.contentMode = .scaleAspectFit
                NSLayoutConstraint.activate([art.widthAnchor.constraint(equalToConstant: 16), art.heightAnchor.constraint(equalToConstant: 16)])
                typingPreviewArt.addArrangedSubview(art)
            }
        }
        typingPreviewLabel.text = indicator.label
        typingPreview.accessibilityLabel = "Preview: \(indicator.label)"
        if shownTypingChips?.0 != typingEmojis || shownTypingChips?.1 != busy {
            shownTypingChips = (typingEmojis, busy)
            typingChips.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for (index, emoji) in typingEmojis.enumerated() {
                let chip = Self.button("", icon: "xmark") { [weak self] in
                    guard let self, self.typingEmojis.indices.contains(index) else { return }
                    self.typingEmojis.remove(at: index); self.renderTypingStatus()
                }
                if let art = UIKitReactions.artwork(emoji) {
                    chip.configuration?.image = UIImage(cgImage: art, scale: CGFloat(art.width) / 20, orientation: .up)
                }
                chip.accessibilityLabel = "Remove \(emoji)"
                chip.isEnabled = !busy
                typingChips.addArrangedSubview(chip)
            }
            typingChips.addArrangedSubview(typingAdd)
        }
        typingAdd.isHidden = typingEmojis.count >= TypingStatus.emojiMax
        typingAdd.isEnabled = !busy
        typingVerb.isEnabled = !busy
        typingSave.configuration?.title = saving ? "Saving…" : "Save"
        typingSave.isEnabled = changed && !saving
        typingReset.isHidden = !(saved?.isCustom ?? false)
        typingReset.isEnabled = !saving
        typingNotice.isHidden = !typingJustSaved || changed
        typingError.text = error ?? (saved == nil ? "Loading…" : nil)
        typingError.textColor = UIColor(error == nil ? CaperTheme.muted : CaperTheme.error)
        typingError.isHidden = typingError.text == nil
        typingRetry.isHidden = error == nil || saved != nil
        typingRetry.isEnabled = !saving
    }

    private func addSection(_ title: String, _ rows: [UIView], to container: UIStackView) {
        let heading = Self.label(title, size: 12, bold: true)
        heading.textColor = UIColor(CaperTheme.muted); heading.accessibilityTraits = .header
        let stack = UIStackView(arrangedSubviews: [heading] + rows); stack.axis = .vertical; stack.spacing = 8
        container.addArrangedSubview(stack)
    }

    /// The existing workspace dialog, over Settings; closing it returns here.
    private func open(_ item: WorkspaceSheet) {
        guard let navigation = navigationController, navigation.presentedViewController == nil else { return }
        navigation.present(UIKitHosting.workspaceDialog(model: model, item), animated: false)
    }

    private func logOut() {
        let model = self.model
        leave()
        Task { await model.logout() }
    }

    private func leave() {
        guard !leaving else { return }
        leaving = true; stop(); close()
    }
}

/// Settings' navigation stack: the bar shows only on sub-pages, where its
/// Back returns to Settings.
@MainActor final class UIKitSettingsNavigation: UINavigationController, UINavigationControllerDelegate {
    init(settings: UIKitSettings) {
        super.init(rootViewController: settings)
        modalPresentationStyle = .fullScreen; overrideUserInterfaceStyle = .dark
        delegate = self
        setNavigationBarHidden(true, animated: false)
        let appearance = UINavigationBarAppearance()
        appearance.configureWithOpaqueBackground()
        appearance.backgroundColor = UIColor(CaperTheme.raised); appearance.shadowColor = .clear
        appearance.titleTextAttributes = [.foregroundColor: UIColor(CaperTheme.text)]
        navigationBar.standardAppearance = appearance; navigationBar.scrollEdgeAppearance = appearance
        navigationBar.tintColor = UIColor(CaperTheme.text)
        view.backgroundColor = UIColor(CaperTheme.raised)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func navigationController(_ navigationController: UINavigationController, willShow viewController: UIViewController, animated: Bool) {
        navigationController.setNavigationBarHidden(viewController === navigationController.viewControllers.first, animated: animated)
    }
}
#endif
