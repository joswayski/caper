import Foundation
import ImageIO
import UniformTypeIdentifiers
import UserNotifications

/// Downloads an image original or existing video poster, never video bytes.
/// Any PNG rendition lives only on this device
/// until UserNotifications takes ownership; nothing is uploaded or cached.
enum NotificationAttachment {
    static let maximumBytes = 50_000_000

    static func load(_ data: [AnyHashable: Any]) async -> UNNotificationAttachment? {
        guard let raw = data["attachmentUrl"] as? String, let url = URL(string: raw),
              url.scheme == "https", url.host != nil, url.user == nil, url.password == nil,
              url.path.range(of: "^/(assets|original|preview)/[A-Za-z0-9]{1,64}$", options: .regularExpression) != nil,
              let type = data["attachmentContentType"] as? String,
              let size = data["attachmentSize"] as? Int, (1...maximumBytes).contains(size),
              ["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif"].contains(type) else { return nil }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 5
        configuration.timeoutIntervalForResource = 5
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        let original = FileManager.default.temporaryDirectory.appendingPathComponent("caper-notification-source-\(UUID().uuidString).image")
        guard FileManager.default.createFile(atPath: original.path, contents: nil) else { return nil }
        defer { try? FileManager.default.removeItem(at: original) }
        guard let outputHandle = try? FileHandle(forWritingTo: original) else { return nil }
        let downloader = StreamDownloader(expectedSize: size, handle: outputHandle)
        let session = URLSession(configuration: configuration, delegate: downloader, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        do {
            let downloaded = await downloader.download(url: url, using: session)
            try Task.checkCancellation()
            guard downloaded,
                  let source = CGImageSourceCreateWithURL(original as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary),
                  let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                    kCGImageSourceCreateThumbnailFromImageAlways: true,
                    kCGImageSourceCreateThumbnailWithTransform: true,
                    kCGImageSourceThumbnailMaxPixelSize: 1024,
                ] as CFDictionary) else { return nil }
            try Task.checkCancellation()
            let output = FileManager.default.temporaryDirectory.appendingPathComponent("caper-notification-\(UUID().uuidString).png")
            guard let destination = CGImageDestinationCreateWithURL(output as CFURL, UTType.png.identifier as CFString, 1, nil) else { return nil }
            CGImageDestinationAddImage(destination, image, nil)
            guard CGImageDestinationFinalize(destination) else {
                try? FileManager.default.removeItem(at: output); return nil
            }
            do {
                try Task.checkCancellation()
                return try UNNotificationAttachment(identifier: "upload", url: output, options: nil)
            } catch {
                try? FileManager.default.removeItem(at: output); return nil
            }
        } catch { return nil }
    }

    private final class StreamDownloader: NSObject, URLSessionDataDelegate, @unchecked Sendable {
        private let lock = NSLock()
        private let expectedSize: Int
        private let handle: FileHandle
        private var total = 0
        private var validResponse = false
        private var failed = false
        private var closed = false
        private var finished = false
        private var finishedOK = false
        private var continuation: CheckedContinuation<Bool, Never>?

        init(expectedSize: Int, handle: FileHandle) {
            self.expectedSize = expectedSize
            self.handle = handle
        }

        deinit {
            if !closed { try? handle.close() }
        }

        func download(url: URL, using session: URLSession) async -> Bool {
            let task = session.dataTask(with: url)
            return await withTaskCancellationHandler {
                await withCheckedContinuation { continuation in
                    let immediate: Bool? = lock.withLock {
                        if finished { return finishedOK }
                        self.continuation = continuation
                        return nil
                    }
                    if let immediate {
                        continuation.resume(returning: immediate)
                    } else {
                        task.resume()
                    }
                }
            } onCancel: {
                task.cancel()
            }
        }

        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
            completionHandler(nil)
        }

        func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
            guard let http = response as? HTTPURLResponse, http.statusCode == 200,
                  response.expectedContentLength <= Int64(expectedSize) else {
                lock.withLock { failed = true }
                completionHandler(.cancel)
                return
            }
            lock.withLock { validResponse = true }
            completionHandler(.allow)
        }

        func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
            let shouldCancel: Bool = lock.withLock {
                guard !failed, !closed, validResponse, total + data.count <= expectedSize else {
                    failed = true
                    return true
                }
                do {
                    try handle.write(contentsOf: data)
                    total += data.count
                    return false
                } catch {
                    failed = true
                    return true
                }
            }
            if shouldCancel { dataTask.cancel() }
        }

        func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
            let result: (CheckedContinuation<Bool, Never>?, Bool) = lock.withLock {
                if !closed {
                    closed = true
                    try? handle.close()
                }
                let ok = error == nil && !failed && validResponse && total == expectedSize
                finished = true
                finishedOK = ok
                let cont = continuation
                continuation = nil
                return (cont, ok)
            }
            result.0?.resume(returning: result.1)
        }
    }
}

/// Taking back the notification of a deleted message. An APNs retraction
/// (kind `message.deleted`, with `deletedMessageId` and no `messageId`)
/// replaces the original by its collapse id; the gateway's
/// `notification.retracted` names the message that a running app showed.
/// Either way the notifications whose `messageId` matches are removed.
/// Compiled into the notification service extension too.
public enum NotificationRetraction {
    public static let kind = "message.deleted"

    /// The deleted message an APNs retraction names, or nil for any other push.
    public static func deletedMessageID(_ userInfo: [AnyHashable: Any]) -> String? {
        guard userInfo["kind"] as? String == kind, let id = userInfo["deletedMessageId"] as? String, !id.isEmpty else { return nil }
        return id
    }

    /// Whether a notification's payload is the original for `messageID`.
    public static func matches(_ userInfo: [AnyHashable: Any], messageID: String) -> Bool {
        !messageID.isEmpty && userInfo["messageId"] as? String == messageID
    }

    /// Removes delivered and pending notifications for `messageID`.
    public static func remove(messageID: String) async {
        let center = UNUserNotificationCenter.current()
        let delivered = await center.deliveredNotifications()
            .filter { matches($0.request.content.userInfo, messageID: messageID) }
            .map(\.request.identifier)
        if !delivered.isEmpty { center.removeDeliveredNotifications(withIdentifiers: delivered) }
        let pending = await center.pendingNotificationRequests()
            .filter { matches($0.content.userInfo, messageID: messageID) }
            .map(\.identifier)
        if !pending.isEmpty { center.removePendingNotificationRequests(withIdentifiers: pending) }
    }

    /// Removes a declined or answered call's delivered push, which stops its ringtone.
    public static func remove(callNotificationID: String) async {
        let center = UNUserNotificationCenter.current()
        let delivered = await center.deliveredNotifications()
            .filter { IncomingCall(userInfo: $0.request.content.userInfo)?.notificationID == callNotificationID }
            .map(\.request.identifier)
        if !delivered.isEmpty { center.removeDeliveredNotifications(withIdentifiers: delivered) }
    }
}
