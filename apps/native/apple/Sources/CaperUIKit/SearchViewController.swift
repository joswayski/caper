import CaperCore
import UIKit

@MainActor
final class SearchViewController: UIViewController, UITextFieldDelegate, UITableViewDataSource, UITableViewDelegate {
    private let model: AppModel
    private var scope: SearchScope = .all
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var hasTags: Set<String> = []
    private var hits: [SearchHit] = []
    private var hasMore = false
    private var nextOffset: Int?
    private var loading = false
    private var errorText: String?
    private var searchTask: Task<Void, Never>?

    private let searchBox = UIView()
    private let searchField = UITextField()
    private let clearButton = UIButton(type: .system)
    private let cancelButton = UIButton(type: .system)
    private let scopeButton = UIButton(type: .system)
    private let sortButton = UIButton(type: .system)
    private var hasButtons: [String: UIButton] = [:]
    private let statusLabel = UILabel()
    private let emptyTipsContainer = UIView()
    private let tableView = UITableView(frame: .zero, style: .plain)

    private static let hasOptions: [(tag: String, label: String)] = [
        ("image", "Image"),
        ("video", "Video"),
        ("voice", "Voice"),
        ("emoji", "Emoji"),
        ("file", "File"),
        ("link", "Link"),
        ("pin", "Pinned"),
    ]

    private static let quickTokens: [(token: String, label: String)] = [
        ("from:", "from:"),
        ("in:#", "in:#channel"),
        ("in:dms ", "in:dms"),
        ("has:image ", "has:image"),
        ("has:emoji ", "has:emoji"),
        ("has:voice ", "has:voice"),
        ("is:pinned ", "is:pinned"),
    ]

    private var activeSpaceID: String? { model.conversationSpaceID }
    private var activeSpaceName: String? {
        guard activeSpaceID != nil else { return nil }
        return model.detail?.space.name
    }

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        navigationController?.setNavigationBarHidden(true, animated: false)
        view.backgroundColor = UIKitStyle.conversation

        // Slack-style top search bar: sleek rounded input + Cancel button.
        let topBar = UIView()
        topBar.translatesAutoresizingMaskIntoConstraints = false

        searchBox.backgroundColor = UIKitStyle.composer
        searchBox.layer.cornerRadius = CaperTheme.Radius.control
        searchBox.layer.borderWidth = 1
        searchBox.layer.borderColor = UIKitStyle.border.cgColor
        searchBox.translatesAutoresizingMaskIntoConstraints = false

        let searchIcon = UIImageView(image: UIImage(systemName: "magnifyingglass"))
        searchIcon.tintColor = UIKitStyle.muted
        searchIcon.contentMode = .scaleAspectFit
        searchIcon.translatesAutoresizingMaskIntoConstraints = false

        searchField.placeholder = "Search messages, photos, emoji…"
        searchField.attributedPlaceholder = NSAttributedString(
            string: "Search messages, photos, emoji…",
            attributes: [.foregroundColor: UIKitStyle.muted]
        )
        searchField.font = .systemFont(ofSize: 15)
        searchField.textColor = UIKitStyle.text
        searchField.tintColor = UIKitStyle.terracottaBright
        searchField.returnKeyType = .search
        searchField.autocorrectionType = .no
        searchField.autocapitalizationType = .none
        searchField.delegate = self
        searchField.addTarget(self, action: #selector(queryDidChange), for: .editingChanged)
        searchField.translatesAutoresizingMaskIntoConstraints = false

        clearButton.setImage(UIImage(systemName: "xmark.circle.fill"), for: .normal)
        clearButton.tintColor = UIKitStyle.muted
        clearButton.isHidden = true
        clearButton.accessibilityLabel = "Clear search"
        clearButton.addTarget(self, action: #selector(clearQuery), for: .touchUpInside)
        clearButton.translatesAutoresizingMaskIntoConstraints = false

        [searchIcon, searchField, clearButton].forEach(searchBox.addSubview)

        cancelButton.setTitle("Cancel", for: .normal)
        cancelButton.setTitleColor(UIKitStyle.text, for: .normal)
        cancelButton.titleLabel?.font = .systemFont(ofSize: 15, weight: .medium)
        cancelButton.addTarget(self, action: #selector(closeSheet), for: .touchUpInside)
        cancelButton.translatesAutoresizingMaskIntoConstraints = false

        [searchBox, cancelButton].forEach(topBar.addSubview)

        // Single sleek horizontal filter strip: Scope menu + Sort menu + quick has: pills.
        let chipScroll = UIScrollView()
        chipScroll.showsHorizontalScrollIndicator = false
        chipScroll.alwaysBounceHorizontal = true
        chipScroll.translatesAutoresizingMaskIntoConstraints = false

        let chipStack = UIStackView()
        chipStack.axis = .horizontal
        chipStack.alignment = .center
        chipStack.spacing = 6
        chipStack.translatesAutoresizingMaskIntoConstraints = false

        configurePillButton(scopeButton, title: "Everywhere ▾", active: false)
        scopeButton.showsMenuAsPrimaryAction = true
        scopeButton.menu = buildScopeMenu()
        chipStack.addArrangedSubview(scopeButton)

        configurePillButton(sortButton, title: "Relevant ▾", active: false)
        sortButton.showsMenuAsPrimaryAction = true
        sortButton.menu = buildSortMenu()
        chipStack.addArrangedSubview(sortButton)

        let divider = UIView()
        divider.backgroundColor = UIKitStyle.border
        divider.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            divider.widthAnchor.constraint(equalToConstant: 1),
            divider.heightAnchor.constraint(equalToConstant: 16),
        ])
        chipStack.addArrangedSubview(divider)

        for (idx, opt) in Self.hasOptions.enumerated() {
            let btn = UIButton(type: .system)
            configurePillButton(btn, title: opt.label, active: false)
            btn.tag = idx
            btn.addTarget(self, action: #selector(toggleHasTag(_:)), for: .touchUpInside)
            hasButtons[opt.tag] = btn
            chipStack.addArrangedSubview(btn)
        }
        chipScroll.addSubview(chipStack)

        let hairline = UIView()
        hairline.backgroundColor = UIKitStyle.border
        hairline.translatesAutoresizingMaskIntoConstraints = false

        // Empty state with Slack-like quick filter chips.
        emptyTipsContainer.translatesAutoresizingMaskIntoConstraints = false
        let tipsTitle = UILabel()
        tipsTitle.text = "Try a phrase, describe a photo (like “red car”), or tap a filter:"
        tipsTitle.font = .systemFont(ofSize: 13)
        tipsTitle.textColor = UIKitStyle.muted
        tipsTitle.numberOfLines = 0
        tipsTitle.translatesAutoresizingMaskIntoConstraints = false

        let tipsScroll = UIScrollView()
        tipsScroll.showsHorizontalScrollIndicator = false
        tipsScroll.translatesAutoresizingMaskIntoConstraints = false
        let tipsStack = UIStackView()
        tipsStack.axis = .horizontal
        tipsStack.spacing = 6
        tipsStack.translatesAutoresizingMaskIntoConstraints = false
        for (idx, item) in Self.quickTokens.enumerated() {
            let btn = UIButton(type: .system)
            configurePillButton(btn, title: item.label, active: false)
            btn.tag = idx
            btn.addTarget(self, action: #selector(insertQuickToken(_:)), for: .touchUpInside)
            tipsStack.addArrangedSubview(btn)
        }
        tipsScroll.addSubview(tipsStack)
        [tipsTitle, tipsScroll].forEach(emptyTipsContainer.addSubview)

        statusLabel.font = .systemFont(ofSize: 13)
        statusLabel.textColor = UIKitStyle.muted
        statusLabel.textAlignment = .center
        statusLabel.isHidden = true
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        tableView.backgroundColor = .clear
        tableView.separatorColor = UIKitStyle.border
        tableView.separatorInset = UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16)
        tableView.rowHeight = UITableView.automaticDimension
        tableView.estimatedRowHeight = 96
        tableView.keyboardDismissMode = .onDrag
        tableView.dataSource = self
        tableView.delegate = self
        tableView.register(SearchHitCell.self, forCellReuseIdentifier: SearchHitCell.reuseID)
        tableView.translatesAutoresizingMaskIntoConstraints = false

        [topBar, chipScroll, hairline, tableView, emptyTipsContainer, statusLabel].forEach(view.addSubview)

        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            topBar.topAnchor.constraint(equalTo: guide.topAnchor, constant: 8),
            topBar.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 14),
            topBar.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -14),
            topBar.heightAnchor.constraint(equalToConstant: 40),

            searchBox.leadingAnchor.constraint(equalTo: topBar.leadingAnchor),
            searchBox.topAnchor.constraint(equalTo: topBar.topAnchor),
            searchBox.bottomAnchor.constraint(equalTo: topBar.bottomAnchor),
            searchBox.trailingAnchor.constraint(equalTo: cancelButton.leadingAnchor, constant: -10),

            cancelButton.trailingAnchor.constraint(equalTo: topBar.trailingAnchor),
            cancelButton.centerYAnchor.constraint(equalTo: topBar.centerYAnchor),

            searchIcon.leadingAnchor.constraint(equalTo: searchBox.leadingAnchor, constant: 10),
            searchIcon.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            searchIcon.widthAnchor.constraint(equalToConstant: 16),
            searchIcon.heightAnchor.constraint(equalToConstant: 16),

            searchField.leadingAnchor.constraint(equalTo: searchIcon.trailingAnchor, constant: 8),
            searchField.trailingAnchor.constraint(equalTo: clearButton.leadingAnchor, constant: -4),
            searchField.topAnchor.constraint(equalTo: searchBox.topAnchor),
            searchField.bottomAnchor.constraint(equalTo: searchBox.bottomAnchor),

            clearButton.trailingAnchor.constraint(equalTo: searchBox.trailingAnchor, constant: -8),
            clearButton.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            clearButton.widthAnchor.constraint(equalToConstant: 24),
            clearButton.heightAnchor.constraint(equalToConstant: 24),

            chipScroll.topAnchor.constraint(equalTo: topBar.bottomAnchor, constant: 10),
            chipScroll.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            chipScroll.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            chipScroll.heightAnchor.constraint(equalToConstant: 32),

            chipStack.topAnchor.constraint(equalTo: chipScroll.contentLayoutGuide.topAnchor),
            chipStack.bottomAnchor.constraint(equalTo: chipScroll.contentLayoutGuide.bottomAnchor),
            chipStack.leadingAnchor.constraint(equalTo: chipScroll.contentLayoutGuide.leadingAnchor, constant: 14),
            chipStack.trailingAnchor.constraint(equalTo: chipScroll.contentLayoutGuide.trailingAnchor, constant: -14),
            chipStack.heightAnchor.constraint(equalTo: chipScroll.frameLayoutGuide.heightAnchor),

            hairline.topAnchor.constraint(equalTo: chipScroll.bottomAnchor, constant: 10),
            hairline.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            hairline.heightAnchor.constraint(equalToConstant: 1 / UIScreen.main.scale),

            tableView.topAnchor.constraint(equalTo: hairline.bottomAnchor),
            tableView.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            tableView.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            tableView.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            emptyTipsContainer.topAnchor.constraint(equalTo: hairline.bottomAnchor, constant: 24),
            emptyTipsContainer.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            emptyTipsContainer.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),

            tipsTitle.topAnchor.constraint(equalTo: emptyTipsContainer.topAnchor),
            tipsTitle.leadingAnchor.constraint(equalTo: emptyTipsContainer.leadingAnchor),
            tipsTitle.trailingAnchor.constraint(equalTo: emptyTipsContainer.trailingAnchor),

            tipsScroll.topAnchor.constraint(equalTo: tipsTitle.bottomAnchor, constant: 12),
            tipsScroll.leadingAnchor.constraint(equalTo: emptyTipsContainer.leadingAnchor),
            tipsScroll.trailingAnchor.constraint(equalTo: emptyTipsContainer.trailingAnchor),
            tipsScroll.heightAnchor.constraint(equalToConstant: 32),
            tipsScroll.bottomAnchor.constraint(equalTo: emptyTipsContainer.bottomAnchor),

            tipsStack.topAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.topAnchor),
            tipsStack.bottomAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.bottomAnchor),
            tipsStack.leadingAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.leadingAnchor),
            tipsStack.trailingAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.trailingAnchor),
            tipsStack.heightAnchor.constraint(equalTo: tipsScroll.frameLayoutGuide.heightAnchor),

            statusLabel.topAnchor.constraint(equalTo: hairline.bottomAnchor, constant: 32),
            statusLabel.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 24),
            statusLabel.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -24),
        ])
        refreshEmptyAndStatus()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        searchField.becomeFirstResponder()
    }

    private func configurePillButton(_ button: UIButton, title: String, active: Bool) {
        var config = UIButton.Configuration.plain()
        config.title = title
        config.contentInsets = NSDirectionalEdgeInsets(top: 5, leading: 11, bottom: 5, trailing: 11)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var out = incoming
            out.font = .systemFont(ofSize: 12, weight: .semibold)
            return out
        }
        button.configuration = config
        button.tintColor = active ? UIKitStyle.terracottaBright : UIKitStyle.muted
        button.backgroundColor = active ? UIKitStyle.terracotta.withAlphaComponent(0.18) : UIKitStyle.composer
        button.layer.cornerRadius = 15
        button.layer.borderWidth = 1
        button.layer.borderColor = (active ? UIKitStyle.terracotta : UIKitStyle.border).cgColor
        button.clipsToBounds = true
    }

    private func buildScopeMenu() -> UIMenu {
        var actions: [UIAction] = [
            UIAction(title: "Everywhere", state: scope == .all ? .on : .off) { [weak self] _ in
                self?.setScope(.all)
            },
        ]
        if let name = activeSpaceName, !name.isEmpty {
            actions.append(
                UIAction(title: "Only in \(name)", state: scope == .space ? .on : .off) { [weak self] _ in
                    self?.setScope(.space)
                }
            )
        }
        actions.append(
            UIAction(title: "Direct messages", state: scope == .direct ? .on : .off) { [weak self] _ in
                self?.setScope(.direct)
            }
        )
        return UIMenu(children: actions)
    }

    private func buildSortMenu() -> UIMenu {
        let q = (searchField.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let activeSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        let items: [(SearchSort, String)] = [(.relevant, "Relevant"), (.newest, "Newest"), (.oldest, "Oldest")]
        return UIMenu(children: items.map { mode, title in
            UIAction(title: title, state: activeSort == mode ? .on : .off) { [weak self] _ in
                self?.setSort(mode)
            }
        })
    }

    private func setScope(_ next: SearchScope) {
        scope = next
        let title: String
        switch next {
        case .all: title = "Everywhere ▾"
        case .space: title = activeSpaceName.map { "Only in \($0) ▾" } ?? "This space ▾"
        case .direct: title = "DMs ▾"
        }
        configurePillButton(scopeButton, title: title, active: next != .all)
        scopeButton.menu = buildScopeMenu()
        scheduleSearch(append: false)
    }

    private func setSort(_ next: SearchSort) {
        sort = next
        sortTouched = true
        let title = next == .relevant ? "Relevant ▾" : (next == .newest ? "Newest ▾" : "Oldest ▾")
        configurePillButton(sortButton, title: title, active: false)
        sortButton.menu = buildSortMenu()
        scheduleSearch(append: false)
    }

    @objc private func queryDidChange() {
        let hasText = !(searchField.text ?? "").isEmpty
        clearButton.isHidden = !hasText
        scheduleSearch(append: false)
    }

    @objc private func clearQuery() {
        searchField.text = ""
        clearButton.isHidden = true
        scheduleSearch(append: false)
        searchField.becomeFirstResponder()
    }

    @objc private func toggleHasTag(_ sender: UIButton) {
        guard Self.hasOptions.indices.contains(sender.tag) else { return }
        let opt = Self.hasOptions[sender.tag]
        if hasTags.contains(opt.tag) {
            hasTags.remove(opt.tag)
            configurePillButton(sender, title: opt.label, active: false)
        } else {
            hasTags.insert(opt.tag)
            configurePillButton(sender, title: opt.label, active: true)
        }
        scheduleSearch(append: false)
    }

    @objc private func insertQuickToken(_ sender: UIButton) {
        guard Self.quickTokens.indices.contains(sender.tag) else { return }
        let token = Self.quickTokens[sender.tag].token
        let current = searchField.text ?? ""
        let sep = !current.isEmpty && !current.hasSuffix(" ") ? " " : ""
        searchField.text = current + sep + token
        clearButton.isHidden = false
        searchField.becomeFirstResponder()
        scheduleSearch(append: false)
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        textField.resignFirstResponder()
        scheduleSearch(append: false, immediate: true)
        return true
    }

    @objc private func closeSheet() {
        searchTask?.cancel()
        dismiss(animated: true)
    }

    private func refreshEmptyAndStatus() {
        let q = (searchField.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let hasCriteria = !q.isEmpty || !hasTags.isEmpty
        emptyTipsContainer.isHidden = hasCriteria
        if !hasCriteria {
            statusLabel.isHidden = true
            tableView.isHidden = true
        } else if let errorText {
            statusLabel.text = errorText
            statusLabel.textColor = UIKitStyle.error
            statusLabel.isHidden = false
            tableView.isHidden = true
        } else if loading && hits.isEmpty {
            statusLabel.text = "Searching…"
            statusLabel.textColor = UIKitStyle.muted
            statusLabel.isHidden = false
            tableView.isHidden = true
        } else if hits.isEmpty {
            statusLabel.text = "No matches."
            statusLabel.textColor = UIKitStyle.muted
            statusLabel.isHidden = false
            tableView.isHidden = true
        } else {
            statusLabel.isHidden = true
            tableView.isHidden = false
        }
    }

    private func scheduleSearch(append: Bool, immediate: Bool = false) {
        searchTask?.cancel()
        let q = (searchField.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty && hasTags.isEmpty {
            hits = []
            hasMore = false
            nextOffset = nil
            loading = false
            errorText = nil
            tableView.reloadData()
            refreshEmptyAndStatus()
            return
        }
        let offset = append ? (nextOffset ?? 0) : 0
        let effectiveSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        let currentScope = scope
        let spaceId = currentScope == .space ? activeSpaceID : nil
        let preferSpaceId = currentScope == .all ? activeSpaceID : nil
        let preferChannelId = currentScope == .all ? (model.selectedDirectMessageID ?? model.selectedChannelID) : nil
        let activeHas = Array(hasTags).sorted()
        if !append {
            loading = true
            errorText = nil
            refreshEmptyAndStatus()
        }

        searchTask = Task { [weak self] in
            if !append && !immediate { try? await Task.sleep(nanoseconds: 220_000_000) }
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
                self.loading = false
                self.errorText = nil
                self.tableView.reloadData()
                self.refreshEmptyAndStatus()
            } catch {
                guard !Task.isCancelled else { return }
                self.loading = false
                self.errorText = "Couldn’t run search. Try again."
                self.refreshEmptyAndStatus()
            }
        }
    }

    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        hits.count + (hasMore ? 1 : 0)
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        if indexPath.row >= hits.count {
            let cell = UITableViewCell(style: .default, reuseIdentifier: nil)
            cell.backgroundColor = .clear
            cell.textLabel?.text = "Load more"
            cell.textLabel?.textAlignment = .center
            cell.textLabel?.font = .systemFont(ofSize: 14, weight: .semibold)
            cell.textLabel?.textColor = UIKitStyle.terracottaBright
            return cell
        }
        let hit = hits[indexPath.row]
        let cell = tableView.dequeueReusableCell(withIdentifier: SearchHitCell.reuseID, for: indexPath) as? SearchHitCell
            ?? SearchHitCell(style: .default, reuseIdentifier: SearchHitCell.reuseID)
        cell.configure(hit: hit, currentSpaceID: activeSpaceID)
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        if indexPath.row >= hits.count {
            scheduleSearch(append: true, immediate: true)
            return
        }
        let hit = hits[indexPath.row]
        searchTask?.cancel()
        dismiss(animated: true) { [model] in
            if let url = URL(string: "caper://m/\(hit.channelId)/\(hit.message.id)") {
                _ = model.openMessageLink(url)
            }
        }
    }
}

@MainActor
private final class SearchHitCell: UITableViewCell {
    static let reuseID = "SearchHitCell"

    private let stack = UIStackView()
    private let metaStack = UIStackView()
    private let authorLabel = UILabel()
    private let locationLabel = UILabel()
    private let badgeContainer = UIView()
    private let badgeLabel = UILabel()
    private let bodyLabel = UILabel()
    private let thumbView = UIImageView()
    private let filenameLabel = UILabel()
    private var thumbWidthConstraint: NSLayoutConstraint!
    private var thumbHeightConstraint: NSLayoutConstraint!
    private var thumbTask: Task<Void, Never>?
    private var currentThumbKey: String?

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        backgroundColor = .clear
        let bg = UIView()
        bg.backgroundColor = UIKitStyle.raised
        selectedBackgroundView = bg

        stack.axis = .vertical
        stack.alignment = .leading
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false

        metaStack.axis = .horizontal
        metaStack.alignment = .center
        metaStack.spacing = 6

        authorLabel.font = .systemFont(ofSize: 13, weight: .semibold)
        authorLabel.textColor = UIKitStyle.text
        authorLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        locationLabel.font = .systemFont(ofSize: 12)
        locationLabel.textColor = UIKitStyle.muted
        locationLabel.lineBreakMode = .byTruncatingTail

        badgeContainer.backgroundColor = UIKitStyle.terracotta.withAlphaComponent(0.18)
        badgeContainer.layer.cornerRadius = CaperTheme.Radius.small
        badgeContainer.layer.borderWidth = 1
        badgeContainer.layer.borderColor = UIKitStyle.terracotta.cgColor
        badgeContainer.translatesAutoresizingMaskIntoConstraints = false

        badgeLabel.font = .systemFont(ofSize: 11, weight: .semibold)
        badgeLabel.textColor = UIKitStyle.terracottaBright
        badgeLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        badgeLabel.translatesAutoresizingMaskIntoConstraints = false
        badgeContainer.addSubview(badgeLabel)
        NSLayoutConstraint.activate([
            badgeLabel.topAnchor.constraint(equalTo: badgeContainer.topAnchor, constant: 2),
            badgeLabel.bottomAnchor.constraint(equalTo: badgeContainer.bottomAnchor, constant: -2),
            badgeLabel.leadingAnchor.constraint(equalTo: badgeContainer.leadingAnchor, constant: 6),
            badgeLabel.trailingAnchor.constraint(equalTo: badgeContainer.trailingAnchor, constant: -6),
        ])

        metaStack.addArrangedSubview(authorLabel)
        metaStack.addArrangedSubview(locationLabel)
        metaStack.addArrangedSubview(badgeContainer)

        bodyLabel.font = .systemFont(ofSize: 14)
        bodyLabel.textColor = UIKitStyle.body
        bodyLabel.numberOfLines = 3
        bodyLabel.lineBreakMode = .byTruncatingTail

        thumbView.contentMode = .scaleAspectFill
        thumbView.clipsToBounds = true
        thumbView.backgroundColor = UIKitStyle.composer
        thumbView.layer.cornerRadius = CaperTheme.Radius.item
        thumbView.layer.borderWidth = 1
        thumbView.translatesAutoresizingMaskIntoConstraints = false
        thumbWidthConstraint = thumbView.widthAnchor.constraint(equalToConstant: 120)
        thumbHeightConstraint = thumbView.heightAnchor.constraint(equalToConstant: 78)
        NSLayoutConstraint.activate([thumbWidthConstraint, thumbHeightConstraint])

        filenameLabel.font = .systemFont(ofSize: 11)
        filenameLabel.textColor = UIKitStyle.muted
        filenameLabel.lineBreakMode = .byTruncatingMiddle

        [metaStack, bodyLabel, thumbView, filenameLabel].forEach(stack.addArrangedSubview)
        contentView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 10),
            stack.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -10),
            stack.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -16),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    override func prepareForReuse() {
        super.prepareForReuse()
        thumbTask?.cancel()
        thumbTask = nil
        currentThumbKey = nil
        thumbView.image = nil
    }

    func configure(hit: SearchHit, currentSpaceID: String?) {
        thumbTask?.cancel()
        thumbTask = nil

        authorLabel.text = hit.message.author.name
        locationLabel.text = "in \(hit.locationLabel(inSpace: currentSpaceID))"

        if let badge = hit.matchBadge {
            badgeLabel.text = badge
            badgeContainer.isHidden = false
        } else {
            badgeContainer.isHidden = true
        }

        let display = hit.displayText
        bodyLabel.text = display.main
        bodyLabel.isHidden = display.main.isEmpty

        if let thumb = hit.thumbnail {
            thumbView.isHidden = false
            thumbWidthConstraint.constant = thumb.isEmoji ? 44 : 120
            thumbHeightConstraint.constant = thumb.isEmoji ? 44 : 78
            thumbView.layer.borderColor = (thumb.isMatched ? UIKitStyle.terracottaBright : UIKitStyle.border).cgColor
            currentThumbKey = thumb.key
            if let cached = SearchThumbnailLoader.cached(key: thumb.key) {
                thumbView.image = UIImage(cgImage: cached)
            } else {
                thumbView.image = nil
                if let url = URL(string: thumb.url) {
                    let expectedKey = thumb.key
                    thumbTask = Task { [weak self] in
                        if let cg = await SearchThumbnailLoader.load(key: expectedKey, url: url, maxPixelSize: 240),
                           !Task.isCancelled,
                           self?.currentThumbKey == expectedKey {
                            self?.thumbView.image = UIImage(cgImage: cg)
                        }
                    }
                }
            }
        } else {
            thumbView.isHidden = true
            thumbView.image = nil
            currentThumbKey = nil
        }

        filenameLabel.text = display.subtleFilename
        filenameLabel.isHidden = display.subtleFilename == nil
    }
}
