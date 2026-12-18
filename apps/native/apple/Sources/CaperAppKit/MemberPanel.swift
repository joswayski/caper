import AppKit
import CaperCore

@MainActor final class MemberPanel: NativeView, NSSearchFieldDelegate {
    private let model: AppModel
    private let observation = NativeObservation()
    private let title = NativeStyle.label("Members", size: 12, bold: true)
    private let count = NativeStyle.label("", size: 10, bold: true)
    private let search = NSSearchField()
    private let scroll = NSScrollView()
    private let document = NativeView()
    private let rule = NativeView(NativeStyle.border)
    private let leftRule = NativeView(NativeStyle.border)
    private lazy var searchButton = NativeButton.icon("Search members", symbol: "magnifyingglass") { [weak self] in
        self?.setSearching(true)
    }
    private lazy var clearButton = NativeButton.icon("Clear and close member search", symbol: "xmark") { [weak self] in
        self?.setSearching(false, focus: .composer)
    }
    private lazy var closeButton = NativeButton.icon("Close member list", symbol: "xmark") { [weak self] in self?.close?() }
    var close: (() -> Void)?
    var focusComposer: (() -> Void)?
    private enum SearchFocus { case keep, button, composer }
    var openProfile: ((Member, NSView) -> Void)?
    private var searching = false
    private var spaceID: String?
    private var entries: [Entry] = []
    private var realized: [EntryKey: (entry: Entry, view: NSView)] = [:]
    private var rendering = false

    private enum EntryKey: Hashable {
        case member(String)
        case heading(String)
        case loadMore
    }

    private struct Entry: Equatable {
        let key: EntryKey
        let y: CGFloat
        let height: CGFloat
        let text: String
        var member: Member? = nil
        var status: PresenceStatus = .unknown
        /// Highest colored role's RGB color, so role-color edits invalidate realized rows.
        var color: Int? = nil
        var quiet = false
        var raised = false
        /// A loaded member past the watched ones ("More members"): no status dot.
        var unwatched = false
        /// A large space's Show more members control.
        var loadMore = false

        func sameContent(as other: Entry) -> Bool {
            key == other.key
                && height == other.height
                && text == other.text
                && member == other.member
                && status == other.status
                && color == other.color
                && quiet == other.quiet
                && raised == other.raised
                && unwatched == other.unwatched
                && loadMore == other.loadMore
        }
    }

    init(model: AppModel) {
        self.model = model
        super.init(NativeStyle.sidebar)
        [title, count, searchButton, closeButton, search, clearButton, scroll, rule, leftRule].forEach { addSubview($0) }
        title.textColor = NativeStyle.muted; count.textColor = NativeStyle.muted
        count.setAccessibilityIdentifier("member-count")
        search.placeholderString = "Name or username"
        search.font = NativeStyle.font(12)
        search.setAccessibilityLabel("Name or username")
        search.delegate = self
        search.sendsSearchStringImmediately = true
        search.isHidden = true; clearButton.isHidden = true
        scroll.documentView = document
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true; scroll.autohidesScrollers = true
        scroll.setAccessibilityLabel("Members")
        scroll.setAccessibilityIdentifier("member-list")
        document.setAccessibilityElement(false)
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        observation.start { [weak self] in self?.updateMembers() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { NotificationCenter.default.removeObserver(self) }

    func setVisible(_ visible: Bool) {
        guard isHidden == visible else { return }
        layer?.removeAnimation(forKey: "entrance")
        isHidden = !visible
        if !visible {
            observation.stop()
            setSearching(false)
            discardRows()
        } else {
            observation.start { [weak self] in self?.updateMembers() }
            needsLayout = true
            if !CaperAccessibility.reduceMotion {
                let opacity = CABasicAnimation(keyPath: "opacity")
                opacity.fromValue = 0; opacity.toValue = 1
                let offset = CABasicAnimation(keyPath: "transform.translation.x")
                offset.fromValue = 12; offset.toValue = 0
                let entrance = CAAnimationGroup()
                entrance.animations = [opacity, offset]
                // shared/design.css --motion-base and --ease-out, as in CaperMotion.panel.
                entrance.duration = 0.2
                entrance.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
                layer?.add(entrance, forKey: "entrance")
            }
        }
    }

    override func layout() {
        super.layout()
        let width = bounds.width
        let titleWidth = ceil(title.cell?.cellSize.width ?? 60)
        // Text fields draw 2 points inside their frame: the text starts 16 past the divider, over the avatars.
        title.frame = NSRect(x: 16, y: 17, width: titleWidth, height: 18)
        count.frame = NSRect(x: title.frame.maxX + 4, y: 19, width: max(0, width - title.frame.maxX - 80), height: 16)
        searchButton.frame = NSRect(x: width - 72, y: 9, width: 28, height: 32)
        closeButton.frame = NSRect(x: width - 36, y: 9, width: 28, height: 32)
        rule.frame = NSRect(x: 0, y: 49, width: width, height: 1)
        leftRule.frame = NSRect(x: 0, y: 0, width: 1, height: bounds.height)
        search.frame = NSRect(x: 12, y: 58, width: max(0, width - 52), height: 26)
        clearButton.frame = NSRect(x: width - 36, y: 55, width: 28, height: 32)
        let top: CGFloat = searching ? 92 : 50
        // Right of the 1-point divider, so rows pad evenly from the visible edge.
        scroll.frame = NSRect(x: 1, y: top, width: max(0, width - 1), height: max(0, bounds.height - top))
        realize()
    }

    private func setSearching(_ value: Bool, focus: SearchFocus = .keep) {
        searching = value
        search.isHidden = !value; clearButton.isHidden = !value
        searchButton.isHidden = value || model.detail?.space.demo == true
        if !value {
            model.presence.query = ""; search.stringValue = ""
            scroll.contentView.scroll(to: .zero)
        }
        needsLayout = true
        layoutSubtreeIfNeeded()
        if value { window?.makeFirstResponder(search) }
        else if focus == .button, searchButton.acceptsFirstResponder, !searchButton.isHidden {
            // Escape returns to the button that opened search, as on web.
            window?.makeFirstResponder(searchButton)
        } else if focus != .keep {
            if window?.firstResponder === search.currentEditor() { window?.makeFirstResponder(nil) }
            focusComposer?()
        } else if window?.firstResponder === search.currentEditor() { window?.makeFirstResponder(nil) }
    }

    func controlTextDidChange(_ notification: Notification) {
        scroll.contentView.scroll(to: .zero)
        model.presence.query = search.stringValue
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        guard commandSelector == #selector(NSResponder.cancelOperation(_:)) else { return false }
        setSearching(false, focus: .button)
        return true
    }

    private func updateMembers() {
        if spaceID != model.selectedSpaceID {
            spaceID = model.selectedSpaceID
            setSearching(false)
            scroll.contentView.scroll(to: .zero)
        }
        let presence = model.presence
        let demo = model.detail?.space.demo == true
        // A large space's payload lists only its first page; the header counts everyone.
        count.stringValue = demo ? "" : "\(model.detail.map { $0.memberCount ?? $0.members.count } ?? 0)"
        searchButton.isHidden = searching || demo
        if search.stringValue != presence.query {
            search.stringValue = presence.query
            scroll.contentView.scroll(to: .zero)
        }
        entries.removeAll(keepingCapacity: true)
        if demo { append("General is open to everyone. People in voice appear in the channel sidebar.", key: .heading("notice-demo"), height: 70) }
        else if model.detail?.members.isEmpty != false { append("No members to show.", key: .heading("notice-empty"), height: 32) }
        else if presence.loading { append("Loading members…", key: .heading("notice-loading"), height: 32) }
        else if presence.searching { append("Searching…", key: .heading("notice-searching"), height: 32) }
        else {
            let visible = presence.visibleMembers
            if visible.isEmpty { append("No matching members.", key: .heading("notice-none"), height: 32) }
            if let groups = model.detail?.memberGroups(channelID: model.selectedChannelID) {
                let ids = Set(groups.inChannel.map(\.id))
                let top = visible.filter { ids.contains($0.id) }
                let rest = visible.filter { !ids.contains($0.id) }
                if !top.isEmpty {
                    let channel = model.detail?.channels.first { $0.id == model.selectedChannelID }?.name ?? ""
                    append("In #\(channel)  \(top.count)", key: .heading("group-top"), raised: true)
                    appendSections(top, scope: "top", raised: true)
                }
                if !rest.isEmpty {
                    append("Others in this space  \(rest.count)", key: .heading("group-rest"))
                    appendSections(rest, scope: "rest", quiet: true)
                }
            } else { appendSections(visible, scope: "all") }
            // Reaching it loads the next page too; the button serves keyboards and VoiceOver.
            if presence.canLoadMore {
                append(presence.loadingMore ? "Loading members…" : "Show more members", key: .loadMore, height: MemberLoadMore.height, loadMore: true)
            }
        }
        realize()
    }

    private func append(_ text: String, key: EntryKey, height: CGFloat = MemberHeading.height, member: Member? = nil,
                        status: PresenceStatus = .unknown, color: Int? = nil, quiet: Bool = false, raised: Bool = false,
                        unwatched: Bool = false, loadMore: Bool = false) {
        let y = entries.last.map { $0.y + $0.height } ?? 4
        // A heading after member rows starts a new group 12 points below them,
        // as web's sections; the gap belongs to the heading, so a raised group's
        // wash stays continuous.
        let gap: CGFloat = member == nil && entries.last?.member != nil ? MemberHeading.gap : 0
        entries.append(Entry(key: key, y: y, height: height + gap, text: text, member: member, status: status, color: color, quiet: quiet, raised: raised,
                             unwatched: unwatched, loadMore: loadMore))
    }

    private func appendSections(_ members: [Member], scope: String, quiet: Bool = false, raised: Bool = false) {
        let presence = model.presence
        let roleColors = model.detail?.roleColorMap() ?? [:]
        var online: [(Member, PresenceStatus)] = []
        var offline: [(Member, PresenceStatus)] = []
        var unknown: [(Member, PresenceStatus)] = []
        var unwatched: [Member] = []
        for snapshot in members {
            if presence.isUnwatched(snapshot) {
                unwatched.append(snapshot)
            } else {
                let status = model.memberStatus(for: snapshot)
                if status.connected { online.append((snapshot, status)) }
                else if status == .offline { offline.append((snapshot, status)) }
                else { unknown.append((snapshot, status)) }
            }
        }
        for (label, rows) in [("Online", online), ("Offline", offline), ("Status unavailable", unknown)] where !rows.isEmpty {
            append("\(label)  \(rows.count)", key: .heading("\(scope)-\(label)"), raised: raised)
            for (snapshot, status) in rows {
                let member = model.profiled(snapshot)
                append(member.displayName, key: .member(member.id), height: MemberRow.height, member: member, status: status,
                    color: SpaceDetail.roleColor(of: member, using: roleColors), quiet: quiet, raised: raised)
            }
        }
        // A large space's loaded members past the 400 watched by id: listed, without status.
        guard !unwatched.isEmpty else { return }
        append("More members  \(unwatched.count)", key: .heading("\(scope)-More"), raised: raised)
        for snapshot in unwatched {
            let member = model.profiled(snapshot)
            append(member.displayName, key: .member(member.id), height: MemberRow.height, member: member,
                   color: SpaceDetail.roleColor(of: member, using: roleColors),
                   quiet: quiet, raised: raised, unwatched: true)
        }
    }

    private func discardRows() {
        realized.values.forEach { $0.view.removeFromSuperview() }
        realized.removeAll(keepingCapacity: true)
    }
    @objc private func scrolled() { realize() }
    private func realize() {
        guard !rendering, !isHidden else { return }
        rendering = true
        defer { rendering = false }
        let height = entries.last.map { $0.y + $0.height + 8 } ?? 0
        document.setFrameSize(NSSize(width: scroll.contentSize.width, height: max(scroll.contentSize.height, height)))
        let clip = scroll.contentView.bounds
        // Binary search offsets, then create only visible rows (including a
        // partially clipped boundary row). AX never sees the entire roster.
        var low = 0, high = entries.count
        while low < high {
            let mid = (low + high) / 2
            if entries[mid].y + entries[mid].height <= clip.minY { low = mid + 1 } else { high = mid }
        }
        var end = low
        while end < entries.count, entries[end].y < clip.maxY { end += 1 }
        let range = low..<end
        var visibleKeys = Set<EntryKey>()
        visibleKeys.reserveCapacity(range.count)
        for index in range { visibleKeys.insert(entries[index].key) }
        for key in Array(realized.keys) where !visibleKeys.contains(key) {
            realized.removeValue(forKey: key)?.view.removeFromSuperview()
        }
        // The list's end is in view: a large space loads its next page (once per page; a failure waits for the button).
        if let last = entries.last, last.loadMore, range.contains(entries.count - 1), !model.presence.loadingMore {
            Task { [weak self] in await self?.model.presence.loadMoreAtEnd() }
        }
        for index in range {
            let entry = entries[index]
            let row: NSView
            // A presence snapshot changes few rows, if any: unchanged rows keep
            // their views by stable identity, and their avatars keep their
            // decoded frames and motion even when rows above shift.
            if let existing = realized[entry.key], existing.entry.sameContent(as: entry) {
                row = existing.view
                realized[entry.key] = (entry, row)
            } else {
                realized.removeValue(forKey: entry.key)?.view.removeFromSuperview()
                if let member = entry.member {
                    row = MemberRow(member: member, status: entry.status, quiet: entry.quiet, raised: entry.raised,
                                    unwatched: entry.unwatched, color: entry.color) { [weak self] view in
                        self?.openProfile?(member, view)
                    }
                } else if entry.loadMore {
                    row = MemberLoadMore(entry.text, loading: model.presence.loadingMore, raised: entry.raised) { [weak self] in
                        guard let self else { return }; Task { await self.model.presence.loadMore() }
                    }
                } else {
                    row = MemberHeading(entry.text, raised: entry.raised)
                }
                realized[entry.key] = (entry, row)
                document.addSubview(row)
            }
            // Web's list: 8 points in, each row's content 8 further, so headings,
            // avatars and the panel title share one left edge.
            row.frame = NSRect(x: 8, y: entry.y, width: max(0, clip.width - 16), height: entry.height)
        }
    }
}

/// A section heading (or a note such as "Loading members…"), centered in the
/// bottom `height` points of its entry; any group gap sits above it.
private final class MemberHeading: NativeView {
    static let height: CGFloat = 28
    static let gap: CGFloat = 12
    private let label: NSTextField
    init(_ text: String, raised: Bool) {
        label = NativeStyle.label(text, size: 11, bold: true)
        super.init(raised ? NativeStyle.sidebarRaised : .clear)
        label.textColor = NativeStyle.muted
        label.lineBreakMode = .byWordWrapping
        label.maximumNumberOfLines = 0
        addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func layout() {
        super.layout()
        let width = max(0, bounds.width - 16)
        let textHeight = ceil(label.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: 1000)).height ?? 16)
        let slot = min(bounds.height, max(Self.height, textHeight))
        label.frame = NSRect(x: 7, y: bounds.height - slot + ((slot - textHeight) / 2).rounded(), width: width, height: textHeight)
    }
}

/// Show more members: the next page of a large space, in the bottom
/// `height` points of its entry like a heading.
private final class MemberLoadMore: NativeView {
    static let height: CGFloat = 36
    private let button: NativeButton
    init(_ title: String, loading: Bool, raised: Bool, action: @escaping () -> Void) {
        button = NativeButton(title, action: action)
        super.init(raised ? NativeStyle.sidebarRaised : .clear)
        button.font = NativeStyle.font(12)
        button.isEnabled = !loading
        button.setAccessibilityIdentifier("member-load-more")
        addSubview(button)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func layout() {
        super.layout()
        button.frame = NSRect(x: 0, y: bounds.height - Self.height + 4, width: bounds.width, height: Self.height - 8)
    }
}

private final class MemberRow: NativeView {
    static let height: CGFloat = 44
    private let avatar = NativeAvatar()
    private let name: NSTextField
    private let badge = CALayer()
    /// Do Not Disturb's moon, in the badge's place.
    private let moon = NSImageView()
    private let status: PresenceStatus
    private let raised: Bool
    private let open: (NSView) -> Void
    private lazy var action = NativeButton("") { [weak self] in
        guard let self else { return }; self.open(self)
    }

    /// `color`: the member's highest colored role, shown on their name.
    init(member: Member, status: PresenceStatus, quiet: Bool, raised: Bool, unwatched: Bool = false, color: Int? = nil, open: @escaping (NSView) -> Void) {
        self.status = status
        self.raised = raised
        self.open = open
        name = NativeStyle.label(member.displayName, size: 12)
        super.init(raised ? NativeStyle.sidebarRaised : NativeStyle.sidebar)
        addSubview(avatar); addSubview(name); addSubview(action)
        action.layer?.backgroundColor = NSColor.clear.cgColor
        action.profileFeedback = true
        action.setAccessibilityIdentifier("profile-member-\(member.id)")
        action.setAccessibilityLabel("Open profile for \(member.displayName)")
        avatar.update(member)
        name.textColor = color.map(NSColor.init(caperRGB:)) ?? (quiet && status != .offline ? NativeStyle.muted : NativeStyle.text)
        alphaValue = status == .offline ? 0.6 : 1
        badge.cornerRadius = 5; badge.borderWidth = 2
        badge.zPosition = 1
        badge.isHidden = unwatched
        layer?.addSublayer(badge)
        moon.image = NSImage(systemSymbolName: "moon.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 7, weight: .bold))
        moon.imageScaling = .scaleNone
        moon.setAccessibilityElement(false)
        moon.isHidden = unwatched || status != .dnd
        // Over the badge, under the row's button so a click still opens the profile.
        moon.wantsLayer = true
        moon.layer?.zPosition = 2
        addSubview(moon, positioned: .below, relativeTo: action)
        applyBadgeColors()
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityIdentifier("member-\(member.id)")
        setAccessibilityLabel(unwatched ? member.displayName : "\(member.displayName), \(status.label)")
        name.setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    private func applyBadgeColors() {
        let background = raised ? NativeStyle.sidebarRaised : NativeStyle.sidebar
        badge.backgroundColor = (status == .online ? NativeStyle.green : status == .idle
            ? NSColor(srgbRed: 0.72, green: 0.60, blue: 0.35, alpha: 1) : status == .dnd ? NativeStyle.raised : NativeStyle.muted).cgColor
        badge.borderColor = background.cgColor
        moon.contentTintColor = NativeStyle.text
    }
    override func applyTheme() {
        super.applyTheme()
        applyBadgeColors()
    }
    override func layout() {
        super.layout()
        // Web's row: the 30-point avatar 8 in and centered, the name 10 after it
        // (its text field draws 2 points inside its frame).
        let side: CGFloat = 30, inset: CGFloat = 8
        avatar.frame = NSRect(x: inset, y: ((bounds.height - side) / 2).rounded(), width: side, height: side)
        let nameHeight = ceil(name.cell?.cellSize.height ?? 16)
        name.frame = NSRect(x: avatar.frame.maxX + 8, y: ((bounds.height - nameHeight) / 2).rounded(),
                            width: max(0, bounds.width - avatar.frame.maxX - 8 - inset), height: nameHeight)
        action.frame = bounds
        CATransaction.begin(); CATransaction.setDisableActions(true)
        // Do Not Disturb's moon needs a larger badge, as on your own avatar.
        let edge: CGFloat = status == .dnd ? 13 : 10
        badge.frame = NSRect(x: avatar.frame.maxX - 10, y: avatar.frame.maxY - 10, width: edge, height: edge)
        badge.cornerRadius = edge / 2
        CATransaction.commit()
        moon.frame = badge.frame
    }
}
