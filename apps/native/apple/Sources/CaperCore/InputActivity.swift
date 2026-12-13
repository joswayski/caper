#if os(macOS)
import AppKit
#else
import UIKit
import UIKit.UIGestureRecognizerSubclass
#endif

/// Any touch (iPhone) or click, scroll or key (Mac) in this app's windows counts as using Caper
/// here, so phone pushes wait while this device is in use. On the Mac, as in Discord's desktop app,
/// input in any app counts too, checked every 10 seconds.
/// Reports at most every few seconds; heartbeats carry the age to the gateway.
@MainActor
final class InputActivity {
    private let report: () -> Void
    private var observers: [Any] = []
    private var last: ContinuousClock.Instant?
    #if os(macOS)
    private var looked = ContinuousClock.now
    private var screenAsleep = false
    private var idleTimer: Timer?
    #endif

    init(report: @escaping () -> Void) { self.report = report }
    #if os(macOS)
    isolated deinit { idleTimer?.invalidate() }
    #endif

    func start() {
        guard observers.isEmpty else { return }
        #if os(macOS)
        let events: NSEvent.EventTypeMask = [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel, .mouseMoved]
        if let monitor = NSEvent.addLocalMonitorForEvents(matching: events, handler: { [weak self] event in
            MainActor.assumeIsolated { self?.noteInput() }
            return event
        }) { observers.append(monitor) }
        let ws = NSWorkspace.shared.notificationCenter
        observers.append(ws.addObserver(forName: NSWorkspace.screensDidSleepNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.setScreenAsleep(true) }
        })
        observers.append(ws.addObserver(forName: NSWorkspace.screensDidWakeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.setScreenAsleep(false) }
        })
        screenAsleep = false
        armIdleTimer()
        #else
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            scene.windows.forEach(attach)
        }
        for name in [UIWindow.didBecomeKeyNotification, UIWindow.didBecomeVisibleNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                MainActor.assumeIsolated { if let window = note.object as? UIWindow { self?.attach(window) } }
            })
        }
        // Software keyboard taps go to UIRemoteKeyboardWindow, not the app's windows.
        for name in [UITextField.textDidChangeNotification, UITextView.textDidChangeNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.noteInput() }
            })
        }
        #endif
    }

    private func noteInput() {
        let now = ContinuousClock.now
        if let last, last.duration(to: now) < .seconds(5) { return }
        last = now
        report()
    }

    #if os(macOS)
    private func armIdleTimer() {
        idleTimer?.invalidate()
        guard !screenAsleep else { idleTimer = nil; return }
        looked = .now
        let timer = Timer.scheduledTimer(withTimeInterval: 10, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.lookForSystemInput() }
        }
        timer.tolerance = 2.0
        idleTimer = timer
    }

    private func setScreenAsleep(_ asleep: Bool) {
        guard screenAsleep != asleep else { return }
        screenAsleep = asleep
        armIdleTimer()
    }

    /// Keys, clicks and pointer movement in any app since the last look.
    private func lookForSystemInput() {
        let now = ContinuousClock.now
        let since = looked.duration(to: now)
        looked = now
        let idle = CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: ~0)!)
        if .seconds(idle) < since { noteInput() }
    }
    #endif

    #if !os(macOS)
    private func attach(_ window: UIWindow) {
        guard !(window.gestureRecognizers ?? []).contains(where: { $0 is TouchObserver }) else { return }
        window.addGestureRecognizer(TouchObserver { [weak self] in self?.noteInput() })
    }
    #endif
}

#if !os(macOS)
/// Sees every touch in its window without recognizing, delaying or cancelling anything.
private final class TouchObserver: UIGestureRecognizer, UIGestureRecognizerDelegate {
    private let touched: @MainActor () -> Void

    init(touched: @escaping @MainActor () -> Void) {
        self.touched = touched
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        touched()
        state = .failed
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}
#endif
