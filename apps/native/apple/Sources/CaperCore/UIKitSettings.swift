#if os(iOS)
import SwiftUI
import UIKit

/// iPhone Settings, opened from the account gear: one full-screen page with
/// every client's sections in order (Profile, Appearance, Notifications,
/// Voice & audio, Privacy & blocked accounts, About, Log out). Notifications
/// and Privacy push onto its navigation stack, where Back returns here; the
/// profile editor and audio dialogs open over it and close back to it.
@MainActor final class UIKitSettings: UIKitMessageDialog {
    private let model: AppModel
    private let avatar = UIKitAvatar(side: 48)
    private let name = UIKitMessageDialog.label("", size: 15, bold: true)
    private let username = UIKitMessageDialog.label("", size: 12)
    private let pauseStatus = UIKitMessageDialog.label("", size: 12)
    private let sendOnStop = UISwitch()
    private var audioTest: UIButton!
    private var connection: UIButton!
    private var diagnostics: UIButton!
    private let version = UIKitVersionControl()
    private var dateChoices: [UIKitSettingsChoice] = []
    private var timeChoices: [UIKitSettingsChoice] = []
    private var leaving = false
    private var clickerTaps = 0
    private let clickerHint = UIKitMessageDialog.label("", size: 11)

    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model
        super.init(title: "Settings", closeLabel: "Close settings", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad(); view.accessibilityIdentifier = "settings"
        body.spacing = 12

        // Profile
        username.textColor = UIColor(CaperTheme.muted)
        let names = UIStackView(arrangedSubviews: [name, username]); names.axis = .vertical; names.spacing = 2
        let identity = UIStackView(arrangedSubviews: [avatar, names]); identity.spacing = 12; identity.alignment = .center
        identity.accessibilityIdentifier = "settings-profile"
        let edit = Self.button("Edit profile") { [weak self] in self?.open(.profile) }
        edit.accessibilityIdentifier = "settings-edit-profile"
        section("Profile", [identity, edit])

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
        let note = Self.label("Choose between Obsidian Dark and Paper Light.")
        note.textColor = UIColor(CaperTheme.muted)
        section("Appearance", [note, themes])

        // Date format: this device's date order, each choice showing today in
        // it. Open timelines redraw in the new one; render marks the choice.
        dateChoices = CaperDateFormat.allCases.map { format in
            let choice = UIKitSettingsChoice(title: format.title, detail: format.settingsDetail()) {
                CaperDateFormatStore.shared.select(format)
            }
            choice.accessibilityIdentifier = "date-format-\(format.rawValue)"
            return choice
        }
        section("Date format", dateChoices)

        // Time format: this device's clock, each choice showing 1:45 PM today.
        timeChoices = CaperTimeFormat.allCases.map { format in
            let choice = UIKitSettingsChoice(title: format.title, detail: format.settingsDetail()) {
                CaperDateFormatStore.shared.selectTime(format)
            }
            choice.accessibilityIdentifier = "time-format-\(format.rawValue)"
            return choice
        }
        let timeNote = Self.label(CaperTimeFormat.settingsNote)
        timeNote.textColor = UIColor(CaperTheme.muted)
        section("Time format", [timeNote] + timeChoices)

        // Notifications
        pauseStatus.textColor = UIColor(CaperTheme.muted); pauseStatus.accessibilityIdentifier = "settings-do-not-disturb-status"
        let notifications = Self.button(NotificationLabels.notifications) { [weak self] in
            guard let self else { return }
            self.push(UIKitNotificationsDialog(model: self.model, close: { [weak self] in self?.popToSettings() }))
        }
        notifications.accessibilityIdentifier = "open-notifications"
        section(NotificationLabels.notifications, [pauseStatus, notifications])

        // Voice & audio
        sendOnStop.accessibilityLabel = VoiceMessage.sendOnStopTitle; sendOnStop.accessibilityIdentifier = "voice-messages-send-on-stop"
        sendOnStop.onTintColor = UIColor(CaperTheme.terracottaBright)
        sendOnStop.addAction(UIAction { [weak self] _ in
            guard let value = self?.sendOnStop.isOn else { return }; VoiceMessageSettings.shared.sendOnStop = value
        }, for: .valueChanged)
        let sendLabel = Self.label(VoiceMessage.sendOnStopTitle, size: 14)
        // The title wraps; the switch keeps its full size inside the page.
        sendLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        sendOnStop.setContentHuggingPriority(.required, for: .horizontal)
        sendOnStop.setContentCompressionResistancePriority(.required, for: .horizontal)
        let sendRow = UIStackView(arrangedSubviews: [sendLabel, sendOnStop]); sendRow.spacing = 10; sendRow.alignment = .center
        sendRow.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        let sendDetail = Self.label(VoiceMessage.sendOnStopDetail); sendDetail.textColor = UIColor(CaperTheme.muted)
        audioTest = Self.button("Audio test") { [weak self] in self?.open(.audio) }
        connection = Self.button("Connection details") { [weak self] in self?.open(.connection) }
        diagnostics = Self.button("Audio diagnostics") { [weak self] in self?.open(.diagnostics) }
        section("Voice & audio", [sendRow, sendDetail, audioTest, connection, diagnostics])

        // Privacy & blocked accounts
        let privacy = Self.button("Privacy and blocked accounts") { [weak self] in
            guard let self else { return }
            self.push(UIKitPrivacyDialog(model: self.model, close: { [weak self] in self?.popToSettings() }))
        }
        privacy.accessibilityIdentifier = "open-privacy"
        section("Privacy & blocked accounts", [privacy])

        // About (with a tiny hidden Caper Clicker Easter egg tucked in the heading)
        let whatsNew = Self.button("What’s new") { [weak self] in self?.model.whatsNew.open() }
        whatsNew.accessibilityIdentifier = "open-whats-new"
        let aboutHeading = Self.label("About", size: 12, bold: true)
        aboutHeading.textColor = UIColor(CaperTheme.muted); aboutHeading.accessibilityTraits = .header
        clickerHint.textColor = UIColor(CaperTheme.terracottaBright)
        clickerHint.isHidden = true
        let secret = UIButton(type: .system)
        secret.setTitle("●", for: .normal)
        secret.titleLabel?.font = .systemFont(ofSize: 10, weight: .bold)
        secret.tintColor = UIColor(CaperTheme.green).withAlphaComponent(CaperClickerEngine.isEasterEggUnlocked ? 0.72 : 0.34)
        secret.accessibilityLabel = CaperClickerEngine.isEasterEggUnlocked ? "Open Caper Clicker" : "Suspicious caper"
        secret.accessibilityIdentifier = "settings-caper-clicker-easter-egg"
        secret.addAction(UIAction { [weak self] _ in self?.tapClickerSecret(secret) }, for: .touchUpInside)
        let aboutHeader = UIStackView(arrangedSubviews: [aboutHeading, clickerHint, UIView(), secret])
        aboutHeader.axis = .horizontal; aboutHeader.spacing = 6; aboutHeader.alignment = .center
        let aboutStack = UIStackView(arrangedSubviews: [aboutHeader, version, whatsNew])
        aboutStack.axis = .vertical; aboutStack.spacing = 8
        body.addArrangedSubview(aboutStack)
        body.setCustomSpacing(22, after: aboutStack)

        // Log out: Settings closes first, so it never stays over sign-in.
        let logOut = Self.button("Log out") { [weak self] in self?.logOut() }
        logOut.configurationUpdateHandler = { button in
            var config = button.configuration
            config?.baseBackgroundColor = UIColor(CaperTheme.surface)
            config?.baseForegroundColor = UIColor(CaperTheme.error)
            button.configuration = config
        }
        logOut.accessibilityIdentifier = "log-out"
        body.addArrangedSubview(logOut)

        observe()
        Task { [model] in await model.loadNotificationSettings() }
    }

    override func render() {
        // Signed out elsewhere (an expired session): leave with the account.
        guard model.account != nil, model.phase == .ready else { leave(); return }
        let account = model.account
        let display = account?.displayName ?? account?.username ?? ""
        avatar.show(name: display, avatarID: account?.avatarId, picture: account?.avatarPicture)
        name.text = display
        username.text = account?.username.map { "@\($0)" }; username.isHidden = account?.username == nil
        let pause = model.doNotDisturb
        pauseStatus.text = "\(DoNotDisturbLabels.title): \(DoNotDisturbLabels.status(pause))"
        sendOnStop.isOn = VoiceMessageSettings.shared.sendOnStop
        let dateFormat = CaperDateFormatStore.shared.format
        for (format, choice) in zip(CaperDateFormat.allCases, dateChoices) { choice.isSelected = format == dateFormat }
        let timeFormat = CaperDateFormatStore.shared.timeFormat
        for (format, choice) in zip(CaperTimeFormat.allCases, timeChoices) { choice.isSelected = format == timeFormat }
        audioTest.isEnabled = model.voice.phase != .leaving
        connection.isHidden = model.voice.phase != .connected
        // In a call; the Audio test has its own, while it captures.
        diagnostics.isHidden = account?.debugEnabled != true || model.voice.phase != .connected
    }

    private func section(_ title: String, _ rows: [UIView]) {
        let heading = Self.label(title, size: 12, bold: true)
        heading.textColor = UIColor(CaperTheme.muted); heading.accessibilityTraits = .header
        let stack = UIStackView(arrangedSubviews: [heading] + rows); stack.axis = .vertical; stack.spacing = 8
        body.addArrangedSubview(stack)
        body.setCustomSpacing(22, after: stack)
    }

    private func push(_ page: UIKitMessageDialog) {
        guard let navigation = navigationController, navigation.topViewController === self,
              navigation.presentedViewController == nil else { return }
        page.embedded = true
        navigation.pushViewController(page, animated: !CaperAccessibility.reduceMotion)
    }

    private func popToSettings() {
        navigationController?.popToViewController(self, animated: !CaperAccessibility.reduceMotion)
    }

    /// The existing workspace dialog, over Settings; closing it returns here.
    private func open(_ item: WorkspaceSheet) {
        guard let navigation = navigationController, navigation.presentedViewController == nil else { return }
        navigation.present(UIKitHosting.workspaceDialog(model: model, item), animated: false)
    }

    private func tapClickerSecret(_ button: UIButton) {
        if CaperClickerEngine.isEasterEggUnlocked {
            openClicker()
            return
        }
        clickerTaps += 1
        if clickerTaps >= 3 {
            clickerTaps = 0
            clickerHint.text = nil
            clickerHint.isHidden = true
            CaperClickerEngine.isEasterEggUnlocked = true
            button.tintColor = UIColor(CaperTheme.green).withAlphaComponent(0.72)
            button.accessibilityLabel = "Open Caper Clicker"
            openClicker()
        } else {
            clickerHint.text = clickerTaps == 1 ? "psst…" : "one more…"
            clickerHint.isHidden = false
        }
    }

    private func openClicker() {
        guard let navigation = navigationController, navigation.presentedViewController == nil else { return }
        let host = UIHostingController(rootView: CaperClickerView(model: model) { [weak navigation] in
            navigation?.dismiss(animated: !CaperAccessibility.reduceMotion)
        })
        host.modalPresentationStyle = .pageSheet
        navigation.present(host, animated: !CaperAccessibility.reduceMotion)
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
