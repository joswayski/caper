import AppKit
import CaperCore

@MainActor
final class SearchViewController: NSViewController, NSSearchFieldDelegate, NSTableViewDataSource, NSTableViewDelegate {
    private let model: AppModel
    private let onClose: () -> Void
    private var scope: SearchScope
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var hasTags: Set<String> = []
    private var hits: [SearchHit] = []
    private var hasMore = false
    private var nextOffset: Int?
    private var searchTask: Task<Void, Never>?

    private let searchField = NSSearchField()
    private let scopeControl = NSSegmentedControl()
    private let sortControl = NSSegmentedControl()
    private let statusLabel = NSTextField(labelWithString: "Search messages, photos, voice notes, and files.")
    private let tableView = NSTableView()
    private let loadMoreButton = NSButton(title: "Load more", target: nil, action: nil)

    private static let hasOptions: [(tag: String, label: String)] = [
        ("image", "Image"),
        ("voice", "Voice"),
        ("video", "Video"),
        ("emoji", "Emoji"),
        ("file", "File"),
        ("link", "Link"),
        ("pin", "Pinned"),
    ]

    init(model: AppModel, onClose: @escaping () -> Void) {
        self.model = model
        self.onClose = onClose
        self.scope = .all
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 640, height: 540))
        view = root

        searchField.placeholderString = "Words, photos (\"red car\"), from:@user, in:#channel, has:image"
        searchField.delegate = self
        searchField.translatesAutoresizingMaskIntoConstraints = false

        scopeControl.segmentCount = 3
        scopeControl.setLabel("This space", forSegment: 0)
        scopeControl.setLabel("All spaces & DMs", forSegment: 1)
        scopeControl.setLabel("DMs", forSegment: 2)
        scopeControl.selectedSegment = scope == .space ? 0 : (scope == .all ? 1 : 2)
        scopeControl.setEnabled(model.selectedSpaceID != nil, forSegment: 0)
        scopeControl.target = self
        scopeControl.action = #selector(scopeChanged(_:))
        scopeControl.translatesAutoresizingMaskIntoConstraints = false

        sortControl.segmentCount = 3
        sortControl.setLabel("Relevant", forSegment: 0)
        sortControl.setLabel("Newest", forSegment: 1)
        sortControl.setLabel("Oldest", forSegment: 2)
        sortControl.selectedSegment = 0
        sortControl.target = self
        sortControl.action = #selector(sortChanged(_:))
        sortControl.translatesAutoresizingMaskIntoConstraints = false

        let controlsRow = NSStackView(views: [scopeControl, NSView(), sortControl])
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
        statusLabel.textColor = .secondaryLabelColor
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("hit"))
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)
        tableView.headerView = nil
        tableView.rowHeight = 56
        tableView.dataSource = self
        tableView.delegate = self
        tableView.target = self
        tableView.action = #selector(openSelectedHit)

        let scroll = NSScrollView()
        scroll.documentView = tableView
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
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

    @objc private func scopeChanged(_ sender: NSSegmentedControl) {
        switch sender.selectedSegment {
        case 0: scope = .space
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
            statusLabel.stringValue = "Search messages, photos, voice notes, and files."
            loadMoreButton.isHidden = true
            tableView.reloadData()
            return
        }
        let offset = append ? (nextOffset ?? 0) : 0
        let effectiveSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        let currentScope = scope
        let spaceId = currentScope == .space ? model.selectedSpaceID : nil
        let preferSpaceId = currentScope == .all ? model.selectedSpaceID : nil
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

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let hit = hits[row]
        let cell = NSView()
        let loc = hit.locationLabel(inSpace: model.selectedSpaceID)
        let metaText = hit.matchBadge.map { "\(hit.message.author.name) in \(loc) · \($0)" }
            ?? "\(hit.message.author.name) in \(loc)"
        let meta = NSTextField(labelWithString: metaText)
        meta.font = .systemFont(ofSize: 11, weight: .medium)
        meta.textColor = .secondaryLabelColor
        meta.lineBreakMode = .byTruncatingTail
        meta.translatesAutoresizingMaskIntoConstraints = false

        let bodyText = (hit.snippet?.isEmpty == false ? hit.snippet! : hit.message.content.text)
        let body = NSTextField(labelWithString: bodyText.isEmpty ? (hit.matchBadge ?? "Attachment") : bodyText)
        body.font = .systemFont(ofSize: 13)
        body.lineBreakMode = .byTruncatingTail
        body.maximumNumberOfLines = 2
        body.translatesAutoresizingMaskIntoConstraints = false

        cell.addSubview(meta)
        cell.addSubview(body)
        NSLayoutConstraint.activate([
            meta.topAnchor.constraint(equalTo: cell.topAnchor, constant: 6),
            meta.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 8),
            meta.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
            body.topAnchor.constraint(equalTo: meta.bottomAnchor, constant: 2),
            body.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 8),
            body.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
        ])
        return cell
    }
}
