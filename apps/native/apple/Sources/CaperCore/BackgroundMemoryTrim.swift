#if os(macOS) || os(iOS)
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import Darwin

/// What Caper holds while it isn't in use counts against it: in Activity
/// Monitor for a Mac app left open behind others for hours, and on iPhone as
/// the chance the system ends a suspended app to free memory. This posts
/// `notification`, on which the caches that can rebuild without the network
/// (decoded profile pictures, emoji bitmaps, laid-out message text, spoiler
/// blurs, full-size viewer stills) empty themselves, and then hands the
/// allocator's freed pages back to the system. A Mac posts it once Caper has
/// been in the background for `delay` seconds; an iPhone as Caper leaves the
/// screen (a suspended app runs no timer) and on a memory warning. Views keep
/// what they are showing, so nothing on screen changes.
public enum BackgroundMemoryTrim {
    public static let notification = Notification.Name("chat.caper.backgroundMemoryTrim")
    static let delay: TimeInterval = 15

    @MainActor private static var observers: [NSObjectProtocol] = []
    @MainActor private static var pending: DispatchWorkItem?

    /// Starts watching the app's activation; call once at launch.
    @MainActor public static func start() {
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        #if os(iOS)
        observers = [UIApplication.didEnterBackgroundNotification, UIApplication.didReceiveMemoryWarningNotification].map {
            center.addObserver(forName: $0, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { trim() }
            }
        }
        #else
        observers = [
            center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { schedule() }
            },
            center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { pending?.cancel(); pending = nil }
            },
            center.addObserver(forName: NSApplication.didChangeOcclusionStateNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated {
                    if !NSApp.occlusionState.contains(.visible) {
                        schedule()
                    } else if NSApp.isActive {
                        pending?.cancel(); pending = nil
                    }
                }
            },
            center.addObserver(forName: NSWindow.didMiniaturizeNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated {
                    if !hasVisibleWindow() { schedule(after: 2) }
                }
            },
            center.addObserver(forName: NSWindow.willCloseNotification, object: nil, queue: .main) { note in
                MainActor.assumeIsolated {
                    let closing = note.object as? NSWindow
                    if !hasVisibleWindow(excluding: closing) { schedule(after: 2) }
                }
            },
        ]
        #endif
    }

    #if os(macOS)
    @MainActor private static func hasVisibleWindow(excluding closing: NSWindow? = nil) -> Bool {
        NSApp.windows.contains { $0 !== closing && $0.isVisible && !$0.isMiniaturized }
    }

    @MainActor private static func schedule(after interval: TimeInterval = delay) {
        pending?.cancel()
        let work = DispatchWorkItem { trim() }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + interval, execute: work)
    }
    #endif

    private static func trim() {
        NotificationCenter.default.post(name: notification, object: nil)
        _ = malloc_zone_pressure_relief(nil, 0)
    }
}
#endif
