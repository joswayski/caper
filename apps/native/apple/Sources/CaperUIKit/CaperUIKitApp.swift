import CaperCore
import Darwin
import os
import UIKit

final class CaperUIKitAppDelegate: UIResponder, UIApplicationDelegate {
    /// APNs and notification taps, shared with the SwiftUI app. It becomes the
    /// notification center's delegate before launch finishes, so a tap that
    /// launched the app is held until the scene attaches the model.
    static let push = PushNotifications()

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        // Inrond is registered by UIAppFonts before launch; nothing to load here.
        BackgroundMemoryTrim.start()
        return Self.push.application(application, didFinishLaunchingWithOptions: launchOptions)
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Self.push.application(application, didRegisterForRemoteNotificationsWithDeviceToken: deviceToken)
    }

    func application(_ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any]) async -> UIBackgroundFetchResult {
        await Self.push.application(application, didReceiveRemoteNotification: userInfo)
    }

    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = CaperUIKitSceneDelegate.self
        return configuration
    }
}

enum CaperUIKitLaunch {
    static let log = Logger(subsystem: "chat.caper.uikit", category: "launch")
    static var parityFixture: Bool { ProcessInfo.processInfo.environment["CAPER_TEST_MODE"] == "parity" }
    /// The server CaperRuntime.makeModel talks to (the loopback fixture in parity launches).
    static var origin: URL { CaperRuntime.fixtureBaseURL() ?? URL(string: "https://caper.chat")! }

    static func mark(_ step: String) {
        guard let start = processStart else { return }
        log.notice("\(step, privacy: .public) at \(Int(Date().timeIntervalSince(start) * 1000), privacy: .public) ms")
    }

    /// When the kernel started this process, so first paint counts dyld and
    /// static initialisers too, not just our code.
    static var processStart: Date? {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var name: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        guard sysctl(&name, u_int(name.count), &info, &size, nil, 0) == 0 else { return nil }
        let start = info.kp_proc.p_starttime
        return Date(timeIntervalSince1970: TimeInterval(start.tv_sec) + TimeInterval(start.tv_usec) / 1_000_000)
    }

    /// Parity launches use the cache only when a test asks for it.
    static var cacheEnabled: Bool {
        !parityFixture || ProcessInfo.processInfo.environment["CAPER_UIKIT_STARTUP_CACHE"] == "1"
    }

    /// The startup cache is read only for a signed-in session: the Keychain
    /// session in normal launches, the fixture bearer in parity launches.
    static func cachedSnapshot() -> StartupSnapshot? {
        let environment = ProcessInfo.processInfo.environment
        if parityFixture {
            guard environment["CAPER_TEST_BEARER"] != nil, cacheEnabled else { return nil }
        } else {
            let store = KeychainTokenStore(service: APIClient.sessionService(for: origin))
            guard (try? store.load()) != nil else { return nil }
        }
        return StartupCache.load(origin: origin)
    }
}

final class CaperUIKitSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var root: RootViewController?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        CaperUIKitLaunch.mark("scene")
        // Loads the saved theme before anything takes a color.
        _ = CaperThemeStore.shared
        let model = CaperRuntime.makeModel()
        CaperUIKitLaunch.mark("model")
        let cached = CaperUIKitLaunch.cachedSnapshot()
        CaperUIKitLaunch.mark("cache")
        // The cached rows' reaction artwork decodes whole sprite sheets; do it
        // off the main thread while the window is built.
        let emoji = Set(cached?.messages.flatMap { ($0.reactions ?? []).map(\.emoji) } ?? [])
        if !emoji.isEmpty {
            DispatchQueue.global(qos: .userInitiated).async { emoji.forEach { _ = UIKitReactions.artwork($0) } }
        }
        let root = RootViewController(model: model, cached: cached)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = root
        window.tintColor = UIKitStyle.terracottaBright
        window.overrideUserInterfaceStyle = CaperTheme.interfaceStyle
        window.makeKeyAndVisible()
        // Views take their colors as they are built, so another theme rebuilds
        // them; the model keeps the open conversation, drafts and any call.
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
        themeObserver = NotificationCenter.default.addObserver(forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyTheme() }
        }
        CaperUIKitLaunch.mark("window")
        self.window = window
        self.root = root
        measureFirstFrame(cached: cached != nil)
        let push = CaperUIKitAppDelegate.push
        push.model = model
        // Wait until onboarding and first-space setup finish before prompting for
        // push authorization, so the OS alert never covers profile setup.
        var pushConfiguredAccountID: String?
        accountObserver.start { [weak model] in
            guard let model else { return }
            guard let current = model.account?.id else {
                pushConfiguredAccountID = nil
                return
            }
            guard model.phase == .ready, !model.spaces.isEmpty || model.selectedDirectMessageID != nil else { return }
            guard current != pushConfiguredAccountID else { return }
            pushConfiguredAccountID = current
            Task { await push.refreshConfiguration() }
        }
        // A link that launched the app; the model holds it until the workspace is ready.
        for context in connectionOptions.urlContexts { model.openInviteLink(context.url) }
        if let url = connectionOptions.userActivities.first(where: { $0.activityType == NSUserActivityTypeBrowsingWeb })?.webpageURL {
            model.openInviteLink(url)
        }
        // Parity launches stand in for a link opened from another app.
        if CaperUIKitLaunch.parityFixture, let raw = ProcessInfo.processInfo.environment["CAPER_TEST_OPEN_URL"], let url = URL(string: raw) {
            model.openInviteLink(url)
        }
        // A UI fixture can open on a phase of its own (onboarding), as SwiftUI's root allows.
        if model.phase == .loading { Task { await model.start() } }
    }

    private let accountObserver = ModelObserver()
    private var themeObserver: NSObjectProtocol?

    isolated deinit {
        accountObserver.stop()
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
    }

    private func applyTheme() {
        guard let window, let model = root?.model else { return }
        window.overrideUserInterfaceStyle = CaperTheme.interfaceStyle
        window.tintColor = UIKitStyle.terracottaBright
        // The old screen stays on top while the new views build, load their
        // rows and settle their layout underneath, then fades into them, so
        // the spaces never visibly reload or jump.
        let cover = window.snapshotView(afterScreenUpdates: false)
        if let cover { cover.frame = window.bounds; window.addSubview(cover) }
        let rebuilt = RootViewController(model: model, cached: nil)
        root = rebuilt
        let presented = window.rootViewController?.presentedViewController
        // Switching from Settings keeps Settings open, drawn in the new theme.
        let reopenSettings = presented.map { UIKitHosting.isSettings($0) } ?? false
        let replace = {
            window.rootViewController = rebuilt
            if let cover { window.bringSubviewToFront(cover) }
            if reopenSettings { rebuilt.present(UIKitHosting.settings(model: model), animated: false) }
            window.layoutIfNeeded()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                UIView.animate(withDuration: UIKitStyle.reduceMotion ? 0 : 0.2, animations: { cover?.alpha = 0 }) { _ in cover?.removeFromSuperview() }
            }
        }
        if let presented { presented.dismiss(animated: false, completion: replace) } else { replace() }
    }

    /// Invite links (`caper://invite/<code>`, https://caper.chat/invite/<code>),
    /// as CaperIOSApp's onOpenURL and onContinueUserActivity route them. Only
    /// the CaperIOSUIKit identity registers them; the development app has neither.
    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        for context in contexts { root?.model.openInviteLink(context.url) }
    }

    func scene(_ scene: UIScene, continue userActivity: NSUserActivity) {
        if let url = userActivity.webpageURL { root?.model.openInviteLink(url) }
    }

    /// The first display refresh after the window is committed: the frame the
    /// reader sees. Logged so device runs can be read from Console.
    private func measureFirstFrame(cached: Bool) {
        CADisplayLink(target: FirstFrame { [weak self] in
            guard let start = CaperUIKitLaunch.processStart else { return }
            let milliseconds = Int(Date().timeIntervalSince(start) * 1000)
            CaperUIKitLaunch.log.notice("first frame \(milliseconds, privacy: .public) ms cached=\(cached, privacy: .public)")
            // Parity launches expose it to the UI tests that record it.
            if CaperUIKitLaunch.parityFixture { self?.window?.accessibilityIdentifier = "first-frame-\(milliseconds)ms-cached-\(cached)" }
        }, selector: #selector(FirstFrame.tick)).add(to: .main, forMode: .common)
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        accountObserver.stop()
        if let themeObserver {
            NotificationCenter.default.removeObserver(themeObserver)
            self.themeObserver = nil
        }
    }

    func sceneDidBecomeActive(_ scene: UIScene) { root?.model.applicationActivityChanged(active: true) }
    func sceneWillResignActive(_ scene: UIScene) { root?.model.applicationActivityChanged(active: false) }
    func sceneDidEnterBackground(_ scene: UIScene) { root?.saveNow() }
}

/// Runs once, on a display link's first tick: after a frame is on screen.
final class FirstFrame: NSObject {
    private var done: (() -> Void)?
    init(_ done: @escaping () -> Void) { self.done = done }
    @objc func tick(_ link: CADisplayLink) {
        link.invalidate()
        done?()
        done = nil
    }
}
