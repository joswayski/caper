import AppKit
import CaperCore

@MainActor
final class SearchViewController: NSViewController, NSTextFieldDelegate, NSTableViewDataSource, NSTableViewDelegate {
    private enum ScopePreset: Equatable {
        case all
        case space
        case channel
        case currentDm
        case direct
    }

    private let model: AppModel
    private let onClose: () -> Void
    private var scope: SearchScope = .all
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var filters = SearchFilters()
    private var draftFilters = SearchFilters()
    private var filtersOpen = false
    private var typeaheadGroup: SearchSuggestionGroup?
    private var typeaheadIndex = 0
    private var typeaheadDismissed = false
    private var history: [SearchHistoryItem] = []
    private var hits: [SearchHit] = []
    private var hasMore = false
    private var nextOffset: Int?
    private var loading = false
    private var errorText: String?
    private var didYouMean: SearchDidYouMean?
    private var searchTask: Task<Void, Never>?
    private var historyTask: Task<Void, Never>?

    private let searchBox = NSView()
    private let searchField = NSTextField()
    private let clearQueryButton = NSButton()
    private let filtersButton = NSButton()
    private let closeButton = NSButton()

    private let scopeButton = NSButton()
    private let sortControl = NSSegmentedControl()

    private let didYouMeanBar = NSView()
    private let didYouMeanButton = NSButton()

    private let activeChipsStack = NSStackView()
    private let activeChipsScroll = NSScrollView()
    private let activeChipsContainer = NSView()

    private let filtersPanel = NSView()
    private let filtersStack = NSStackView()
    private var hasFilterButtons: [String: NSButton] = [:]
    private var fromFilterButtons: [String: NSButton] = [:]
    private var inFilterButtons: [String: NSButton] = [:]
    private var authorFilterButtons: [String: NSButton] = [:]
    private var pinnedFilterButtons: [String: NSButton] = [:]
    private var afterButton: NSButton!
    private var beforeButton: NSButton!
    private let datePicker = NSDatePicker()
    /// Which date the calendar picks while it shows: After (`true`) or Before.
    private var datePicking: Bool?

    private let typeaheadContainer = NSView()
    private let typeaheadStack = NSStackView()

    private let emptyScroll = NSScrollView()
    private let emptyStack = NSStackView()
    private let historySection = NSStackView()
    private let historyListStack = NSStackView()

    private let resultsContainer = NSView()
    private let statusLabel = NSTextField(labelWithString: "")
    private let tableView = NSTableView()
    private let tableScroll = NSScrollView()
    private let loadMoreButton = NSButton(title: "Load more", target: nil, action: nil)

    private var activeSpaceID: String? { model.conversationSpaceID }
    private var activeSpaceName: String? {
        guard activeSpaceID != nil else { return nil }
        return model.detail?.space.name
    }
    private var activeChannelName: String? {
        guard model.selectedDirectMessageID == nil, let cid = model.selectedChannelID else { return nil }
        return model.detail?.channels.first(where: { $0.id == cid })?.name
    }
    private var activeDirect: (id: String, label: String, username: String?, isGroup: Bool)? {
        guard let did = model.selectedDirectMessageID,
              let dm = model.directMessages.first(where: { $0.id == did }) else { return nil }
        if let g = dm.group { return (dm.id, g.title, nil, true) }
        if let p = dm.peer { return (dm.id, p.displayName, p.username, false) }
        return nil
    }
    private var activeDirectToken: String? {
        guard let dm = activeDirect else { return nil }
        if let u = dm.username, !u.isEmpty { return "@\(u)" }
        return dm.label
    }
    private var suggestionMembers: [(username: String, displayName: String)] {
        (model.detail?.members ?? []).map { ($0.username, $0.displayName) }
    }
    private var suggestionChannels: [String] {
        (model.detail?.channels ?? []).map(\.name)
    }
    private var suggestionDirects: [(id: String, label: String, username: String?, isGroup: Bool)] {
        model.directMessages.compactMap { dm in
            if let g = dm.group { return (dm.id, g.title, nil, true) }
            if let p = dm.peer { return (dm.id, p.displayName, p.username, false) }
            return nil
        }
    }

    init(model: AppModel, onClose: @escaping () -> Void) {
        self.model = model
        self.onClose = onClose
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        searchTask?.cancel()
        historyTask?.cancel()
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 700, height: 540))
        root.wantsLayer = true
        root.layer?.backgroundColor = NativeStyle.surface.cgColor
        root.layer?.cornerRadius = CaperTheme.Radius.card
        root.layer?.borderWidth = 1
        root.layer?.borderColor = NativeStyle.border.cgColor
        root.layer?.masksToBounds = true
        view = root

        let mainStack = NSStackView()
        mainStack.orientation = .vertical
        mainStack.alignment = .leading
        mainStack.spacing = 0
        mainStack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(mainStack)

        // 1. Header bar
        let headerBar = NSView()
        headerBar.wantsLayer = true
        headerBar.layer?.backgroundColor = NativeStyle.raised.cgColor
        headerBar.translatesAutoresizingMaskIntoConstraints = false

        searchBox.wantsLayer = true
        searchBox.layer?.backgroundColor = NativeStyle.composer.cgColor
        searchBox.layer?.cornerRadius = CaperTheme.Radius.control
        searchBox.layer?.borderWidth = 1
        searchBox.layer?.borderColor = NativeStyle.accentBright.cgColor
        searchBox.translatesAutoresizingMaskIntoConstraints = false

        let searchIcon = NSImageView()
        searchIcon.image = NSImage(systemSymbolName: "magnifyingglass", accessibilityDescription: nil)
        searchIcon.contentTintColor = NativeStyle.muted
        searchIcon.translatesAutoresizingMaskIntoConstraints = false

        searchField.isBordered = false
        searchField.drawsBackground = false
        searchField.focusRingType = .none
        searchField.font = NativeStyle.font(14)
        searchField.textColor = NativeStyle.text
        searchField.placeholderString = "Search everywhere — words, photos, videos, voice notes, files, emoji"
        searchField.delegate = self
        searchField.translatesAutoresizingMaskIntoConstraints = false

        clearQueryButton.isBordered = false
        clearQueryButton.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: "Clear search")
        clearQueryButton.contentTintColor = NativeStyle.muted
        clearQueryButton.target = self
        clearQueryButton.action = #selector(clearQuery)
        clearQueryButton.isHidden = true
        clearQueryButton.translatesAutoresizingMaskIntoConstraints = false

        [searchIcon, searchField, clearQueryButton].forEach(searchBox.addSubview)

        filtersButton.isBordered = false
        filtersButton.wantsLayer = true
        filtersButton.layer?.cornerRadius = CaperTheme.Radius.control
        filtersButton.layer?.borderWidth = 1
        filtersButton.image = NSImage(systemSymbolName: "slider.horizontal.3", accessibilityDescription: nil)
        filtersButton.imagePosition = .imageLeading
        filtersButton.title = " Filters"
        filtersButton.font = NativeStyle.font(13, bold: false)
        filtersButton.target = self
        filtersButton.action = #selector(toggleFiltersPanel)
        filtersButton.translatesAutoresizingMaskIntoConstraints = false

        closeButton.isBordered = false
        closeButton.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: "Close search")
        closeButton.contentTintColor = NativeStyle.muted
        closeButton.target = self
        closeButton.action = #selector(closeSheet)
        closeButton.keyEquivalent = "\u{1b}"
        closeButton.translatesAutoresizingMaskIntoConstraints = false

        let headerHairline = makeHairline()
        [searchBox, filtersButton, closeButton, headerHairline].forEach(headerBar.addSubview)

        NSLayoutConstraint.activate([
            headerBar.heightAnchor.constraint(equalToConstant: 58),
            searchBox.leadingAnchor.constraint(equalTo: headerBar.leadingAnchor, constant: 12),
            searchBox.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            searchBox.heightAnchor.constraint(equalToConstant: 36),
            searchBox.trailingAnchor.constraint(equalTo: filtersButton.leadingAnchor, constant: -8),

            searchIcon.leadingAnchor.constraint(equalTo: searchBox.leadingAnchor, constant: 10),
            searchIcon.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            searchIcon.widthAnchor.constraint(equalToConstant: 15),
            searchIcon.heightAnchor.constraint(equalToConstant: 15),

            searchField.leadingAnchor.constraint(equalTo: searchIcon.trailingAnchor, constant: 8),
            searchField.trailingAnchor.constraint(equalTo: clearQueryButton.leadingAnchor, constant: -4),
            searchField.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),

            clearQueryButton.trailingAnchor.constraint(equalTo: searchBox.trailingAnchor, constant: -8),
            clearQueryButton.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            clearQueryButton.widthAnchor.constraint(equalToConstant: 20),
            clearQueryButton.heightAnchor.constraint(equalToConstant: 20),

            filtersButton.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            filtersButton.heightAnchor.constraint(equalToConstant: 36),
            filtersButton.trailingAnchor.constraint(equalTo: closeButton.leadingAnchor, constant: -6),
            filtersButton.widthAnchor.constraint(greaterThanOrEqualToConstant: 90),

            closeButton.trailingAnchor.constraint(equalTo: headerBar.trailingAnchor, constant: -10),
            closeButton.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            closeButton.widthAnchor.constraint(equalToConstant: 28),
            closeButton.heightAnchor.constraint(equalToConstant: 28),

            headerHairline.leadingAnchor.constraint(equalTo: headerBar.leadingAnchor),
            headerHairline.trailingAnchor.constraint(equalTo: headerBar.trailingAnchor),
            headerHairline.bottomAnchor.constraint(equalTo: headerBar.bottomAnchor),
        ])

        // 1b. "Did you mean?" typo suggestion bar
        didYouMeanBar.isHidden = true
        didYouMeanBar.wantsLayer = true
        didYouMeanBar.layer?.backgroundColor = NativeStyle.sidebar.cgColor
        didYouMeanBar.translatesAutoresizingMaskIntoConstraints = false
        let dymPrefix = NSTextField(labelWithString: "Did you mean")
        dymPrefix.font = NativeStyle.font(12, bold: false)
        dymPrefix.textColor = NativeStyle.muted
        dymPrefix.translatesAutoresizingMaskIntoConstraints = false
        didYouMeanButton.isBordered = false
        didYouMeanButton.wantsLayer = true
        didYouMeanButton.layer?.cornerRadius = 6
        didYouMeanButton.layer?.borderWidth = 1
        didYouMeanButton.layer?.borderColor = NativeStyle.accent.cgColor
        didYouMeanButton.layer?.backgroundColor = CaperThemeStore.accentSurfaceColor.cgColor
        didYouMeanButton.font = NativeStyle.font(12, bold: true)
        didYouMeanButton.contentTintColor = NativeStyle.accentBright
        didYouMeanButton.target = self
        didYouMeanButton.action = #selector(applyDidYouMean(_:))
        didYouMeanButton.translatesAutoresizingMaskIntoConstraints = false
        let dymHairline = makeHairline()
        [dymPrefix, didYouMeanButton, dymHairline].forEach(didYouMeanBar.addSubview)
        NSLayoutConstraint.activate([
            didYouMeanBar.heightAnchor.constraint(equalToConstant: 34),
            dymPrefix.leadingAnchor.constraint(equalTo: didYouMeanBar.leadingAnchor, constant: 14),
            dymPrefix.centerYAnchor.constraint(equalTo: didYouMeanBar.centerYAnchor),
            didYouMeanButton.leadingAnchor.constraint(equalTo: dymPrefix.trailingAnchor, constant: 6),
            didYouMeanButton.centerYAnchor.constraint(equalTo: didYouMeanBar.centerYAnchor),
            didYouMeanButton.heightAnchor.constraint(equalToConstant: 22),
            dymHairline.leadingAnchor.constraint(equalTo: didYouMeanBar.leadingAnchor),
            dymHairline.trailingAnchor.constraint(equalTo: didYouMeanBar.trailingAnchor),
            dymHairline.bottomAnchor.constraint(equalTo: didYouMeanBar.bottomAnchor),
        ])

        // 2. Controls row: Scope dropdown button + segmented Sort
        let controlsBar = NSView()
        controlsBar.translatesAutoresizingMaskIntoConstraints = false

        scopeButton.isBordered = false
        scopeButton.wantsLayer = true
        scopeButton.layer?.cornerRadius = CaperTheme.Radius.control
        scopeButton.layer?.borderWidth = 1
        scopeButton.font = NativeStyle.font(12.5, bold: false)
        scopeButton.target = self
        scopeButton.action = #selector(showScopeMenu(_:))
        scopeButton.translatesAutoresizingMaskIntoConstraints = false

        sortControl.segmentCount = 3
        sortControl.setLabel("Relevant", forSegment: 0)
        sortControl.setLabel("Newest", forSegment: 1)
        sortControl.setLabel("Oldest", forSegment: 2)
        sortControl.selectedSegment = 1
        sortControl.target = self
        sortControl.action = #selector(sortChanged(_:))
        sortControl.translatesAutoresizingMaskIntoConstraints = false

        let controlsHairline = makeHairline()
        [scopeButton, sortControl, controlsHairline].forEach(controlsBar.addSubview)

        NSLayoutConstraint.activate([
            controlsBar.heightAnchor.constraint(equalToConstant: 46),
            scopeButton.leadingAnchor.constraint(equalTo: controlsBar.leadingAnchor, constant: 12),
            scopeButton.centerYAnchor.constraint(equalTo: controlsBar.centerYAnchor),
            scopeButton.heightAnchor.constraint(equalToConstant: 30),

            sortControl.trailingAnchor.constraint(equalTo: controlsBar.trailingAnchor, constant: -12),
            sortControl.centerYAnchor.constraint(equalTo: controlsBar.centerYAnchor),

            controlsHairline.leadingAnchor.constraint(equalTo: controlsBar.leadingAnchor),
            controlsHairline.trailingAnchor.constraint(equalTo: controlsBar.trailingAnchor),
            controlsHairline.bottomAnchor.constraint(equalTo: controlsBar.bottomAnchor),
        ])

        // 3. Active filter chips strip
        activeChipsContainer.isHidden = true
        activeChipsContainer.translatesAutoresizingMaskIntoConstraints = false
        activeChipsStack.orientation = .horizontal
        activeChipsStack.alignment = .centerY
        activeChipsStack.spacing = 6
        activeChipsStack.translatesAutoresizingMaskIntoConstraints = false
        activeChipsScroll.documentView = activeChipsStack
        activeChipsScroll.hasHorizontalScroller = false
        activeChipsScroll.drawsBackground = false
        activeChipsScroll.borderType = .noBorder
        activeChipsScroll.translatesAutoresizingMaskIntoConstraints = false
        let chipsHairline = makeHairline()
        [activeChipsScroll, chipsHairline].forEach(activeChipsContainer.addSubview)
        NSLayoutConstraint.activate([
            activeChipsContainer.heightAnchor.constraint(equalToConstant: 38),
            activeChipsScroll.leadingAnchor.constraint(equalTo: activeChipsContainer.leadingAnchor, constant: 12),
            activeChipsScroll.trailingAnchor.constraint(equalTo: activeChipsContainer.trailingAnchor, constant: -12),
            activeChipsScroll.topAnchor.constraint(equalTo: activeChipsContainer.topAnchor, constant: 6),
            activeChipsScroll.bottomAnchor.constraint(equalTo: activeChipsContainer.bottomAnchor, constant: -6),
            activeChipsStack.leadingAnchor.constraint(equalTo: activeChipsScroll.contentView.leadingAnchor),
            activeChipsStack.centerYAnchor.constraint(equalTo: activeChipsScroll.contentView.centerYAnchor),
            activeChipsStack.heightAnchor.constraint(equalTo: activeChipsScroll.contentView.heightAnchor),
            chipsHairline.leadingAnchor.constraint(equalTo: activeChipsContainer.leadingAnchor),
            chipsHairline.trailingAnchor.constraint(equalTo: activeChipsContainer.trailingAnchor),
            chipsHairline.bottomAnchor.constraint(equalTo: activeChipsContainer.bottomAnchor),
        ])

        // 4. Collapsible Filters drawer
        buildFiltersPanel()

        // 5. Empty state (Recent searches + prompt + quick filter tips)
        buildEmptyState()

        // 6. Results container
        resultsContainer.isHidden = true
        resultsContainer.translatesAutoresizingMaskIntoConstraints = false

        statusLabel.font = NativeStyle.font(13)
        statusLabel.textColor = NativeStyle.muted
        statusLabel.alignment = .center
        statusLabel.isHidden = true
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

        tableScroll.documentView = tableView
        tableScroll.hasVerticalScroller = true
        tableScroll.drawsBackground = false
        tableScroll.borderType = .noBorder
        tableScroll.translatesAutoresizingMaskIntoConstraints = false

        loadMoreButton.target = self
        loadMoreButton.action = #selector(loadMore)
        loadMoreButton.isHidden = true
        loadMoreButton.translatesAutoresizingMaskIntoConstraints = false

        [tableScroll, statusLabel, loadMoreButton].forEach(resultsContainer.addSubview)
        NSLayoutConstraint.activate([
            tableScroll.topAnchor.constraint(equalTo: resultsContainer.topAnchor, constant: 6),
            tableScroll.leadingAnchor.constraint(equalTo: resultsContainer.leadingAnchor, constant: 10),
            tableScroll.trailingAnchor.constraint(equalTo: resultsContainer.trailingAnchor, constant: -10),
            tableScroll.bottomAnchor.constraint(equalTo: loadMoreButton.topAnchor, constant: -6),

            statusLabel.centerXAnchor.constraint(equalTo: resultsContainer.centerXAnchor),
            statusLabel.topAnchor.constraint(equalTo: resultsContainer.topAnchor, constant: 36),
            statusLabel.leadingAnchor.constraint(greaterThanOrEqualTo: resultsContainer.leadingAnchor, constant: 20),
            statusLabel.trailingAnchor.constraint(lessThanOrEqualTo: resultsContainer.trailingAnchor, constant: -20),

            loadMoreButton.centerXAnchor.constraint(equalTo: resultsContainer.centerXAnchor),
            loadMoreButton.bottomAnchor.constraint(equalTo: resultsContainer.bottomAnchor, constant: -8),
        ])

        // 7. Footer bar
        let footerBar = NSView()
        footerBar.wantsLayer = true
        footerBar.layer?.backgroundColor = NativeStyle.sidebar.cgColor
        footerBar.translatesAutoresizingMaskIntoConstraints = false
        let footerHairline = makeHairline()
        let leftHint = NSTextField(labelWithString: "↑ ↓ navigate · Return select · Esc close")
        leftHint.font = NativeStyle.font(11.5)
        leftHint.textColor = NativeStyle.muted
        leftHint.translatesAutoresizingMaskIntoConstraints = false
        let rightHint = NSTextField(labelWithString: "Type from:, in:, mentions:, has: for suggestions")
        rightHint.font = NativeStyle.font(11.5)
        rightHint.textColor = NativeStyle.muted
        rightHint.translatesAutoresizingMaskIntoConstraints = false
        [footerHairline, leftHint, rightHint].forEach(footerBar.addSubview)
        NSLayoutConstraint.activate([
            footerBar.heightAnchor.constraint(equalToConstant: 32),
            footerHairline.topAnchor.constraint(equalTo: footerBar.topAnchor),
            footerHairline.leadingAnchor.constraint(equalTo: footerBar.leadingAnchor),
            footerHairline.trailingAnchor.constraint(equalTo: footerBar.trailingAnchor),
            leftHint.leadingAnchor.constraint(equalTo: footerBar.leadingAnchor, constant: 14),
            leftHint.centerYAnchor.constraint(equalTo: footerBar.centerYAnchor),
            rightHint.trailingAnchor.constraint(equalTo: footerBar.trailingAnchor, constant: -14),
            rightHint.centerYAnchor.constraint(equalTo: footerBar.centerYAnchor),
        ])

        [headerBar, didYouMeanBar, controlsBar, activeChipsContainer, filtersPanel, emptyScroll, resultsContainer, footerBar].forEach {
            mainStack.addArrangedSubview($0)
            $0.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        }

        // Floating inline Typeahead dropdown anchored under searchBox
        typeaheadContainer.wantsLayer = true
        typeaheadContainer.layer?.backgroundColor = NativeStyle.raised.cgColor
        typeaheadContainer.layer?.cornerRadius = CaperTheme.Radius.popover
        typeaheadContainer.layer?.borderWidth = 1
        typeaheadContainer.layer?.borderColor = NativeStyle.border.cgColor
        typeaheadContainer.isHidden = true
        typeaheadContainer.translatesAutoresizingMaskIntoConstraints = false

        typeaheadStack.orientation = .vertical
        typeaheadStack.alignment = .leading
        typeaheadStack.spacing = 2
        typeaheadStack.translatesAutoresizingMaskIntoConstraints = false
        typeaheadContainer.addSubview(typeaheadStack)
        root.addSubview(typeaheadContainer)

        NSLayoutConstraint.activate([
            mainStack.topAnchor.constraint(equalTo: root.topAnchor),
            mainStack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            mainStack.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            mainStack.trailingAnchor.constraint(equalTo: root.trailingAnchor),

            emptyScroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 240),
            resultsContainer.heightAnchor.constraint(greaterThanOrEqualToConstant: 240),

            typeaheadContainer.topAnchor.constraint(equalTo: searchBox.bottomAnchor, constant: 6),
            typeaheadContainer.leadingAnchor.constraint(equalTo: searchBox.leadingAnchor),
            typeaheadContainer.trailingAnchor.constraint(equalTo: searchBox.trailingAnchor),

            typeaheadStack.topAnchor.constraint(equalTo: typeaheadContainer.topAnchor, constant: 6),
            typeaheadStack.bottomAnchor.constraint(equalTo: typeaheadContainer.bottomAnchor, constant: -6),
            typeaheadStack.leadingAnchor.constraint(equalTo: typeaheadContainer.leadingAnchor, constant: 6),
            typeaheadStack.trailingAnchor.constraint(equalTo: typeaheadContainer.trailingAnchor, constant: -6),
        ])

        refreshChrome()
        loadHistory()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.makeFirstResponder(searchField)
    }

    func focusInput() {
        view.window?.makeFirstResponder(searchField)
    }

    private func focusInputAtEnd() {
        view.window?.makeFirstResponder(searchField)
        let len = (searchField.stringValue as NSString).length
        searchField.currentEditor()?.selectedRange = NSRange(location: len, length: 0)
    }

    private func makeHairline() -> NSView {
        let v = NSView()
        v.wantsLayer = true
        v.layer?.backgroundColor = NativeStyle.border.cgColor
        v.translatesAutoresizingMaskIntoConstraints = false
        v.heightAnchor.constraint(equalToConstant: 1).isActive = true
        return v
    }

    private func makePillButton(title: String, target: AnyObject, action: Selector, tag: Int = 0) -> NSButton {
        let btn = NSButton(title: title, target: target, action: action)
        btn.isBordered = false
        btn.wantsLayer = true
        btn.layer?.cornerRadius = CaperTheme.Radius.item
        btn.layer?.borderWidth = 1
        btn.font = NativeStyle.font(12, bold: false)
        btn.tag = tag
        btn.translatesAutoresizingMaskIntoConstraints = false
        btn.heightAnchor.constraint(equalToConstant: 26).isActive = true
        stylePill(btn, active: false)
        return btn
    }

    private func stylePill(_ btn: NSButton, active: Bool) {
        btn.layer?.backgroundColor = (active ? CaperThemeStore.accentSurfaceColor : NativeStyle.raised).cgColor
        btn.layer?.borderColor = (active ? NativeStyle.accent : NativeStyle.border).cgColor
        btn.attributedTitle = NSAttributedString(
            string: "  \(btn.title.trimmingCharacters(in: .whitespaces))  ",
            attributes: [
                .font: NativeStyle.font(12, bold: active),
                .foregroundColor: active ? NativeStyle.accentBright : NativeStyle.muted,
            ]
        )
    }

    private func buildFiltersPanel() {
        filtersPanel.wantsLayer = true
        filtersPanel.layer?.backgroundColor = NativeStyle.sidebar.cgColor
        filtersPanel.isHidden = true
        filtersPanel.translatesAutoresizingMaskIntoConstraints = false

        filtersStack.orientation = .vertical
        filtersStack.alignment = .leading
        filtersStack.spacing = 10
        filtersStack.translatesAutoresizingMaskIntoConstraints = false

        if !suggestionMembers.isEmpty {
            filtersStack.addArrangedSubview(NativeStyle.label("From", size: 12, bold: true))
            let row = makeWrappedRow(items: suggestionMembers.prefix(8).enumerated().map { idx, m in
                let b = makePillButton(title: "@\(m.username)", target: self, action: #selector(toggleFromFilter(_:)), tag: idx)
                b.identifier = NSUserInterfaceItemIdentifier(m.username)
                fromFilterButtons[m.username] = b
                return b
            })
            filtersStack.addArrangedSubview(row)
        }

        if !suggestionChannels.isEmpty || !suggestionDirects.isEmpty {
            filtersStack.addArrangedSubview(NativeStyle.label("In", size: 12, bold: true))
            var btns: [NSButton] = suggestionChannels.prefix(6).map { ch in
                let b = makePillButton(title: "#\(ch)", target: self, action: #selector(toggleInFilter(_:)))
                b.identifier = NSUserInterfaceItemIdentifier(ch)
                inFilterButtons[ch] = b
                return b
            }
            if !suggestionDirects.isEmpty {
                let dmBtn = makePillButton(title: "All DMs", target: self, action: #selector(toggleInFilter(_:)))
                dmBtn.identifier = NSUserInterfaceItemIdentifier("dms")
                inFilterButtons["dms"] = dmBtn
                btns.append(dmBtn)
            }
            filtersStack.addArrangedSubview(makeWrappedRow(items: btns))
        }

        filtersStack.addArrangedSubview(NativeStyle.label("Has", size: 12, bold: true))
        let hasRow1 = makeWrappedRow(items: searchHasOptions.prefix(6).map { opt in
            let b = makePillButton(title: opt.label, target: self, action: #selector(toggleHasFilter(_:)))
            b.identifier = NSUserInterfaceItemIdentifier(opt.value)
            hasFilterButtons[opt.value] = b
            return b
        })
        let hasRow2 = makeWrappedRow(items: searchHasOptions.dropFirst(6).map { opt in
            let b = makePillButton(title: opt.label, target: self, action: #selector(toggleHasFilter(_:)))
            b.identifier = NSUserInterfaceItemIdentifier(opt.value)
            hasFilterButtons[opt.value] = b
            return b
        })
        filtersStack.addArrangedSubview(hasRow1)
        filtersStack.addArrangedSubview(hasRow2)

        filtersStack.addArrangedSubview(NativeStyle.label("Date", size: 12, bold: true))
        let d7 = makePillButton(title: "Last 7 days", target: self, action: #selector(setDate7d))
        let d30 = makePillButton(title: "Last 30 days", target: self, action: #selector(setDate30d))
        let dClr = makePillButton(title: "Clear dates", target: self, action: #selector(clearDates))
        // After and Before pick any day, as web's date fields.
        afterButton = makePillButton(title: "After", target: self, action: #selector(pickAfterDate))
        beforeButton = makePillButton(title: "Before", target: self, action: #selector(pickBeforeDate))
        let pickRow = NSStackView(views: [afterButton, beforeButton])
        pickRow.orientation = .horizontal
        pickRow.spacing = 6
        filtersStack.addArrangedSubview(pickRow)
        datePicker.datePickerStyle = .clockAndCalendar
        datePicker.datePickerElements = .yearMonthDay
        datePicker.timeZone = TimeZone(secondsFromGMT: 0)
        datePicker.isHidden = true
        datePicker.target = self
        datePicker.action = #selector(datePicked)
        filtersStack.addArrangedSubview(datePicker)
        let dateRow = NSStackView(views: [d7, d30, dClr])
        dateRow.orientation = .horizontal
        dateRow.spacing = 6
        filtersStack.addArrangedSubview(dateRow)

        let authorStack = NSStackView()
        authorStack.orientation = .horizontal
        authorStack.spacing = 6
        for (val, title) in [("", "Any"), ("user", "Member"), ("guest", "Guest"), ("bot", "Bot")] {
            let b = makePillButton(title: title, target: self, action: #selector(pickAuthorType(_:)))
            b.identifier = NSUserInterfaceItemIdentifier(val)
            authorFilterButtons[val] = b
            authorStack.addArrangedSubview(b)
        }
        let pinStack = NSStackView()
        pinStack.orientation = .horizontal
        pinStack.spacing = 6
        for (val, title) in [("", "Any"), ("true", "Pinned"), ("false", "Not pinned")] {
            let b = makePillButton(title: title, target: self, action: #selector(pickPinned(_:)))
            b.identifier = NSUserInterfaceItemIdentifier(val)
            pinnedFilterButtons[val] = b
            pinStack.addArrangedSubview(b)
        }
        let metaRow = NSStackView(views: [
            labeledColumn("Author Type", content: authorStack),
            labeledColumn("Pinned", content: pinStack),
        ])
        metaRow.orientation = .horizontal
        metaRow.spacing = 18
        filtersStack.addArrangedSubview(metaRow)

        let clearAll = NSButton(title: "Clear Filters", target: self, action: #selector(clearAllFilters))
        clearAll.isBordered = false
        clearAll.font = NativeStyle.font(12.5)
        clearAll.contentTintColor = NativeStyle.muted

        let cancelBtn = NSButton(title: "Cancel", target: self, action: #selector(cancelFilters))
        cancelBtn.bezelStyle = .rounded
        let applyBtn = NSButton(title: "Apply Filters", target: self, action: #selector(applyFilters))
        applyBtn.bezelStyle = .rounded
        applyBtn.keyEquivalent = ""

        let footerRow = NSStackView(views: [clearAll, NSView(), cancelBtn, applyBtn])
        footerRow.orientation = .horizontal
        footerRow.alignment = .centerY
        footerRow.spacing = 8
        filtersStack.addArrangedSubview(footerRow)
        footerRow.widthAnchor.constraint(equalTo: filtersStack.widthAnchor).isActive = true

        let bottomLine = makeHairline()
        [filtersStack, bottomLine].forEach(filtersPanel.addSubview)
        NSLayoutConstraint.activate([
            filtersStack.topAnchor.constraint(equalTo: filtersPanel.topAnchor, constant: 12),
            filtersStack.bottomAnchor.constraint(equalTo: filtersPanel.bottomAnchor, constant: -12),
            filtersStack.leadingAnchor.constraint(equalTo: filtersPanel.leadingAnchor, constant: 14),
            filtersStack.trailingAnchor.constraint(equalTo: filtersPanel.trailingAnchor, constant: -14),
            bottomLine.leadingAnchor.constraint(equalTo: filtersPanel.leadingAnchor),
            bottomLine.trailingAnchor.constraint(equalTo: filtersPanel.trailingAnchor),
            bottomLine.bottomAnchor.constraint(equalTo: filtersPanel.bottomAnchor),
        ])
    }

    private func labeledColumn(_ title: String, content: NSView) -> NSStackView {
        let col = NSStackView(views: [NativeStyle.label(title, size: 12, bold: true), content])
        col.orientation = .vertical
        col.alignment = .leading
        col.spacing = 6
        return col
    }

    private func makeWrappedRow(items: [NSView]) -> NSStackView {
        let row = NSStackView(views: items)
        row.orientation = .horizontal
        row.spacing = 6
        return row
    }

    private func buildEmptyState() {
        emptyScroll.drawsBackground = false
        emptyScroll.borderType = .noBorder
        emptyScroll.hasVerticalScroller = true
        emptyScroll.translatesAutoresizingMaskIntoConstraints = false

        emptyStack.orientation = .vertical
        emptyStack.alignment = .centerX
        emptyStack.spacing = 12
        emptyStack.edgeInsets = NSEdgeInsets(top: 12, left: 16, bottom: 20, right: 16)
        emptyStack.translatesAutoresizingMaskIntoConstraints = false

        historySection.orientation = .vertical
        historySection.alignment = .leading
        historySection.spacing = 4
        historySection.isHidden = true
        let histHeadLabel = NativeStyle.label("Recent searches", size: 12, bold: true)
        histHeadLabel.textColor = NativeStyle.muted
        let histClearBtn = NSButton(title: "Clear", target: self, action: #selector(clearAllHistory))
        histClearBtn.isBordered = false
        histClearBtn.font = NativeStyle.font(12)
        histClearBtn.contentTintColor = NativeStyle.muted
        let histHead = NSStackView(views: [histHeadLabel, NSView(), histClearBtn])
        histHead.orientation = .horizontal
        historyListStack.orientation = .vertical
        historyListStack.alignment = .leading
        historyListStack.spacing = 2
        historySection.addArrangedSubview(histHead)
        historySection.addArrangedSubview(historyListStack)
        historySection.addArrangedSubview(makeHairline())
        emptyStack.addArrangedSubview(historySection)

        let title = NativeStyle.label("Search messages, photos, videos, voice notes, and emoji", size: 14, bold: true)
        let sub = NSTextField(labelWithString: "Try a phrase, describe a photo or emoji (like “red car”), or type a filter:")
        sub.font = NativeStyle.font(13)
        sub.textColor = NativeStyle.muted

        let chTip: (String, String) = activeChannelName.map { ("in:#\($0) ", "in:#\($0)") } ?? ("in:", "in:")
        let tips: [(String, String)] = [
            ("from:", "from:"), chTip, ("in:dms ", "in:dms"),
            ("has:image ", "has:image"), ("has:emoji ", "has:emoji"),
            ("has:voice ", "has:voice"), ("is:pinned ", "is:pinned"),
        ]
        let tipsRow = NSStackView(views: tips.map { token, lbl in
            let b = makePillButton(title: lbl, target: self, action: #selector(insertQuickTip(_:)))
            b.identifier = NSUserInterfaceItemIdentifier(token)
            return b
        })
        tipsRow.orientation = .horizontal
        tipsRow.spacing = 6

        emptyStack.addArrangedSubview(title)
        emptyStack.addArrangedSubview(sub)
        emptyStack.addArrangedSubview(tipsRow)

        emptyScroll.documentView = emptyStack
        NSLayoutConstraint.activate([
            emptyStack.widthAnchor.constraint(equalTo: emptyScroll.widthAnchor),
            historySection.widthAnchor.constraint(equalTo: emptyStack.widthAnchor, constant: -32),
            histHead.widthAnchor.constraint(equalTo: historySection.widthAnchor),
            historyListStack.widthAnchor.constraint(equalTo: historySection.widthAnchor),
        ])
    }

    private var activeScopePreset: ScopePreset {
        if let ch = activeChannelName, filters.inChannels.contains(ch) { return .channel }
        if let dm = activeDirectToken, filters.inChannels.contains(dm) { return .currentDm }
        if scope == .space, activeSpaceID != nil { return .space }
        if scope == .direct { return .direct }
        return .all
    }

    private var scopeTriggerLabel: String {
        switch activeScopePreset {
        case .channel: return activeChannelName.map { "#\($0)" } ?? "Everywhere"
        case .currentDm: return activeDirect?.label ?? "Direct messages"
        case .space: return activeSpaceName ?? "This space"
        case .direct: return "Direct messages"
        case .all: return "Everywhere"
        }
    }

    private func refreshChrome() {
        let narrowed = activeScopePreset != .all
        scopeButton.layer?.backgroundColor = (narrowed ? CaperThemeStore.accentSurfaceColor : NativeStyle.sidebar).cgColor
        scopeButton.layer?.borderColor = (narrowed ? NativeStyle.accent : NativeStyle.border).cgColor
        scopeButton.attributedTitle = NSAttributedString(
            string: "  \(scopeTriggerLabel) ⌄  ",
            attributes: [
                .font: NativeStyle.font(12.5, bold: false),
                .foregroundColor: narrowed ? NativeStyle.accentBright : NativeStyle.text,
            ]
        )

        let count = filters.activeCount
        let filtersActive = filtersOpen || count > 0
        filtersButton.layer?.backgroundColor = (filtersActive ? CaperThemeStore.accentSurfaceColor : NativeStyle.composer).cgColor
        filtersButton.layer?.borderColor = (filtersActive ? NativeStyle.accent : NativeStyle.border).cgColor
        filtersButton.contentTintColor = filtersActive ? NativeStyle.accentBright : NativeStyle.text
        let fTitle = count > 0 ? " Filters (\(count)) " : " Filters "
        filtersButton.attributedTitle = NSAttributedString(
            string: fTitle,
            attributes: [
                .font: NativeStyle.font(13, bold: false),
                .foregroundColor: filtersActive ? NativeStyle.accentBright : NativeStyle.text,
            ]
        )

        filtersPanel.isHidden = !filtersOpen
        if filtersOpen { syncFiltersDrawer() }

        // Active filter chips strip
        activeChipsStack.arrangedSubviews.forEach { activeChipsStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        let showChips = count > 0 && !filtersOpen
        activeChipsContainer.isHidden = !showChips
        if showChips {
            for token in filters.describeTokens() {
                let chip = makePillButton(title: "\(token) ×", target: self, action: #selector(removeActiveChip(_:)))
                chip.identifier = NSUserInterfaceItemIdentifier(token)
                stylePill(chip, active: true)
                activeChipsStack.addArrangedSubview(chip)
            }
            let clr = NSButton(title: "Clear all", target: self, action: #selector(clearAllFilters))
            clr.isBordered = false
            clr.font = NativeStyle.font(12)
            clr.contentTintColor = NativeStyle.muted
            activeChipsStack.addArrangedSubview(clr)
        }
    }

    private func syncFiltersDrawer() {
        for (u, btn) in fromFilterButtons { stylePill(btn, active: draftFilters.from.contains(u)) }
        for (c, btn) in inFilterButtons { stylePill(btn, active: draftFilters.inChannels.contains(c)) }
        for (h, btn) in hasFilterButtons { stylePill(btn, active: draftFilters.has.contains(h)) }
        for (a, btn) in authorFilterButtons { stylePill(btn, active: draftFilters.authorType == a) }
        for (p, btn) in pinnedFilterButtons { stylePill(btn, active: draftFilters.pinned == p) }
        afterButton.title = searchDateLabel("After", draftFilters.after)
        stylePill(afterButton, active: datePicking == true || !draftFilters.after.isEmpty)
        beforeButton.title = searchDateLabel("Before", draftFilters.before)
        stylePill(beforeButton, active: datePicking == false || !draftFilters.before.isEmpty)
        datePicker.isHidden = datePicking == nil
    }

    private func renderHistory() {
        historyListStack.arrangedSubviews.forEach { historyListStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        historySection.isHidden = history.isEmpty
        for (idx, item) in history.prefix(6).enumerated() {
            let tokens = (item.filters ?? SearchFilters()).describeTokens()
            let mainText: String
            if item.query.isEmpty {
                mainText = tokens.joined(separator: " ")
            } else if tokens.isEmpty {
                mainText = item.query
            } else {
                mainText = "\(item.query)   \(tokens.joined(separator: " "))"
            }
            let btn = NSButton(title: mainText, target: self, action: #selector(applyHistoryItem(_:)))
            btn.isBordered = false
            btn.alignment = .left
            btn.image = NSImage(systemSymbolName: "clock", accessibilityDescription: nil)
            btn.imagePosition = .imageLeading
            btn.contentTintColor = NativeStyle.muted
            btn.font = NativeStyle.font(13)
            btn.tag = idx
            let del = NSButton(image: NSImage(systemSymbolName: "xmark", accessibilityDescription: "Remove") ?? NSImage(), target: self, action: #selector(deleteHistoryItem(_:)))
            del.isBordered = false
            del.contentTintColor = NativeStyle.muted
            del.tag = idx
            let row = NSStackView(views: [btn, NSView(), del])
            row.orientation = .horizontal
            row.alignment = .centerY
            historyListStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: historyListStack.widthAnchor).isActive = true
        }
    }

    private func loadHistory() {
        historyTask?.cancel()
        let sc = scope
        let sid = sc == .space ? activeSpaceID : nil
        historyTask = Task { [weak self] in
            guard let self else { return }
            if let items = try? await model.api.searchHistory(scope: sc, spaceId: sid), !Task.isCancelled {
                self.history = items
                self.renderHistory()
            }
        }
    }

    private func recordCurrentHistory() {
        let q = searchField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard q.count >= 2 || !filters.isEmpty else { return }
        let sc = scope
        let sid = sc == .space ? activeSpaceID : nil
        let f = filters
        let so: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        Task { [weak self] in
            guard let self else { return }
            if let saved = try? await model.api.recordSearchHistory(scope: sc, spaceId: sid, query: q, filters: f, sort: so) {
                self.history.removeAll { $0.id == saved.id }
                self.history.insert(saved, at: 0)
                if self.history.count > 12 { self.history = Array(self.history.prefix(12)) }
                self.renderHistory()
            }
        }
    }

    private func updateTypeahead() {
        guard !typeaheadDismissed, !filtersOpen else {
            typeaheadGroup = nil
            typeaheadContainer.isHidden = true
            return
        }
        let q = searchField.stringValue
        let group = searchSuggestions(
            query: q,
            members: suggestionMembers,
            channels: suggestionChannels,
            directs: suggestionDirects,
            currentChannelName: activeChannelName,
            currentDirectID: activeDirect?.id
        )
        typeaheadGroup = group
        typeaheadStack.arrangedSubviews.forEach { typeaheadStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        guard let group, !group.items.isEmpty else {
            typeaheadContainer.isHidden = true
            return
        }
        typeaheadIndex = min(typeaheadIndex, group.items.count - 1)
        let head = NativeStyle.label(group.heading, size: 11, bold: true)
        head.textColor = NativeStyle.muted
        typeaheadStack.addArrangedSubview(head)
        for (idx, item) in group.items.prefix(8).enumerated() {
            let label = item.detail.map { "\(item.label)   \($0)" } ?? item.label
            let btn = NSButton(title: label, target: self, action: #selector(pickSuggestion(_:)))
            btn.isBordered = false
            btn.alignment = .left
            btn.font = NativeStyle.font(13)
            btn.tag = idx
            btn.wantsLayer = true
            btn.layer?.cornerRadius = CaperTheme.Radius.item
            btn.layer?.backgroundColor = (idx == typeaheadIndex ? NativeStyle.hoverWash : .clear).cgColor
            typeaheadStack.addArrangedSubview(btn)
            btn.widthAnchor.constraint(equalTo: typeaheadStack.widthAnchor).isActive = true
        }
        typeaheadContainer.isHidden = false
    }

    // MARK: - Actions

    @objc private func showScopeMenu(_ sender: NSButton) {
        let menu = NSMenu()
        let active = activeScopePreset
        func addOption(title: String, subtitle: String, preset: ScopePreset, tag: Int) {
            let item = NSMenuItem(title: "\(title) — \(subtitle)", action: #selector(selectScopeMenuItem(_:)), keyEquivalent: "")
            item.target = self
            item.tag = tag
            item.state = preset == active ? .on : .off
            menu.addItem(item)
        }
        let allSub = activeSpaceName.map { "\($0) ranked first" } ?? activeDirect.map { "\($0.label) ranked first" } ?? "All spaces & DMs"
        addOption(title: "Everywhere", subtitle: allSub, preset: .all, tag: 0)
        if let name = activeSpaceName, !name.isEmpty {
            addOption(title: name, subtitle: "Only this space", preset: .space, tag: 1)
        }
        if let ch = activeChannelName {
            addOption(title: "#\(ch)", subtitle: "Only this channel", preset: .channel, tag: 2)
        }
        if let dm = activeDirect {
            addOption(title: dm.label, subtitle: "Only this DM", preset: .currentDm, tag: 3)
        }
        addOption(title: "Direct messages", subtitle: "All 1:1 and group DMs", preset: .direct, tag: 4)
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.height + 4), in: sender)
    }

    @objc private func selectScopeMenuItem(_ sender: NSMenuItem) {
        let quick = Set([activeChannelName, activeDirectToken].compactMap { $0 })
        filters.inChannels.removeAll { quick.contains($0) }
        switch sender.tag {
        case 1 where activeSpaceID != nil:
            scope = .space
        case 2:
            if let ch = activeChannelName {
                scope = activeSpaceID != nil ? .space : .all
                filters.inChannels.append(ch)
            }
        case 3:
            if let tok = activeDirectToken {
                scope = .direct
                filters.inChannels.append(tok)
            }
        case 4:
            scope = .direct
        default:
            scope = .all
        }
        draftFilters = filters
        refreshChrome()
        loadHistory()
        scheduleSearch(append: false)
    }

    @objc private func toggleFiltersPanel() {
        if !filtersOpen { draftFilters = filters }
        filtersOpen.toggle()
        if filtersOpen {
            typeaheadGroup = nil
            typeaheadContainer.isHidden = true
        }
        refreshChrome()
    }

    @objc private func toggleFromFilter(_ sender: NSButton) {
        guard let u = sender.identifier?.rawValue else { return }
        if let idx = draftFilters.from.firstIndex(of: u) { draftFilters.from.remove(at: idx) } else { draftFilters.from.append(u) }
        syncFiltersDrawer()
    }

    @objc private func toggleInFilter(_ sender: NSButton) {
        guard let ch = sender.identifier?.rawValue else { return }
        if let idx = draftFilters.inChannels.firstIndex(of: ch) { draftFilters.inChannels.remove(at: idx) } else { draftFilters.inChannels.append(ch) }
        syncFiltersDrawer()
    }

    @objc private func toggleHasFilter(_ sender: NSButton) {
        guard let tag = sender.identifier?.rawValue else { return }
        draftFilters.toggleHas(tag)
        syncFiltersDrawer()
    }

    @objc private func setDate7d() {
        draftFilters.after = isoDateDaysAgo(7)
        draftFilters.before = ""
        syncFiltersDrawer()
    }

    @objc private func setDate30d() {
        draftFilters.after = isoDateDaysAgo(30)
        draftFilters.before = ""
        syncFiltersDrawer()
    }

    @objc private func clearDates() {
        draftFilters.after = ""
        draftFilters.before = ""
        datePicking = nil
        syncFiltersDrawer()
    }

    @objc private func pickAfterDate() { toggleDatePicker(after: true) }
    @objc private func pickBeforeDate() { toggleDatePicker(after: false) }

    /// Shows the calendar at After's or Before's day (or today), or hides it
    /// when it already picks that one.
    private func toggleDatePicker(after: Bool) {
        datePicking = datePicking == after ? nil : after
        if datePicking != nil {
            datePicker.dateValue = searchDay(after ? draftFilters.after : draftFilters.before) ?? Date()
        }
        syncFiltersDrawer()
    }

    @objc private func datePicked() {
        guard let after = datePicking else { return }
        let day = searchDayString(datePicker.dateValue)
        // Stays open: the calendar's month arrows move the date too.
        if after { draftFilters.after = day } else { draftFilters.before = day }
        syncFiltersDrawer()
    }

    @objc private func pickAuthorType(_ sender: NSButton) {
        draftFilters.authorType = sender.identifier?.rawValue ?? ""
        syncFiltersDrawer()
    }

    @objc private func pickPinned(_ sender: NSButton) {
        draftFilters.pinned = sender.identifier?.rawValue ?? ""
        syncFiltersDrawer()
    }

    @objc private func cancelFilters() {
        filtersOpen = false
        refreshChrome()
    }

    @objc private func applyFilters() {
        filters = draftFilters
        filtersOpen = false
        refreshChrome()
        scheduleSearch(append: false)
        recordCurrentHistory()
        focusInput()
    }

    @objc private func clearAllFilters() {
        filters = SearchFilters()
        draftFilters = SearchFilters()
        refreshChrome()
        scheduleSearch(append: false)
    }

    @objc private func removeActiveChip(_ sender: NSButton) {
        guard let token = sender.identifier?.rawValue else { return }
        if token.hasPrefix("from:@") {
            let u = String(token.dropFirst(6))
            filters.from.removeAll { $0 == u }
        } else if token.hasPrefix("mentions:@") {
            let u = String(token.dropFirst(10))
            filters.mentions.removeAll { $0 == u }
        } else if token.hasPrefix("has:") {
            let h = String(token.dropFirst(4))
            filters.has.removeAll { $0 == h }
        } else if token.hasPrefix("in:") {
            filters.inChannels.removeAll { formatInFilterToken($0) == token }
        } else if token.hasPrefix("after:") {
            filters.after = ""
        } else if token.hasPrefix("before:") {
            filters.before = ""
        } else if token.hasPrefix("author:") {
            filters.authorType = ""
        } else if token == "is:pinned" || token == "pinned:false" {
            filters.pinned = ""
        }
        draftFilters = filters
        refreshChrome()
        scheduleSearch(append: false)
    }

    @objc private func insertQuickTip(_ sender: NSButton) {
        guard let token = sender.identifier?.rawValue else { return }
        let cur = searchField.stringValue
        let sep = (!cur.isEmpty && !cur.hasSuffix(" ")) ? " " : ""
        searchField.stringValue = cur + sep + token
        clearQueryButton.isHidden = false
        typeaheadDismissed = false
        updateTypeahead()
        if !token.hasSuffix(":") {
            scheduleSearch(append: false)
        }
        focusInputAtEnd()
    }

    @objc private func pickSuggestion(_ sender: NSButton) {
        guard let group = typeaheadGroup, group.items.indices.contains(sender.tag) else { return }
        acceptSuggestion(group.items[sender.tag], in: group)
    }

    private func acceptSuggestion(_ item: SearchSuggestion, in group: SearchSuggestionGroup) {
        var q = searchField.stringValue
        q.replaceSubrange(group.tokenRange, with: item.insertText)
        searchField.stringValue = q
        clearQueryButton.isHidden = q.isEmpty
        typeaheadDismissed = false
        typeaheadIndex = 0
        updateTypeahead()
        scheduleSearch(append: false)
        focusInputAtEnd()
    }

    @objc private func applyHistoryItem(_ sender: NSButton) {
        guard history.indices.contains(sender.tag) else { return }
        let item = history[sender.tag]
        scope = (item.scope == "space" && activeSpaceID == nil) ? .all : (SearchScope(rawValue: item.scope) ?? .all)
        filters = item.filters ?? SearchFilters()
        draftFilters = filters
        if let so = SearchSort(rawValue: item.sort) {
            sort = so
            sortTouched = true
            sortControl.selectedSegment = so == .relevant ? 0 : (so == .newest ? 1 : 2)
        }
        filtersOpen = false
        typeaheadDismissed = true
        typeaheadContainer.isHidden = true
        searchField.stringValue = item.query
        clearQueryButton.isHidden = item.query.isEmpty
        refreshChrome()
        scheduleSearch(append: false)
        focusInputAtEnd()
    }

    @objc private func deleteHistoryItem(_ sender: NSButton) {
        guard history.indices.contains(sender.tag) else { return }
        let removed = history.remove(at: sender.tag)
        renderHistory()
        Task { [model] in try? await model.api.deleteSearchHistoryItem(id: removed.id) }
    }

    @objc private func clearAllHistory() {
        history = []
        renderHistory()
        let sid = scope == .space ? activeSpaceID : nil
        Task { [model] in try? await model.api.clearSearchHistory(spaceId: sid) }
    }

    @objc private func clearQuery() {
        searchField.stringValue = ""
        clearQueryButton.isHidden = true
        typeaheadDismissed = false
        updateTypeahead()
        scheduleSearch(append: false)
        focusInput()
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
        recordCurrentHistory()
        searchTask?.cancel()
        onClose()
        if let url = URL(string: "caper://m/\(hit.channelId)/\(hit.message.id)") {
            _ = model.openMessageLink(url)
        }
    }

    func controlTextDidChange(_ obj: Notification) {
        clearQueryButton.isHidden = searchField.stringValue.isEmpty
        typeaheadDismissed = false
        typeaheadIndex = 0
        updateTypeahead()
        scheduleSearch(append: false)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if let group = typeaheadGroup, !typeaheadContainer.isHidden, !group.items.isEmpty {
            if commandSelector == #selector(NSResponder.moveDown(_:)) {
                typeaheadIndex = (typeaheadIndex + 1) % group.items.count
                updateTypeahead()
                return true
            }
            if commandSelector == #selector(NSResponder.moveUp(_:)) {
                typeaheadIndex = (typeaheadIndex - 1 + group.items.count) % group.items.count
                updateTypeahead()
                return true
            }
            if commandSelector == #selector(NSResponder.insertTab(_:)) || commandSelector == #selector(NSResponder.insertNewline(_:)) {
                acceptSuggestion(group.items[min(typeaheadIndex, group.items.count - 1)], in: group)
                return true
            }
            if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
                typeaheadDismissed = true
                typeaheadContainer.isHidden = true
                return true
            }
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            if filtersOpen {
                filtersOpen = false
                refreshChrome()
                return true
            }
            closeSheet()
            return true
        }
        if commandSelector == #selector(NSResponder.moveDown(_:)), !hits.isEmpty {
            let next = (tableView.selectedRow + 1) % hits.count
            tableView.selectRowIndexes(IndexSet(integer: next), byExtendingSelection: false)
            tableView.scrollRowToVisible(next)
            return true
        }
        if commandSelector == #selector(NSResponder.moveUp(_:)), !hits.isEmpty {
            let cur = tableView.selectedRow
            let prev = cur <= 0 ? hits.count - 1 : cur - 1
            tableView.selectRowIndexes(IndexSet(integer: prev), byExtendingSelection: false)
            tableView.scrollRowToVisible(prev)
            return true
        }
        if commandSelector == #selector(NSResponder.insertNewline(_:)), !hits.isEmpty, !filtersOpen {
            if tableView.selectedRow < 0 { tableView.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
            openSelectedHit()
            return true
        }
        return false
    }

    private func scheduleSearch(append: Bool) {
        searchTask?.cancel()
        let q = searchField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        sortControl.selectedSegment = effectiveSort == .relevant ? 0 : (effectiveSort == .newest ? 1 : 2)
        if q.isEmpty && filters.isEmpty {
            hits = []
            hasMore = false
            nextOffset = nil
            loading = false
            errorText = nil
            emptyScroll.isHidden = false
            resultsContainer.isHidden = true
            loadMoreButton.isHidden = true
            tableView.reloadData()
            return
        }
        emptyScroll.isHidden = true
        resultsContainer.isHidden = false
        let offset = append ? (nextOffset ?? 0) : 0
        let currentScope = scope
        let spaceId = currentScope == .space ? activeSpaceID : nil
        let preferSpaceId = currentScope == .all ? activeSpaceID : nil
        let preferChannelId = currentScope == .all ? (model.selectedDirectMessageID ?? model.selectedChannelID) : nil
        let activeFilters = filters
        if !append {
            loading = true
            errorText = nil
            statusLabel.stringValue = "Searching…"
            statusLabel.isHidden = false
        }

        searchTask = Task { [weak self] in
            if !append { try? await Task.sleep(nanoseconds: 220_000_000) }
            guard let self, !Task.isCancelled else { return }
            do {
                let page = try await model.api.search(
                    SearchQuery(
                        q: q,
                        scope: currentScope,
                        spaceId: spaceId,
                        preferSpaceId: preferSpaceId,
                        preferChannelId: preferChannelId,
                        filters: activeFilters,
                        sort: effectiveSort,
                        limit: 25,
                        offset: offset
                    )
                )
                guard !Task.isCancelled else { return }
                if append { self.hits.append(contentsOf: page.results) } else { self.hits = page.results }
                self.hasMore = page.hasMore
                self.nextOffset = page.nextOffset
                self.didYouMean = page.didYouMean
                if let suggestion = page.didYouMean {
                    self.didYouMeanButton.title = "  \(suggestion.displayLabel)  "
                    self.didYouMeanBar.isHidden = false
                } else {
                    self.didYouMeanBar.isHidden = true
                }
                self.loading = false
                self.loadMoreButton.isHidden = !page.hasMore
                if self.hits.isEmpty {
                    self.statusLabel.stringValue = self.activeScopePreset != .all
                        ? "No matches. Switch scope to Everywhere or clear a filter."
                        : "No matches. Try different words or clear a filter."
                    self.statusLabel.isHidden = false
                } else {
                    self.statusLabel.isHidden = true
                }
                self.tableView.reloadData()
                if !append && !self.hits.isEmpty {
                    self.tableView.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
                }
            } catch {
                guard !Task.isCancelled else { return }
                self.loading = false
                self.statusLabel.stringValue = "Couldn’t run search. Try again."
                self.statusLabel.isHidden = false
            }
        }
    }

    @objc private func applyDidYouMean(_ sender: Any?) {
        guard let suggestion = didYouMean else { return }
        searchField.stringValue = suggestion.query
        didYouMean = nil
        didYouMeanBar.isHidden = true
        scheduleSearch(append: false)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { hits.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard hits.indices.contains(row) else { return 58 }
        let hit = hits[row]
        let text = hit.displayText
        let hasFiles = (hit.message.content.attachments ?? []).contains { $0.kind == .file || $0.kind == .audio }
        var h: CGFloat = 32
        if !text.main.isEmpty { h += 26 }
        if let thumb = hit.thumbnail { h += thumb.isEmoji ? 52 : 74 }
        if hasFiles { h += 28 }
        if text.subtleFilename != nil { h += 18 }
        return max(58, h + 10)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        SearchHitRowView(hit: hits[row], currentSpaceID: scope == .space ? activeSpaceID : nil)
    }
}

@MainActor
private final class SearchHitRowView: NSView {
    private var thumbTask: Task<Void, Never>?

    init(hit: SearchHit, currentSpaceID: String?) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control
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
        author.font = NativeStyle.font(12.5, bold: true)
        author.textColor = NativeStyle.text
        author.lineBreakMode = .byTruncatingTail
        author.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)

        let loc = NSTextField(labelWithString: "in \(hit.locationLabel(inSpace: currentSpaceID))")
        loc.font = NativeStyle.font(12)
        loc.textColor = NativeStyle.muted
        loc.lineBreakMode = .byTruncatingTail
        loc.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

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
            badgeBox.setContentCompressionResistancePriority(.required, for: .horizontal)

            let badgeLabel = NSTextField(labelWithString: badgeText)
            badgeLabel.font = NativeStyle.font(11, bold: true)
            badgeLabel.textColor = CaperThemeStore.accentBrightColor
            badgeLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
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
        metaStack.addArrangedSubview(NSView())
        let dateStr = formatSearchHitDate(hit.message.createdAt)
        if !dateStr.isEmpty {
            let dateLbl = NSTextField(labelWithString: dateStr)
            dateLbl.font = NativeStyle.font(11)
            dateLbl.textColor = NativeStyle.muted
            dateLbl.setContentCompressionResistancePriority(.required, for: .horizontal)
            metaStack.addArrangedSubview(dateLbl)
        }
        stack.addArrangedSubview(metaStack)
        metaStack.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        let display = hit.displayText
        if !display.main.isEmpty {
            let body = NSTextField(labelWithString: display.main)
            body.font = NativeStyle.font(13)
            body.textColor = NativeStyle.message
            body.lineBreakMode = .byTruncatingTail
            body.maximumNumberOfLines = 2
            stack.addArrangedSubview(body)
        }

        if let thumb = hit.thumbnail {
            let size = thumb.isEmoji ? NSSize(width: 44, height: 44) : NSSize(width: 84, height: 64)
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

        let fileAttachments = (hit.message.content.attachments ?? []).filter { $0.kind == .file || $0.kind == .audio }.prefix(3)
        if !fileAttachments.isEmpty {
            let filesRow = NSStackView()
            filesRow.orientation = .horizontal
            filesRow.spacing = 6
            for att in fileAttachments {
                let chip = NSView()
                chip.wantsLayer = true
                chip.layer?.cornerRadius = CaperTheme.Radius.item
                chip.layer?.backgroundColor = NativeStyle.sidebar.cgColor
                chip.layer?.borderWidth = 1
                chip.layer?.borderColor = NativeStyle.border.cgColor
                chip.translatesAutoresizingMaskIntoConstraints = false
                let lbl = NSTextField(labelWithString: att.voice ? "Voice message" : att.name)
                lbl.font = NativeStyle.font(11.5)
                lbl.textColor = NativeStyle.muted
                lbl.lineBreakMode = .byTruncatingMiddle
                lbl.translatesAutoresizingMaskIntoConstraints = false
                chip.addSubview(lbl)
                NSLayoutConstraint.activate([
                    lbl.topAnchor.constraint(equalTo: chip.topAnchor, constant: 3),
                    lbl.bottomAnchor.constraint(equalTo: chip.bottomAnchor, constant: -3),
                    lbl.leadingAnchor.constraint(equalTo: chip.leadingAnchor, constant: 8),
                    lbl.trailingAnchor.constraint(equalTo: chip.trailingAnchor, constant: -8),
                ])
                filesRow.addArrangedSubview(chip)
            }
            stack.addArrangedSubview(filesRow)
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
            stack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        thumbTask?.cancel()
    }
}
