import Foundation
import Observation
@_implementationOnly import CaperMobile

/// One run of message text: plain text, or a link with the address it opens.
struct LinkSegment: Equatable {
    let text: String
    /// Always `http://` or `https://`; nil for plain text.
    var href: String? = nil
}

/// Plain-text link detection for message text, shared by every client.
///
/// Messages stay plain text on the wire; links are found at render time, on
/// the text between mention pills. The rules follow GitHub Flavored
/// Markdown's autolink literals, so a later Markdown renderer can call this
/// for bare URLs without changing how old messages look. They run in Rust
/// (shared/messages/links.rs, as apps/web/src/chat/links.ts);
/// MessageLinksTests runs every case in shared/messages/link-cases.json.
enum MessageLinks {
    /// Splits plain text into text runs and `http(s)://` / `www.` links.
    static func segments(in text: String) -> [LinkSegment] {
        // Every link starts with `http(s)://` or `www.`: most text has neither,
        // and needs no call into Rust.
        if text.range(of: "://", options: .literal) == nil,
           text.range(of: "www.", options: [.literal, .caseInsensitive]) == nil {
            return text.isEmpty ? [] : [LinkSegment(text: text)]
        }
        var source = text
        return source.withUTF8 { bytes in
            let spans = caper_mobile_link_spans(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(spans) }
            func string(_ start: Int, _ end: Int) -> String {
                String(decoding: UnsafeBufferPointer(rebasing: bytes[start..<end]), as: UTF8.self)
            }
            var segments: [LinkSegment] = []
            var plainStart = 0
            for span in stride(from: 0, to: spans.len, by: 5) {
                let values = spans.data.advanced(by: span)
                let start = Int(values[2]), end = Int(values[3]), scheme = Int(values[4])
                if start > plainStart { segments.append(LinkSegment(text: string(plainStart, start))) }
                let visible = string(start, end)
                // `www.` (scheme 0) opens as https; otherwise only the scheme is lowercased.
                let href = scheme == 0 ? "https://" + visible
                    : (scheme == 8 ? "https://" : "http://") + string(start + scheme, end)
                segments.append(LinkSegment(text: visible, href: href))
                plainStart = end
            }
            if plainStart < bytes.count { segments.append(LinkSegment(text: string(plainStart, bytes.count))) }
            return segments
        }
    }
}

/// Links to one message: `https://caper.chat/m/<channel>/<message>` (a
/// message's Copy link) and `caper://m/<channel>/<message>`, through shared
/// Rust (shared/messages/message_links.rs). Only caper.chat hosts count, so
/// another site's `/m/...` stays an ordinary link. Every client runs
/// shared/messages/message-link-cases.json.
public struct MessageLinkTarget: Equatable, Sendable {
    public let channelID: String
    public let messageID: String

    public init?(_ input: String) {
        var source = input
        let value: String = source.withUTF8 { bytes in
            let link = caper_mobile_message_link(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(link) }
            return String(decoding: UnsafeBufferPointer(start: link.data, count: link.len).map { UInt8(truncatingIfNeeded: $0) }, as: UTF8.self)
        }
        let parts = value.split(separator: "/")
        guard parts.count == 2 else { return nil }
        channelID = String(parts[0]); messageID = String(parts[1])
    }

    public init?(_ url: URL) { self.init(url.absoluteString) }

    /// The link Copy link puts on the clipboard.
    public static func url(channelID: String, messageID: String) -> String {
        "https://caper.chat/m/\(channelID)/\(messageID)"
    }
}

/// Live cards for the message links in message text, as web's
/// `MessageLinkCards`: up to five distinct links per message, each resolved
/// through `GET /api/chat/message-links/{channel}/{message}`, which answers
/// only for readers who can see the original. Until the first answer, or
/// when it fails, no card shows and the link stays plain text. A link still
/// being shown asks again every `refresh`, so edits, reactions and deletions
/// follow the original. `AppModel` supplies `resolve` and `open`.
@MainActor @Observable public final class MessageLinkCards {
    public static let shared = MessageLinkCards()
    nonisolated public static let maximum = 5
    static let refresh: TimeInterval = 30

    public enum Card: Equatable, Sendable {
        /// The API answered that this account can't see it.
        case unavailable
        case original(ChatMessage)
    }

    /// One link and its answer.
    public struct Linked: Identifiable, Sendable {
        public let target: MessageLinkTarget
        public let card: Card
        public var id: String { target.messageID }
    }

    /// Advanced whenever an answer changes a card.
    public private(set) var revision = 0
    private var cards: [String: Card] = [:]
    @ObservationIgnored private var asked: [String: Date] = [:]
    @ObservationIgnored private var pending: Set<String> = []
    @ObservationIgnored private var shown: [String: Date] = [:]
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]
    /// A view showing link cards (`cards(for:in:)`), held weakly, and its links.
    private struct Viewer {
        weak var view: AnyObject?
        var ids: Set<String>
    }
    @ObservationIgnored private var viewers: [ObjectIdentifier: Viewer] = [:]
    /// Links every view showing them has since left: they wait, without
    /// refreshing, until a card for them is shown again.
    @ObservationIgnored private var offscreen: Set<String> = []
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var paused = false
    @ObservationIgnored var resolve: ((MessageLinkTarget) async throws -> ForwardSource?)?
    @ObservationIgnored var open: ((URL) -> Bool)?
    nonisolated private static let maxEntries = 200

    /// The distinct message links in `text`, at most `maximum`.
    nonisolated public static func targets(in text: String) -> [MessageLinkTarget] {
        guard text.contains("/m/") else { return [] }
        var found: [MessageLinkTarget] = []
        for href in MessageLinks.segments(in: text).compactMap(\.href) {
            guard let target = MessageLinkTarget(href), !found.contains(where: { $0.messageID == target.messageID }) else { continue }
            found.append(target)
            if found.count == maximum { break }
        }
        return found
    }

    nonisolated public static func hasLinks(_ message: ChatMessage) -> Bool {
        !message.isDeleted && !targets(in: message.content.text).isEmpty
    }

    /// Passive read of already-resolved cards for snapshot/diff builders,
    /// without starting or extending background refresh polling for offscreen rows.
    public func cachedCards(for message: ChatMessage) -> [Linked] {
        guard !message.isDeleted, message.content.text.contains("/m/") else { return [] }
        let targets = Self.targets(in: message.content.text)
        guard !targets.isEmpty else { return [] }
        _ = revision
        return targets.compactMap { target in cards[target.messageID].map { Linked(target: target, card: $0) } }
    }

    /// The answered cards for `message`'s links, in order; asks about any
    /// that are due. Reading it observes the answers. `viewer`, the view
    /// showing them, keeps them refreshing until it shows another message
    /// or calls `hide(in:)` on leaving the window.
    public func cards(for message: ChatMessage, in viewer: AnyObject? = nil) -> [Linked] {
        let targets = message.isDeleted ? [] : Self.targets(in: message.content.text)
        if let viewer { watch(Set(targets.map(\.messageID)), in: viewer) }
        guard !targets.isEmpty else { return [] }
        let now = Date()
        for target in targets { shown[target.messageID] = now; offscreen.remove(target.messageID); ask(target, now: now) }
        pruneIfNeeded()
        return targets.compactMap { target in cards[target.messageID].map { Linked(target: target, card: $0) } }
    }

    /// `viewer` no longer shows link cards (its row left the window or was
    /// reused): links no other view shows stop refreshing until shown again,
    /// when a stale one asks at once.
    public func hide(in viewer: AnyObject) { watch([], in: viewer) }

    /// Whether a link's card keeps asking every `refresh`: shown in the last
    /// ten minutes, and not since left by every view that showed it.
    func keepsRefreshing(_ id: String, now: Date = Date()) -> Bool {
        guard let seen = shown[id], !offscreen.contains(id) else { return false }
        return now.timeIntervalSince(seen) < 10 * 60
    }

    /// Records that `viewer` now shows `ids`. A link it stopped showing, or
    /// one a view that went away without hiding showed, goes offscreen once
    /// no other view shows it.
    private func watch(_ ids: Set<String>, in viewer: AnyObject) {
        if ids.isEmpty && viewers.isEmpty { return }
        let key = ObjectIdentifier(viewer)
        var left = Set<String>()
        for (entryKey, entry) in viewers where entry.view == nil {
            left.formUnion(entry.ids)
            viewers[entryKey] = nil
        }
        if ids.isEmpty && viewers[key] == nil && left.isEmpty { return }
        left.formUnion((viewers[key]?.ids ?? []).subtracting(ids))
        viewers[key] = ids.isEmpty ? nil : Viewer(view: viewer, ids: ids)
        for id in left where !viewers.values.contains(where: { $0.ids.contains(id) }) {
            offscreen.insert(id)
        }
    }

    /// Pre-resolves message links in `messages` before the workspace appears so
    /// linked-message cards are ready on the first frame instead of popping in.
    public func preload(messages: [ChatMessage]) async {
        guard !paused, let resolve else { return }
        var targets: [MessageLinkTarget] = []
        var seen: Set<String> = []
        for message in messages where !message.isDeleted && message.content.text.contains("/m/") {
            for target in Self.targets(in: message.content.text) where seen.insert(target.messageID).inserted {
                targets.append(target)
            }
        }
        guard !targets.isEmpty else { return }
        let now = Date()
        let attempt = generation
        let toFetch = targets.filter { target in
            let id = target.messageID
            shown[id] = now
            guard !pending.contains(id), asked[id].map({ now.timeIntervalSince($0) >= Self.refresh }) ?? true else { return false }
            pending.insert(id)
            asked[id] = now
            return true
        }
        guard !toFetch.isEmpty else { return }
        let tasks: [Task<(String, Card?), Never>] = toFetch.map { target in
            Task {
                let answer: Card?
                do {
                    if let source = try await resolve(target) { answer = .original(source.message) } else { answer = .unavailable }
                } catch {
                    answer = nil
                }
                return (target.messageID, answer)
            }
        }
        await withTaskCancellationHandler {
            for task in tasks {
                let (id, answer) = await task.value
                guard generation == attempt else { continue }
                pending.remove(id)
                if let answer, cards[id] != answer {
                    cards[id] = answer
                    revision += 1
                }
            }
        } onCancel: {
            for task in tasks { task.cancel() }
        }
        pruneIfNeeded()
    }

    /// Cancels background polling while inactive; resumes on foreground.
    public func setPaused(_ paused: Bool) {
        guard self.paused != paused else { return }
        self.paused = paused
        if paused {
            generation += 1
            for task in tasks.values { task.cancel() }
            tasks = [:]
            pending = []
        } else if !shown.isEmpty {
            revision += 1
        }
    }

    /// Jump to message: opens it where it lives, as an opened link does.
    public func jump(_ target: MessageLinkTarget) {
        if let url = URL(string: MessageLinkTarget.url(channelID: target.channelID, messageID: target.messageID)) { _ = open?(url) }
    }

    /// Signed out or another account: nothing carries over.
    public func clear() {
        generation += 1
        for task in tasks.values { task.cancel() }
        tasks = [:]
        cards = [:]; asked = [:]; pending = []; shown = [:]; viewers = [:]; offscreen = []; revision += 1
    }

    private func pruneIfNeeded() {
        guard cards.count > Self.maxEntries || shown.count > Self.maxEntries || asked.count > Self.maxEntries else { return }
        let keep = Set(shown.sorted { $0.value > $1.value }.prefix(Self.maxEntries).map(\.key))
        for key in Array(cards.keys) where !keep.contains(key) && !pending.contains(key) { cards.removeValue(forKey: key) }
        for key in Array(asked.keys) where !keep.contains(key) && !pending.contains(key) { asked.removeValue(forKey: key) }
        for key in Array(shown.keys) where !keep.contains(key) && !pending.contains(key) {
            shown.removeValue(forKey: key)
            tasks.removeValue(forKey: key)?.cancel()
        }
        offscreen = offscreen.filter { shown[$0] != nil }
    }

    private func ask(_ target: MessageLinkTarget, now: Date) {
        let id = target.messageID
        guard !paused, let resolve, !pending.contains(id), asked[id].map({ now.timeIntervalSince($0) >= Self.refresh }) ?? true else { return }
        pending.insert(id); asked[id] = now
        let attempt = generation
        tasks[id]?.cancel()
        tasks[id] = Task { [weak self] in
            var answer: Card?
            do {
                if let source = try await resolve(target) { answer = .original(source.message) } else { answer = .unavailable }
            } catch { answer = nil } // Asked again at the next refresh; the last answer stays.
            guard let self, self.generation == attempt else { return }
            self.pending.remove(id)
            guard !Task.isCancelled, !self.paused else { self.tasks.removeValue(forKey: id); return }
            if let answer, self.cards[id] != answer { self.cards[id] = answer; self.revision += 1 }
            // Shown cards keep following the original while they are on screen.
            try? await Task.sleep(for: .seconds(Self.refresh))
            guard !Task.isCancelled, !self.paused, self.generation == attempt, self.keepsRefreshing(id) else {
                self.tasks.removeValue(forKey: id)
                return
            }
            self.ask(target, now: Date())
        }
    }
}
