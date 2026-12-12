import CoreGraphics
import Foundation

/// One entry of a Caper menu: the app's own popup and context menu, drawn the
/// same on every client (web's `.space-actions` menu) instead of the system's.
/// AppKit draws it with `CaperMenu` (AppKitCaperMenu.swift). Submenus expand
/// in place under their row, as on the website, rather than cascading.
public struct CaperMenuItem {
    public enum Kind {
        case action(() -> Void)
        case submenu([CaperMenuItem])
        /// Muted information, such as "Muted until 5:00 PM".
        case note
        case separator
    }

    public var title: String
    /// A muted second line under the title, as web's `<small>`.
    public var detail: String?
    public var kind: Kind
    public var isEnabled: Bool
    /// The current choice: a terracotta check before the title.
    public var isSelected: Bool
    /// Delete, Block, Leave: error-coloured.
    public var isDestructive: Bool
    /// The accessibility identifier; the title when nil.
    public var identifier: String?
    /// A small leading SF Symbol (web's Lucide icon), tinted like the title.
    public var symbol: String?
    /// Colours `symbol` and draws the title at full strength, for a status
    /// line such as your presence ("Grok · Online" with its green dot).
    public var symbolTint: CGColor?

    public init(title: String, detail: String? = nil, kind: Kind, isEnabled: Bool = true, isSelected: Bool = false,
                isDestructive: Bool = false, identifier: String? = nil, symbol: String? = nil) {
        self.title = title
        self.detail = detail
        self.kind = kind
        self.isEnabled = isEnabled
        self.isSelected = isSelected
        self.isDestructive = isDestructive
        self.identifier = identifier
        self.symbol = symbol
    }

    public static func action(_ title: String, detail: String? = nil, symbol: String? = nil, enabled: Bool = true, selected: Bool = false,
                              destructive: Bool = false, identifier: String? = nil,
                              _ perform: @escaping () -> Void) -> CaperMenuItem {
        CaperMenuItem(title: title, detail: detail, kind: .action(perform), isEnabled: enabled, isSelected: selected,
                      isDestructive: destructive, identifier: identifier, symbol: symbol)
    }

    public static func submenu(_ title: String, symbol: String? = nil, enabled: Bool = true, _ items: [CaperMenuItem]) -> CaperMenuItem {
        CaperMenuItem(title: title, kind: .submenu(items), isEnabled: enabled, symbol: symbol)
    }

    public static func note(_ title: String, symbol: String? = nil) -> CaperMenuItem {
        CaperMenuItem(title: title, kind: .note, isEnabled: false, symbol: symbol)
    }

    public static var separator: CaperMenuItem { CaperMenuItem(title: "", kind: .separator) }

    var isSeparator: Bool { if case .separator = kind { true } else { false } }
    var children: [CaperMenuItem]? { if case let .submenu(items) = kind { items } else { nil } }
    /// Rows the keyboard and VoiceOver can act on.
    var isInteractive: Bool {
        switch kind {
        case .action, .submenu: isEnabled
        case .note, .separator: false
        }
    }

    /// Drops empty submenus and leading, trailing and repeated separators, so
    /// builders can append groups without tracking what came before.
    public static func normalized(_ items: [CaperMenuItem]) -> [CaperMenuItem] {
        var result: [CaperMenuItem] = []
        for var item in items {
            if let children = item.children {
                let kept = normalized(children)
                if kept.isEmpty { continue }
                item.kind = .submenu(kept)
            }
            if item.isSeparator, result.last?.isSeparator ?? true { continue }
            result.append(item)
        }
        if result.last?.isSeparator == true { result.removeLast() }
        return result
    }
}

/// The menu's measurements (web: 5px padding, popover corners, concentric
/// item corners (popover − padding), 8px item inset, 9px icon gap).
enum CaperMenuMetrics {
    static let padding: CGFloat = 5
    static let cornerRadius: CGFloat = CaperTheme.Radius.popover
    static let itemRadius: CGFloat = CaperTheme.Radius.item
    static let itemInset: CGFloat = 8
    static let checkWidth: CGFloat = 16
    /// The leading icon's column, so titles line up when any row has one.
    static let iconWidth: CGFloat = 16
    static let gap: CGFloat = 9
    /// Expanded choices step in under their submenu's title.
    static let childIndent: CGFloat = 12
    static let separatorHeight: CGFloat = 11
    static let edgeMargin: CGFloat = 8
}
