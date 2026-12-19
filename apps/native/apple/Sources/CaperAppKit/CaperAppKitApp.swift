import AppKit
import CaperCore

@main @MainActor
final class CaperAppKitApp: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    private var window: NSWindow?
    private var model: AppModel?
    private var settings: AppKitSettingsPresenter?
    /// Built under any identity but the development host's, this is the
    /// shipping app: same Keychain session, login item, updater and links.
    private let shipping = Bundle.main.bundleIdentifier != "chat.caper.appkit-development"
    /// The shipping app's updater, or the local update-review fixture's.
    private var updater: AppUpdater?
    /// Links that arrive before launch finishes, such as the one that opened Caper.
    private var pendingLinks: [URL] = []

    static func main() {
        useOverlayScrollBars()
        let application = NSApplication.shared
        let delegate = CaperAppKitApp()
        application.delegate = delegate
        application.setActivationPolicy(.regular)
        withExtendedLifetime(delegate) { application.run() }
    }

    /// With a mouse connected macOS gives every list, the message history
    /// and the composer a 15-point scroll bar track, which takes width from
    /// their content as it comes and goes. Caper's panes use scroll bars
    /// that appear over the content while scrolling, as web's thin ones do,
    /// unless System Settings says to show scroll bars always. The app's own
    /// value for the system key takes precedence over the system-wide one.
    private static func useOverlayScrollBars() {
        let key = "AppleShowScrollBars"
        let system = UserDefaults.standard.persistentDomain(forName: UserDefaults.globalDomain)?[key] as? String
        if system == "Always" { UserDefaults.standard.removeObject(forKey: key) }
        else { UserDefaults.standard.set("WhenScrolling", forKey: key) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        CaperFontLoader.register()
        CaperThemeStore.shared.applySystemAppearance()
        HoverSync.start()
        BackgroundMemoryTrim.start()
        let environment = ProcessInfo.processInfo.environment
        let fixture = environment["CAPER_TEST_MODE"] == "parity"
            && URL(string: environment["CAPER_API_BASE_URL"] ?? "").map {
                ["localhost", "127.0.0.1", "::1"].contains($0.host ?? "")
            } == true
        // The sandboxed UI-test runner cannot clear this app's real defaults
        // domain, so a fixture launch may name keys for the app to clear itself.
        if fixture, let keys = environment["CAPER_TEST_CLEAR_DEFAULTS"] {
            keys.split(separator: ",").forEach { UserDefaults.standard.removeObject(forKey: String($0)) }
        }
        // The development host never reads, overwrites, or revokes the shipping app's session.
        let model = fixture || shipping ? CaperRuntime.makeModel() : AppModel(api: APIClient(
            tokenStore: KeychainTokenStore(service: "chat.caper.appkit-development.session|https://caper.chat")))
        self.model = model
        model.installNotificationHandling()
        let updater = shipping || fixture && environment["CAPER_UI_FIXTURE"] == "update" ? AppUpdater() : nil
        self.updater = updater
        // As the SwiftUI app does: a copy that must be installed first (from
        // the disk image) never opens the account UI or starts the session.
        if let updater, !updater.prepareInstallation() { return }
        let settings = shipping
            ? AppKitSettingsPresenter(model: model, loginItem: .shared, updater: updater, title: "Caper Settings")
            : AppKitSettingsPresenter(model: model, updater: updater)
        self.settings = settings
        let window = CaperWindow(contentRect: NSRect(x: 0, y: 0, width: fixture ? 1440 : 1180, height: fixture ? 900 : 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = shipping ? "Caper" : "Caper — AppKit development (not feature complete)"
        window.identifier = NSUserInterfaceItemIdentifier(shipping ? "caper-main" : "caper-appkit-development")
        window.contentMinSize = NSSize(width: 390, height: 578)
        // Closing only hides it while Caper keeps running; the Dock brings it back.
        window.isReleasedWhenClosed = false
        let root = AppKitRootController(model: model, settings: settings, updater: updater)
        window.contentViewController = root
        window.onZoomSteps = { [weak root] steps in root?.zoomBy(steps) }
        window.onScrollZoom = { [weak root] notches in root?.zoomByWheel(notches) }
        window.setContentSize(NSSize(width: fixture ? 1440 : 1180, height: fixture ? 900 : 760))
        window.center()
        // Reopens where you left it, including after restart to update.
        if shipping { window.setFrameAutosaveName("caper-main") }
        self.window = window
        // Decoded images are drawn in the space this window composites in.
        let center = NotificationCenter.default
        for name in [NSWindow.didChangeScreenNotification, NSApplication.didChangeScreenParametersNotification] {
            center.addObserver(self, selector: #selector(trackDisplayColorSpace), name: name, object: nil)
        }
        center.addObserver(self, selector: #selector(windowWillClose(_:)), name: NSWindow.willCloseNotification, object: window)
        // Minimizing stops reading; restoring, or a menu bringing the window back, resumes it.
        for name in [NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification, NSWindow.didBecomeKeyNotification] {
            center.addObserver(self, selector: #selector(windowShownChanged(_:)), name: name, object: window)
        }
        center.addObserver(self, selector: #selector(showMainWindow(_:)), name: .caperShowMainWindow, object: nil)
        trackDisplayColorSpace()
        installMenus()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // Caper was in front when it restarted to update: on top even if
        // macOS keeps another app active.
        if updater != nil, AppUpdater.takeReopenInFront() { window.orderFrontRegardless() }
        pendingLinks.forEach(model.openInviteLink); pendingLinks = []
        Task { await model.start() }
        if updater != nil { Task { await model.rejoinAfterUpdate() } }
        updater?.start()
    }

    /// APNs, for notifications while Caper is not running (DesktopNotifications).
    func application(_ application: NSApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        model?.registeredForRemoteNotifications(deviceToken: deviceToken)
    }

    /// caper://invite/<code>, registered only by the shipping Info.plist.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let model else { pendingLinks += urls; return }
        urls.forEach(model.openInviteLink)
        showMainWindow(nil)
    }

    /// The Dock icon, or opening Caper again, brings the main window back,
    /// even while Settings is open on its own.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if window?.isVisible != true { showMainWindow(nil) }
        return true
    }

    @objc private func showMainWindow(_ sender: Any?) {
        window?.deminiaturize(nil)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // Reading resumes in a window that closed while Caper stayed active.
        syncReading()
    }

    /// Whether you are reading Caper: it is the active app and its window is
    /// open and not minimized. Messages are marked read, and the open
    /// conversation's notifications are held back, only while you are.
    private var reading: Bool?
    private func syncReading(active: Bool? = nil, closing: Bool = false) {
        let now = !closing && (active ?? NSApp.isActive) && window?.isVisible == true && window?.isMiniaturized != true
        guard now != reading else { return }
        reading = now
        model?.applicationActivityChanged(active: now)
    }
    @objc private func windowShownChanged(_ notification: Notification) { syncReading() }

    /// Whether you are in a call, from joining until it has left.
    private var inCall: Bool {
        guard let phase = model?.voice.phase else { return false }
        return phase == .joining || phase == .connected || phase == .reconnecting
    }

    /// Nothing is read with the window closed, even while Caper stays the
    /// active app; and when a call goes on, the close says so.
    @objc private func windowWillClose(_ notification: Notification) {
        syncReading(closing: true)
        guard DesktopWindowSettings.shared.keepRunning, inCall, let call = model?.voice.context else { return }
        BackgroundCallNotice.post(channelName: call.label, direct: call.direct)
    }

    /// The Dock icon's menu: your call's controls while you are in one. macOS
    /// adds the open windows and Quit.
    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
        guard inCall, let voice = model?.voice else { return nil }
        let menu = NSMenu()
        if window?.isVisible != true {
            menu.addItem(withTitle: "Open Caper", action: #selector(showMainWindow(_:)), keyEquivalent: "").target = self
            menu.addItem(.separator())
        }
        // validateMenuItem keeps these titles current, as in the menu bar.
        menu.addItem(withTitle: voice.muted ? "Unmute Microphone" : "Mute Microphone",
                     action: #selector(toggleMute(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: voice.deafened ? "Undeafen Audio" : "Deafen Audio",
                     action: #selector(toggleDeafen(_:)), keyEquivalent: "").target = self
        menu.addItem(withTitle: voice.phase == .joining ? "Cancel joining" : "Leave call",
                     action: #selector(leaveCall(_:)), keyEquivalent: "").target = self
        return menu
    }

    @objc private func leaveCall(_ sender: Any?) { if let model { VoicePresentation.leave(model) } }

    /// A prepared update installs once Caper has exited.
    func applicationWillTerminate(_ notification: Notification) { updater?.installOnQuit() }
    func applicationDidBecomeActive(_ notification: Notification) { syncReading(active: true) }
    func applicationDidResignActive(_ notification: Notification) { syncReading(active: false) }
    /// As Mac apps do, closing the window leaves Caper running (calls and
    /// notifications carry on) unless that setting is off.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !DesktopWindowSettings.shared.keepRunning
    }

    @objc private func trackDisplayColorSpace() {
        DisplayPixels.colorSpace = (window?.screen ?? NSScreen.main)?.colorSpace?.cgColorSpace
    }

    @objc private func showSettings(_ sender: Any?) {
        // Settings opens on the window, so a closed or minimized one comes back first.
        if window?.isVisible != true || window?.isMiniaturized == true { showMainWindow(nil) }
        settings?.show(from: window)
    }
    @objc private func showWhatsNew(_ sender: Any?) { settings?.openWhatsNew(from: window) }
    @objc private func checkForUpdates(_ sender: Any?) { updater?.check(manual: true) }
    /// The signed-in workspace, while one is showing.
    private var workspace: WorkspaceController? {
        window?.contentViewController?.children.lazy.compactMap { $0 as? WorkspaceController }.first
    }
    private var rootController: AppKitRootController? {
        window?.contentViewController as? AppKitRootController
    }
    @objc private func zoomIn(_ sender: Any?) { rootController?.zoomBy(1) }
    @objc private func zoomOut(_ sender: Any?) { rootController?.zoomBy(-1) }
    @objc private func resetZoom(_ sender: Any?) { rootController?.zoomBy(0) }
    @objc private func quickSwitcher(_ sender: Any?) { workspace?.toggleQuickSwitcher() }
    @objc private func openSearch(_ sender: Any?) { workspace?.toggleSearch() }
    @objc private func shortcutHelp(_ sender: Any?) { workspace?.toggleShortcutHelp() }
    @objc private func previousConversation(_ sender: Any?) { workspace?.stepConversation(forward: false, unreadOnly: false) }
    @objc private func nextConversation(_ sender: Any?) { workspace?.stepConversation(forward: true, unreadOnly: false) }
    @objc private func previousUnread(_ sender: Any?) { workspace?.stepConversation(forward: false, unreadOnly: true) }
    @objc private func nextUnread(_ sender: Any?) { workspace?.stepConversation(forward: true, unreadOnly: true) }
    @objc private func toggleMute(_ sender: Any?) { if let voice = model?.voice { VoicePresentation.toggleMute(voice) } }
    @objc private func toggleDeafen(_ sender: Any?) { if let voice = model?.voice { VoicePresentation.toggleDeafen(voice) } }
    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        if menuItem.action == #selector(showWhatsNew(_:)) { return settings?.canOpenWhatsNew == true }
        let action = menuItem.action
        if action == #selector(quickSwitcher(_:)) || action == #selector(shortcutHelp(_:)) { return workspace != nil }
        if [#selector(previousConversation(_:)), #selector(nextConversation(_:)), #selector(previousUnread(_:)), #selector(nextUnread(_:))].contains(action) {
            return workspace?.canStepConversations == true
        }
        if action == #selector(toggleMute(_:)) || action == #selector(toggleDeafen(_:)) {
            guard let voice = model?.voice, model?.inVoiceCall == true else { return false }
            if action == #selector(toggleMute(_:)) { menuItem.title = voice.muted ? "Unmute Microphone" : "Mute Microphone" }
            else { menuItem.title = voice.deafened ? "Undeafen Audio" : "Deafen Audio" }
            return true
        }
        if menuItem.action == #selector(checkForUpdates(_:)) { return updater?.isAvailable == true && updater?.checking == false }
        return true
    }

    private func installMenus() {
        let menu = NSMenu()
        let app = NSMenuItem()
        let appMenu = NSMenu()
        if shipping {
            appMenu.addItem(withTitle: "Check for Updates…", action: #selector(checkForUpdates(_:)), keyEquivalent: "").target = self
            appMenu.addItem(.separator())
        }
        appMenu.addItem(withTitle: "Settings…", action: #selector(showSettings(_:)), keyEquivalent: ",").target = self
        appMenu.addItem(withTitle: "What’s new", action: #selector(showWhatsNew(_:)), keyEquivalent: "").target = self
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Hide Caper", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        appMenu.addItem(withTitle: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
            .keyEquivalentModifierMask = [.command, .option]
        appMenu.addItem(withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: shipping ? "Quit Caper" : "Quit Caper AppKit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        app.submenu = appMenu; menu.addItem(app)
        let file = NSMenuItem()
        let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        file.submenu = fileMenu; menu.addItem(file)
        let edit = NSMenuItem()
        let editMenu = NSMenu(title: "Edit")
        // "Z" is Shift-Command-Z.
        for (title, action, key) in [("Undo", "undo:", "z"), ("Redo", "redo:", "Z"), ("Cut", "cut:", "x"), ("Copy", "copy:", "c"),
                                    ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a")] {
            editMenu.addItem(withTitle: title, action: Selector(action), keyEquivalent: key)
        }
        editMenu.addItem(.separator())
        // The composer's formatting, in the toolbar's order; Bold, Italic and
        // Underline keep their Command shortcuts.
        for item in MessageFormattingAction.all {
            if item.style == .quote { editMenu.addItem(.separator()) }
            let entry = editMenu.addItem(withTitle: ComposerTextView.formatMenuTitle(item),
                                         action: ComposerTextView.formatSelector(item.style), keyEquivalent: item.key ?? "")
            if item.shift { entry.keyEquivalentModifierMask = [.command, .shift] }
            entry.image = item.image(size: 16)
        }
        edit.submenu = editMenu; menu.addItem(edit)
        let viewItem = NSMenuItem()
        let viewMenu = NSMenu(title: "View")
        viewMenu.addItem(withTitle: "Zoom In", action: #selector(zoomIn(_:)), keyEquivalent: "=").target = self
        viewMenu.addItem(withTitle: "Zoom Out", action: #selector(zoomOut(_:)), keyEquivalent: "-").target = self
        viewMenu.addItem(withTitle: "Actual Size", action: #selector(resetZoom(_:)), keyEquivalent: "0").target = self
        viewItem.submenu = viewMenu; menu.addItem(viewItem)
        // Keyboard navigation, as on every client: ⌘K, ⌥↑/↓ (with ⇧ the
        // unread ones) and, in a call, ⌘⇧M and ⌘⇧D.
        let go = NSMenuItem()
        let goMenu = NSMenu(title: "Go")
        let up = String(UnicodeScalar(NSUpArrowFunctionKey)!), down = String(UnicodeScalar(NSDownArrowFunctionKey)!)
        for (title, action, key, modifiers): (String, Selector, String, NSEvent.ModifierFlags) in [
            ("Search…", #selector(openSearch(_:)), "f", [.command]),
            ("Quick Switcher…", #selector(quickSwitcher(_:)), "k", [.command]),
            ("Previous Conversation", #selector(previousConversation(_:)), up, [.option]),
            ("Next Conversation", #selector(nextConversation(_:)), down, [.option]),
            ("Previous Unread Conversation", #selector(previousUnread(_:)), up, [.option, .shift]),
            ("Next Unread Conversation", #selector(nextUnread(_:)), down, [.option, .shift]),
        ] {
            let item = goMenu.addItem(withTitle: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers; item.target = self
        }
        goMenu.addItem(.separator())
        for (title, action, key) in [("Mute Microphone", #selector(toggleMute(_:)), "m"),
                                     ("Deafen Audio", #selector(toggleDeafen(_:)), "d")] {
            let item = goMenu.addItem(withTitle: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = [.command, .shift]; item.target = self
        }
        go.submenu = goMenu; menu.addItem(go)
        let windowItem = NSMenuItem()
        let windowMenu = NSMenu(title: "Window")
        windowMenu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(.separator())
        // Brings the main window back after it was closed.
        windowMenu.addItem(withTitle: "Caper", action: #selector(showMainWindow(_:)), keyEquivalent: "").target = self
        windowItem.submenu = windowMenu; menu.addItem(windowItem)
        let help = NSMenuItem()
        let helpMenu = NSMenu(title: "Help")
        helpMenu.addItem(withTitle: "Keyboard Shortcuts", action: #selector(shortcutHelp(_:)), keyEquivalent: "/").target = self
        help.submenu = helpMenu; menu.addItem(help)
        NSApp.helpMenu = helpMenu
        NSApp.mainMenu = menu
    }
}

/// Tab order for the main window: see KeyboardTabOrder.
@MainActor final class CaperWindow: NSWindow {
    var onZoomSteps: ((Int) -> Void)?
    var onScrollZoom: ((Double) -> Void)?

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.type == .keyDown {
            let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            let commandOnly = mods == .command || mods == [.command, .numericPad]
            let commandShift = mods == [.command, .shift]
            if (commandShift && event.charactersIgnoringModifiers == "+")
                || (commandOnly && event.keyCode == 69)
            {
                onZoomSteps?(1)
                return true
            }
            if commandOnly && event.keyCode == 78 {
                onZoomSteps?(-1)
                return true
            }
            if commandOnly && event.keyCode == 82 {
                onZoomSteps?(0)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .scrollWheel, event.momentumPhase.isEmpty {
            let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            if (mods == .command || mods == .control), !isOverMediaViewer(event), let onScrollZoom {
                let raw = event.isDirectionInvertedFromDevice ? -event.scrollingDeltaY : event.scrollingDeltaY
                let notches: Double
                if event.hasPreciseScrollingDeltas {
                    notches = Double(raw) / 40.0
                } else if raw != 0 {
                    notches = raw > 0 ? 1.0 : -1.0
                } else {
                    notches = 0
                }
                if notches != 0 { onScrollZoom(notches) }
                return
            }
        }
        if event.type == .leftMouseDown,
           let textResponder = firstResponder as? NSTextView,
           let contentView {
            // Ask the frame view, which owns the title bar and the resize edges
            // (they overlap the content's outer points): dragging or resizing the
            // window keeps the text's focus, as in other Mac apps.
            // The frame view is the window's root view, so its superview
            // coordinates are the window's.
            let hit = contentView.superview?.hitTest(event.locationInWindow) ?? contentView.hitTest(hitPoint(event, in: contentView))
            if let hit, hit === contentView || hit.isDescendant(of: contentView) {
                let insideText = hit === textResponder
                    || hit.isDescendant(of: textResponder)
                    || hit is NSTextView
                    || hit is NSTextField
                    || (hit as? NSControl) != nil
                    || hit.accessibilityIdentifier() == "format-toolbar"
                    || hit.superview?.accessibilityIdentifier() == "format-toolbar"
                if !insideText {
                    makeFirstResponder(nil)
                }
            }
        }
        super.sendEvent(event)
    }

    /// hitTest takes a point in the view's superview. The content view is
    /// flipped and zoom-scaled, so its own coordinates would probe a mirrored
    /// spot: a click on a composer suggestion then resigned the composer,
    /// closing the popup before the click reached it.
    private func hitPoint(_ event: NSEvent, in contentView: NSView) -> NSPoint {
        contentView.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow
    }

    private func isOverMediaViewer(_ event: NSEvent) -> Bool {
        guard let contentView else { return false }
        var view = contentView.hitTest(hitPoint(event, in: contentView))
        while let current = view {
            if current.accessibilityIdentifier() == "media-viewer" { return true }
            view = current.superview
        }
        return false
    }
    override func selectNextKeyView(_ sender: Any?) { KeyboardTabOrder.step(in: self, forward: true) }
    override func selectPreviousKeyView(_ sender: Any?) { KeyboardTabOrder.step(in: self, forward: false) }
    override func selectKeyView(following view: NSView) { KeyboardTabOrder.step(in: self, forward: true, from: view) }
    override func selectKeyView(preceding view: NSView) { KeyboardTabOrder.step(in: self, forward: false, from: view) }
    /// Text fields (dialog fields, member search) move on in the same order.
    private lazy var tabbingFieldEditor: TabbingFieldEditor = {
        let editor = TabbingFieldEditor(); editor.isFieldEditor = true; return editor
    }()
    override func fieldEditor(_ createFlag: Bool, for object: Any?) -> NSText? {
        guard let field = object as? NSTextField, !(field is NSSecureTextField) else { return super.fieldEditor(createFlag, for: object) }
        return tabbingFieldEditor
    }
}

/// The field's delegate still sees Tab first (a suggestion list may take it).
private final class TabbingFieldEditor: NSTextView {
    override func insertTab(_ sender: Any?) { KeyboardTabOrder.step(in: window, forward: true, from: delegate as? NSView) }
    override func insertBacktab(_ sender: Any?) { KeyboardTabOrder.step(in: window, forward: false, from: delegate as? NSView) }
}

@MainActor final class AppKitRootController: NSViewController {
    private static let zoomDefaultsKey = "caper.interfaceZoom"
    private let model: AppModel
    private let settings: AppKitSettingsPresenter
    private let updater: AppUpdater?
    private lazy var whatsNew = AppKitWhatsNew.presenter(model: model)
    private let observation = NativeObservation()
    private let updateObservation = NativeObservation()
    private enum RootScreen: Equatable { case loading, signIn, workspace }
    private var shownScreen: RootScreen?
    private var review: NSView?
    private var zoom: Double
    private var zoomWheel: Double = 0

    init(model: AppModel, settings: AppKitSettingsPresenter, updater: AppUpdater?) {
        self.model = model; self.settings = settings; self.updater = updater
        if let saved = UserDefaults.standard.object(forKey: Self.zoomDefaultsKey) as? Double {
            self.zoom = InterfaceZoom.valid(saved)
        } else {
            self.zoom = 1.0
        }
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private var rootView: RootView? { view as? RootView }
    private var contentHost: NSView { rootView?.zoomHost ?? view }

    override func loadView() {
        let root = RootView(NativeStyle.blackout)
        root.applyZoom(CGFloat(zoom), announce: false)
        view = root
    }

    func zoomBy(_ steps: Int) {
        zoomWheel = 0
        setZoom(InterfaceZoom.stepped(zoom, steps: steps))
    }

    func zoomByWheel(_ notches: Double) {
        let steps = InterfaceZoom.wheelSteps(accum: &zoomWheel, notches: notches)
        if steps != 0 {
            setZoom(InterfaceZoom.stepped(zoom, steps: steps))
        }
    }

    private func setZoom(_ next: Double) {
        guard next != zoom else { return }
        zoom = next
        UserDefaults.standard.set(next, forKey: Self.zoomDefaultsKey)
        rootView?.applyZoom(CGFloat(next), announce: true)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        addChild(whatsNew)
        whatsNew.view.frame = .zero
        view.addSubview(whatsNew.view)
        observation.start(reading: { [model] in (model.phase, model.restoringWorkspace) }) { [weak self] state in
            self?.updateScreen(phase: state.0, restoring: state.1)
        }
        if let updater {
            updateObservation.start(reading: { [updater] in (updater.offeredUpdate, updater.reviewRequest) }) { [weak self] in
                self?.showReview($0.0)
            }
        }
    }

    /// As the SwiftUI window does: the review covers the account UI, which
    /// stays inert underneath until it closes.
    private func showReview(_ update: DesktopUpdate?) {
        review?.removeFromSuperview(); review = nil
        rootView?.modal = nil
        guard let update, let updater else { return }
        let model = model
        let host = AppKitUpdateReview(update: update,
            inCall: model.voice.phase != .idle && model.voice.phase != .failed,
            close: { updater.dismissReview() },
            restart: {
                if let sequence = update.sequence { model.whatsNew.markRead(sequence) }
                // The reopened Caper joins the call this leaves.
                model.saveRejoin()
                updater.applyReviewedUpdate()
            },
            download: { updater.download() },
            report: model.canSendUpdateReport ? { [installed = updater.installedVersion] error in
                await model.sendUpdateReport(error: error, installed: String(installed.dropFirst("Installed: ".count)),
                                             target: update.version)
            } : nil)
        host.frame = contentHost.bounds
        host.autoresizingMask = [.width, .height]
        contentHost.addSubview(host)
        review = host
        rootView?.modal = host
        view.window?.makeFirstResponder(host)
        view.window?.deminiaturize(nil)
        view.window?.makeKeyAndOrderFront(nil)
    }
    private func updateScreen(phase: AppModel.Phase, restoring: Bool) {
        let next: RootScreen
        switch phase {
        case .loading: next = .loading
        case .ready: next = restoring ? .loading : .workspace
        case .signedOut, .onboarding: next = .signIn
        }
        guard shownScreen != next else { return }
        let wasLoading = shownScreen == .loading
        shownScreen = next
        let outgoing = children.filter { $0 !== whatsNew }
        let child: NSViewController
        switch next {
        case .workspace:
            let workspace = WorkspaceController(model: model)
            workspace.updater = updater
            workspace.showSettings = { [weak self] in self?.settings.show(from: self?.view.window) }
            workspace.showWhatsNew = { [weak self] in self?.settings.openWhatsNew(from: self?.view.window) }
            child = workspace
        case .loading:
            child = AppKitLoadingController(api: model.api)
        case .signIn:
            child = SignInController(model: model)
        }
        addChild(child)
        child.view.frame = contentHost.bounds
        child.view.autoresizingMask = [.width, .height]
        if wasLoading && next == .workspace, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, let overlay = outgoing.first {
            overlay.view.wantsLayer = true
            contentHost.addSubview(child.view, positioned: .below, relativeTo: overlay.view)
            child.view.layoutSubtreeIfNeeded()
            NSAnimationContext.runAnimationGroup({ context in
                context.duration = 0.2
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                overlay.view.animator().alphaValue = 0
            }, completionHandler: {
                Task { @MainActor in
                    for old in outgoing { old.view.removeFromSuperview(); old.removeFromParent() }
                }
            })
        } else {
            for old in outgoing { old.view.removeFromSuperview(); old.removeFromParent() }
            contentHost.addSubview(child.view)
        }
        // A review open while Caper finishes loading stays on top.
        if let review { contentHost.addSubview(review) }
    }
}

@MainActor private final class AppKitLoadingController: NSViewController {
    private let api: APIClient

    init(api: APIClient) {
        self.api = api
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func loadView() {
        let root = NativeView(NativeStyle.blackout)
        let mascot = AppKitSquishyCaperView()
        mascot.translatesAutoresizingMaskIntoConstraints = false
        let api = self.api
        mascot.onReportSquishes = { squishes, flings in
            Task { await api.reportSquishes(squishes: squishes, flings: flings, client: "macos") }
        }
        let status = NativeStyle.label("Loading your spaces…", size: 12)
        status.textColor = NativeStyle.muted
        status.alignment = .center
        let sub = NativeStyle.label("psst — squish me", size: 12)
        sub.textColor = NativeStyle.muted
        sub.alignment = .center
        sub.alphaValue = 0
        mascot.onCaptionChange = { caption, hintAlpha in
            if let caption {
                sub.stringValue = caption
                sub.textColor = NativeStyle.accentBright
                sub.alphaValue = 1
            } else {
                sub.stringValue = "psst — squish me"
                sub.textColor = NativeStyle.muted
                sub.alphaValue = hintAlpha
            }
        }
        var views: [NSView] = []
        if let wordmarkImage = NSImage(named: "CaperWordmark") {
            let wordmark = NSImageView(image: wordmarkImage)
            wordmark.imageScaling = .scaleProportionallyUpOrDown
            wordmark.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([
                wordmark.widthAnchor.constraint(equalToConstant: 132),
                wordmark.heightAnchor.constraint(equalToConstant: 35),
            ])
            wordmark.setAccessibilityLabel("Caper")
            views.append(wordmark)
        }
        views.append(contentsOf: [mascot, status, sub])
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .centerX
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            mascot.widthAnchor.constraint(equalToConstant: 164),
            mascot.heightAnchor.constraint(equalToConstant: 164),
            stack.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: root.centerYAnchor),
        ])
        view = root
    }
}

/// While the update review is open, VoiceOver reaches only the review.
/// Hosts `zoomHost` (scaled to the interface zoom) and the transient "Zoom N%" pill.
private final class RootView: NativeView {
    weak var modal: NSView?
    let zoomHost = NativeView(.clear)
    private let zoomPill = ZoomNoticePill(NativeStyle.surface)
    private let zoomNotice = NativeStyle.label("", size: 12, bold: true)
    private var zoom: CGFloat = 1.0
    private var noticeToken = 0

    override init(_ color: @autoclosure @escaping () -> NSColor = .clear) {
        super.init(color())
        zoomHost.autoresizingMask = []
        addSubview(zoomHost)
        zoomPill.layer?.cornerRadius = 13
        zoomPill.layer?.borderWidth = 1
        zoomPill.layer?.borderColor = NativeStyle.border.cgColor
        zoomPill.isHidden = true
        zoomPill.setAccessibilityElement(false)
        zoomNotice.alignment = .center
        zoomNotice.setAccessibilityElement(false)
        zoomPill.addSubview(zoomNotice)
        addSubview(zoomPill)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func applyZoom(_ factor: CGFloat, announce: Bool) {
        zoom = factor
        applyZoomBounds()
        guard announce else { return }
        zoomNotice.stringValue = "Zoom \(Int((factor * 100).rounded()))%"
        zoomPill.isHidden = false
        layoutNotice()
        noticeToken += 1
        let token = noticeToken
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard let self, self.noticeToken == token else { return }
            self.zoomPill.isHidden = true
        }
    }

    override func applyTheme() {
        super.applyTheme()
        zoomPill.layer?.borderColor = NativeStyle.border.cgColor
        zoomNotice.textColor = NativeStyle.text
    }

    override func layout() {
        super.layout()
        applyZoomBounds()
        layoutNotice()
    }

    private func applyZoomBounds() {
        let size = bounds.size
        guard size.width > 0, size.height > 0 else { return }
        zoomHost.frame = bounds
        let scaled = NSSize(width: size.width / zoom, height: size.height / zoom)
        if zoomHost.bounds.size != scaled {
            zoomHost.setBoundsSize(scaled)
        }
        for subview in zoomHost.subviews {
            subview.frame = zoomHost.bounds
        }
        zoomHost.needsLayout = true
        zoomHost.needsDisplay = true
    }

    private func layoutNotice() {
        guard !zoomPill.isHidden else { return }
        zoomNotice.sizeToFit()
        let labelSize = zoomNotice.frame.size
        let pillWidth = ceil(labelSize.width) + 24
        let pillHeight = ceil(labelSize.height) + 14
        zoomPill.frame = NSRect(x: max(16, bounds.width - 16 - pillWidth), y: 16, width: pillWidth, height: pillHeight)
        zoomNotice.frame = NSRect(x: 12, y: (pillHeight - labelSize.height) / 2, width: labelSize.width, height: labelSize.height)
    }

    override func accessibilityChildren() -> [Any]? { modal.map { [$0] } ?? super.accessibilityChildren() }
}

private final class ZoomNoticePill: NativeView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
