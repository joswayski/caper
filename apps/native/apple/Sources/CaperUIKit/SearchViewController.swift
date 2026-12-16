import CaperCore
import UIKit

@MainActor
final class SearchViewController: UIViewController, UISearchBarDelegate, UITableViewDataSource, UITableViewDelegate {
    private let model: AppModel
    private var scope: SearchScope
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var hasTags: Set<String> = []
    private var hits: [SearchHit] = []
    private var hasMore = false
    private var nextOffset: Int?
    private var searchTask: Task<Void, Never>?

    private let searchBar = UISearchBar()
    private let scopeControl = UISegmentedControl(items: ["Space", "All", "DMs"])
    private let sortControl = UISegmentedControl(items: ["Relevant", "Newest", "Oldest"])
    private let statusLabel = UILabel()
    private let tableView = UITableView(frame: .zero, style: .plain)

    private static let hasOptions: [(tag: String, label: String)] = [
        ("image", "Image"),
        ("voice", "Voice"),
        ("video", "Video"),
        ("emoji", "Emoji"),
        ("file", "File"),
        ("link", "Link"),
        ("pin", "Pinned"),
    ]

    init(model: AppModel) {
        self.model = model
        self.scope = .all
        super.init(nibName: nil, bundle: nil)
        title = "Search"
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        navigationItem.rightBarButtonItem = UIBarButtonItem(
            barButtonSystemItem: .close,
            target: self,
            action: #selector(closeSheet)
        )

        searchBar.placeholder = "Words, photos (\"red car\"), from:@user, has:image"
        searchBar.searchBarStyle = .minimal
        searchBar.delegate = self
        searchBar.translatesAutoresizingMaskIntoConstraints = false

        scopeControl.selectedSegmentIndex = scope == .space ? 0 : (scope == .all ? 1 : 2)
        scopeControl.setEnabled(model.selectedSpaceID != nil, forSegmentAt: 0)
        scopeControl.addTarget(self, action: #selector(scopeChanged), for: .valueChanged)
        scopeControl.translatesAutoresizingMaskIntoConstraints = false

        sortControl.selectedSegmentIndex = 0
        sortControl.addTarget(self, action: #selector(sortChanged), for: .valueChanged)
        sortControl.translatesAutoresizingMaskIntoConstraints = false

        let hasStack = UIStackView()
        hasStack.axis = .horizontal
        hasStack.spacing = 6
        hasStack.translatesAutoresizingMaskIntoConstraints = false
        for (idx, opt) in Self.hasOptions.enumerated() {
            var config = UIButton.Configuration.tinted()
            config.title = opt.label
            config.cornerStyle = .capsule
            config.buttonSize = .small
            let button = UIButton(configuration: config)
            button.tag = idx
            button.addTarget(self, action: #selector(toggleHasTag(_:)), for: .touchUpInside)
            hasStack.addArrangedSubview(button)
        }
        let hasScroll = UIScrollView()
        hasScroll.showsHorizontalScrollIndicator = false
        hasScroll.addSubview(hasStack)
        hasScroll.translatesAutoresizingMaskIntoConstraints = false

        statusLabel.text = "Search messages, photos, voice notes, and files."
        statusLabel.font = .preferredFont(forTextStyle: .footnote)
        statusLabel.textColor = .secondaryLabel
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        tableView.dataSource = self
        tableView.delegate = self
        tableView.keyboardDismissMode = .onDrag
        tableView.translatesAutoresizingMaskIntoConstraints = false

        [searchBar, scopeControl, sortControl, hasScroll, statusLabel, tableView].forEach(view.addSubview)

        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            searchBar.topAnchor.constraint(equalTo: guide.topAnchor, constant: 4),
            searchBar.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 8),
            searchBar.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -8),

            scopeControl.topAnchor.constraint(equalTo: searchBar.bottomAnchor, constant: 6),
            scopeControl.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            scopeControl.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),

            sortControl.topAnchor.constraint(equalTo: scopeControl.bottomAnchor, constant: 6),
            sortControl.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            sortControl.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),

            hasScroll.topAnchor.constraint(equalTo: sortControl.bottomAnchor, constant: 8),
            hasScroll.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            hasScroll.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),
            hasScroll.heightAnchor.constraint(equalToConstant: 32),

            hasStack.topAnchor.constraint(equalTo: hasScroll.contentLayoutGuide.topAnchor),
            hasStack.bottomAnchor.constraint(equalTo: hasScroll.contentLayoutGuide.bottomAnchor),
            hasStack.leadingAnchor.constraint(equalTo: hasScroll.contentLayoutGuide.leadingAnchor),
            hasStack.trailingAnchor.constraint(equalTo: hasScroll.contentLayoutGuide.trailingAnchor),

            statusLabel.topAnchor.constraint(equalTo: hasScroll.bottomAnchor, constant: 8),
            statusLabel.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            statusLabel.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),

            tableView.topAnchor.constraint(equalTo: statusLabel.bottomAnchor, constant: 6),
            tableView.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            tableView.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            tableView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        searchBar.becomeFirstResponder()
    }

    func searchBar(_ searchBar: UISearchBar, textDidChange searchText: String) {
        scheduleSearch(append: false)
    }

    @objc private func scopeChanged() {
        switch scopeControl.selectedSegmentIndex {
        case 0: scope = .space
        case 2: scope = .direct
        default: scope = .all
        }
        scheduleSearch(append: false)
    }

    @objc private func sortChanged() {
        sortTouched = true
        switch sortControl.selectedSegmentIndex {
        case 1: sort = .newest
        case 2: sort = .oldest
        default: sort = .relevant
        }
        scheduleSearch(append: false)
    }

    @objc private func toggleHasTag(_ sender: UIButton) {
        guard Self.hasOptions.indices.contains(sender.tag) else { return }
        let tag = Self.hasOptions[sender.tag].tag
        if hasTags.contains(tag) {
            hasTags.remove(tag)
            sender.isSelected = false
        } else {
            hasTags.insert(tag)
            sender.isSelected = true
        }
        scheduleSearch(append: false)
    }

    @objc private func closeSheet() {
        searchTask?.cancel()
        dismiss(animated: true)
    }

    private func scheduleSearch(append: Bool) {
        searchTask?.cancel()
        let q = (searchBar.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if q.isEmpty && hasTags.isEmpty {
            hits = []
            hasMore = false
            nextOffset = nil
            statusLabel.text = "Search messages, photos, voice notes, and files."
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
        if !append { statusLabel.text = "Searching…" }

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
                self.statusLabel.text = self.hits.isEmpty
                    ? "No matches."
                    : "\(self.hits.count) \(self.hits.count == 1 ? "match" : "matches")"
                self.tableView.reloadData()
            } catch {
                guard !Task.isCancelled else { return }
                self.statusLabel.text = "Couldn’t run search. Try again."
            }
        }
    }

    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        hits.count + (hasMore ? 1 : 0)
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        if indexPath.row >= hits.count {
            let cell = UITableViewCell(style: .default, reuseIdentifier: nil)
            cell.textLabel?.text = "Load more"
            cell.textLabel?.textAlignment = .center
            cell.textLabel?.textColor = view.tintColor
            return cell
        }
        let hit = hits[indexPath.row]
        let cell = UITableViewCell(style: .subtitle, reuseIdentifier: nil)
        let loc = hit.locationLabel(inSpace: model.selectedSpaceID)
        let meta = hit.matchBadge.map { "\(hit.message.author.name) in \(loc) · \($0)" }
            ?? "\(hit.message.author.name) in \(loc)"
        cell.textLabel?.text = meta
        cell.textLabel?.font = .preferredFont(forTextStyle: .caption1)
        cell.textLabel?.textColor = .secondaryLabel
        let body = (hit.snippet?.isEmpty == false ? hit.snippet! : hit.message.content.text)
        cell.detailTextLabel?.text = body.isEmpty ? (hit.matchBadge ?? "Attachment") : body
        cell.detailTextLabel?.font = .preferredFont(forTextStyle: .subheadline)
        cell.detailTextLabel?.numberOfLines = 2
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        if indexPath.row >= hits.count {
            scheduleSearch(append: true)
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
