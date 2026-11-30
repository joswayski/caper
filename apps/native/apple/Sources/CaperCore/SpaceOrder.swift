import CoreGraphics
import Foundation

/// Rearranging the space rail, as web's SpaceRail: a dragged tile lands in the
/// slot nearest it, and the tiles between its place and that slot step into
/// the gap. The order is per account (`PUT /api/spaces/order`).
public enum SpaceOrder {
    /// `items` with the one at `from` moved to `to`; unchanged when either is out of range.
    public static func moving<T>(_ items: [T], from: Int, to: Int) -> [T] {
        guard items.indices.contains(from), items.indices.contains(to), from != to else { return items }
        var items = items
        items.insert(items.remove(at: from), at: to)
        return items
    }

    /// The slot whose top is nearest the tile from slot `index`, dragged `delta` points.
    public static func target(tops: [CGFloat], index: Int, delta: CGFloat) -> Int {
        guard tops.indices.contains(index) else { return index }
        let top = tops[index] + delta
        return tops.indices.min { abs(tops[$0] - top) < abs(tops[$1] - top) } ?? index
    }

    /// How far the tile in `slot` steps aside while the one from `index` hovers over `target`.
    public static func shift(tops: [CGFloat], index: Int, target: Int, slot: Int) -> CGFloat {
        guard tops.indices.contains(slot), slot != index else { return 0 }
        if index < slot && slot <= target { return tops[slot - 1] - tops[slot] }
        if target <= slot && slot < index { return tops[slot + 1] - tops[slot] }
        return 0
    }

    /// A space list fetched while the rail was rearranged here, in the rail's
    /// order: spaces still listed keep their local order, new ones follow in
    /// the fetched order.
    public static func keeping(_ fetched: [Space], orderOf local: [String]) -> [Space] {
        let rank = Dictionary(local.enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
        let known = fetched.filter { rank[$0.id] != nil }.sorted { rank[$0.id]! < rank[$1.id]! }
        return known + fetched.filter { rank[$0.id] == nil }
    }
}
