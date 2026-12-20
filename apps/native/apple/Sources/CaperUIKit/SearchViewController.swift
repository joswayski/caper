import CaperCore
import UIKit

@MainActor
final class SearchViewController: UIViewController, UITextFieldDelegate, UITableViewDataSource, UITableViewDelegate {
    private enum ScopePreset: Equatable {
        case all
        case space
        case channel
        case currentDm
        case direct
    }

    private let model: AppModel
    private var scope: SearchScope = .all
    private var sort: SearchSort = .relevant
    private var sortTouched = false
    private var filters = SearchFilters()
    private var draftFilters = SearchFilters()
    private var filtersOpen = false
    private var typeaheadGroup: SearchSuggestionGroup?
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

    private let mainStack = UIStackView()
    private let searchBox = UIView()
    private let searchField = UITextField()
    private let clearButton = UIButton(type: .system)
    private let filtersButton = UIButton(type: .system)
    private let cancelButton = UIButton(type: .system)
    private let scopeButton = UIButton(type: .system)
    private let sortControl = UISegmentedControl(items: ["Relevant", "Newest", "Oldest"])

    private let didYouMeanBar = UIView()
    private let didYouMeanButton = UIButton(type: .system)

    private let activeChipsScroll = UIScrollView()
    private let activeChipsStack = UIStackView()

    private let filtersScroll = UIScrollView()
    private let filtersStack = UIStackView()
    private var fromButtons: [String: UIButton] = [:]
    private var inButtons: [String: UIButton] = [:]
    private var hasButtons: [String: UIButton] = [:]
    private var authorButtons: [String: UIButton] = [:]
    private var pinnedButtons: [String: UIButton] = [:]
    private let afterButton = UIButton(type: .system)
    private let beforeButton = UIButton(type: .system)
    private let datePicker = UIDatePicker()
    /// Which date the calendar picks while it shows: After (`true`) or Before.
    private var datePicking: Bool?

    private let typeaheadBox = UIView()
    private let typeaheadStack = UIStackView()

    private let emptyScroll = UIScrollView()
    private let emptyStack = UIStackView()
    private let historySection = UIStackView()
    private let historyListStack = UIStackView()

    private let statusLabel = UILabel()
    private let tableView = UITableView(frame: .zero, style: .plain)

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

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit {
        searchTask?.cancel()
        historyTask?.cancel()
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        navigationController?.setNavigationBarHidden(true, animated: false)
        view.backgroundColor = UIKitStyle.conversation

        mainStack.axis = .vertical
        mainStack.spacing = 0
        mainStack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(mainStack)

        // 1. Header bar: [Search field + clear] [Filters] [Cancel]
        let headerBar = UIView()
        headerBar.backgroundColor = UIKitStyle.raised
        headerBar.translatesAutoresizingMaskIntoConstraints = false

        searchBox.backgroundColor = UIKitStyle.composer
        searchBox.layer.cornerRadius = CaperTheme.Radius.control
        searchBox.layer.borderWidth = 1
        searchBox.layer.borderColor = UIKitStyle.terracottaBright.cgColor
        searchBox.translatesAutoresizingMaskIntoConstraints = false

        let searchIcon = UIImageView(image: UIImage(systemName: "magnifyingglass"))
        searchIcon.tintColor = UIKitStyle.muted
        searchIcon.contentMode = .scaleAspectFit
        searchIcon.translatesAutoresizingMaskIntoConstraints = false

        searchField.attributedPlaceholder = NSAttributedString(
            string: "Search everywhere — try from:, in:, has:video, OR, -exclude",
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

        filtersButton.addTarget(self, action: #selector(toggleFilters), for: .touchUpInside)
        filtersButton.translatesAutoresizingMaskIntoConstraints = false

        cancelButton.setTitle("Cancel", for: .normal)
        cancelButton.setTitleColor(UIKitStyle.text, for: .normal)
        cancelButton.titleLabel?.font = .systemFont(ofSize: 15, weight: .medium)
        cancelButton.addTarget(self, action: #selector(closeSheet), for: .touchUpInside)
        cancelButton.translatesAutoresizingMaskIntoConstraints = false

        [searchBox, filtersButton, cancelButton].forEach(headerBar.addSubview)
        NSLayoutConstraint.activate([
            headerBar.heightAnchor.constraint(equalToConstant: 56),
            searchBox.leadingAnchor.constraint(equalTo: headerBar.leadingAnchor, constant: 12),
            searchBox.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            searchBox.heightAnchor.constraint(equalToConstant: 38),
            searchBox.trailingAnchor.constraint(equalTo: filtersButton.leadingAnchor, constant: -8),

            searchIcon.leadingAnchor.constraint(equalTo: searchBox.leadingAnchor, constant: 10),
            searchIcon.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            searchIcon.widthAnchor.constraint(equalToConstant: 16),
            searchIcon.heightAnchor.constraint(equalToConstant: 16),

            searchField.leadingAnchor.constraint(equalTo: searchIcon.trailingAnchor, constant: 8),
            searchField.trailingAnchor.constraint(equalTo: clearButton.leadingAnchor, constant: -4),
            searchField.topAnchor.constraint(equalTo: searchBox.topAnchor),
            searchField.bottomAnchor.constraint(equalTo: searchBox.bottomAnchor),

            clearButton.trailingAnchor.constraint(equalTo: searchBox.trailingAnchor, constant: -6),
            clearButton.centerYAnchor.constraint(equalTo: searchBox.centerYAnchor),
            clearButton.widthAnchor.constraint(equalToConstant: 24),
            clearButton.heightAnchor.constraint(equalToConstant: 24),

            filtersButton.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            filtersButton.heightAnchor.constraint(equalToConstant: 38),
            filtersButton.trailingAnchor.constraint(equalTo: cancelButton.leadingAnchor, constant: -8),

            cancelButton.trailingAnchor.constraint(equalTo: headerBar.trailingAnchor, constant: -12),
            cancelButton.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
        ])

        // 2. Controls row: [Scope dropdown menu] [Relevant | Newest | Oldest]
        let controlsBar = UIView()
        controlsBar.backgroundColor = UIKitStyle.surface
        controlsBar.translatesAutoresizingMaskIntoConstraints = false

        scopeButton.showsMenuAsPrimaryAction = true
        scopeButton.translatesAutoresizingMaskIntoConstraints = false

        sortControl.selectedSegmentIndex = 1
        sortControl.backgroundColor = UIKitStyle.sidebar
        sortControl.selectedSegmentTintColor = UIKitStyle.raised
        sortControl.setTitleTextAttributes([.foregroundColor: UIKitStyle.muted, .font: UIFont.systemFont(ofSize: 12, weight: .medium)], for: .normal)
        sortControl.setTitleTextAttributes([.foregroundColor: UIKitStyle.text, .font: UIFont.systemFont(ofSize: 12, weight: .semibold)], for: .selected)
        sortControl.addTarget(self, action: #selector(sortChanged), for: .valueChanged)
        sortControl.translatesAutoresizingMaskIntoConstraints = false

        [scopeButton, sortControl].forEach(controlsBar.addSubview)
        NSLayoutConstraint.activate([
            controlsBar.heightAnchor.constraint(equalToConstant: 46),
            scopeButton.leadingAnchor.constraint(equalTo: controlsBar.leadingAnchor, constant: 12),
            scopeButton.centerYAnchor.constraint(equalTo: controlsBar.centerYAnchor),
            scopeButton.heightAnchor.constraint(equalToConstant: 30),

            sortControl.trailingAnchor.constraint(equalTo: controlsBar.trailingAnchor, constant: -12),
            sortControl.centerYAnchor.constraint(equalTo: controlsBar.centerYAnchor),
            sortControl.heightAnchor.constraint(equalToConstant: 30),
        ])

        // 3. Inline Typeahead suggestions
        typeaheadBox.backgroundColor = UIKitStyle.raised
        typeaheadBox.isHidden = true
        typeaheadStack.axis = .vertical
        typeaheadStack.spacing = 2
        typeaheadStack.translatesAutoresizingMaskIntoConstraints = false
        typeaheadBox.addSubview(typeaheadStack)
        NSLayoutConstraint.activate([
            typeaheadStack.topAnchor.constraint(equalTo: typeaheadBox.topAnchor, constant: 6),
            typeaheadStack.bottomAnchor.constraint(equalTo: typeaheadBox.bottomAnchor, constant: -6),
            typeaheadStack.leadingAnchor.constraint(equalTo: typeaheadBox.leadingAnchor, constant: 12),
            typeaheadStack.trailingAnchor.constraint(equalTo: typeaheadBox.trailingAnchor, constant: -12),
        ])

        // 4. Active Filter Chips
        activeChipsScroll.showsHorizontalScrollIndicator = false
        activeChipsScroll.backgroundColor = UIKitStyle.surface
        activeChipsScroll.isHidden = true
        activeChipsScroll.heightAnchor.constraint(equalToConstant: 38).isActive = true
        activeChipsStack.axis = .horizontal
        activeChipsStack.alignment = .center
        activeChipsStack.spacing = 6
        activeChipsStack.translatesAutoresizingMaskIntoConstraints = false
        activeChipsScroll.addSubview(activeChipsStack)
        NSLayoutConstraint.activate([
            activeChipsStack.topAnchor.constraint(equalTo: activeChipsScroll.contentLayoutGuide.topAnchor),
            activeChipsStack.bottomAnchor.constraint(equalTo: activeChipsScroll.contentLayoutGuide.bottomAnchor),
            activeChipsStack.leadingAnchor.constraint(equalTo: activeChipsScroll.contentLayoutGuide.leadingAnchor, constant: 12),
            activeChipsStack.trailingAnchor.constraint(equalTo: activeChipsScroll.contentLayoutGuide.trailingAnchor, constant: -12),
            activeChipsStack.heightAnchor.constraint(equalTo: activeChipsScroll.frameLayoutGuide.heightAnchor),
        ])

        // 5. Collapsible Filters panel
        buildFiltersPanel()

        // 6. Body container (Empty state + Recent searches OR Results table + status)
        let bodyContainer = UIView()
        bodyContainer.translatesAutoresizingMaskIntoConstraints = false
        buildEmptyState()

        statusLabel.font = .systemFont(ofSize: 13)
        statusLabel.textColor = UIKitStyle.muted
        statusLabel.textAlignment = .center
        statusLabel.numberOfLines = 0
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

        [tableView, emptyScroll, statusLabel].forEach(bodyContainer.addSubview)
        NSLayoutConstraint.activate([
            tableView.topAnchor.constraint(equalTo: bodyContainer.topAnchor),
            tableView.bottomAnchor.constraint(equalTo: bodyContainer.bottomAnchor),
            tableView.leadingAnchor.constraint(equalTo: bodyContainer.leadingAnchor),
            tableView.trailingAnchor.constraint(equalTo: bodyContainer.trailingAnchor),

            emptyScroll.topAnchor.constraint(equalTo: bodyContainer.topAnchor),
            emptyScroll.bottomAnchor.constraint(equalTo: bodyContainer.bottomAnchor),
            emptyScroll.leadingAnchor.constraint(equalTo: bodyContainer.leadingAnchor),
            emptyScroll.trailingAnchor.constraint(equalTo: bodyContainer.trailingAnchor),

            statusLabel.topAnchor.constraint(equalTo: bodyContainer.topAnchor, constant: 32),
            statusLabel.leadingAnchor.constraint(equalTo: bodyContainer.leadingAnchor, constant: 24),
            statusLabel.trailingAnchor.constraint(equalTo: bodyContainer.trailingAnchor, constant: -24),
        ])

        didYouMeanBar.isHidden = true
        didYouMeanBar.backgroundColor = UIKitStyle.sidebar
        didYouMeanBar.translatesAutoresizingMaskIntoConstraints = false
        let dymLabel = UILabel()
        dymLabel.text = "Did you mean"
        dymLabel.font = .systemFont(ofSize: 12)
        dymLabel.textColor = UIKitStyle.muted
        dymLabel.translatesAutoresizingMaskIntoConstraints = false
        didYouMeanButton.titleLabel?.font = .systemFont(ofSize: 12, weight: .semibold)
        didYouMeanButton.setTitleColor(UIKitStyle.terracottaBright, for: .normal)
        didYouMeanButton.backgroundColor = UIKitStyle.terracotta.withAlphaComponent(0.18)
        didYouMeanButton.layer.cornerRadius = 6
        didYouMeanButton.layer.borderWidth = 1
        didYouMeanButton.layer.borderColor = UIKitStyle.terracotta.withAlphaComponent(0.55).cgColor
        didYouMeanButton.contentEdgeInsets = UIEdgeInsets(top: 3, left: 8, bottom: 3, right: 8)
        didYouMeanButton.addTarget(self, action: #selector(applyDidYouMean), for: .touchUpInside)
        didYouMeanButton.translatesAutoresizingMaskIntoConstraints = false
        [dymLabel, didYouMeanButton].forEach(didYouMeanBar.addSubview)
        NSLayoutConstraint.activate([
            didYouMeanBar.heightAnchor.constraint(equalToConstant: 36),
            dymLabel.leadingAnchor.constraint(equalTo: didYouMeanBar.leadingAnchor, constant: 14),
            dymLabel.centerYAnchor.constraint(equalTo: didYouMeanBar.centerYAnchor),
            didYouMeanButton.leadingAnchor.constraint(equalTo: dymLabel.trailingAnchor, constant: 6),
            didYouMeanButton.centerYAnchor.constraint(equalTo: didYouMeanBar.centerYAnchor),
        ])

        [headerBar, makeHairline(), didYouMeanBar, typeaheadBox, controlsBar, makeHairline(), activeChipsScroll, filtersScroll, bodyContainer].forEach(mainStack.addArrangedSubview)

        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            mainStack.topAnchor.constraint(equalTo: guide.topAnchor),
            mainStack.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
            mainStack.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
            mainStack.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])

        refreshChrome()
        refreshEmptyAndStatus()
        loadHistory()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        searchField.becomeFirstResponder()
    }

    private func makeHairline() -> UIView {
        let v = UIView()
        v.backgroundColor = UIKitStyle.border
        v.heightAnchor.constraint(equalToConstant: 1 / UIScreen.main.scale).isActive = true
        return v
    }

    private func configurePillButton(_ button: UIButton, title: String, active: Bool, symbol: String? = nil) {
        var config = UIButton.Configuration.plain()
        config.title = title
        if let symbol {
            let symConfig = UIImage.SymbolConfiguration(pointSize: 12, weight: .medium)
            config.image = UIImage(systemName: symbol, withConfiguration: symConfig)
            config.imagePadding = 5
        }
        config.contentInsets = NSDirectionalEdgeInsets(top: 5, leading: 10, bottom: 5, trailing: 10)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var out = incoming
            out.font = .systemFont(ofSize: 12, weight: .semibold)
            return out
        }
        button.configuration = config
        button.tintColor = active ? UIKitStyle.terracottaBright : UIKitStyle.text
        button.backgroundColor = active ? UIKitStyle.terracotta.withAlphaComponent(0.18) : UIKitStyle.raised
        button.layer.cornerRadius = CaperTheme.Radius.item
        button.layer.borderWidth = 1
        button.layer.borderColor = (active ? UIKitStyle.terracotta : UIKitStyle.border).cgColor
        button.clipsToBounds = true
    }

    private func buildFiltersPanel() {
        filtersScroll.backgroundColor = UIKitStyle.sidebar
        filtersScroll.isHidden = true
        filtersScroll.heightAnchor.constraint(lessThanOrEqualToConstant: 320).isActive = true

        filtersStack.axis = .vertical
        filtersStack.spacing = 10
        filtersStack.layoutMargins = UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14)
        filtersStack.isLayoutMarginsRelativeArrangement = true
        filtersStack.translatesAutoresizingMaskIntoConstraints = false

        func sectionTitle(_ text: String) -> UILabel {
            let l = UILabel()
            l.text = text
            l.font = .systemFont(ofSize: 12, weight: .semibold)
            l.textColor = UIKitStyle.text
            return l
        }
        func horizontalScroll(views: [UIView]) -> UIScrollView {
            let s = UIScrollView()
            s.showsHorizontalScrollIndicator = false
            s.heightAnchor.constraint(equalToConstant: 30).isActive = true
            let st = UIStackView(arrangedSubviews: views)
            st.axis = .horizontal
            st.spacing = 6
            st.translatesAutoresizingMaskIntoConstraints = false
            s.addSubview(st)
            NSLayoutConstraint.activate([
                st.topAnchor.constraint(equalTo: s.contentLayoutGuide.topAnchor),
                st.bottomAnchor.constraint(equalTo: s.contentLayoutGuide.bottomAnchor),
                st.leadingAnchor.constraint(equalTo: s.contentLayoutGuide.leadingAnchor),
                st.trailingAnchor.constraint(equalTo: s.contentLayoutGuide.trailingAnchor),
                st.heightAnchor.constraint(equalTo: s.frameLayoutGuide.heightAnchor),
            ])
            return s
        }

        if !suggestionMembers.isEmpty {
            filtersStack.addArrangedSubview(sectionTitle("From"))
            let btns: [UIButton] = suggestionMembers.prefix(10).map { m in
                let b = UIButton(type: .system)
                configurePillButton(b, title: "@\(m.username)", active: false)
                b.accessibilityIdentifier = m.username
                b.addTarget(self, action: #selector(toggleFromFilter(_:)), for: .touchUpInside)
                fromButtons[m.username] = b
                return b
            }
            filtersStack.addArrangedSubview(horizontalScroll(views: btns))
        }

        if !suggestionChannels.isEmpty || !suggestionDirects.isEmpty {
            filtersStack.addArrangedSubview(sectionTitle("In"))
            var btns: [UIButton] = suggestionChannels.prefix(8).map { ch in
                let b = UIButton(type: .system)
                configurePillButton(b, title: "#\(ch)", active: false)
                b.accessibilityIdentifier = ch
                b.addTarget(self, action: #selector(toggleInFilter(_:)), for: .touchUpInside)
                inButtons[ch] = b
                return b
            }
            if !suggestionDirects.isEmpty {
                let dmBtn = UIButton(type: .system)
                configurePillButton(dmBtn, title: "All DMs", active: false)
                dmBtn.accessibilityIdentifier = "dms"
                dmBtn.addTarget(self, action: #selector(toggleInFilter(_:)), for: .touchUpInside)
                inButtons["dms"] = dmBtn
                btns.append(dmBtn)
            }
            filtersStack.addArrangedSubview(horizontalScroll(views: btns))
        }

        filtersStack.addArrangedSubview(sectionTitle("Has"))
        let hasBtns: [UIButton] = searchHasOptions.map { opt in
            let b = UIButton(type: .system)
            configurePillButton(b, title: opt.label, active: false)
            b.accessibilityIdentifier = opt.value
            b.addTarget(self, action: #selector(toggleHasFilter(_:)), for: .touchUpInside)
            hasButtons[opt.value] = b
            return b
        }
        filtersStack.addArrangedSubview(horizontalScroll(views: hasBtns))

        filtersStack.addArrangedSubview(sectionTitle("Date"))
        let d7 = UIButton(type: .system)
        configurePillButton(d7, title: "Last 7 days", active: false)
        d7.addTarget(self, action: #selector(setDate7d), for: .touchUpInside)
        let d30 = UIButton(type: .system)
        configurePillButton(d30, title: "Last 30 days", active: false)
        d30.addTarget(self, action: #selector(setDate30d), for: .touchUpInside)
        let dClr = UIButton(type: .system)
        configurePillButton(dClr, title: "Clear dates", active: false)
        dClr.addTarget(self, action: #selector(clearDates), for: .touchUpInside)
        // After and Before pick any day, as web's date fields.
        afterButton.addTarget(self, action: #selector(pickAfterDate), for: .touchUpInside)
        beforeButton.addTarget(self, action: #selector(pickBeforeDate), for: .touchUpInside)
        filtersStack.addArrangedSubview(horizontalScroll(views: [afterButton, beforeButton]))
        datePicker.datePickerMode = .date
        datePicker.preferredDatePickerStyle = .inline
        datePicker.timeZone = TimeZone(secondsFromGMT: 0)
        datePicker.tintColor = UIKitStyle.terracotta
        datePicker.isHidden = true
        datePicker.addTarget(self, action: #selector(datePicked), for: .valueChanged)
        filtersStack.addArrangedSubview(datePicker)
        filtersStack.addArrangedSubview(horizontalScroll(views: [d7, d30, dClr]))

        filtersStack.addArrangedSubview(sectionTitle("Author Type"))
        let aBtns: [UIButton] = [("", "Any"), ("user", "Member"), ("guest", "Guest"), ("bot", "Bot")].map { val, title in
            let b = UIButton(type: .system)
            configurePillButton(b, title: title, active: val.isEmpty)
            b.accessibilityIdentifier = val
            b.addTarget(self, action: #selector(pickAuthor(_:)), for: .touchUpInside)
            authorButtons[val] = b
            return b
        }
        filtersStack.addArrangedSubview(horizontalScroll(views: aBtns))

        filtersStack.addArrangedSubview(sectionTitle("Pinned"))
        let pBtns: [UIButton] = [("", "Any"), ("true", "Pinned"), ("false", "Not pinned")].map { val, title in
            let b = UIButton(type: .system)
            configurePillButton(b, title: title, active: val.isEmpty)
            b.accessibilityIdentifier = val
            b.addTarget(self, action: #selector(pickPinned(_:)), for: .touchUpInside)
            pinnedButtons[val] = b
            return b
        }
        filtersStack.addArrangedSubview(horizontalScroll(views: pBtns))

        let clearBtn = UIButton(type: .system)
        clearBtn.setTitle("Clear Filters", for: .normal)
        clearBtn.setTitleColor(UIKitStyle.muted, for: .normal)
        clearBtn.titleLabel?.font = .systemFont(ofSize: 13, weight: .medium)
        clearBtn.addTarget(self, action: #selector(clearAllFilters), for: .touchUpInside)

        let applyBtn = UIButton(type: .system)
        var applyCfg = UIButton.Configuration.filled()
        applyCfg.title = "Apply Filters"
        applyCfg.baseBackgroundColor = UIKitStyle.action
        applyCfg.baseForegroundColor = UIKitStyle.onAction
        applyCfg.cornerStyle = .medium
        applyCfg.contentInsets = NSDirectionalEdgeInsets(top: 7, leading: 14, bottom: 7, trailing: 14)
        applyCfg.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var out = incoming
            out.font = .systemFont(ofSize: 13, weight: .semibold)
            return out
        }
        applyBtn.configuration = applyCfg
        applyBtn.addTarget(self, action: #selector(applyFilters), for: .touchUpInside)

        let foot = UIStackView(arrangedSubviews: [clearBtn, UIView(), applyBtn])
        foot.axis = .horizontal
        foot.alignment = .center
        filtersStack.addArrangedSubview(foot)

        filtersScroll.addSubview(filtersStack)
        NSLayoutConstraint.activate([
            filtersStack.topAnchor.constraint(equalTo: filtersScroll.contentLayoutGuide.topAnchor),
            filtersStack.bottomAnchor.constraint(equalTo: filtersScroll.contentLayoutGuide.bottomAnchor),
            filtersStack.leadingAnchor.constraint(equalTo: filtersScroll.contentLayoutGuide.leadingAnchor),
            filtersStack.trailingAnchor.constraint(equalTo: filtersScroll.contentLayoutGuide.trailingAnchor),
            filtersStack.widthAnchor.constraint(equalTo: filtersScroll.frameLayoutGuide.widthAnchor),
        ])
    }

    private func buildEmptyState() {
        emptyScroll.translatesAutoresizingMaskIntoConstraints = false
        emptyStack.axis = .vertical
        emptyStack.spacing = 14
        emptyStack.layoutMargins = UIEdgeInsets(top: 14, left: 16, bottom: 24, right: 16)
        emptyStack.isLayoutMarginsRelativeArrangement = true
        emptyStack.translatesAutoresizingMaskIntoConstraints = false

        historySection.axis = .vertical
        historySection.spacing = 6
        historySection.isHidden = true
        let hTitle = UILabel()
        hTitle.text = "Recent searches"
        hTitle.font = .systemFont(ofSize: 12, weight: .semibold)
        hTitle.textColor = UIKitStyle.muted
        let hClear = UIButton(type: .system)
        hClear.setTitle("Clear", for: .normal)
        hClear.setTitleColor(UIKitStyle.muted, for: .normal)
        hClear.titleLabel?.font = .systemFont(ofSize: 12, weight: .medium)
        hClear.addTarget(self, action: #selector(clearAllHistory), for: .touchUpInside)
        let hHead = UIStackView(arrangedSubviews: [hTitle, UIView(), hClear])
        hHead.axis = .horizontal
        historyListStack.axis = .vertical
        historyListStack.spacing = 4
        historySection.addArrangedSubview(hHead)
        historySection.addArrangedSubview(historyListStack)
        historySection.addArrangedSubview(makeHairline())
        emptyStack.addArrangedSubview(historySection)

        let title = UILabel()
        title.text = "Search messages, photos, videos, voice notes, and emoji"
        title.font = .systemFont(ofSize: 15, weight: .semibold)
        title.textColor = UIKitStyle.text
        title.textAlignment = .center
        title.numberOfLines = 0

        let sub = UILabel()
        sub.text = "Try a phrase, describe a photo or emoji (like “red car”), or tap a filter:"
        sub.font = .systemFont(ofSize: 13)
        sub.textColor = UIKitStyle.muted
        sub.textAlignment = .center
        sub.numberOfLines = 0

        let chTip: (String, String) = activeChannelName.map { ("in:#\($0) ", "in:#\($0)") } ?? ("in:", "in:")
        let tips: [(String, String)] = [
            ("from:", "from:"), chTip, ("in:dms ", "in:dms"),
            ("has:image ", "has:image"), ("has:emoji ", "has:emoji"),
            ("has:voice ", "has:voice"), ("is:pinned ", "is:pinned"),
        ]
        let tipsScroll = UIScrollView()
        tipsScroll.showsHorizontalScrollIndicator = false
        tipsScroll.heightAnchor.constraint(equalToConstant: 32).isActive = true
        let tipsStack = UIStackView(arrangedSubviews: tips.map { token, lbl in
            let b = UIButton(type: .system)
            configurePillButton(b, title: lbl, active: false)
            b.accessibilityIdentifier = token
            b.addTarget(self, action: #selector(insertQuickToken(_:)), for: .touchUpInside)
            return b
        })
        tipsStack.axis = .horizontal
        tipsStack.spacing = 6
        tipsStack.translatesAutoresizingMaskIntoConstraints = false
        tipsScroll.addSubview(tipsStack)
        NSLayoutConstraint.activate([
            tipsStack.topAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.topAnchor),
            tipsStack.bottomAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.bottomAnchor),
            tipsStack.leadingAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.leadingAnchor),
            tipsStack.trailingAnchor.constraint(equalTo: tipsScroll.contentLayoutGuide.trailingAnchor),
            tipsStack.heightAnchor.constraint(equalTo: tipsScroll.frameLayoutGuide.heightAnchor),
        ])

        [title, sub, tipsScroll].forEach(emptyStack.addArrangedSubview)
        emptyScroll.addSubview(emptyStack)
        NSLayoutConstraint.activate([
            emptyStack.topAnchor.constraint(equalTo: emptyScroll.contentLayoutGuide.topAnchor),
            emptyStack.bottomAnchor.constraint(equalTo: emptyScroll.contentLayoutGuide.bottomAnchor),
            emptyStack.leadingAnchor.constraint(equalTo: emptyScroll.contentLayoutGuide.leadingAnchor),
            emptyStack.trailingAnchor.constraint(equalTo: emptyScroll.contentLayoutGuide.trailingAnchor),
            emptyStack.widthAnchor.constraint(equalTo: emptyScroll.frameLayoutGuide.widthAnchor),
        ])
    }

    private var activeScopePreset: ScopePreset {
        if let ch = activeChannelName, filters.inChannels.contains(ch) { return .channel }
        if let dm = activeDirectToken, filters.inChannels.contains(dm) { return .currentDm }
        if scope == .space, activeSpaceID != nil { return .space }
        if scope == .direct { return .direct }
        return .all
    }

    private func buildScopeMenu() -> UIMenu {
        let active = activeScopePreset
        let allSub = activeSpaceName.map { "\($0) ranked first" } ?? activeDirect.map { "\($0.label) ranked first" } ?? "All spaces & DMs"
        var actions: [UIAction] = [
            UIAction(title: "Everywhere", subtitle: allSub, image: UIImage(systemName: "globe"), state: active == .all ? .on : .off) { [weak self] _ in
                self?.selectScopePreset(.all)
            },
        ]
        if let name = activeSpaceName, !name.isEmpty {
            actions.append(UIAction(title: name, subtitle: "Only this space", image: UIImage(systemName: "magnifyingglass"), state: active == .space ? .on : .off) { [weak self] _ in
                self?.selectScopePreset(.space)
            })
        }
        if let ch = activeChannelName {
            actions.append(UIAction(title: "#\(ch)", subtitle: "Only this channel", image: UIImage(systemName: "number"), state: active == .channel ? .on : .off) { [weak self] _ in
                self?.selectScopePreset(.channel)
            })
        }
        if let dm = activeDirect {
            actions.append(UIAction(title: dm.label, subtitle: "Only this DM", image: UIImage(systemName: "bubble.left"), state: active == .currentDm ? .on : .off) { [weak self] _ in
                self?.selectScopePreset(.currentDm)
            })
        }
        actions.append(UIAction(title: "Direct messages", subtitle: "All 1:1 and group DMs", image: UIImage(systemName: "bubble.left.and.bubble.right"), state: active == .direct ? .on : .off) { [weak self] _ in
            self?.selectScopePreset(.direct)
        })
        return UIMenu(children: actions)
    }

    private func selectScopePreset(_ preset: ScopePreset) {
        let quick = Set([activeChannelName, activeDirectToken].compactMap { $0 })
        filters.inChannels.removeAll { quick.contains($0) }
        switch preset {
        case .all: scope = .all
        case .space where activeSpaceID != nil: scope = .space
        case .channel:
            if let ch = activeChannelName {
                scope = activeSpaceID != nil ? .space : .all
                filters.inChannels.append(ch)
            }
        case .currentDm:
            if let tok = activeDirectToken {
                scope = .direct
                filters.inChannels.append(tok)
            }
        case .direct: scope = .direct
        default: break
        }
        draftFilters = filters
        refreshChrome()
        loadHistory()
        scheduleSearch(append: false)
    }

    private func refreshChrome() {
        let placeholder: String
        if scope == .space, let name = activeSpaceName, !name.isEmpty {
            placeholder = "Search \(name) — try from:(alice OR bob), -has:emoji"
        } else if scope == .direct {
            placeholder = "Search direct messages — words, photos, videos, voice notes, files"
        } else {
            placeholder = "Search everywhere — try from:, in:, has:video, OR, -exclude"
        }
        searchField.attributedPlaceholder = NSAttributedString(
            string: placeholder,
            attributes: [.foregroundColor: UIKitStyle.muted]
        )

        let scopeTitle: String
        let scopeSymbol: String
        switch activeScopePreset {
        case .channel:
            scopeTitle = activeChannelName.map { "#\($0) ⌄" } ?? "Everywhere ⌄"
            scopeSymbol = "number"
        case .currentDm:
            scopeTitle = (activeDirect?.label ?? "DMs") + " ⌄"
            scopeSymbol = "bubble.left.and.bubble.right"
        case .space:
            scopeTitle = (activeSpaceName ?? "This space") + " ⌄"
            scopeSymbol = "magnifyingglass"
        case .direct:
            scopeTitle = "Direct messages ⌄"
            scopeSymbol = "bubble.left.and.bubble.right"
        case .all:
            scopeTitle = "Everywhere ⌄"
            scopeSymbol = "globe"
        }
        configurePillButton(scopeButton, title: scopeTitle, active: activeScopePreset != .all, symbol: scopeSymbol)
        scopeButton.menu = buildScopeMenu()

        let count = filters.activeCount
        let fTitle = count > 0 ? "Filters (\(count))" : "Filters"
        configurePillButton(filtersButton, title: fTitle, active: filtersOpen || count > 0, symbol: "slider.horizontal.3")

        activeChipsStack.arrangedSubviews.forEach { activeChipsStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        let showChips = count > 0 && !filtersOpen
        activeChipsScroll.isHidden = !showChips
        if showChips {
            for token in filters.describeTokens() {
                let chip = UIButton(type: .system)
                configurePillButton(chip, title: "\(token) ×", active: true)
                chip.accessibilityIdentifier = token
                chip.addTarget(self, action: #selector(removeActiveChip(_:)), for: .touchUpInside)
                activeChipsStack.addArrangedSubview(chip)
            }
            let clr = UIButton(type: .system)
            clr.setTitle("Clear all", for: .normal)
            clr.setTitleColor(UIKitStyle.muted, for: .normal)
            clr.titleLabel?.font = .systemFont(ofSize: 12, weight: .medium)
            clr.addTarget(self, action: #selector(clearAllFilters), for: .touchUpInside)
            activeChipsStack.addArrangedSubview(clr)
        }
        syncDrawer()
    }

    private func syncDrawer() {
        for (u, b) in fromButtons { configurePillButton(b, title: "@\(u)", active: draftFilters.from.contains(u)) }
        for (c, b) in inButtons { configurePillButton(b, title: c == "dms" ? "All DMs" : "#\(c)", active: draftFilters.inChannels.contains(c)) }
        for (h, b) in hasButtons {
            let lbl = searchHasOptions.first(where: { $0.value == h })?.label ?? h
            configurePillButton(b, title: lbl, active: draftFilters.has.contains(h))
        }
        for (a, b) in authorButtons {
            let lbl = a.isEmpty ? "Any" : (a == "user" ? "Member" : a.capitalized)
            configurePillButton(b, title: lbl, active: draftFilters.authorType == a)
        }
        for (p, b) in pinnedButtons {
            let lbl = p.isEmpty ? "Any" : (p == "true" ? "Pinned" : "Not pinned")
            configurePillButton(b, title: lbl, active: draftFilters.pinned == p)
        }
        configurePillButton(afterButton, title: searchDateLabel("After", draftFilters.after),
            active: datePicking == true || !draftFilters.after.isEmpty)
        configurePillButton(beforeButton, title: searchDateLabel("Before", draftFilters.before),
            active: datePicking == false || !draftFilters.before.isEmpty)
        datePicker.isHidden = datePicking == nil
    }

    private func renderHistory() {
        historyListStack.arrangedSubviews.forEach { historyListStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        historySection.isHidden = history.isEmpty
        for (idx, item) in history.prefix(6).enumerated() {
            let tokens = (item.filters ?? SearchFilters()).describeTokens()
            let mainTxt = item.query.isEmpty ? tokens.joined(separator: " ") : item.query
            let btn = UIButton(type: .system)
            var cfg = UIButton.Configuration.plain()
            cfg.title = mainTxt
            cfg.image = UIImage(systemName: "clock")
            cfg.imagePadding = 8
            cfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 2, bottom: 6, trailing: 4)
            btn.configuration = cfg
            btn.tintColor = UIKitStyle.text
            btn.contentHorizontalAlignment = .leading
            btn.tag = idx
            btn.addTarget(self, action: #selector(applyHistoryItem(_:)), for: .touchUpInside)

            let del = UIButton(type: .system)
            del.setImage(UIImage(systemName: "xmark"), for: .normal)
            del.tintColor = UIKitStyle.muted
            del.tag = idx
            del.addTarget(self, action: #selector(deleteHistoryItem(_:)), for: .touchUpInside)
            del.widthAnchor.constraint(equalToConstant: 28).isActive = true

            let row = UIStackView(arrangedSubviews: [btn, del])
            row.axis = .horizontal
            row.alignment = .center
            historyListStack.addArrangedSubview(row)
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
        let q = (searchField.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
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
        typeaheadStack.arrangedSubviews.forEach { typeaheadStack.removeArrangedSubview($0); $0.removeFromSuperview() }
        guard !typeaheadDismissed, !filtersOpen,
              let group = searchSuggestions(
                  query: searchField.text ?? "",
                  members: suggestionMembers,
                  channels: suggestionChannels,
                  directs: suggestionDirects,
                  currentChannelName: activeChannelName,
                  currentDirectID: activeDirect?.id
              ), !group.items.isEmpty else {
            typeaheadGroup = nil
            typeaheadBox.isHidden = true
            return
        }
        typeaheadGroup = group
        let head = UILabel()
        head.text = group.heading
        head.font = .systemFont(ofSize: 11, weight: .semibold)
        head.textColor = UIKitStyle.muted
        typeaheadStack.addArrangedSubview(head)
        for (idx, item) in group.items.prefix(6).enumerated() {
            let btn = UIButton(type: .system)
            var cfg = UIButton.Configuration.plain()
            cfg.title = item.detail.map { "\(item.label)   \($0)" } ?? item.label
            cfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 6, bottom: 6, trailing: 6)
            btn.configuration = cfg
            btn.tintColor = UIKitStyle.text
            btn.contentHorizontalAlignment = .leading
            btn.tag = idx
            btn.addTarget(self, action: #selector(pickSuggestion(_:)), for: .touchUpInside)
            typeaheadStack.addArrangedSubview(btn)
        }
        typeaheadBox.isHidden = false
    }

    // MARK: - Actions

    @objc private func toggleFilters() {
        if !filtersOpen { draftFilters = filters }
        filtersOpen.toggle()
        if filtersOpen {
            typeaheadGroup = nil
            typeaheadBox.isHidden = true
        }
        let apply = {
            self.filtersScroll.isHidden = !self.filtersOpen
            self.refreshChrome()
            self.view.layoutIfNeeded()
        }
        if UIKitStyle.reduceMotion {
            apply()
        } else {
            UIView.animate(withDuration: 0.18, delay: 0, options: [.curveEaseOut], animations: apply)
        }
    }

    @objc private func toggleFromFilter(_ sender: UIButton) {
        guard let u = sender.accessibilityIdentifier else { return }
        if let idx = draftFilters.from.firstIndex(of: u) { draftFilters.from.remove(at: idx) } else { draftFilters.from.append(u) }
        syncDrawer()
    }

    @objc private func toggleInFilter(_ sender: UIButton) {
        guard let c = sender.accessibilityIdentifier else { return }
        if let idx = draftFilters.inChannels.firstIndex(of: c) { draftFilters.inChannels.remove(at: idx) } else { draftFilters.inChannels.append(c) }
        syncDrawer()
    }

    @objc private func toggleHasFilter(_ sender: UIButton) {
        guard let h = sender.accessibilityIdentifier else { return }
        draftFilters.toggleHas(h)
        syncDrawer()
    }

    @objc private func setDate7d() {
        draftFilters.after = isoDateDaysAgo(7)
        draftFilters.before = ""
        syncDrawer()
    }

    @objc private func setDate30d() {
        draftFilters.after = isoDateDaysAgo(30)
        draftFilters.before = ""
        syncDrawer()
    }

    @objc private func clearDates() {
        draftFilters.after = ""
        draftFilters.before = ""
        datePicking = nil
        syncDrawer()
    }

    @objc private func pickAfterDate() { toggleDatePicker(after: true) }
    @objc private func pickBeforeDate() { toggleDatePicker(after: false) }

    /// Shows the calendar at After's or Before's day (or today), or hides it
    /// when it already picks that one.
    private func toggleDatePicker(after: Bool) {
        datePicking = datePicking == after ? nil : after
        if datePicking != nil {
            datePicker.date = searchDay(after ? draftFilters.after : draftFilters.before) ?? Date()
        }
        syncDrawer()
    }

    @objc private func datePicked() {
        guard let after = datePicking else { return }
        let day = searchDayString(datePicker.date)
        if after { draftFilters.after = day } else { draftFilters.before = day }
        datePicking = nil
        syncDrawer()
    }

    @objc private func pickAuthor(_ sender: UIButton) {
        draftFilters.authorType = sender.accessibilityIdentifier ?? ""
        syncDrawer()
    }

    @objc private func pickPinned(_ sender: UIButton) {
        draftFilters.pinned = sender.accessibilityIdentifier ?? ""
        syncDrawer()
    }

    @objc private func applyFilters() {
        filters = draftFilters
        filtersOpen = false
        filtersScroll.isHidden = true
        refreshChrome()
        scheduleSearch(append: false)
        recordCurrentHistory()
    }

    @objc private func clearAllFilters() {
        filters = SearchFilters()
        draftFilters = SearchFilters()
        refreshChrome()
        scheduleSearch(append: false)
    }

    @objc private func removeActiveChip(_ sender: UIButton) {
        guard let token = sender.accessibilityIdentifier else { return }
        if token.hasPrefix("from:@") { filters.from.removeAll { $0 == String(token.dropFirst(6)) } }
        else if token.hasPrefix("mentions:@") { filters.mentions.removeAll { $0 == String(token.dropFirst(10)) } }
        else if token.hasPrefix("has:") { filters.has.removeAll { $0 == String(token.dropFirst(4)) } }
        else if token.hasPrefix("in:") { filters.inChannels.removeAll { formatInFilterToken($0) == token } }
        else if token.hasPrefix("after:") { filters.after = "" }
        else if token.hasPrefix("before:") { filters.before = "" }
        else if token.hasPrefix("author:") { filters.authorType = "" }
        else if token == "is:pinned" || token == "pinned:false" { filters.pinned = "" }
        draftFilters = filters
        refreshChrome()
        scheduleSearch(append: false)
    }

    @objc private func sortChanged() {
        sortTouched = true
        switch sortControl.selectedSegmentIndex {
        case 0: sort = .relevant
        case 2: sort = .oldest
        default: sort = .newest
        }
        scheduleSearch(append: false)
    }

    @objc private func queryDidChange() {
        clearButton.isHidden = (searchField.text ?? "").isEmpty
        typeaheadDismissed = false
        updateTypeahead()
        scheduleSearch(append: false)
    }

    @objc private func clearQuery() {
        searchField.text = ""
        clearButton.isHidden = true
        typeaheadDismissed = false
        updateTypeahead()
        scheduleSearch(append: false)
        searchField.becomeFirstResponder()
    }

    @objc private func insertQuickToken(_ sender: UIButton) {
        guard let token = sender.accessibilityIdentifier else { return }
        let current = searchField.text ?? ""
        let sep = !current.isEmpty && !current.hasSuffix(" ") ? " " : ""
        searchField.text = current + sep + token
        clearButton.isHidden = false
        typeaheadDismissed = false
        updateTypeahead()
        searchField.becomeFirstResponder()
        scheduleSearch(append: false)
    }

    @objc private func pickSuggestion(_ sender: UIButton) {
        guard let group = typeaheadGroup, group.items.indices.contains(sender.tag) else { return }
        var q = searchField.text ?? ""
        q.replaceSubrange(group.tokenRange, with: group.items[sender.tag].insertText)
        searchField.text = q
        clearButton.isHidden = q.isEmpty
        updateTypeahead()
        scheduleSearch(append: false)
    }

    @objc private func applyHistoryItem(_ sender: UIButton) {
        guard history.indices.contains(sender.tag) else { return }
        let item = history[sender.tag]
        scope = (item.scope == "space" && activeSpaceID == nil) ? .all : (SearchScope(rawValue: item.scope) ?? .all)
        filters = item.filters ?? SearchFilters()
        draftFilters = filters
        if let so = SearchSort(rawValue: item.sort) {
            sort = so
            sortTouched = true
            sortControl.selectedSegmentIndex = so == .relevant ? 0 : (so == .newest ? 1 : 2)
        }
        filtersOpen = false
        filtersScroll.isHidden = true
        typeaheadDismissed = true
        typeaheadBox.isHidden = true
        searchField.text = item.query
        clearButton.isHidden = item.query.isEmpty
        refreshChrome()
        scheduleSearch(append: false)
    }

    @objc private func deleteHistoryItem(_ sender: UIButton) {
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
        let hasCriteria = !q.isEmpty || !filters.isEmpty
        emptyScroll.isHidden = hasCriteria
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
            statusLabel.text = activeScopePreset != .all
                ? "No matches. Switch scope to Everywhere or clear a filter."
                : "No matches. Try different words or clear a filter."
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
        let effectiveSort: SearchSort = sortTouched ? sort : (q.isEmpty ? .newest : .relevant)
        sortControl.selectedSegmentIndex = effectiveSort == .relevant ? 0 : (effectiveSort == .newest ? 1 : 2)
        if q.isEmpty && filters.isEmpty {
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
        let currentScope = scope
        let spaceId = currentScope == .space ? activeSpaceID : nil
        let preferSpaceId = currentScope == .all ? activeSpaceID : nil
        let preferChannelId = currentScope == .all ? (model.selectedDirectMessageID ?? model.selectedChannelID) : nil
        let activeFilters = filters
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
                    self.didYouMeanButton.setTitle(suggestion.displayLabel, for: .normal)
                    self.didYouMeanBar.isHidden = false
                } else {
                    self.didYouMeanBar.isHidden = true
                }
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

    @objc private func applyDidYouMean() {
        guard let suggestion = didYouMean else { return }
        searchField.text = suggestion.query
        didYouMean = nil
        didYouMeanBar.isHidden = true
        scheduleSearch(append: false, immediate: true)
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
        cell.configure(hit: hit, currentSpaceID: scope == .space ? activeSpaceID : nil)
        return cell
    }

    func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        tableView.deselectRow(at: indexPath, animated: true)
        if indexPath.row >= hits.count {
            scheduleSearch(append: true, immediate: true)
            return
        }
        let hit = hits[indexPath.row]
        recordCurrentHistory()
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
    private let dateLabel = UILabel()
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

        dateLabel.font = .systemFont(ofSize: 11)
        dateLabel.textColor = UIKitStyle.muted
        dateLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        metaStack.addArrangedSubview(authorLabel)
        metaStack.addArrangedSubview(locationLabel)
        metaStack.addArrangedSubview(badgeContainer)
        metaStack.addArrangedSubview(UIView())
        metaStack.addArrangedSubview(dateLabel)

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
        thumbWidthConstraint = thumbView.widthAnchor.constraint(equalToConstant: 84)
        thumbHeightConstraint = thumbView.heightAnchor.constraint(equalToConstant: 64)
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
            metaStack.widthAnchor.constraint(equalTo: stack.widthAnchor),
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
        dateLabel.text = formatSearchHitDate(hit.message.createdAt)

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
            thumbWidthConstraint.constant = thumb.isEmoji ? 44 : 84
            thumbHeightConstraint.constant = thumb.isEmoji ? 44 : 64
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
