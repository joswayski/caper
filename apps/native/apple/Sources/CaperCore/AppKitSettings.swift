#if os(macOS)
import AppKit
import Observation
import ServiceManagement
import SwiftUI

/// "Keep Caper running when the window closes": a per-device setting, on by
/// default. On, closing the window hides it as Mac apps do, so a call and
/// notifications carry on and the Dock icon brings it back; off, closing it
/// quits. Windows and Linux keep the same setting (caper_client::background).
@MainActor @Observable public final class DesktopWindowSettings {
    public static let shared = DesktopWindowSettings()
    static let key = "keep-running-when-closed-v1"
    public static let title = "Keep Caper running when the window closes"
    static let detail = "Hides the window when closed so calls and notifications keep running — click Caper in the Dock to reopen it. Turn off to quit when closing the window."
    @ObservationIgnored private let defaults: UserDefaults
    public var keepRunning: Bool {
        didSet { defaults.set(keepRunning, forKey: Self.key) }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        keepRunning = defaults.object(forKey: Self.key) as? Bool ?? true
    }
}

/// One Settings window shares the shipping preferences and release history.
/// The development host passes no login item or updater, so it never registers
/// one or installs an update.
@MainActor public final class AppKitSettingsPresenter: NSObject, NSWindowDelegate {
    private let model: AppModel
    private let loginItem: CaperLoginItem?
    private let updater: AppUpdater?
    private let title: String
    private var window: NSWindow?
    private var outsideClick: Any?
    private weak var previousWindow: NSWindow?
    private weak var previousResponder: NSResponder?
    private var previousContext: String?
    private var focusContext: String { "\(model.chat.editingContext):\(model.chat.threadRootID ?? "channel")" }

    public init(model: AppModel, loginItem: CaperLoginItem? = nil, updater: AppUpdater? = nil,
                title: String = "Caper Settings — AppKit development") {
        self.model = model; self.loginItem = loginItem; self.updater = updater; self.title = title
        super.init()
    }

    public var canOpenWhatsNew: Bool { !model.whatsNew.workspaceModalOpen || model.whatsNew.settingsOpen }

    public func show(from parent: NSWindow?) {
        // Do not transfer or acknowledge an already-presented main-window sheet.
        if model.whatsNew.presentation != nil && !model.whatsNew.settingsOpen {
            (parent?.attachedSheet ?? parent)?.makeKeyAndOrderFront(nil)
            return
        }
        if window?.isVisible != true {
            previousWindow = parent
            previousResponder = parent?.firstResponder
            previousContext = focusContext
        }
        let parityMode = ProcessInfo.processInfo.environment["CAPER_TEST_MODE"] == "parity"
        let useSheet = !parityMode && parent != nil && parent?.attachedSheet == nil
        if window == nil {
            let window = AppKitSettingsSheetWindow(
                contentRect: NSRect(x: 0, y: 0, width: 760, height: 600),
                styleMask: useSheet ? [.titled] : [.titled, .closable],
                backing: .buffered,
                defer: false
            )
            window.title = title
            window.identifier = AppKitWhatsNew.settingsWindowID
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: CaperThemeStore.shared.active.isLight ? .aqua : .darkAqua)
            window.backgroundColor = CaperThemeStore.baseColor
            window.delegate = self
            window.onCancel = { [weak self] in self?.cancel() }
            let loginItem = loginItem ?? CaperLoginItem(available: false, status: { .notRegistered }, register: {}, unregister: {})
            window.contentViewController = AppKitSettingsController(
                model: model,
                whatsNew: model.whatsNew,
                loginItem: loginItem,
                updater: updater,
                onClose: { [weak self] in self?.dismiss() }
            )
            window.setContentSize(NSSize(width: 760, height: 600))
            window.center()
            self.window = window
        }
        // Rebuilt on next open; visibility owns the release-note presentation gate.
        model.whatsNew.settingsOpen = true
        (window?.contentViewController as? AppKitSettingsController)?.refreshLoginItem()
        guard let window else { return }
        if useSheet, let parent {
            if window.sheetParent == nil {
                parent.beginSheet(window) { [weak self] _ in
                    self?.handleDismissed()
                }
                // A click on the window behind closes Settings like Escape, as
                // web and Windows close it on a click outside. A release sheet
                // over Settings closes first, through its own monitor.
                outsideClick = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { [weak self, weak window] event in
                    guard let self, let window, let parent = window.sheetParent, event.window === parent,
                          self.windowShouldClose(window) else { return event }
                    self.cancel()
                    return nil
                }
            }
        } else {
            window.makeKeyAndOrderFront(nil)
        }
    }

    public func dismiss() {
        guard let window else { return }
        guard windowShouldClose(window) else { return }
        if let parent = window.sheetParent {
            parent.endSheet(window)
            window.orderOut(nil)
        } else {
            window.close()
        }
    }

    /// Escape leaves an open sub-page (Notifications, Privacy, Edit profile,
    /// Audio test) for Settings, then closes Settings.
    private func cancel() {
        if (window?.contentViewController as? AppKitSettingsController)?.cancelPage() == true { return }
        dismiss()
    }

    public func openWhatsNew(from parent: NSWindow?) {
        guard canOpenWhatsNew else { return }
        let owner = model.whatsNew.settingsOpen ? window : parent
        (owner?.attachedSheet ?? owner)?.makeKeyAndOrderFront(nil)
        guard model.whatsNew.presentation == nil else { return }
        model.whatsNew.open()
    }

    public func windowShouldClose(_ sender: NSWindow) -> Bool {
        // Escape/Done dismisses the nested sheet first, preserving its explicit
        // acknowledgment. Command-W must not reparent it onto the workspace.
        sender.attachedSheet == nil && model.whatsNew.presentation == nil
    }

    public func windowWillClose(_ notification: Notification) {
        handleDismissed()
    }

    private func handleDismissed() {
        guard window != nil || model.whatsNew.settingsOpen || outsideClick != nil else { return }
        let restore = window?.isKeyWindow == true || window?.sheetParent != nil
        if let outsideClick { NSEvent.removeMonitor(outsideClick); self.outsideClick = nil }
        model.whatsNew.settingsOpen = false
        if let closed = window {
            closed.delegate = nil
            (closed.contentViewController as? AppKitSettingsController)?.teardown()
            closed.contentViewController = nil
            self.window = nil
        }
        let context = previousContext
        let responder = previousResponder as? NSView
        let parent = previousWindow
        previousResponder = nil; previousWindow = nil; previousContext = nil
        DispatchQueue.main.async { [weak self, weak responder, weak parent] in
            guard let self, restore, NSApp.isActive, let parent, parent.isVisible,
                  self.window?.isVisible != true, context == self.focusContext,
                  !self.model.whatsNew.workspaceModalOpen, parent.attachedSheet == nil,
                  NSApp.keyWindow == nil || NSApp.keyWindow === parent,
                  let responder, responder.window === parent, !responder.isHiddenOrHasHiddenAncestor else { return }
            parent.makeKeyAndOrderFront(nil)
            parent.makeFirstResponder(responder)
        }
    }
}

@MainActor private final class AppKitSettingsSheetWindow: NSWindow {
    var onCancel: (() -> Void)?
    override func cancelOperation(_ sender: Any?) { onCancel?() }
}

/// Clickable miniature app preview card for choosing Obsidian (Dark) or Paper (Light).
@MainActor private final class AppKitThemePresetCard: NSView, HoverSyncing {
    private let preset: CaperThemeDocument
    private let onSelect: () -> Void
    private var hovered = false
    private var pressed = false
    private var tracking: NSTrackingArea?
    /// Focus that Tab or VoiceOver gave, as web's `:focus-visible`. The window
    /// focuses the first card when Settings opens; that draws no ring, so
    /// only the selected card reads as chosen.
    private var focusVisible = false

    var isSelected = false {
        didSet {
            if oldValue != isSelected {
                setAccessibilitySelected(isSelected)
                setAccessibilityValue(isSelected ? 1 : 0)
                needsDisplay = true
            }
        }
    }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { KeyboardTabOrder.keyboardFocusAllowed }
    override var canBecomeKeyView: Bool { acceptsFirstResponder && !isHiddenOrHasHiddenAncestor && window != nil }

    init(preset: CaperThemeDocument, onSelect: @escaping () -> Void) {
        self.preset = preset
        self.onSelect = onSelect
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        setAccessibilityElement(true)
        setAccessibilityRole(.radioButton)
        setAccessibilityLabel(preset.name)
        setAccessibilityValue(0)
        setAccessibilityIdentifier("appearance-theme-\(preset.id)")
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 102),
        ])
        NotificationCenter.default.addObserver(self, selector: #selector(handleThemeChange),
                                               name: CaperThemeStore.didChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func handleThemeChange() { needsDisplay = true }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
        syncHover()
    }

    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); syncHover() }
    override func viewDidHide() { super.viewDidHide(); setHovered(false) }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .pointingHand) }

    override func mouseEntered(with event: NSEvent) {
        guard AppKitKit.windowActive(window) else { return }
        setHovered(true)
    }
    override func mouseExited(with event: NSEvent) { setHovered(false); pressed = false }
    func syncHover() {
        let next = AppKitKit.windowActive(window) && pointerIsOver
        setHovered(next)
    }
    private func setHovered(_ value: Bool) {
        guard hovered != value else { return }
        hovered = value
        HoverSync.noteHover(self, value)
        needsDisplay = true
    }
    override func mouseDown(with event: NSEvent) { pressed = true; needsDisplay = true }
    override func mouseUp(with event: NSEvent) {
        let inside = bounds.contains(convert(event.locationInWindow, from: nil))
        pressed = false
        needsDisplay = true
        if inside { onSelect() }
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 48 {
            KeyboardTabOrder.step(in: window, forward: !event.modifierFlags.contains(.shift), from: self)
            return
        }
        if [36, 49, 76].contains(event.keyCode) {
            onSelect()
            return
        }
        super.keyDown(with: event)
    }

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        focusVisible = NSApp.currentEvent?.type == .keyDown
        needsDisplay = true
        return ok
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        focusVisible = false
        needsDisplay = true
        return ok
    }

    override func accessibilityPerformPress() -> Bool {
        onSelect()
        return true
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let isLight = CaperThemeStore.shared.active.isLight
        let focused = focusVisible && window?.firstResponder === self && window?.isKeyWindow == true
        let cardRect = bounds.insetBy(dx: 2, dy: 2)
        let cardPath = NSBezierPath(roundedRect: cardRect, xRadius: CaperTheme.Radius.card, yRadius: CaperTheme.Radius.card)

        var fill = pressed ? AppKitKit.composer : AppKitKit.raised
        if hovered && !pressed {
            fill = fill.blended(withFraction: isLight ? 0.04 : 0.08, of: isLight ? .black : .white) ?? fill
        }
        fill.setFill()
        cardPath.fill()

        if isSelected {
            let haloRect = bounds.insetBy(dx: 0.75, dy: 0.75)
            let haloPath = NSBezierPath(roundedRect: haloRect, xRadius: CaperTheme.Radius.card + 1, yRadius: CaperTheme.Radius.card + 1)
            AppKitKit.terracottaBright.withAlphaComponent(0.26).setStroke()
            haloPath.lineWidth = 3
            haloPath.stroke()
        }

        let borderColor: NSColor = isSelected
            ? AppKitKit.terracottaBright
            : hovered
                ? AppKitKit.border.blended(withFraction: isLight ? 0.16 : 0.22, of: isLight ? .black : .white) ?? AppKitKit.border
                : AppKitKit.border
        borderColor.setStroke()
        cardPath.lineWidth = isSelected ? 1.5 : 1
        cardPath.stroke()
        // Keyboard focus: a dashed inner ring, distinct from the selected border.
        if focused {
            let ring = NSBezierPath(roundedRect: cardRect.insetBy(dx: 3, dy: 3), xRadius: CaperTheme.Radius.card - 3, yRadius: CaperTheme.Radius.card - 3)
            ring.lineWidth = 1.5; ring.setLineDash([4, 3], count: 2, phase: 0)
            AppKitKit.terracottaBright.setStroke(); ring.stroke()
        }

        // Miniature Caper preview swatch
        let swatchRect = NSRect(x: cardRect.minX + 10, y: cardRect.minY + 10, width: cardRect.width - 20, height: 54)
        let frameColor = CaperThemeStore.nsColor(fromHex: preset.surfaces.frame) ?? .black
        let sidebarColor = CaperThemeStore.nsColor(fromHex: preset.surfaces.sidebar) ?? frameColor
        let convoColor = CaperThemeStore.nsColor(fromHex: preset.surfaces.conversation) ?? frameColor
        let brandColor = CaperThemeStore.nsColor(fromHex: preset.brand.caper) ?? AppKitKit.terracotta
        let primaryText = CaperThemeStore.nsColor(fromHex: preset.text.primary) ?? .white
        let mutedText = CaperThemeStore.nsColor(fromHex: preset.text.muted) ?? .gray
        let actionColor = CaperThemeStore.nsColor(fromHex: preset.action.primary) ?? primaryText

        let swatchPath = NSBezierPath(roundedRect: swatchRect, xRadius: CaperTheme.Radius.item, yRadius: CaperTheme.Radius.item)
        frameColor.setFill()
        swatchPath.fill()
        NSColor(srgbRed: 0.5, green: 0.5, blue: 0.5, alpha: 0.24).setStroke()
        swatchPath.lineWidth = 1
        swatchPath.stroke()

        let inner = swatchRect.insetBy(dx: 6, dy: 6)
        let sidebarW = floor(inner.width * 0.28)
        let sidebarRect = NSRect(x: inner.minX, y: inner.minY, width: sidebarW, height: inner.height)
        let convoRect = NSRect(x: sidebarRect.maxX + 5, y: inner.minY, width: inner.width - sidebarW - 5, height: inner.height)

        sidebarColor.setFill()
        NSBezierPath(roundedRect: sidebarRect, xRadius: CaperTheme.Radius.small, yRadius: CaperTheme.Radius.small).fill()
        convoColor.setFill()
        NSBezierPath(roundedRect: convoRect, xRadius: CaperTheme.Radius.small, yRadius: CaperTheme.Radius.small).fill()

        func drawBar(_ rect: NSRect, color: NSColor, alpha: CGFloat = 0.72) {
            color.withAlphaComponent(alpha).setFill()
            NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2).fill()
        }

        let sbPad: CGFloat = 5
        let sbW = max(6, sidebarRect.width - sbPad * 2)
        drawBar(NSRect(x: sidebarRect.minX + sbPad, y: sidebarRect.minY + 6, width: sbW * 0.78, height: 4.5), color: brandColor, alpha: 0.9)
        drawBar(NSRect(x: sidebarRect.minX + sbPad, y: sidebarRect.minY + 15, width: sbW * 0.56, height: 4.5), color: mutedText)
        drawBar(NSRect(x: sidebarRect.minX + sbPad, y: sidebarRect.minY + 24, width: sbW * 0.66, height: 4.5), color: mutedText)

        let cvPad: CGFloat = 6
        let cvW = max(12, convoRect.width - cvPad * 2)
        drawBar(NSRect(x: convoRect.minX + cvPad, y: convoRect.minY + 6, width: cvW * 0.68, height: 4.5), color: primaryText, alpha: 0.78)
        drawBar(NSRect(x: convoRect.minX + cvPad, y: convoRect.minY + 14.5, width: cvW * 0.48, height: 4.5), color: mutedText, alpha: 0.68)
        let pillRect = NSRect(x: convoRect.maxX - cvPad - 26, y: convoRect.maxY - cvPad - 8.5, width: 26, height: 8.5)
        drawBar(pillRect, color: actionColor, alpha: 1)

        // Footer label row
        let titleAttrs: [NSAttributedString.Key: Any] = [
            .font: AppKitKit.font(13, weight: .bold),
            .foregroundColor: AppKitKit.text,
        ]
        let titleStr = NSAttributedString(string: preset.name, attributes: titleAttrs)
        let metaY = swatchRect.maxY + 9
        titleStr.draw(at: NSPoint(x: cardRect.minX + 12, y: metaY))
    }
}

/// Sidebar-navigated Settings window: Account, Appearance, Notifications,
/// Voice & audio (with embedded audio controls and unified microphone studio),
/// Privacy, System, and About. Sub-pages (Edit profile, diagnostics) open
/// inside this window and Escape returns here.
@MainActor private final class AppKitSettingsController: NSViewController {
    private enum Category: Int, CaseIterable {
        case account, appearance, notifications, voice, privacy, system, about

        var title: String {
            switch self {
            case .account: return "Account"
            case .appearance: return "Appearance"
            case .notifications: return NotificationLabels.notifications
            case .voice: return "Voice & audio"
            case .privacy: return "Privacy"
            case .system: return "System"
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
            case .system: return "desktopcomputer"
            case .about: return "info.circle"
            }
        }

        var requiresAccount: Bool {
            switch self {
            case .account, .notifications, .privacy: return true
            case .appearance, .voice, .system, .about: return false
            }
        }
    }

    private let model: AppModel
    private let whatsNew: WhatsNewModel
    private let loginItem: CaperLoginItem
    private let updater: AppUpdater?
    private let onClose: () -> Void
    private let voiceMessages = VoiceMessageSettings.shared
    private let closing = DesktopWindowSettings.shared
    private let themeStore = CaperThemeStore.shared
    private let observation = AppKitObservation()

    private var activeCategory: Category = .account
    private var navButtons: [Category: AppKitKitButton] = [:]
    private var categoryPanes: [Category: NSView] = [:]
    private let sidebarView = NSView()
    private let sidebarDivider = NSView()
    private let sidebarFooterRule = AppKitKit.divider()
    private let paneContainer = NSView()
    /// Privacy and Terms, pinned to the About pane's bottom edge level with Log out.
    private var aboutLegalLinks: NSView?

    private lazy var header = AppKitDialogHeader(title: "Settings", closeLabel: "Close settings") { [weak self] in self?.onClose() }
    private var obsidianCard: AppKitThemePresetCard?
    private var paperCard: AppKitThemePresetCard?
    private let dateFormat = CaperDateFormatStore.shared
    /// This device's date order, each choice showing today in it.
    private var dateChoices: [AppKitKitChoiceRow] = []
    private var dateRows: NSStackView?
    private var listedDates: [CaperDateFormat] = []
    /// This device's clock, each choice showing 1:45 PM today in it.
    private var timeChoices: [AppKitKitChoiceRow] = []
    private var timeRows: NSStackView?
    private var listedTimes: [CaperTimeFormat] = []

    private var launch: AppKitKitSwitchRow?
    private var startupNotes: NSStackView?
    private var keepRunning: AppKitKitSwitchRow?
    private var sendOnStop: AppKitKitSwitchRow?
    private var status: NSTextField?
    private var check: AppKitKitButton?

    private var avatar: AppKitAvatar?
    private var profileName: NSTextField?
    private var profileUsername: NSTextField?
    private var typingStatus: AppKitTypingStatusSettings?
    private var notificationsPaneView: AppKitNotificationsPane?
    private var audioStudio: AppKitAudioStudioView?
    private var connection: AppKitKitButton?
    private var diagnostics: AppKitKitButton?
    private var privacyPaneView: AppKitPrivacyPane?
    private lazy var logOut = AppKitKitButton("Log out", kind: .navDestructive, icon: "rectangle.portrait.and.arrow.right") { [weak self] in
        guard let self else { return }
        let model = self.model
        self.onClose()
        Task { await model.logout() }
    }
    private var shellView: NSView!
    private var scroll: NSScrollView!
    private var page: NSView?
    private var profile: AppKitProfilePresentation?
    private var aboutCaper: AppKitSquishyCaperView?

    init(model: AppModel, whatsNew: WhatsNewModel, loginItem: CaperLoginItem, updater: AppUpdater?, onClose: @escaping () -> Void) {
        self.model = model; self.whatsNew = whatsNew; self.loginItem = loginItem; self.updater = updater; self.onClose = onClose
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    isolated deinit {
        observation.stop()
        NotificationCenter.default.removeObserver(self)
        typingStatus?.stop()
        audioStudio?.stop()
        aboutCaper?.isActive = false
    }

    private var controls: DesktopUpdateControls { updater?.controls ?? DesktopUpdateControls() }

    private static func section(_ title: String, _ rows: [NSView]) -> NSStackView {
        let stack = AppKitKit.stack([AppKitKit.label(title, size: 12, weight: .bold, color: AppKitKit.muted, selectable: true)] + rows, spacing: 12)
        for child in stack.arrangedSubviews where !(child is NSButton) && !(child is NSTextField) {
            AppKitKit.fillWidth(child, of: stack)
        }
        return stack
    }

    private static func row(_ views: [NSView]) -> NSStackView {
        let row = NSStackView(views: views); row.orientation = .horizontal; row.spacing = 8; return row
    }

    private func buildPane(for category: Category) -> NSView {
        switch category {
        case .account:
            let avatar = AppKitAvatar()
            avatar.translatesAutoresizingMaskIntoConstraints = false
            avatar.widthAnchor.constraint(equalToConstant: 44).isActive = true
            avatar.heightAnchor.constraint(equalToConstant: 44).isActive = true
            let profileName = AppKitKit.label("", size: 15, weight: .bold, wraps: false, selectable: true)
            let profileUsername = AppKitKit.label("", size: 12, color: AppKitKit.muted, wraps: false, selectable: true)
            let editProfile = AppKitKitButton("Edit profile") { [weak self] in self?.openProfile() }
            let names = AppKitKit.stack([profileName, profileUsername], spacing: 2)
            let profileSpacer = NSView()
            profileSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
            editProfile.setContentHuggingPriority(.required, for: .horizontal)
            editProfile.setAccessibilityIdentifier("settings-edit-profile")
            let identity = Self.row([avatar, names, profileSpacer, editProfile])
            identity.spacing = 12
            identity.alignment = .centerY
            identity.setAccessibilityElement(true); identity.setAccessibilityRole(.group); identity.setAccessibilityIdentifier("settings-profile")
            let profileCard = AppKitSettingsCard(content: identity)
            let typingStatus = AppKitTypingStatusSettings(model: model)
            typingStatus.start()
            self.avatar = avatar
            self.profileName = profileName
            self.profileUsername = profileUsername
            self.typingStatus = typingStatus
            return AppKitKit.stack([
                Self.section("Profile", [profileCard]),
                Self.section("Typing status", [typingStatus.card]),
            ], spacing: 20)

        case .appearance:
            let appearanceNote = AppKitKit.label("Choose how Caper looks on this device.", size: 12, color: AppKitKit.muted, selectable: true)
            let obsidianCard = AppKitThemePresetCard(preset: .obsidian) { [weak self] in
                self?.themeStore.selectPreset("obsidian")
            }
            let paperCard = AppKitThemePresetCard(preset: .paper) { [weak self] in
                self?.themeStore.selectPreset("paper")
            }
            self.obsidianCard = obsidianCard
            self.paperCard = paperCard
            let themeCards = NSStackView(views: [obsidianCard, paperCard])
            themeCards.orientation = .horizontal
            themeCards.distribution = .fillEqually
            themeCards.spacing = 10
            themeCards.translatesAutoresizingMaskIntoConstraints = false
            let dateChoices = CaperDateFormat.allCases.map { format in
                let row = AppKitKitChoiceRow(title: format.title, detail: format.settingsDetail()) { [weak self] in self?.dateFormat.select(format) }
                row.setAccessibilityIdentifier("date-format-\(format.rawValue)")
                return row
            }
            let timeChoices = CaperTimeFormat.allCases.map { format in
                let row = AppKitKitChoiceRow(title: format.title, detail: format.settingsDetail()) { [weak self] in self?.dateFormat.selectTime(format) }
                row.setAccessibilityIdentifier("time-format-\(format.rawValue)")
                return row
            }
            let dateRows = AppKitKit.stack([], spacing: 2)
            dateRows.setAccessibilityElement(true); dateRows.setAccessibilityRole(.radioGroup); dateRows.setAccessibilityLabel("Date format")
            let timeRows = AppKitKit.stack([], spacing: 2)
            timeRows.setAccessibilityElement(true); timeRows.setAccessibilityRole(.radioGroup); timeRows.setAccessibilityLabel("Time format")
            self.dateChoices = dateChoices
            self.dateRows = dateRows
            self.listedDates = []
            self.timeChoices = timeChoices
            self.timeRows = timeRows
            self.listedTimes = []
            return AppKitKit.stack([
                Self.section("Appearance", [appearanceNote, themeCards]),
                AppKitKit.divider(),
                Self.section("Date format", [dateRows]),
                AppKitKit.divider(),
                Self.section("Time format", [AppKitKit.label(CaperTimeFormat.settingsNote, size: 12, color: AppKitKit.muted, selectable: true), timeRows]),
            ], spacing: 18)

        case .notifications:
            let pane = AppKitNotificationsPane(model: model)
            notificationsPaneView = pane
            return AppKitKit.stack([pane], spacing: 18)

        case .voice:
            let audioStudio = AppKitAudioStudioView(voice: model.voice, debugEnabled: model.account?.debugEnabled == true)
            let sendOnStop = AppKitKitSwitchRow(title: VoiceMessage.sendOnStopTitle, detail: VoiceMessage.sendOnStopDetail,
                                                identifier: "voice-messages-send-on-stop") { [weak self] on in self?.voiceMessages.sendOnStop = on }
            let connection = AppKitKitButton("Connection details") { [weak self] in
                guard let self else { return }
                self.showPage(AppKitAudioDiagnostics(voice: self.model.voice, kind: .connection, close: { [weak self] in self?.closePage() }))
            }
            let diagnostics = AppKitKitButton("Audio diagnostics") { [weak self] in
                guard let self, self.model.account?.debugEnabled == true else { return }
                self.showPage(AppKitAudioDiagnostics(voice: self.model.voice, kind: .processing, close: { [weak self] in self?.closePage() }))
            }
            self.audioStudio = audioStudio
            self.sendOnStop = sendOnStop
            self.connection = connection
            self.diagnostics = diagnostics
            return AppKitKit.stack([
                Self.section("Voice & audio", [audioStudio]),
                AppKitKit.divider(),
                Self.section("Voice messages", [sendOnStop]),
                Self.row([connection, diagnostics]),
            ], spacing: 18)

        case .system:
            let launch = AppKitKitSwitchRow(title: "Launch at login", detail: "Automatically open Caper when you sign in to your computer.",
                                            identifier: "launch-at-login") { [weak self] on in self?.loginItem.setEnabled(on) }
            let startupNotes = AppKitKit.stack([], spacing: 8)
            let keepRunning = AppKitKitSwitchRow(title: DesktopWindowSettings.title, detail: DesktopWindowSettings.detail,
                                                 identifier: "keep-running-when-closed") { [weak self] on in self?.closing.keepRunning = on }
            self.launch = launch
            self.startupNotes = startupNotes
            self.keepRunning = keepRunning
            return AppKitKit.stack([
                Self.section("System", [launch, startupNotes, keepRunning]),
            ], spacing: 18)

        case .privacy:
            let pane = AppKitPrivacyPane(model: model)
            privacyPaneView = pane
            return AppKitKit.stack([pane], spacing: 18)

        case .about:
            let version = NSStackView()
            version.orientation = .horizontal; version.spacing = 4
            // Built once, so its "Copied" feedback and keyboard focus survive renders.
            version.addArrangedSubview(appKitVersionControl())
            let check = AppKitKitButton("Check for updates") { [weak self] in self?.controls.check?() }
            check.minimumHeight = 30
            check.setAccessibilityIdentifier("check-for-updates")
            let notes = AppKitKitButton("What’s new", kind: .plain) { [weak self] in self?.whatsNew.open() }
            notes.minimumHeight = 30
            notes.setAccessibilityIdentifier("open-whats-new")
            let status = AppKitKit.label("", size: 12, color: AppKitKit.muted, selectable: true)
            let clicker = AppKitKitButton("Caper Clicker", kind: .plain) { [weak self] in
                guard let self else { return }
                self.showPage(AppKitCaperClickerView(model: self.model) { [weak self] in self?.closePage() })
            }
            clicker.minimumHeight = 30
            clicker.setAccessibilityIdentifier("about-caper-clicker")
            let buttons = Self.row([check, notes, clicker])
            buttons.alignment = .centerY
            let privacyLink = AppKitKitLink("Privacy", url: PrivacySettings.privacyURL, color: AppKitKit.muted, help: nil)
            privacyLink.setAccessibilityIdentifier("about-privacy-link")
            let termsLink = AppKitKitLink("Terms", url: PrivacySettings.termsURL, color: AppKitKit.muted, help: nil)
            termsLink.setAccessibilityIdentifier("about-terms-link")
            let legalLinks = Self.row([privacyLink, termsLink])
            legalLinks.spacing = 24
            legalLinks.translatesAutoresizingMaskIntoConstraints = false
            aboutLegalLinks = legalLinks
            if let shell = shellView, let scroll = self.scroll {
                shell.addSubview(legalLinks)
                NSLayoutConstraint.activate([
                    legalLinks.centerXAnchor.constraint(equalTo: scroll.centerXAnchor),
                    legalLinks.centerYAnchor.constraint(equalTo: logOut.centerYAnchor),
                ])
            }
            let aboutCaper = AppKitSquishyCaperView()
            aboutCaper.translatesAutoresizingMaskIntoConstraints = false
            aboutCaper.isActive = false
            aboutCaper.onReportSquishes = { [weak model] squishes, flings in
                model?.reportSquishes(squishes: squishes, flings: flings)
            }
            self.check = check
            self.status = status
            self.aboutCaper = aboutCaper
            let aboutHeading = AppKitKit.label("About", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true)
            let aboutCaperWrap = NSView()
            aboutCaperWrap.translatesAutoresizingMaskIntoConstraints = false
            aboutCaperWrap.addSubview(aboutCaper)
            NSLayoutConstraint.activate([
                aboutCaper.centerXAnchor.constraint(equalTo: aboutCaperWrap.centerXAnchor),
                aboutCaper.topAnchor.constraint(equalTo: aboutCaperWrap.topAnchor, constant: 24),
                aboutCaper.bottomAnchor.constraint(equalTo: aboutCaperWrap.bottomAnchor, constant: -12),
                aboutCaper.widthAnchor.constraint(equalToConstant: 120),
                aboutCaper.heightAnchor.constraint(equalToConstant: 120),
            ])
            let about = AppKitKit.stack([aboutHeading, version, buttons, status, aboutCaperWrap], spacing: 12)
            AppKitKit.fillWidth(aboutCaperWrap, of: about)
            return AppKitKit.stack([about], spacing: 18)
        }
    }

    private func ensurePane(for category: Category) -> NSView {
        if let existing = categoryPanes[category] { return existing }
        let pane = buildPane(for: category)
        if let stack = pane as? NSStackView {
            for child in stack.arrangedSubviews where !(child is NSButton) && !(child is NSTextField) {
                AppKitKit.fillWidth(child, of: stack)
            }
        }
        pane.translatesAutoresizingMaskIntoConstraints = false
        paneContainer.addSubview(pane)
        NSLayoutConstraint.activate([
            pane.leadingAnchor.constraint(equalTo: paneContainer.leadingAnchor),
            pane.trailingAnchor.constraint(equalTo: paneContainer.trailingAnchor),
            pane.topAnchor.constraint(equalTo: paneContainer.topAnchor),
            pane.bottomAnchor.constraint(lessThanOrEqualTo: paneContainer.bottomAnchor),
        ])
        categoryPanes[category] = pane
        return pane
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 760, height: 600))
        root.wantsLayer = true
        root.layer?.backgroundColor = AppKitKit.surface.cgColor
        header.close.setAccessibilityIdentifier("close-settings")
        paneContainer.translatesAutoresizingMaskIntoConstraints = false

        // Left navigation sidebar
        sidebarView.translatesAutoresizingMaskIntoConstraints = false
        sidebarView.wantsLayer = true
        sidebarView.layer?.backgroundColor = CaperThemeStore.sidebarColor.cgColor
        sidebarDivider.translatesAutoresizingMaskIntoConstraints = false
        sidebarDivider.wantsLayer = true
        sidebarDivider.layer?.backgroundColor = AppKitKit.border.cgColor

        let navStack = AppKitKit.stack([], spacing: 3)
        for cat in Category.allCases {
            let btn = AppKitKitButton(cat.title, kind: .nav, icon: cat.icon) { [weak self] in
                self?.selectCategory(cat)
            }
            btn.alignment = .left
            btn.minimumHeight = 36
            btn.fillsWidth = true
            btn.setAccessibilityIdentifier("settings-tab-\(cat.title.lowercased().replacingOccurrences(of: " ", with: "-"))")
            navButtons[cat] = btn
            navStack.addArrangedSubview(btn)
            AppKitKit.fillWidth(btn, of: navStack)
        }
        logOut.setAccessibilityIdentifier("log-out")
        logOut.alignment = .left
        logOut.minimumHeight = 36
        logOut.fillsWidth = true
        sidebarView.addSubview(navStack)
        sidebarView.addSubview(sidebarFooterRule)
        sidebarView.addSubview(logOut)
        NSLayoutConstraint.activate([
            sidebarView.widthAnchor.constraint(equalToConstant: 196),
            navStack.leadingAnchor.constraint(equalTo: sidebarView.leadingAnchor, constant: 10),
            navStack.trailingAnchor.constraint(equalTo: sidebarView.trailingAnchor, constant: -10),
            navStack.topAnchor.constraint(equalTo: sidebarView.topAnchor, constant: 12),
            sidebarFooterRule.leadingAnchor.constraint(equalTo: sidebarView.leadingAnchor, constant: 10),
            sidebarFooterRule.trailingAnchor.constraint(equalTo: sidebarView.trailingAnchor, constant: -10),
            sidebarFooterRule.bottomAnchor.constraint(equalTo: logOut.topAnchor, constant: -10),
            logOut.leadingAnchor.constraint(equalTo: sidebarView.leadingAnchor, constant: 10),
            logOut.trailingAnchor.constraint(equalTo: sidebarView.trailingAnchor, constant: -10),
            logOut.bottomAnchor.constraint(equalTo: sidebarView.bottomAnchor, constant: -12),
        ])

        let scroll = appKitKitScroll(paneContainer, insets: NSEdgeInsets(top: 20, left: 24, bottom: 24, right: 24))
        self.scroll = scroll
        scroll.setAccessibilityIdentifier("desktop-settings")

        let shell = NSView()
        shell.translatesAutoresizingMaskIntoConstraints = false
        shell.addSubview(sidebarView)
        shell.addSubview(sidebarDivider)
        shell.addSubview(scroll)
        NSLayoutConstraint.activate([
            sidebarView.leadingAnchor.constraint(equalTo: shell.leadingAnchor),
            sidebarView.topAnchor.constraint(equalTo: shell.topAnchor),
            sidebarView.bottomAnchor.constraint(equalTo: shell.bottomAnchor),
            sidebarDivider.leadingAnchor.constraint(equalTo: sidebarView.trailingAnchor),
            sidebarDivider.topAnchor.constraint(equalTo: shell.topAnchor),
            sidebarDivider.bottomAnchor.constraint(equalTo: shell.bottomAnchor),
            sidebarDivider.widthAnchor.constraint(equalToConstant: 1),
            scroll.leadingAnchor.constraint(equalTo: sidebarDivider.trailingAnchor),
            scroll.trailingAnchor.constraint(equalTo: shell.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: shell.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: shell.bottomAnchor),
        ])
        shellView = shell

        root.addSubview(header)
        root.addSubview(shell)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: root.leadingAnchor), header.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            header.topAnchor.constraint(equalTo: root.topAnchor),
            shell.leadingAnchor.constraint(equalTo: root.leadingAnchor), shell.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            shell.topAnchor.constraint(equalTo: header.bottomAnchor), shell.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
        view = root
        activeCategory = model.account != nil ? .account : .appearance
        applyCategoryVisibility()
    }

    private func selectCategory(_ next: Category) {
        if activeCategory == .voice && next != .voice {
            audioStudio?.stop()
        }
        activeCategory = next
        render()
        if next == .voice {
            audioStudio?.start()
        }
        scroll.contentView.scroll(to: .zero)
    }

    private func applyCategoryVisibility() {
        let signedIn = model.account != nil
        if !signedIn && activeCategory.requiresAccount {
            activeCategory = .appearance
        }
        _ = ensurePane(for: activeCategory)
        for cat in Category.allCases {
            navButtons[cat]?.isHidden = !signedIn && cat.requiresAccount
            navButtons[cat]?.showsSelection = cat == activeCategory
            categoryPanes[cat]?.isHidden = cat != activeCategory
        }
        logOut.isHidden = !signedIn
        sidebarFooterRule.isHidden = !signedIn
        aboutLegalLinks?.isHidden = activeCategory != .about
        syncAboutCaperActivity()
    }

    private func syncAboutCaperActivity() {
        aboutCaper?.isActive = activeCategory == .about && page == nil && view.window != nil
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        observation.start(reading: { [weak self] in self?.snapshot() }) { [weak self] _ in self?.render() }
        NotificationCenter.default.addObserver(self, selector: #selector(applicationBecameActive),
                                               name: NSApplication.didBecomeActiveNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(handleThemeChange),
                                               name: CaperThemeStore.didChangeNotification, object: nil)
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        refreshLoginItem()
        render()
        if activeCategory == .voice && page == nil {
            audioStudio?.start()
        }
        syncAboutCaperActivity()
        if model.account != nil {
            Task { [model] in await model.loadNotificationSettings() }
            Task { [model] in await model.loadTypingStatus() }
            Task { [model] in
                await model.loadPrivacy()
                await model.refreshBlocks()
            }
        }
    }

    override func viewDidDisappear() {
        super.viewDidDisappear()
        aboutCaper?.isActive = false
    }

    func teardown() {
        observation.stop()
        NotificationCenter.default.removeObserver(self)
        closePage()
        typingStatus?.stop()
        audioStudio?.stop()
        aboutCaper?.isActive = false
    }

    // MARK: Pages

    private func showPage(_ next: NSView) {
        closePage()
        page = next
        next.translatesAutoresizingMaskIntoConstraints = false
        shellView.isHidden = true; header.isHidden = true
        aboutCaper?.isActive = false
        // A page returns to Settings, so its header leads with Back, not ✕.
        (next as? AppKitSettingsDialog)?.header.showBack()
        view.addSubview(next)
        NSLayoutConstraint.activate([
            next.leadingAnchor.constraint(equalTo: view.leadingAnchor), next.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            next.topAnchor.constraint(equalTo: view.topAnchor), next.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        if let focus = (next as? AppKitDialogContent)?.initialFocus { view.window?.makeFirstResponder(focus) }
    }

    private func openProfile() {
        let profile = AppKitProfilePresentation(model: model, close: { [weak self] in self?.closePage() })
        addChild(profile)
        showPage(profile.view)
        self.profile = profile
    }

    /// Back to Settings from a page; nothing when none is open.
    func closePage() {
        audioStudio?.stop()
        guard let page else { return }
        self.page = nil
        if let profile { profile.stop(); profile.removeFromParent(); self.profile = nil }
        page.removeFromSuperview()
        shellView.isHidden = false; header.isHidden = false
        if activeCategory == .voice { audioStudio?.start() }
        syncAboutCaperActivity()
    }

    /// Escape: true when a page was open. The profile editor asks before
    /// discarding changes; a page with a request running stays open.
    func cancelPage() -> Bool {
        if activeCategory == .voice && audioStudio?.hasOpenPopover == true { return true }
        guard let page else { return false }
        if let profile { profile.requestClose() }
        else if (page as? AppKitDialogContent)?.dismissDisabled != true { closePage() }
        return true
    }

    func refreshLoginItem() { loginItem.refresh() }
    @objc private func applicationBecameActive() { loginItem.refresh() }
    @objc private func handleThemeChange() {
        view.layer?.backgroundColor = AppKitKit.surface.cgColor
        sidebarView.layer?.backgroundColor = CaperThemeStore.sidebarColor.cgColor
        sidebarDivider.layer?.backgroundColor = AppKitKit.border.cgColor
        view.window?.backgroundColor = AppKitKit.surface
        view.window?.appearance = NSAppearance(named: themeStore.active.isLight ? .aqua : .darkAqua)
        obsidianCard?.isSelected = themeStore.active.id != "paper"
        paperCard?.isSelected = themeStore.active.id == "paper"
        view.needsDisplay = true
    }

    /// Reads every observed value the window shows.
    private func snapshot() -> [AnyHashable] {
        let c = controls
        return [loginItem.registered, loginItem.available, loginItem.status == .requiresApproval, loginItem.error,
                voiceMessages.sendOnStop, closing.keepRunning, themeStore.active.id, dateFormat.format, dateFormat.timeFormat,
                model.account?.id, model.account?.displayName, model.account?.username, model.account?.avatarId,
                model.account?.avatarAsset, model.account?.debugEnabled, model.doNotDisturb,
                model.voice.phase == .connected, model.voice.phase == .leaving,
                c.isChecking, c.review != nil, c.check != nil, c.lastSuccessfulCheck, c.installedVersion, c.sourceRevision]
    }

    private func render() {
        view.layer?.backgroundColor = AppKitKit.surface.cgColor
        sidebarView.layer?.backgroundColor = CaperThemeStore.sidebarColor.cgColor
        sidebarDivider.layer?.backgroundColor = AppKitKit.border.cgColor
        let account = model.account
        applyCategoryVisibility()
        if categoryPanes[.appearance] != nil, let dateRows, let timeRows {
            obsidianCard?.isSelected = themeStore.active.id != "paper"
            paperCard?.isSelected = themeStore.active.id == "paper"
            let nextDates = CaperDateFormat.allCases.filter { $0.isListed(selected: dateFormat.format) }
            if nextDates != listedDates {
                listedDates = nextDates
                dateRows.arrangedSubviews.forEach { $0.removeFromSuperview() }
                for (format, row) in zip(CaperDateFormat.allCases, dateChoices) where nextDates.contains(format) {
                    dateRows.addArrangedSubview(row)
                    AppKitKit.fillWidth(row, of: dateRows)
                }
            }
            for (format, row) in zip(CaperDateFormat.allCases, dateChoices) {
                row.isSelected = format == dateFormat.format
            }
            let nextTimes = CaperTimeFormat.allCases.filter { $0.isListed(selected: dateFormat.timeFormat) }
            if nextTimes != listedTimes {
                listedTimes = nextTimes
                timeRows.arrangedSubviews.forEach { $0.removeFromSuperview() }
                for (format, row) in zip(CaperTimeFormat.allCases, timeChoices) where nextTimes.contains(format) {
                    timeRows.addArrangedSubview(row)
                    AppKitKit.fillWidth(row, of: timeRows)
                }
            }
            for (format, row) in zip(CaperTimeFormat.allCases, timeChoices) {
                row.isSelected = format == dateFormat.timeFormat
            }
        }
        if categoryPanes[.system] != nil, let launch, let startupNotes, let keepRunning {
            launch.isOn = loginItem.registered
            launch.isEnabled = loginItem.available
            startupNotes.arrangedSubviews.forEach { $0.removeFromSuperview() }
            if !loginItem.available {
                startupNotes.addArrangedSubview(AppKitKit.label("Startup registration is disabled in this build.", size: 12, color: AppKitKit.muted, selectable: true))
            }
            if loginItem.status == .requiresApproval {
                startupNotes.addArrangedSubview(AppKitKit.label("Launch at login needs approval in System Settings.", size: 12, color: AppKitKit.muted, selectable: true))
                startupNotes.addArrangedSubview(AppKitKitButton("Open Login Items Settings…") { SMAppService.openSystemSettingsLoginItems() })
            }
            if let error = loginItem.error {
                startupNotes.addArrangedSubview(AppKitKit.label(error, size: 12, color: AppKitKit.error, selectable: true))
                startupNotes.addArrangedSubview(AppKitKitButton("Dismiss startup error") { [weak self] in self?.loginItem.error = nil })
            }
            startupNotes.isHidden = startupNotes.arrangedSubviews.isEmpty
            keepRunning.isOn = closing.keepRunning
        }
        if categoryPanes[.voice] != nil {
            sendOnStop?.isOn = voiceMessages.sendOnStop
            connection?.isHidden = model.voice.phase != .connected
            diagnostics?.isHidden = account?.debugEnabled != true || model.voice.phase != .connected
        }
        if categoryPanes[.account] != nil, let account {
            avatar?.update(account)
            profileName?.stringValue = account.displayName ?? account.username ?? ""
            profileUsername?.stringValue = account.username.map { "@\($0)" } ?? ""
        }
        if categoryPanes[.about] != nil, let status, let check {
            let c = controls
            status.stringValue = c.isChecking ? "Checking for updates…" : c.review != nil ? "An update is available."
                : c.lastSuccessfulCheck != nil ? "Caper is up to date." : ""
            status.isHidden = status.stringValue.isEmpty
            check.isEnabled = c.check != nil && !c.isChecking
        }
    }
}

/// Settings' "Typing status": up to three emoji and the word that replaces
/// "typing" when others see you type ("Rose is yapping…"), under a live
/// preview of the row. Save sends the draft; Reset saves the plain one.
@MainActor private final class AppKitTypingStatusSettings: NSObject, NSTextFieldDelegate, NSPopoverDelegate {
    private let model: AppModel
    private let observation = AppKitObservation()
    private let hint = AppKitKit.label("Add up to 3 emoji or replace “typing” with your own word.", size: 12, color: AppKitKit.muted, selectable: true)
    private let previewArt = NSStackView()
    private let preview = NSStackView()
    private let previewLabel = AppKitKit.label("", size: 12, color: AppKitKit.muted, wraps: false, selectable: true)
    private let chips = NSStackView()
    private lazy var add = AppKitKitButton("Add emoji", icon: "plus") { [weak self] in self?.chooseEmoji() }
    private let verb = AppKitKitField(height: 36)
    private lazy var save = AppKitKitButton("Save", kind: .primary) { [weak self] in
        guard let self else { return }; self.commit(self.draft)
    }
    private lazy var reset = AppKitKitButton("Reset") { [weak self] in self?.commit(.plain) }
    private let notice = AppKitKit.label("Saved.", size: 12, color: AppKitKit.muted, wraps: false, selectable: true)
    private let failure = AppKitKit.label("", size: 12, color: AppKitKit.error, selectable: true)
    private lazy var retry = AppKitKitButton("Try again") { [weak self] in
        guard let self else { return }; Task { [model = self.model] in await model.loadTypingStatus() }
    }
    private var popover: NSPopover?
    private var emojis: [String] = []
    /// The saved status the draft last took up.
    private var shownSaved: TypingStatus?
    private var shownChips: ([String], Bool)?
    private var justSaved = false

    init(model: AppModel) {
        self.model = model
        super.init()
        previewArt.orientation = .horizontal; previewArt.spacing = 2
        previewArt.setAccessibilityElement(false)
        previewArt.setContentHuggingPriority(.required, for: .horizontal)
        previewLabel.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        let previewSpacer = NSView()
        previewSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        preview.addArrangedSubview(previewArt)
        preview.addArrangedSubview(previewLabel)
        preview.addArrangedSubview(previewSpacer)
        preview.orientation = .horizontal; preview.spacing = 7; preview.alignment = .centerY
        preview.setAccessibilityElement(true); preview.setAccessibilityRole(.staticText)
        preview.setAccessibilityIdentifier("typing-status-preview")
        chips.orientation = .horizontal; chips.spacing = 6
        add.setAccessibilityLabel("Add a typing emoji"); add.setAccessibilityIdentifier("typing-status-add")
        verb.placeholderString = "typing"; verb.delegate = self
        verb.setAccessibilityLabel("Custom word"); verb.setAccessibilityIdentifier("typing-status-verb")
        verb.widthAnchor.constraint(equalToConstant: 260).isActive = true
        save.pill = false; save.minimumHeight = 34
        save.setAccessibilityIdentifier("typing-status-save"); reset.setAccessibilityIdentifier("typing-status-reset")
        failure.setAccessibilityIdentifier("typing-status-error")
    }

    /// The Typing status editor wrapped in a bordered card matching Profile and Do Not Disturb.
    var card: NSView {
        func line(_ views: [NSView]) -> NSStackView {
            let row = NSStackView(views: views); row.orientation = .horizontal; row.spacing = 8; row.alignment = .centerY; return row
        }
        let previewBox = AppKitSettingsCard(
            content: preview,
            insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12),
            radius: CaperTheme.Radius.item,
            fill: { AppKitKit.surface }
        )
        let content = AppKitKit.stack([
            hint,
            previewBox,
            AppKitKit.label("Emoji (up to \(TypingStatus.emojiMax))", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true),
            chips,
            AppKitKit.label("Custom word", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true),
            verb,
            line([save, reset, notice]),
            line([failure, retry]),
        ], spacing: 10)
        AppKitKit.fillWidth(hint, of: content)
        AppKitKit.fillWidth(previewBox, of: content)
        return AppKitSettingsCard(content: content)
    }

    func start() {
        observation.start(reading: { [model] in
            (model.typingStatus, model.typingStatusSaving, model.typingStatusError, model.account?.displayName, model.account?.username)
        }) { [weak self] _ in self?.render() }
    }

    func stop() {
        observation.stop()
        if let popover {
            popover.close()
            popover.contentViewController = nil
            self.popover = nil
        }
    }

    private var draft: TypingStatus { TypingStatus.draft(emojis: emojis, verb: verb.stringValue) }

    func controlTextDidChange(_ notification: Notification) {
        let text = TypingStatus.limitVerb(verb.stringValue)
        if verb.stringValue != text { verb.stringValue = text }
        render()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard selector == #selector(NSResponder.insertNewline(_:)) else { return false }
        if save.isEnabled { commit(draft) }
        return true
    }

    private func chooseEmoji() {
        guard popover == nil, emojis.count < TypingStatus.emojiMax else { return }
        let popover = NSPopover(); popover.behavior = .transient; popover.delegate = self
        let close: () -> Void = { [weak popover] in popover?.close() }
        // Unicode emoji only: the status shows in every space.
        popover.contentViewController = AppKitReactionPicker(title: "Add a typing emoji", close: close) { [weak self] emoji in
            close()
            guard let self, self.emojis.count < TypingStatus.emojiMax else { return }
            self.emojis.append(emoji); self.render()
        }
        self.popover = popover
        popover.show(relativeTo: add.bounds, of: add, preferredEdge: .maxY)
    }

    func popoverDidClose(_ notification: Notification) {
        (notification.object as? NSPopover)?.contentViewController = nil
        popover = nil
    }

    private func commit(_ status: TypingStatus) {
        justSaved = false
        Task { [weak self, model] in
            guard await model.saveTypingStatus(status), let self, let saved = model.typingStatus else { return }
            self.take(saved); self.justSaved = true; self.render()
        }
    }

    /// The draft takes up the saved status.
    private func take(_ saved: TypingStatus) {
        shownSaved = saved; emojis = saved.emojis
        if verb.stringValue != (saved.verb ?? "") { verb.stringValue = saved.verb ?? "" }
    }

    private func render() {
        let saved = model.typingStatus
        if saved != shownSaved {
            if let saved { take(saved) } else { shownSaved = nil }
        }
        let busy = saved == nil || model.typingStatusSaving
        let draft = self.draft
        let changed = saved != nil && draft != saved
        let name = model.account?.displayName ?? model.account?.username ?? "You"
        let indicator = TypingIndicator(names: [name], status: draft)
        previewArt.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if indicator.emojis.isEmpty {
            previewArt.addArrangedSubview(AppKitKit.label("•••", size: 10, color: AppKitKit.muted, wraps: false))
        } else {
            for emoji in indicator.emojis { previewArt.addArrangedSubview(Self.art(emoji, size: 16)) }
        }
        previewLabel.stringValue = indicator.label
        preview.setAccessibilityLabel("Preview: \(indicator.label)")
        if shownChips?.0 != emojis || shownChips?.1 != busy {
            shownChips = (emojis, busy)
            chips.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for (index, emoji) in emojis.enumerated() {
                let chip = AppKitKitButton("") { [weak self] in
                    guard let self, self.emojis.indices.contains(index) else { return }
                    self.emojis.remove(at: index); self.render()
                }
                chip.image = NativePresentation.emojiImage(emoji).map { NSImage(cgImage: $0, size: NSSize(width: 20, height: 20)) }
                chip.imagePosition = .imageOnly; chip.minimumHeight = 36
                NSLayoutConstraint.activate([
                    chip.widthAnchor.constraint(equalToConstant: 36),
                    chip.heightAnchor.constraint(equalToConstant: 36),
                ])
                chip.toolTip = "Remove"; chip.setAccessibilityLabel("Remove \(emoji)")
                chip.isEnabled = !busy
                chips.addArrangedSubview(chip)
            }
            chips.addArrangedSubview(add)
        }
        add.isHidden = emojis.count >= TypingStatus.emojiMax
        add.isEnabled = !busy
        verb.isEnabled = !busy
        save.title = model.typingStatusSaving ? "Saving…" : "Save"
        save.isEnabled = changed && !model.typingStatusSaving
        reset.isHidden = !(saved?.isCustom ?? false)
        reset.isEnabled = !model.typingStatusSaving
        notice.isHidden = !justSaved || changed
        failure.stringValue = model.typingStatusError ?? (saved == nil ? "Loading…" : "")
        failure.textColor = model.typingStatusError == nil ? AppKitKit.muted : AppKitKit.error
        failure.isHidden = failure.stringValue.isEmpty
        retry.isHidden = model.typingStatusError == nil || saved != nil
        retry.isEnabled = !model.typingStatusSaving
    }

    static func art(_ emoji: String, size: CGFloat) -> NSImageView {
        let view = NSImageView()
        view.image = NativePresentation.emojiImage(emoji).map { NSImage(cgImage: $0, size: NSSize(width: size, height: size)) }
        view.imageScaling = .scaleProportionallyUpOrDown
        view.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([view.widthAnchor.constraint(equalToConstant: size), view.heightAnchor.constraint(equalToConstant: size)])
        view.setAccessibilityElement(false)
        return view
    }
}

/// Release notes for the AppKit app: a zero-size controller in the main window
/// presents What's new as a sheet on the main window, or on Settings while
/// Settings is open, and runs the loading and automatic-presentation loops.
@MainActor public enum AppKitWhatsNew {
    static let settingsWindowID = NSUserInterfaceItemIdentifier("caper-appkit-settings")

    public static func presenter(model: AppModel) -> NSViewController {
        AppKitWhatsNewController(model: model)
    }
}

@MainActor private final class AppKitWhatsNewController: NSViewController {
    private let model: AppModel
    private let observation = AppKitObservation()
    private let readiness = AppKitObservation()
    private let voiceSpeaking = AppKitObservation()
    private lazy var speaking = NativeVoiceSpeaking(voice: model.voice)
    private var sheet: AppKitWhatsNewSheet?
    private weak var owner: NSWindow?
    private var dismissMonitor: Any?
    private var timer: Timer?
    private var refreshing = false
    private var lastRefresh: Date?
    private var wasLive = false

    init(model: AppModel) { self.model = model; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    isolated deinit {
        timer?.invalidate()
        observation.stop()
        readiness.stop()
        voiceSpeaking.stop()
        speaking.stop()
        NotificationCenter.default.removeObserver(self)
        if let dismissMonitor { NSEvent.removeMonitor(dismissMonitor) }
    }

    override func loadView() { view = NSView(frame: .zero) }

    private var ready: Bool { model.phase == .ready && model.account != nil && model.spacesLoaded && !model.restoringWorkspace }

    override func viewDidLoad() {
        super.viewDidLoad()
        observation.start(reading: { [model] in (model.whatsNew.presentation?.id, model.whatsNew.settingsOpen) }) { [weak self] _ in
            self?.sync()
        }
        // The call's speaking rings; nothing samples while no Caper window
        // shows (minimized, covered or on another Space).
        voiceSpeaking.start(reading: { [speaking] in speaking.sync() }, apply: { _ in })
        NotificationCenter.default.addObserver(self, selector: #selector(occlusionChanged),
            name: NSApplication.didChangeOcclusionStateNotification, object: nil)
        occlusionChanged()
        var wasReady = false
        readiness.start(reading: { [model] in
            let notes = model.whatsNew
            _ = (model.account?.id, model.spacesLoaded, model.restoringWorkspace,
                 notes.settled, notes.hasSnapshot, notes.workspaceModalOpen, notes.settingsOpen, model.voice.phase)
            return model.phase == .ready
        }) { [weak self, model] isReady in
            if isReady && !wasReady { CaperRuntime.showWhatsNewPreview(model) }
            wasReady = isReady
            self?.tick()
        }
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(activityChanged), name: NSApplication.didBecomeActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(activityChanged), name: NSApplication.didResignActiveNotification, object: nil)
        activityChanged()
    }

    @objc private func occlusionChanged() { speaking.sampling = NSApp.occlusionState.contains(.visible) }

    @objc private func activityChanged() {
        timer?.invalidate(); timer = nil
        tick()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        sync()
        tick()
    }

    private func scheduleRetry(after interval: TimeInterval) {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: interval, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.timer = nil
                self?.tick()
            }
        }
    }

    /// Loads the release-notes snapshot (retrying after 60 s when offline) and
    /// presents unread highlights once ready, not in a call, and no modal is open.
    private func tick() {
        let live = ready && NSApp.isActive
        defer { wasLive = live }
        guard live else { timer?.invalidate(); timer = nil; return }
        if !wasLive { lastRefresh = nil }
        let notes = model.whatsNew
        if notes.settled { timer?.invalidate(); timer = nil; return }
        if !notes.hasSnapshot {
            guard !refreshing else { return }
            if let lastRefresh {
                let remaining = 60 - Date().timeIntervalSince(lastRefresh)
                if remaining > 0 { scheduleRetry(after: remaining); return }
            }
            refreshing = true; lastRefresh = Date()
            Task { [weak self] in
                await notes.refresh()
                guard let self else { return }
                self.refreshing = false
                self.tick()
            }
            return
        }
        guard model.voice.phase == .idle || model.voice.phase == .failed else {
            timer?.invalidate(); timer = nil
            return
        }
        guard !notes.workspaceModalOpen && !notes.settingsOpen else {
            timer?.invalidate(); timer = nil
            return
        }
        if WhatsNewModel.nativeModalOpen {
            if timer == nil { scheduleRetry(after: 2) }
            return
        }
        timer?.invalidate(); timer = nil
        notes.presentAutomatically()
    }

    private func sync() {
        let notes = model.whatsNew
        guard let display = notes.presentation else { endSheet(); return }
        let target = notes.settingsOpen ? NSApp.windows.first { $0.identifier == AppKitWhatsNew.settingsWindowID } : view.window
        if let sheet, sheet.display.id == display.id, owner === target { return }
        endSheet()
        guard let target, target.isVisible else { return }
        let next = AppKitWhatsNewSheet(notes: notes, display: display, ownerHeight: target.frame.height) { [weak self] in self?.endSheet() }
        sheet = next; owner = target
        target.beginSheet(next) { _ in }
        // A click on the window behind (or Settings' own parent) closes it, like
        // web's light-dismiss dialog, and goes no further. Escape closes it even
        // while selected text has focus, which would otherwise take the key.
        dismissMonitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .keyDown]) { [weak self, weak next] event in
            guard let self, let next, let window = event.window, let parent = next.sheetParent else { return event }
            let close = event.type == .keyDown
                ? window === next && event.keyCode == 53
                : sequence(first: parent, next: { $0.sheetParent }).contains { $0 === window }
            guard close else { return event }
            self.endSheet()
            return nil
        }
    }

    private func endSheet() {
        guard let sheet else { return }
        self.sheet = nil
        if let dismissMonitor { NSEvent.removeMonitor(dismissMonitor); self.dismissMonitor = nil }
        let display = sheet.display
        owner?.endSheet(sheet)
        owner = nil
        sheet.orderOut(nil)
        model.whatsNew.dismiss(display)
    }
}

/// The release highlights sheet: the face, title and installed version, then
/// each day's releases, and Done (or Got it for an automatic presentation).
/// Escape, Done or a click outside closes it; it is as tall as its notes.
@MainActor private final class AppKitWhatsNewSheet: NSWindow {
    private static let width: CGFloat = 520
    private let notes: WhatsNewModel
    private(set) var display: WhatsNewDisplay
    private let ownerHeight: CGFloat
    private let finish: () -> Void
    private let observation = AppKitObservation()
    private let body = AppKitKit.stack([], spacing: 16)
    private var scroll: NSScrollView!
    private var scrollHeight: NSLayoutConstraint!
    private var renderedSignature: String?

    init(notes: WhatsNewModel, display: WhatsNewDisplay, ownerHeight: CGFloat, close: @escaping () -> Void) {
        self.notes = notes; self.display = display; self.ownerHeight = ownerHeight; self.finish = close
        super.init(contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        appearance = NSAppearance(named: CaperThemeStore.shared.active.isLight ? .aqua : .darkAqua)
        isReleasedWhenClosed = false
        contentView = makeContent()
        observation.start(reading: { [notes] in (notes.presentation?.id, notes.presentation?.releases?.count, notes.loading, notes.error) }) { [weak self] _ in
            self?.render()
        }
    }

    private func makeContent() -> NSView {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: Self.width, height: 400))
        root.wantsLayer = true
        root.layer?.backgroundColor = AppKitKit.surface.cgColor
        root.setAccessibilityElement(true)
        root.setAccessibilityRole(.group)
        root.setAccessibilityIdentifier("whats-new")

        let title = AppKitKit.label("What’s new", size: 20, weight: .bold, wraps: false, selectable: true)
        title.setAccessibilityRole(.staticText)
        var heading: [NSView] = [AppKitKit.image("caper-face", size: 36), title]
        heading.append(appKitVersionControl())
        let header = AppKitKit.stack(heading, spacing: 2)
        header.setCustomSpacing(10, after: heading[0])

        let scroll = appKitKitScroll(body, insets: NSEdgeInsets(top: 22, left: 22, bottom: 22, right: 22))
        self.scroll = scroll
        scrollHeight = scroll.heightAnchor.constraint(equalToConstant: 200)
        // Done is the one way out on screen; Escape and a click outside also close.
        let done = AppKitKitButton(display.automatic ? "Got it" : "Done", kind: .primary) { [weak self] in self?.finish() }
        done.keyEquivalent = "\r"
        done.setAccessibilityIdentifier("whats-new-done")
        let divider = AppKitKit.divider()
        let footerDivider = AppKitKit.divider()
        for view in [header, divider, scroll, footerDivider, done] as [NSView] { root.addSubview(view) }
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 22),
            header.trailingAnchor.constraint(lessThanOrEqualTo: root.trailingAnchor, constant: -22),
            header.topAnchor.constraint(equalTo: root.topAnchor, constant: 22),
            divider.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            divider.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            divider.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 18),
            scroll.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: divider.bottomAnchor),
            scrollHeight,
            footerDivider.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            footerDivider.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            footerDivider.topAnchor.constraint(equalTo: scroll.bottomAnchor),
            done.topAnchor.constraint(equalTo: footerDivider.bottomAnchor, constant: 14),
            done.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -22),
            done.widthAnchor.constraint(greaterThanOrEqualToConstant: 120),
            done.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -14),
        ])
        return root
    }

    private func render() {
        if display.releases == nil, let loaded = notes.presentation, loaded.id == display.id { display = loaded }
        let signature: String
        if let releases = display.releases {
            signature = "releases:" + releases.map { "\($0.sequence):\($0.revision):\($0.highlights.count)" }.joined(separator: ",")
        } else if notes.loading {
            signature = "loading"
        } else {
            signature = "error:\(notes.error ?? "")"
        }
        guard signature != renderedSignature else { return }
        renderedSignature = signature
        body.arrangedSubviews.forEach { $0.removeFromSuperview() }
        func add(_ view: NSView, fill: Bool = true) {
            body.addArrangedSubview(view)
            if fill { AppKitKit.fillWidth(view, of: body) }
        }
        defer { fitHeight() }
        if let releases = display.releases {
            if releases.isEmpty {
                add(AppKitKit.label("No release highlights for this version yet.", color: AppKitKit.muted, selectable: true))
                if let url = ReleaseChanges.url(from: nil, to: InstalledVersion.current.revision) {
                    add(AppKitKitLink(ReleaseChanges.label, url: url, help: "Open this version’s changes on GitHub"), fill: false)
                }
            }
            // Like captures: one list under the installed version; only older releases name theirs.
            for (index, release) in releases.enumerated() {
                if index > 0 { add(AppKitKit.divider()) }
                var rows: [NSView] = []
                if release.revision != notes.revision,
                   let url = URL(string: "https://github.com/joswayski/caper/commit/\(release.revision)") {
                    rows.append(AppKitKitLink(release.version.map { "Version \($0)" } ?? String(release.revision.prefix(7)), url: url, size: 12))
                }
                // Release notes can be selected and copied, like any text on web, across highlights.
                let notes = appKitReleaseNotes(release.highlights.map { (title: $0.title, body: $0.body) },
                                               titleSize: 16, bodySize: 14, titleGap: 4, itemGap: 12)
                rows.append(notes)
                let release = AppKitKit.stack(rows, spacing: 12)
                AppKitKit.fillWidth(notes, of: release)
                add(release)
            }
        } else if notes.loading {
            let spinner = NSProgressIndicator()
            spinner.style = .spinning; spinner.controlSize = .small; spinner.startAnimation(nil)
            spinner.setAccessibilityLabel("Loading release highlights")
            add(spinner, fill: false)
            add(AppKitKit.label("Loading release highlights…", color: AppKitKit.muted, selectable: true))
        } else if let error = notes.error {
            add(AppKitKit.label(error, color: AppKitKit.error, selectable: true))
            add(AppKitKitButton("Retry") { [notes] in Task { await notes.refresh() } }, fill: false)
        }
    }

    /// Tall enough for the notes, so a short list leaves no empty space under
    /// it; a long one scrolls within the parent window's height.
    func fitHeight() {
        guard let root = contentView, let document = scroll.documentView else { return }
        // Twice: wrapped labels settle their height once they know their width.
        root.layoutSubtreeIfNeeded(); root.layoutSubtreeIfNeeded()
        let chrome = root.bounds.height - scroll.frame.height
        let parentHeight = sheetParent?.frame.height ?? ownerHeight
        let limit = min(680, max(320, parentHeight - 40))
        let height = min(chrome + document.frame.height, max(limit, chrome + 120))
        scrollHeight.constant = height - chrome
        // Keep the top edge where it is, attached under the parent's title bar.
        var next = frame
        let size = frameRect(forContentRect: NSRect(x: 0, y: 0, width: Self.width, height: height)).size
        if abs(next.size.width - size.width) < 0.5 && abs(next.size.height - size.height) < 0.5 { return }
        next.origin.y += next.height - size.height; next.size = size
        setFrame(next, display: true)
    }

    override func cancelOperation(_ sender: Any?) { finish() }
}
#endif
