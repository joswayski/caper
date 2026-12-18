import CaperCore
import UIKit

/// The member list on phones (SwiftUI's MembersOverlay and MemberPresenceView):
/// a rounded panel that slides over the conversation from the trailing edge,
/// below its header, over a dimmed conversation. The channel's readers lead;
/// each group splits into Online, Offline and Status unavailable.
final class MembersPanel: UIView, UICollectionViewDelegate, UISearchTextFieldDelegate {
    private enum Item: Hashable {
        case label(String, Int, primary: Bool, group: String)
        case member(String, group: String)
        case note(String)
        /// A large space's Show more members ("Loading members…" while it loads).
        case loadMore(loading: Bool)
    }

    private let model: AppModel
    private let dimming = UIView()
    private let panel = UIView()
    private let count = UIKitStyle.label(size: 10, weight: .bold, color: UIKitStyle.muted)
    private lazy var searchButton = IconButton(icon: "search", label: "Search members", size: 16) { [weak self] in self?.startSearch() }
    private lazy var closeButton = IconButton(icon: "x", label: "Close member list", size: 18) { [weak self] in self?.close() }
    private let search = UISearchTextField()
    private lazy var clearSearch = IconButton(icon: "x", label: "Clear and close member search", size: 16) { [weak self] in self?.endSearch() }
    private let searchRow = UIStackView()
    private var collection: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, Item>!
    private var members: [String: Member] = [:]
    /// Each listed member's status, so a change within a section (online to
    /// idle or Do Not Disturb) redraws its row.
    private var statuses: [String: PresenceStatus] = [:]
    private var quiet: Set<String> = []
    /// A large space's loaded members past the watched ones ("More members"): no status dot.
    private var unwatched: Set<String> = []
    private var colors: [String: Int] = [:]
    private let observer = ModelObserver()
    /// Opens a member's profile, when profiles are available.
    var openProfile: ((Member) -> Void)?
    var closed: (() -> Void)?
    var searchClosed: (() -> Void)?
    private(set) var isOpen = false
    /// Wide layouts' leading-edge resize handle.
    let handle = ResizeHandle(label: "Member list width", identifier: "members-panel-resize")
    private var floating: [NSLayoutConstraint] = []
    private var docked: [NSLayoutConstraint] = []
    /// Wide layouts: SwiftUI's MemberPresenceView beside the conversation, a
    /// plain column with a leading rule, no dimming and a resize handle.
    /// Phones: the rounded panel over a dimmed conversation.
    var side = false {
        didSet {
            guard side != oldValue else { return }
            NSLayoutConstraint.deactivate(side ? floating : docked)
            NSLayoutConstraint.activate(side ? docked : floating)
            dimming.isHidden = side
            panel.layer.cornerRadius = side ? 0 : CaperTheme.Radius.canvas
            panel.layer.shadowOpacity = side ? 0 : 0.45
            if side { panel.layer.shadowPath = nil } else { setNeedsLayout() }
            panel.layer.borderWidth = side ? 0 : 1
            sideRule.isHidden = !side
            handle.isHidden = !side
            panelSwipe.isEnabled = !side
            panel.accessibilityViewIsModal = !side
            accessibilityViewIsModal = !side
        }
    }
    private let sideRule = UIView()
    private var panelSwipe: DirectionalSwipe!

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isHidden = true
        dimming.backgroundColor = UIColor.black.withAlphaComponent(0.25)
        dimming.translatesAutoresizingMaskIntoConstraints = false
        dimming.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(dismissTap)))
        dimming.isAccessibilityElement = false
        addSubview(dimming)

        panel.backgroundColor = UIKitStyle.sidebar
        panel.layer.cornerRadius = CaperTheme.Radius.canvas
        panel.layer.borderWidth = 1
        panel.layer.borderColor = UIKitStyle.border.cgColor
        panel.layer.shadowColor = UIColor.black.cgColor
        panel.layer.shadowOpacity = 0.45
        panel.layer.shadowRadius = 16
        panel.layer.shadowOffset = CGSize(width: -12, height: 0)
        panel.translatesAutoresizingMaskIntoConstraints = false
        panel.accessibilityViewIsModal = true
        // Modal among the conversation's views too, not only beside the dimming.
        accessibilityViewIsModal = true
        panel.accessibilityIdentifier = "members-panel"
        addSubview(panel)
        // A swipe right on the panel follows the finger out, from wherever a
        // slide had it; it leaves the list's vertical scrolling alone.
        let swipe = DirectionalSwipe(direction: 1)
        swipe.allowed = { [weak self] in self?.isOpen ?? false }
        swipe.moved = { [weak self] distance in
            guard let self else { return }
            self.pose(shown: self.travel - min(self.travel, max(0, self.grab() + distance)))
        }
        swipe.ended = { [weak self] lift in
            self?.grabbed = nil
            guard let self, self.isOpen else { return }
            // As SwiftUI's MembersSwipe: halfway, or a fling, closes it, and
            // the panel carries on out at the finger's speed.
            let release = lift.map {
                DrawerRelease(open: true, position: 1 - self.panel.transform.tx / self.travel, velocity: -$0.velocity,
                              distance: -$0.reach, travel: self.travel, shadow: Self.shadowRoom)
            }
            if let release, release.commit { self.close(sliding: release); return }
            self.settle(release) { self.pose(shown: self.travel) }
        }
        panel.addGestureRecognizer(swipe)
        panelSwipe = swipe
        sideRule.backgroundColor = UIKitStyle.border
        sideRule.isHidden = true
        sideRule.translatesAutoresizingMaskIntoConstraints = false
        panel.addSubview(sideRule)
        handle.isHidden = true
        handle.translatesAutoresizingMaskIntoConstraints = false
        addSubview(handle)

        let title = UIKitStyle.label("Members", size: 12, weight: .bold, color: UIKitStyle.muted)
        title.accessibilityTraits = .header
        searchButton.tintColor = UIKitStyle.muted
        closeButton.tintColor = UIKitStyle.muted
        let bar = UIStackView(arrangedSubviews: [title, count, UIView(), searchButton, closeButton])
        bar.spacing = 6
        bar.alignment = .center
        bar.translatesAutoresizingMaskIntoConstraints = false
        let rule = UIView()
        rule.backgroundColor = UIKitStyle.border
        rule.translatesAutoresizingMaskIntoConstraints = false

        search.placeholder = "Name or username"
        search.font = UIKitStyle.font(12)
        search.textColor = UIKitStyle.text
        search.keyboardAppearance = .default
        search.autocorrectionType = .no
        search.autocapitalizationType = .none
        search.returnKeyType = .done
        search.delegate = self
        search.accessibilityLabel = "Search members"
        search.addAction(UIAction { [weak self] _ in self?.model.presence.query = self?.search.text ?? "" }, for: .editingChanged)
        clearSearch.tintColor = UIKitStyle.muted
        [search, clearSearch].forEach(searchRow.addArrangedSubview)
        searchRow.spacing = 4
        searchRow.alignment = .center
        searchRow.isHidden = true

        var list = UICollectionLayoutListConfiguration(appearance: .plain)
        list.showsSeparators = false
        list.backgroundColor = .clear
        collection = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: list))
        collection.backgroundColor = .clear
        collection.delegate = self
        collection.keyboardDismissMode = .onDrag
        collection.accessibilityIdentifier = "member-list"
        let column = UIStackView(arrangedSubviews: [searchRow, collection])
        column.axis = .vertical
        column.translatesAutoresizingMaskIntoConstraints = false
        [bar, rule, column].forEach(panel.addSubview)

        let labelCell = UICollectionView.CellRegistration<UICollectionViewListCell, Item> { cell, _, item in
            var content = UIListContentConfiguration.cell()
            var background = UIBackgroundConfiguration.clear()
            cell.accessibilityIdentifier = nil
            switch item {
            case let .label(title, count, primary, group):
                let text = NSMutableAttributedString(string: title + "  ", attributes: [.font: UIKitStyle.font(11, .bold)])
                text.append(NSAttributedString(string: "\(count)", attributes: [.font: UIKitStyle.font(10, .bold)]))
                content.attributedText = text
                content.textProperties.color = primary ? UIKitStyle.text : UIKitStyle.muted
                content.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 12, bottom: 2, trailing: 12)
                cell.accessibilityTraits = .header
                cell.accessibilityLabel = "\(title), \(count)"
                if group == "channel" { background.backgroundColor = UIKitStyle.sidebarRaised }
            case let .note(text):
                content.text = text
                cell.accessibilityTraits = .staticText
                cell.accessibilityLabel = text
                content.textProperties.font = UIKitStyle.font(11)
                content.textProperties.color = UIKitStyle.muted
                content.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12)
            case let .loadMore(loading):
                let title = loading ? "Loading members…" : "Show more members"
                content.text = title
                content.textProperties.font = UIKitStyle.font(12, .medium)
                content.textProperties.color = loading ? UIKitStyle.muted : UIKitStyle.text
                content.textProperties.alignment = .center
                content.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12)
                cell.accessibilityTraits = loading ? [.button, .notEnabled] : .button
                cell.accessibilityLabel = title
                cell.accessibilityIdentifier = "member-load-more"
            case .member: break
            }
            cell.contentConfiguration = content
            cell.backgroundConfiguration = background
        }
        let memberCell = UICollectionView.CellRegistration<MemberCell, Item> { [weak self] cell, _, item in
            guard let self, case let .member(id, group) = item, let member = self.members[id] else { return }
            cell.configure(member, status: self.statuses[id] ?? .unknown, quiet: self.quiet.contains(id),
                           raised: group == "channel", opens: self.openProfile != nil, unwatched: self.unwatched.contains(id),
                           color: self.colors[id])
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: collection) { collection, path, item in
            if case .member = item { return collection.dequeueConfiguredReusableCell(using: memberCell, for: path, item: item) }
            return collection.dequeueConfiguredReusableCell(using: labelCell, for: path, item: item)
        }

        NSLayoutConstraint.activate([
            dimming.topAnchor.constraint(equalTo: topAnchor),
            dimming.leadingAnchor.constraint(equalTo: leadingAnchor),
            dimming.trailingAnchor.constraint(equalTo: trailingAnchor),
            dimming.bottomAnchor.constraint(equalTo: bottomAnchor),
            sideRule.leadingAnchor.constraint(equalTo: panel.leadingAnchor),
            sideRule.topAnchor.constraint(equalTo: panel.topAnchor),
            sideRule.bottomAnchor.constraint(equalTo: panel.bottomAnchor),
            sideRule.widthAnchor.constraint(equalToConstant: 1),
            handle.leadingAnchor.constraint(equalTo: leadingAnchor, constant: -4),
            handle.topAnchor.constraint(equalTo: topAnchor),
            handle.bottomAnchor.constraint(equalTo: bottomAnchor),
            handle.widthAnchor.constraint(equalToConstant: 8),
            bar.topAnchor.constraint(equalTo: panel.topAnchor),
            bar.leadingAnchor.constraint(equalTo: panel.leadingAnchor, constant: 12),
            bar.trailingAnchor.constraint(equalTo: panel.trailingAnchor, constant: -4),
            bar.heightAnchor.constraint(equalToConstant: 50),
            rule.topAnchor.constraint(equalTo: bar.bottomAnchor),
            rule.leadingAnchor.constraint(equalTo: panel.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: panel.trailingAnchor),
            rule.heightAnchor.constraint(equalToConstant: 1),
            column.topAnchor.constraint(equalTo: rule.bottomAnchor),
            column.leadingAnchor.constraint(equalTo: panel.leadingAnchor, constant: 6),
            column.trailingAnchor.constraint(equalTo: panel.trailingAnchor, constant: -6),
            column.bottomAnchor.constraint(equalTo: panel.bottomAnchor, constant: -6),
            search.heightAnchor.constraint(equalToConstant: 36),
        ])
        floating = [
            panel.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            panel.bottomAnchor.constraint(equalTo: safeAreaLayoutGuide.bottomAnchor, constant: -8),
            panel.widthAnchor.constraint(equalToConstant: 280).withPriority(.defaultHigh),
            panel.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -64),
            panel.trailingAnchor.constraint(equalTo: safeAreaLayoutGuide.trailingAnchor, constant: -8),
        ]
        docked = [
            panel.topAnchor.constraint(equalTo: topAnchor),
            panel.bottomAnchor.constraint(equalTo: bottomAnchor),
            panel.leadingAnchor.constraint(equalTo: leadingAnchor),
            panel.trailingAnchor.constraint(equalTo: trailingAnchor),
        ]
        NSLayoutConstraint.activate(floating)
    }

    /// The handle hangs 4 points outside the column's leading edge.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        super.point(inside: point, with: event) || (!handle.isHidden && handle.frame.contains(point))
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    // MARK: Presentation

    /// VoiceOver's two-finger scrub closes the panel, not the conversation.
    override func accessibilityPerformEscape() -> Bool {
        guard isOpen else { return false }
        close()
        return true
    }

    func open() {
        guard !isOpen else { return }
        let arriving = isHidden
        halt()
        isOpen = true
        isHidden = false
        isUserInteractionEnabled = true
        observer.start { [weak self] in self?.render() }
        layoutIfNeeded()
        if UIKitStyle.reduceMotion {
            pose(shown: travel)
        } else {
            // Arrives from past the trailing edge, so its shadow travels with
            // it, or carries on from where a slide out had it.
            if arriving { pose(shown: 0) }
            let animator = UIViewPropertyAnimator(duration: 0.24, timingParameters: UIKitStyle.easeOut)
            animator.addAnimations { self.pose(shown: self.travel) }
            slide = animator
            animator.startAnimation()
        }
        UIAccessibility.post(notification: .screenChanged, argument: panel)
    }

    /// The panel's shadow travels with it, past the trailing edge.
    private static let shadowRoom: CGFloat = 24
    /// From the panel's resting leading edge (its center ignores the
    /// transform) past the screen's trailing edge, as the web drawer's: the
    /// panel sits inside the trailing safe area and its margin, which a
    /// sideways island's column makes wide, so its width alone left part of
    /// it on screen when a slide out ended.
    private var travel: CGFloat {
        max(1, bounds.maxX - (panel.center.x - panel.bounds.width / 2) + Self.shadowRoom)
    }
    /// The running slide in or out, which a finger stops where it is.
    private var slide: UIViewPropertyAnimator?
    /// While a finger moves the panel: how far it was past its open place
    /// when the finger took it.
    private var grabbed: CGFloat?

    /// Places the panel with this much of its travel in view, the backdrop
    /// dimming with it.
    private func pose(shown: CGFloat) {
        panel.transform = CGAffineTransform(translationX: travel - shown, y: 0)
        dimming.alpha = shown / travel
    }

    /// Stops a running slide where it is drawn.
    private func halt() {
        if slide?.state == .active { slide?.stopAnimation(true) }
        slide = nil
    }

    /// Where the panel was when the finger took it, stopping any slide there,
    /// so it moves on from under the finger rather than jumping.
    private func grab() -> CGFloat {
        if let grabbed { return grabbed }
        halt()
        let start = panel.transform.tx
        grabbed = start
        return start
    }

    /// A swipe left on the timeline: the panel follows the finger in, and
    /// back out when the finger goes back. It catches a panel sliding out.
    func follow(_ distance: CGFloat) {
        guard !isOpen else { return }
        if isHidden {
            isHidden = false
            observer.start { [weak self] in self?.render() }
            layoutIfNeeded()
            pose(shown: 0)
        }
        isUserInteractionEnabled = true
        pose(shown: min(travel, max(0, travel - grab() + distance)))
    }

    /// The swipe lifted (or, nil, the system took it). As SwiftUI's
    /// MembersSwipe, halfway or a fling opens it, and it reports that;
    /// otherwise it slides back out.
    func release(_ lift: DirectionalSwipe.Lift?) -> Bool {
        grabbed = nil
        guard !isOpen, !isHidden else { return false }
        let release = lift.map {
            DrawerRelease(open: false, position: 1 - panel.transform.tx / travel, velocity: $0.velocity,
                          distance: $0.reach, travel: travel, shadow: Self.shadowRoom)
        }
        guard let release, release.commit else {
            slideOut(release)
            return false
        }
        isOpen = true
        settle(release) { self.pose(shown: self.travel) }
        UIAccessibility.post(notification: .screenChanged, argument: panel)
        return true
    }

    private func settle(_ release: DrawerRelease?, _ changes: @escaping () -> Void) {
        guard !UIKitStyle.reduceMotion else { return changes() }
        let animator = UIViewPropertyAnimator.drawer(release)
        animator.addAnimations(changes)
        slide = animator
        animator.startAnimation()
    }

    /// Finishes a swipe out at the finger's speed (nil: a short or taken
    /// swipe going back), then hides. Touches pass through to the
    /// conversation meanwhile, where a swipe left catches it again.
    private func slideOut(_ release: DrawerRelease?) {
        guard !UIKitStyle.reduceMotion else { return hide() }
        isUserInteractionEnabled = false
        let animator = UIViewPropertyAnimator.drawer(release)
        animator.addAnimations { self.pose(shown: 0) }
        // A stopped slide calls nothing: whatever stopped it owns the panel.
        animator.addCompletion { [weak self] position in if position == .end { self?.hide() } }
        slide = animator
        animator.startAnimation()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if !side && !panel.bounds.isEmpty {
            panel.layer.shadowPath = UIBezierPath(roundedRect: panel.bounds, cornerRadius: panel.layer.cornerRadius).cgPath
        } else {
            panel.layer.shadowPath = nil
        }
    }

    private func hide() {
        halt()
        grabbed = nil
        isHidden = true
        isUserInteractionEnabled = true
        observer.stop()
    }

    /// Closing is instant, as everywhere in Caper, except that a released
    /// swipe (`sliding`) carries the panel on out at the finger's speed.
    /// `report: false` is the conversation's own change (a toggle or a
    /// layout), not the reader closing it here.
    func close(report: Bool = true, sliding release: DrawerRelease? = nil) {
        guard isOpen || !isHidden else { return }
        isOpen = false
        endSearch()
        if let release { slideOut(release) } else { hide() }
        if report { closed?() }
    }

    @objc private func dismissTap() { close() }

    // MARK: Search

    private func startSearch() {
        searchRow.isHidden = false
        searchButton.isHidden = true
        search.becomeFirstResponder()
    }

    /// Escape in member search ends it, as on web.
    override var keyCommands: [UIKeyCommand]? {
        guard !searchRow.isHidden else { return nil }
        // The search field would otherwise take Escape as a system key.
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(escapeSearch))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape]
    }
    @objc private func escapeSearch() { endSearch() }

    private func endSearch() {
        let wasSearching = !searchRow.isHidden
        defer { if wasSearching { searchClosed?() } }
        search.text = ""
        model.presence.query = ""
        searchRow.isHidden = true
        searchButton.isHidden = false
        search.resignFirstResponder()
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        textField.resignFirstResponder()
        return true
    }

    // MARK: Content

    private func render() {
        let presence = model.presence
        let detail = model.detail
        // A large space's payload lists only its first page; the header counts everyone.
        count.text = detail.map { "\($0.memberCount ?? $0.members.count)" }
        var items: [Item] = []
        var shown: [String: Member] = [:]
        var shownStatuses: [String: PresenceStatus] = [:]
        var quietIDs: Set<String> = []
        var unwatchedIDs: Set<String> = []
        var shownColors: [String: Int] = [:]
        if detail?.members.isEmpty != false {
            items = [.note("No members to show.")]
        } else if presence.loading {
            items = [.note("Loading members…")]
        } else if presence.searching {
            items = [.note("Searching…")]
        } else {
            let roleColors = detail?.roleColorMap() ?? [:]
            let visible = presence.visibleMembers.map { model.profiled($0) }
            if visible.isEmpty { items.append(.note("No matching members.")) }
            func sections(_ members: [Member], group: String, quiet: Bool) {
                var online: [(Member, PresenceStatus)] = []
                var offline: [(Member, PresenceStatus)] = []
                var unknown: [(Member, PresenceStatus)] = []
                var more: [Member] = []
                for member in members {
                    if presence.isUnwatched(member) {
                        more.append(member)
                    } else {
                        let status = model.memberStatus(for: member)
                        if status.connected { online.append((member, status)) }
                        else if status == .offline { offline.append((member, status)) }
                        else { unknown.append((member, status)) }
                    }
                }
                for (title, rows, isOffline) in [("Online", online, false), ("Offline", offline, true), ("Status unavailable", unknown, false)] where !rows.isEmpty {
                    items.append(.label(title, rows.count, primary: false, group: group))
                    for (member, status) in rows {
                        shown[member.id] = member
                        shownStatuses[member.id] = status
                        if let color = SpaceDetail.roleColor(of: member, using: roleColors) { shownColors[member.id] = color }
                        if quiet || isOffline { quietIDs.insert(member.id) }
                        items.append(.member(member.id, group: group))
                    }
                }
                // A large space's loaded members past the 400 watched by id: listed, without status.
                guard !more.isEmpty else { return }
                items.append(.label("More members", more.count, primary: false, group: group))
                for member in more {
                    shown[member.id] = member
                    if let color = SpaceDetail.roleColor(of: member, using: roleColors) { shownColors[member.id] = color }
                    unwatchedIDs.insert(member.id)
                    if quiet { quietIDs.insert(member.id) }
                    items.append(.member(member.id, group: group))
                }
            }
            if let groups = detail?.memberGroups(channelID: model.selectedChannelID) {
                let ids = Set(groups.inChannel.map(\.id))
                let top = visible.filter { ids.contains($0.id) }
                let rest = visible.filter { !ids.contains($0.id) }
                let name = detail?.channels.first { $0.id == model.selectedChannelID }?.name ?? ""
                if !top.isEmpty {
                    items.append(.label("In #\(name)", top.count, primary: true, group: "channel"))
                    sections(top, group: "channel", quiet: false)
                }
                if !rest.isEmpty {
                    items.append(.label("Others in this space", rest.count, primary: false, group: "others"))
                    sections(rest, group: "others", quiet: true)
                }
            } else {
                sections(visible, group: "space", quiet: false)
            }
            // Reaching it loads the next page too; the button serves keyboards and VoiceOver.
            if presence.canLoadMore { items.append(.loadMore(loading: presence.loadingMore)) }
        }
        let previousMembers = members
        let previousStatuses = statuses
        let previousQuiet = quiet
        let previousUnwatched = unwatched
        let previousColors = colors
        members = shown
        statuses = shownStatuses
        quiet = quietIDs
        unwatched = unwatchedIDs
        colors = shownColors
        let existingItems = Set(dataSource.snapshot().itemIdentifiers)
        var snapshot = NSDiffableDataSourceSnapshot<Int, Item>()
        snapshot.appendSections([0])
        snapshot.appendItems(items)
        let changedMembers = items.filter { item in
            guard existingItems.contains(item), case let .member(id, _) = item else { return false }
            return previousMembers[id] != shown[id]
                || previousStatuses[id] != shownStatuses[id]
                || previousQuiet.contains(id) != quietIDs.contains(id)
                || previousUnwatched.contains(id) != unwatchedIDs.contains(id)
                || previousColors[id] != shownColors[id]
        }
        if !changedMembers.isEmpty { snapshot.reconfigureItems(changedMembers) }
        dataSource.apply(snapshot, animatingDifferences: false)
    }

    func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt indexPath: IndexPath) -> Bool {
        switch dataSource.itemIdentifier(for: indexPath) {
        case .member: return openProfile != nil
        case .loadMore(loading: false): return true
        default: return false
        }
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        collectionView.deselectItem(at: indexPath, animated: false)
        if case .loadMore = dataSource.itemIdentifier(for: indexPath) {
            Task { [weak self] in await self?.model.presence.loadMore() }
            return
        }
        guard case let .member(id, _) = dataSource.itemIdentifier(for: indexPath), let member = members[id] else { return }
        openProfile?(member)
    }

    /// The list's end came into view: a large space loads its next page (once per page; a failure waits for the button).
    func collectionView(_ collectionView: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt indexPath: IndexPath) {
        guard case .loadMore(loading: false) = dataSource.itemIdentifier(for: indexPath) else { return }
        Task { [weak self] in await self?.model.presence.loadMoreAtEnd() }
    }
}

/// A face with its presence dot, then the name.
private final class MemberCell: UICollectionViewListCell {
    private let avatar = AvatarView(side: 30)
    private let dot = UIView()
    /// Do Not Disturb's moon, in the dot's place.
    private let moon = UIImageView(image: UIImage(systemName: "moon.fill",
        withConfiguration: UIImage.SymbolConfiguration(pointSize: 7, weight: .bold)))
    private let name = UIKitStyle.label(size: 12, weight: .medium)

    override init(frame: CGRect) {
        super.init(frame: frame)
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.layer.cornerRadius = 5
        dot.layer.borderWidth = 2
        moon.translatesAutoresizingMaskIntoConstraints = false
        moon.contentMode = .center
        moon.tintColor = UIKitStyle.text
        moon.isHidden = true
        dot.addSubview(moon)
        name.lineBreakMode = .byTruncatingTail
        [avatar, dot, name].forEach(contentView.addSubview)
        NSLayoutConstraint.activate([
            avatar.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 12),
            avatar.centerYAnchor.constraint(equalTo: contentView.centerYAnchor),
            dot.widthAnchor.constraint(equalToConstant: 10), dot.heightAnchor.constraint(equalToConstant: 10),
            dot.trailingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 1),
            dot.bottomAnchor.constraint(equalTo: avatar.bottomAnchor, constant: 1),
            moon.centerXAnchor.constraint(equalTo: dot.centerXAnchor),
            moon.centerYAnchor.constraint(equalTo: dot.centerYAnchor),
            name.leadingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 10),
            name.trailingAnchor.constraint(lessThanOrEqualTo: contentView.trailingAnchor, constant: -12),
            name.centerYAnchor.constraint(equalTo: contentView.centerYAnchor),
            contentView.heightAnchor.constraint(equalToConstant: 38).withPriority(.init(999)),
        ])
        isAccessibilityElement = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// `color`: the member's highest colored role, shown on their name.
    func configure(_ member: Member, status: PresenceStatus, quiet: Bool, raised: Bool, opens: Bool, unwatched: Bool = false, color: Int? = nil) {
        avatar.show(name: member.displayName, avatarID: member.avatarId, picture: member.avatarPicture)
        name.text = member.displayName
        let offline = status == .offline
        name.textColor = color.map(UIColor.init(caperRGB:)) ?? (quiet && !offline ? UIKitStyle.muted : UIKitStyle.text)
        contentView.alpha = offline ? 0.6 : 1
        let ring = raised ? UIKitStyle.sidebarRaised : UIKitStyle.sidebar
        dot.layer.borderColor = ring.cgColor
        switch status {
        case .online: dot.backgroundColor = UIKitStyle.green
        case .idle: dot.backgroundColor = UIColor(red: 0.72, green: 0.60, blue: 0.35, alpha: 1)
        case .dnd: dot.backgroundColor = UIKitStyle.raised
        case .offline, .unknown: dot.backgroundColor = UIKitStyle.muted
        }
        dot.transform = status == .dnd ? CGAffineTransform(scaleX: 1.3, y: 1.3) : .identity
        moon.isHidden = status != .dnd
        dot.isHidden = unwatched
        var background = UIBackgroundConfiguration.clear()
        if raised { background.backgroundColor = UIKitStyle.sidebarRaised }
        backgroundConfiguration = background
        let state = status == .dnd ? status.label : status.label.lowercased()
        accessibilityLabel = opens ? "Open profile for \(member.displayName)" : member.displayName
        accessibilityValue = unwatched ? nil : state
        accessibilityIdentifier = "member-\(member.username)"
        accessibilityTraits = opens ? .button : .staticText
    }
}
