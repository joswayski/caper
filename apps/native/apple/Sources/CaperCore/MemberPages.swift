import Foundation

/// A large space's member list past the space payload's first page, like
/// Discord's lazy member list (web's MemberPresence): later pages load as the
/// list reaches its end, and search asks the server.
public struct MemberPages: Equatable, Sendable {
    /// Members past the first page watched live by id, per presence subscription (the gateway's limit).
    public static let chunk = 100
    /// Members past the first page that get live status: 4 subscriptions of
    /// `chunk`. A gateway connection allows 32 subscriptions and closes past
    /// that; the member list's socket carries only the first page's presence
    /// besides these. Loaded members beyond these list under "More members".
    public static let extraWatched = 400

    public let spaceID: String
    /// Members from later pages, in server order, never repeating the first page's.
    public var extra: [Member]
    /// The next page's `after`; nil once everyone is loaded.
    public var next: String?
    public var loading: Bool
    /// The search (trimmed, lowercase) `found` answers; `found` is nil until the server does.
    public var query: String
    public var found: [Member]?

    public init(spaceID: String, extra: [Member] = [], next: String?, loading: Bool = false, query: String = "", found: [Member]? = nil) {
        self.spaceID = spaceID; self.extra = extra; self.next = next; self.loading = loading; self.query = query; self.found = found
    }

    /// With `page` appended: new members only, and its cursor.
    public func appended(_ page: MemberPage, firstPage: Set<String>) -> MemberPages {
        var known = firstPage.union(extra.map(\.id))
        var copy = self
        copy.extra += page.members.filter { known.insert($0.id).inserted }
        copy.next = page.next
        copy.loading = false
        return copy
    }

    /// The server's answer to `query`, or nil while it is still searching (or for another query).
    public func results(for query: String) -> [Member]? {
        self.query == Self.searchKey(query) ? found : nil
    }

    /// Who gets live status by id: the search's results once they arrive,
    /// otherwise the later pages; outside the first page and at most
    /// `extraWatched`, in order (so appending keeps earlier subscriptions).
    public func watched(firstPage: Set<String>) -> [String] {
        let listed = query.isEmpty ? extra : (found ?? extra)
        var seen = Set<String>()
        var ids: [String] = []
        for member in listed where !firstPage.contains(member.id) && seen.insert(member.id).inserted {
            ids.append(member.id)
            if ids.count == Self.extraWatched { break }
        }
        return ids
    }

    /// How a member search is sent and matched: trimmed and lowercase.
    public static func searchKey(_ query: String) -> String {
        query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    /// The ids in subscriptions of at most `chunk`.
    public static func chunks(_ ids: [String]) -> [[String]] {
        let capped = Array(ids.prefix(extraWatched))
        return stride(from: 0, to: capped.count, by: chunk).map { Array(capped[$0..<min($0 + chunk, capped.count)]) }
    }

    /// The members the list shows for `query`: the server's results when
    /// paged and searching (nil while it answers, shown as "Searching…"),
    /// otherwise everything loaded, filtered by name or username like before.
    public static func shown(members: [Member], pages: MemberPages?, query: String) -> [Member]? {
        let filter = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if let pages, !filter.isEmpty { return pages.results(for: query) }
        let loaded: [Member]
        if let pages, !pages.extra.isEmpty {
            let first = Set(members.map(\.id))
            loaded = members + pages.extra.filter { !first.contains($0.id) }
        } else { loaded = members }
        guard !filter.isEmpty else { return loaded }
        return loaded.filter { $0.displayName.localizedCaseInsensitiveContains(filter) || $0.username.localizedCaseInsensitiveContains(filter) }
    }
}
