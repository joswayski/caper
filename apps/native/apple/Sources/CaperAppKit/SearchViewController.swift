import AppKit
import CaperCore

@MainActor
final class SearchViewController: NSViewController, NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate {
    private let model: AppModel
    private let onClose: () -> Void
    private var scope: SearchScope = .all
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var hasTags: Set<String> = []
    private var hits: [SearchHit] = []
    private var hasMore = false
    private var nextOffset: Int?
    private var searchTask: Task<Void, Never>?

    private let searchField = NSSearchField()
    private let scopePopup = NSPopUpButton()
    private let sortControl = NSSegmentedControl()
    private let statusLabel = NSTextField(labelWithString: "Try a phrase, describe a photo (like “red car”), or pick a filter.")
    private let tableView = NSTableView()
    private let loadMoreButton = NSButton(title: "Load more", target: nil, action: nil)

    private static let hasOptions: [(tag: String, label: String)] = [
        ("image", "Image"),
        ("video", "Video"),
        ("voice", "Voice"),
        ("emoji", "Emoji"),
        ("file", "File"),
        ("link", "Link"),
        ("pin", "Pinned"),
    ]

    private var activeSpaceID: String? { model.conversationSpaceID }
    private var activeSpaceName: String? {
        guard activeSpaceID != nil else { return nil }
        return model.detail?.space.name
    }

    init(model: AppModel, onClose: @escaping () -> Void) {
        self.model = model
        self.onClose = onClose
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 680, height: 580))
        root.wantsLayer = true
        root.layer?.backgroundColor = NativeStyle.conversation.cgColor
        view = root

        searchField.placeholderString = "Search everywhere — words, photos, videos, emoji, from:@user, in:#channel"
        searchField.delegate = self
        searchField.translatesAutoresizingMaskIntoConstraints = false

        scopePopup.removeAllItems()
        scopePopup.addItem(withTitle: "Everywhere")
        scopePopup.lastItem?.tag = 0
        if let name = activeSpaceName, !name.isEmpty {
            scopePopup.addItem(withTitle: "Only in \(name)")
            scopePopup.lastItem?.tag = 1
        }
        scopePopup.addItem(withTitle: "Direct messages")
        scopePopup.lastItem?.tag = 2
        scopePopup.selectItem(withTag: 0)
        scopePopup.target = self
        scopePopup.action = #selector(scopeChanged(_:))
        scopePopup.translatesAutoresizingMaskIntoConstraints = false

        sortControl.segmentCount = 3
        sortControl.setLabel("Relevant", forSegment: 0)
        sortControl.setLabel("Newest", forSegment: 1)
        sortControl.setLabel("Oldest", forSegment: 2)
        sortControl.selectedSegment = 0
        sortControl.target = self
        sortControl.action = #selector(sortChanged(_:))
        sortControl.translatesAutoresizingMaskIntoConstraints = false

        let controlsRow = NSStackView(views: [scopePopup, NSView(), sortControl])
        controlsRow.orientation = .horizontal
        controlsRow.alignment = .centerY
        controlsRow.translatesAutoresizingMaskIntoConstraints = false

        let hasButtons: [NSButton] = Self.hasOptions.enumerated().map { idx, opt in
            let btn = NSButton(title: opt.label, target: self, action: #selector(toggleHasTag(_:)))
            btn.setButtonType(.pushOnPushOff)
            btn.bezelStyle = .recessed
            btn.tag = idx
            return btn
        }
        let hasRow = NSStackView(views: hasButtons)
        hasRow.orientation = .horizontal
        hasRow.spacing = 6
        hasRow.translatesAutoresizingMaskIntoConstraints = false

        statusLabel.font = .systemFont(ofSize: 12)
        statusLabel.textColor = NativeStyle.muted
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("hit"))
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)
        tableView.headerView = nil
        tableView.backgroundColor = .clear
        tableView.intercellSpacing = NSSize(width: 0, height: 4)
        tableView.dataSource = self
        tableView.delegate = self
        tableView.target = self
        tableView.action = #selector(openSelectedHit)

        let scroll = NSScrollView()
        scroll.documentView = tableView
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.borderType = .noBorder
        scroll.translatesAutoresizingMaskIntoConstraints = false

        loadMoreButton.target = self
        loadMoreButton.action = #selector(loadMore)
        loadMoreButton.isHidden = true
        loadMoreButton.translatesAutoresizingMaskIntoConstraints = false

        let closeButton = NSButton(title: "Close", target: self, action: #selector(closeSheet))
        closeButton.keyEquivalent = "\u{1b}"
        closeButton.translatesAutoresizingMaskIntoConstraints = false

        let footer = NSStackView(views: [loadMoreButton, NSView(), closeButton])
        footer.orientation = .horizontal
        footer.translatesAutoresizingMaskIntoConstraints = false

        [searchField, controlsRow, hasRow, statusLabel, scroll, footer].forEach(root.addSubview)

        NSLayoutConstraint.activate([
            searchField.topAnchor.constraint(equalTo: root.topAnchor, constant: 14),
            searchField.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            searchField.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),

            controlsRow.topAnchor.constraint(equalTo: searchField.bottomAnchor, constant: 8),
            controlsRow.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            controlsRow.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),

            hasRow.topAnchor.constraint(equalTo: controlsRow.bottomAnchor, constant: 8),
            hasRow.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),

            statusLabel.topAnchor.constraint(equalTo: hasRow.bottomAnchor, constant: 8),
            statusLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            statusLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),

            scroll.topAnchor.constraint(equalTo: statusLabel.bottomAnchor, constant: 6),
            scroll.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),
            scroll.bottomAnchor.constraint(equalTo: footer.topAnchor, constant: -10),

            footer.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            footer.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),
            footer.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -12),
        ])
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.makeFirstResponder(searchField)
    }

    func controlTextDidChange(_ obj: Notification) {
        scheduleSearch(append: false)
    }

    @objc private func scopeChanged(_ sender: NSPopUpButton) {
        switch sender.selectedTag() {
        case 1: scope = .space
        case 2: scope = .direct
        default: scope = .all
        }
        scheduleSearch(append: false)
    }

    @objc private func sortChanged(_ sender: NSSegmentedControl) {
        sortTouched = true
        switch sender.selectedSegment {
        case 1: sort = .newest
        case 2: sort = .oldest
        default: sort = .relevant
        }
        scheduleSearch(append: false)
    }

    @objc private func toggleHasTag(_ sender: NSButton) {
        guard Self.hasOptions.indices.contains(sender.tag) else { return }
        let tag = Self.hasOptions[sender.tag].tag
        if sender.state == .on { hasTags.insert(tag) } else { hasTags.remove(tag) }
        scheduleSearch(append: false)
    }

    @objc private func loadMore() {
        scheduleSearch(append: true)
    }

    @objc private func closeSheet() {
        searchTask?.cancel()
        onClose()
    }

    @objc private func openSelectedHit() {
        let row = tableView.selectedRow
        guard hits.indices.contains(row) else { return }
        let hit = hits[row]
        searchTask?.cancel()
        onClose()
        if let url = URL(string: "caper://m/\(hit.channelId)/\(hit.message.id)") {
            _ = model.openMessageLink(url)
        }
    }

    private func scheduleSearch(append: Bool) {
        searchTask?.cancel()
        let q = searchField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty && hasTags.isEmpty {
            hits = []
            hasMore = false
            nextOffset = nil
            statusLabel.stringValue = "Try a phrase, describe a photo (like “red car”), or pick a filter."
            loadMoreButton.isHidden = true
            tableView.reloadData()
            return
        }
        let offset = append ? (nextOffset ?? 0) : 0
        let effectiveSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        let currentScope = scope
        let spaceId = currentScope == .space ? activeSpaceID : nil
        let preferSpaceId = currentScope == .all ? activeSpaceID : nil
        let preferChannelId = currentScope == .all ? (model.selectedDirectMessageID ?? model.selectedChannelID) : nil
        let activeHas = Array(hasTags).sorted()
        if !append { statusLabel.stringValue = "Searching…" }

        searchTask = Task { [weak self] in
            if !append {
                try? await Task.sleep(nanoseconds: 220_000_000)
            }
            guard let self, !Task.isCancelled else { return }
            do {
                let page = try await model.api.search(
                    SearchQuery(
                        q: q,
                        scope: currentScope,
                        spaceId: spaceId,
                        preferSpaceId: preferSpaceId,
                        preferChannelId: preferChannelId,
                        has: activeHas,
                        sort: effectiveSort,
                        limit: 25,
                        offset: offset
                    )
                )
                guard !Task.isCancelled else { return }
                if append { self.hits.append(contentsOf: page.results) } else { self.hits = page.results }
                self.hasMore = page.hasMore
                self.nextOffset = page.nextOffset
                self.loadMoreButton.isHidden = !page.hasMore
                self.statusLabel.stringValue = self.hits.isEmpty
                    ? "No matches."
                    : "\(self.hits.count) \(self.hits.count == 1 ? "match" : "matches")"
                self.tableView.reloadData()
            } catch {
                guard !Task.isCancelled else { return }
                self.statusLabel.stringValue = "Couldn’t run search. Try again."
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { hits.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard hits.indices.contains(row) else { return 58 }
        let hit = hits[row]
        let text = hit.displayText
        var h: CGFloat = 32
        if !text.main.isEmpty { h += 26 }
        if let thumb = hit.thumbnail { h += thumb.isEmoji ? 52 : 78 }
        if text.subtleFilename != nil { h += 18 }
        return max(58, h + 10)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let hit = hits[row]
        let cell = SearchHitRowView(hit: hit, currentSpaceID: activeSpaceID)
        return cell
    }
}

@MainActor
private final class SearchHitRowView: NSView {
    private var thumbTask: Task<Void, Never>?

    init(hit: SearchHit, currentSpaceID: String?) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.item
        layer?.backgroundColor = NativeStyle.surface.cgColor
        layer?.borderWidth = 1
        layer?.borderColor = NativeStyle.border.cgColor

        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 4
        stack.translatesAutoresizingMaskIntoConstraints = false

        let metaStack = NSStackView()
        metaStack.orientation = .horizontal
        metaStack.alignment = .centerY
        metaStack.spacing = 6

        let author = NSTextField(labelWithString: hit.message.author.name)
        author.font = NativeStyle.font(12, bold: true)
        author.textColor = NativeStyle.text
        author.lineBreakMode = .byTruncatingTail

        let loc = NSTextField(labelWithString: "in \(hit.locationLabel(inSpace: currentSpaceID))")
        loc.font = NativeStyle.font(12)
        loc.textColor = NativeStyle.muted
        loc.lineBreakMode = .byTruncatingTail

        metaStack.addArrangedSubview(author)
        metaStack.addArrangedSubview(loc)

        if let badgeText = hit.matchBadge {
            let badgeBox = NSView()
            badgeBox.wantsLayer = true
            badgeBox.layer?.cornerRadius = CaperTheme.Radius.small
            badgeBox.layer?.backgroundColor = CaperThemeStore.accentSurfaceColor.cgColor
            badgeBox.layer?.borderWidth = 1
            badgeBox.layer?.borderColor = CaperThemeStore.accentColor.cgColor
            badgeBox.translatesAutoresizingMaskIntoConstraints = false

            let badgeLabel = NSTextField(labelWithString: badgeText)
            badgeLabel.font = NativeStyle.font(11, bold: true)
            badgeLabel.textColor = CaperThemeStore.accentBrightColor
            badgeLabel.translatesAutoresizingMaskIntoConstraints = false
            badgeBox.addSubview(badgeLabel)
            NSLayoutConstraint.activate([
                badgeLabel.topAnchor.constraint(equalTo: badgeBox.topAnchor, constant: 2),
                badgeLabel.bottomAnchor.constraint(equalTo: badgeBox.bottomAnchor, constant: -2),
                badgeLabel.leadingAnchor.constraint(equalTo: badgeBox.leadingAnchor, constant: 6),
                badgeLabel.trailingAnchor.constraint(equalTo: badgeBox.trailingAnchor, constant: -6),
            ])
            metaStack.addArrangedSubview(badgeBox)
        }
        stack.addArrangedSubview(metaStack)

        let display = hit.displayText
        if !display.main.isEmpty {
            let body = NSTextField(labelWithString: display.main)
            body.font = NativeStyle.font(13)
            body.textColor = NativeStyle.text
            body.lineBreakMode = .byTruncatingTail
            body.maximumNumberOfLines = 2
            stack.addArrangedSubview(body)
        }

        if let thumb = hit.thumbnail {
            let size = thumb.isEmoji ? NSSize(width: 44, height: 44) : NSSize(width: 108, height: 70)
            let imageView = NSImageView()
            imageView.imageScaling = .scaleProportionallyUpOrDown
            imageView.wantsLayer = true
            imageView.layer?.cornerRadius = CaperTheme.Radius.item
            imageView.layer?.masksToBounds = true
            imageView.layer?.backgroundColor = NativeStyle.composer.cgColor
            imageView.layer?.borderWidth = 1
            imageView.layer?.borderColor = (thumb.isMatched ? CaperThemeStore.accentBrightColor : NativeStyle.border).cgColor
            imageView.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([
                imageView.widthAnchor.constraint(equalToConstant: size.width),
                imageView.heightAnchor.constraint(equalToConstant: size.height),
            ])
            if let cached = SearchThumbnailLoader.cached(key: thumb.key) {
                imageView.image = NSImage(cgImage: cached, size: size)
            } else if let url = URL(string: thumb.url) {
                thumbTask = Task { [weak imageView] in
                    if let cg = await SearchThumbnailLoader.load(key: thumb.key, url: url, maxPixelSize: 240),
                       !Task.isCancelled {
                        imageView?.image = NSImage(cgImage: cg, size: size)
                    }
                }
            }
            stack.addArrangedSubview(imageView)
        }

        if let fname = display.subtleFilename {
            let fnameLabel = NSTextField(labelWithString: fname)
            fnameLabel.font = NativeStyle.font(11)
            fnameLabel.textColor = NativeStyle.muted
            fnameLabel.lineBreakMode = .byTruncatingMiddle
            stack.addArrangedSubview(fnameLabel)
        }

        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            stack.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -8),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        thumbTask?.cancel()
    }
}
