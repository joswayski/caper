#if os(macOS)
import AppKit
import Darwin

/// A Mac app stays open behind other apps for hours, and what it holds there
/// counts against it in Activity Monitor. Once Caper has been in the
/// background for `delay` seconds this posts `notification`, on which the
/// caches that can rebuild without the network (decoded profile pictures,
/// emoji bitmaps, laid-out message text, spoiler blurs) empty themselves, and
/// then hands the allocator's freed pages back to the system. Views keep what
/// they are showing, so nothing on screen changes.
public enum BackgroundMemoryTrim {
    public static let notification = Notification.Name("chat.caper.backgroundMemoryTrim")
    static let delay: TimeInterval = 30

    @MainActor private static var observers: [NSObjectProtocol] = []
    @MainActor private static var pending: DispatchWorkItem?

    /// Starts watching the app's activation; call once at launch.
    @MainActor public static func start() {
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { schedule() }
            },
            center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { pending?.cancel(); pending = nil }
            },
        ]
    }

    @MainActor private static func schedule() {
        pending?.cancel()
        let work = DispatchWorkItem {
            NotificationCenter.default.post(name: notification, object: nil)
            _ = malloc_zone_pressure_relief(nil, 0)
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }
}
#endif
