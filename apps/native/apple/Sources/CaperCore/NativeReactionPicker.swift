import Observation
import SwiftUI

/// Both native pickers use the same catalog and search order as autocomplete.
enum NativeEmojiPickerCatalog {
    static let categories = [
        ("smileys_people", "Smileys & people", "smile"), ("animals_nature", "Animals & nature", "paw-print"),
        ("food_drink", "Food & drink", "utensils"), ("travel_places", "Travel & places", "plane"),
        ("activities", "Activities", "trophy"), ("objects", "Objects", "lightbulb"),
        ("symbols", "Symbols", "hash"), ("flags", "Flags", "flag"),
    ]
    private static func lowerIfNeeded(_ value: String) -> String {
        value.utf8.contains(where: { $0 >= 65 && $0 <= 90 }) ? value.lowercased() : value
    }

    private static let categoryNames: [String: String] = Dictionary(uniqueKeysWithValues: categories.map {
        ($0.0, $0.0.replacingOccurrences(of: "_", with: " "))
    })

    private static let searchableChoices: [(index: Int, name: String, keywords: String, category: String)] =
        EmojiArtwork.pickerChoiceIndices.compactMap { index in
            guard let entry = EmojiArtwork.entry(at: index) else { return nil }
            return (index, lowerIfNeeded(entry.name), lowerIfNeeded(entry.keywords),
                    categoryNames[entry.category] ?? entry.category.replacingOccurrences(of: "_", with: " "))
        }

    static func choices(query: String, category: String) -> [EmojiCatalogEntry] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if term.isEmpty {
            return EmojiArtwork.pickerChoiceIndices.compactMap { index in
                guard let entry = EmojiArtwork.entry(at: index), entry.category == category else { return nil }
                return entry
            }
        }
        return searchableChoices.compactMap { item in
            (item.name.contains(term) || item.keywords.contains(term) || item.category.contains(term))
                ? EmojiArtwork.entry(at: item.index) : nil
        }
    }

    /// A space's category after the standard ones (reaction pickers only).
    static func spaceCategory(_ space: EmojiSpace) -> String { "space:\(space.id)" }

    /// The grid for `category`, or search results: matching custom emoji
    /// from `spaces` first (lexical, then server semantic hits), then standard
    /// emoji, as on web.
    static func choices(query: String, category: String, spaces: [EmojiSpace], semanticIDs: [String] = []) -> [NativeEmojiChoice] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if term.isEmpty, let space = spaces.first(where: { spaceCategory($0) == category }) {
            return space.emojis.map { .custom($0) }
        }
        var custom: [CustomEmoji] = []
        if !term.isEmpty {
            let allCustom = spaces.flatMap(\.emojis)
            var seen = Set<String>()
            for emoji in allCustom where CustomEmojiRules.matches(emoji, term: term) {
                if seen.insert(emoji.id).inserted { custom.append(emoji) }
            }
            if !semanticIDs.isEmpty {
                let byID = Dictionary(uniqueKeysWithValues: allCustom.map { ($0.id, $0) })
                for id in semanticIDs where seen.insert(id).inserted {
                    if let emoji = byID[id] { custom.append(emoji) }
                }
            }
        }
        return custom.map { .custom($0) } + choices(query: query, category: category).map { .standard($0) }
    }

    /// Where a reaction picker's Add emoji adds: the message's space
    /// (`here`), else the space whose `category` shows, whichever you may
    /// add to first.
    @MainActor static func addSpace(here: String?, category: String) -> String? {
        let shown = category.hasPrefix("space:") ? String(category.dropFirst("space:".count)) : nil
        let creatable = CustomEmojiCatalog.shared.creatable(in: here)
        if let match = [here, shown].compactMap({ $0 }).first(where: { id in creatable.contains { $0.id == id } }) {
            return match
        }
        return creatable.count == 1 ? creatable[0].id : nil
    }

    /// The heading over the grid.
    static func heading(searching: Bool, category: String, spaces: [EmojiSpace]) -> String {
        if searching { return "Search results" }
        return spaces.first { spaceCategory($0) == category }?.name ?? categories.first { $0.0 == category }?.1 ?? ""
    }
}

/// One cell in a picker's grid.
enum NativeEmojiChoice: Equatable {
    case standard(EmojiCatalogEntry)
    case custom(CustomEmoji)

    /// What choosing it reacts with: the emoji, or `custom:{id}`.
    var emoji: String {
        switch self {
        case .standard(let entry): entry.emoji
        case .custom(let custom): custom.key
        }
    }
    var label: String {
        switch self {
        case .standard(let entry): entry.name
        case .custom(let custom): custom.label
        }
    }
    var identifier: String {
        switch self {
        case .standard(let entry): "emoji-\(entry.id)"
        case .custom(let custom): "emoji-custom-\(custom.id)"
        }
    }
}

#if os(macOS)
import AppKit

/// Lets clicks through to the button underneath (a space tab's icon).
private final class AppKitPickerPassthrough: NSView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

@MainActor final class AppKitReactionPicker: NSViewController, NSTextFieldDelegate, NSCollectionViewDataSource {
    private let pickerTitle: String
    private let close: () -> Void
    private let select: (String) -> Void
    /// A reaction picker: also your spaces' custom emoji, and Add emoji.
    private let custom: Bool
    private let search = AppKitKitField(height: 36)
    private let heading = AppKitKit.label("", size: 12, weight: .semibold, color: AppKitKit.muted)
    private lazy var inlineAdd = AppKitKitButton("Add emoji", kind: .plain, icon: "plus") { [weak self] in self?.addEmoji() }
    private let empty = AppKitKit.label("No emoji found. Try another search.", size: 13, color: AppKitKit.muted)
    private let grid = NSCollectionView()
    private let scroll = NSScrollView()
    private let canvas = NSView()
    private let dock = NSView()
    private let railTrack = NSView()
    private let tabs = NSStackView()
    private let railDivider = NSView()
    private var category = "smileys_people"
    private var choices: [NativeEmojiChoice] = []
    private var categories: [(id: String, button: AppKitKitButton)] = []
    private var spaces: [EmojiSpace] = []
    private var add: AppKitKitButton?
    private var canAdd = false
    private var semanticQuery = ""
    private var semanticIDs: [String] = []
    private var semanticTask: Task<Void, Never>?
    private let observation = AppKitObservation()
    private var themeObserver: NSObjectProtocol?

    /// The message's space, where Add emoji adds when you may.
    private let spaceID: String?

    init(title: String = "Add reaction", custom: Bool = false, spaceID: String? = nil,
         close: @escaping () -> Void, select: @escaping (String) -> Void) {
        pickerTitle = title; self.custom = custom; self.spaceID = spaceID; self.close = close; self.select = select
        super.init(nibName: nil, bundle: nil)
        preferredContentSize = NSSize(width: 352, height: custom ? 460 : 420)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        semanticTask?.cancel()
        observation.stop()
        NotificationCenter.default.removeObserver(self)
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
    }
    private func applyTheme() {
        view.layer?.backgroundColor = AppKitKit.raised.cgColor
        canvas.layer?.backgroundColor = CaperThemeStore.conversationColor.cgColor
        canvas.layer?.borderColor = AppKitKit.border.cgColor
        dock.layer?.backgroundColor = AppKitKit.raised.cgColor
        railTrack.layer?.backgroundColor = CaperThemeStore.frameColor.cgColor
        railTrack.layer?.borderColor = AppKitKit.border.cgColor
        railDivider.layer?.backgroundColor = AppKitKit.border.cgColor
    }
    override func loadView() {
        view = NSView(); view.wantsLayer = true
        view.setAccessibilityIdentifier("reaction-picker"); view.setAccessibilityLabel(pickerTitle)

        let cancel = AppKitKitButton("Cancel", action: close); cancel.keyEquivalent = "\u{1b}"
        search.placeholderString = "Search emoji"; search.setAccessibilityLabel("Search emoji")
        search.setAccessibilityIdentifier("reaction-picker-search"); search.delegate = self
        let searchRow = NSStackView(views: [search, cancel])
        searchRow.orientation = .horizontal; searchRow.spacing = 8; searchRow.alignment = .centerY
        searchRow.translatesAutoresizingMaskIntoConstraints = false

        canvas.wantsLayer = true; canvas.layer?.borderWidth = 1; canvas.translatesAutoresizingMaskIntoConstraints = false
        heading.translatesAutoresizingMaskIntoConstraints = false
        inlineAdd.setAccessibilityIdentifier("reaction-picker-inline-add")
        inlineAdd.isHidden = true
        let headerRow = NSStackView(views: [heading, NSView(), inlineAdd])
        headerRow.orientation = .horizontal; headerRow.spacing = 6; headerRow.alignment = .centerY
        headerRow.translatesAutoresizingMaskIntoConstraints = false

        empty.setAccessibilityIdentifier("reaction-picker-empty")
        empty.alignment = .center; empty.translatesAutoresizingMaskIntoConstraints = false

        let layout = NSCollectionViewFlowLayout()
        layout.itemSize = NSSize(width: 40, height: 40); layout.minimumInteritemSpacing = 4; layout.minimumLineSpacing = 4
        grid.collectionViewLayout = layout; grid.dataSource = self; grid.backgroundColors = [.clear]
        grid.register(AppKitEmojiItem.self, forItemWithIdentifier: NSUserInterfaceItemIdentifier("emoji"))
        scroll.setAccessibilityIdentifier("reaction-picker-grid")
        scroll.documentView = grid; scroll.hasVerticalScroller = true; scroll.drawsBackground = false
        scroll.translatesAutoresizingMaskIntoConstraints = false
        // Only the cell under the pointer stays lit while the grid scrolls beneath it.
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(gridScrolled),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)

        canvas.addSubview(headerRow); canvas.addSubview(empty); canvas.addSubview(scroll)
        NSLayoutConstraint.activate([
            headerRow.leadingAnchor.constraint(equalTo: canvas.leadingAnchor, constant: 12),
            headerRow.trailingAnchor.constraint(equalTo: canvas.trailingAnchor, constant: -12),
            headerRow.topAnchor.constraint(equalTo: canvas.topAnchor, constant: 8),
            empty.leadingAnchor.constraint(equalTo: canvas.leadingAnchor, constant: 16),
            empty.trailingAnchor.constraint(equalTo: canvas.trailingAnchor, constant: -16),
            empty.topAnchor.constraint(equalTo: headerRow.bottomAnchor, constant: 16),
            scroll.leadingAnchor.constraint(equalTo: canvas.leadingAnchor, constant: 8),
            scroll.trailingAnchor.constraint(equalTo: canvas.trailingAnchor, constant: -8),
            scroll.topAnchor.constraint(equalTo: headerRow.bottomAnchor, constant: 4),
            scroll.bottomAnchor.constraint(equalTo: canvas.bottomAnchor, constant: -6),
        ])

        dock.wantsLayer = true; dock.translatesAutoresizingMaskIntoConstraints = false
        railTrack.wantsLayer = true; railTrack.layer?.cornerRadius = 11; railTrack.layer?.borderWidth = 1
        railTrack.translatesAutoresizingMaskIntoConstraints = false

        tabs.orientation = .horizontal; tabs.spacing = 2; tabs.alignment = .centerY
        tabs.translatesAutoresizingMaskIntoConstraints = false
        for item in NativeEmojiPickerCatalog.categories {
            let button = tab(id: item.0, name: item.1)
            if let icon = (NSImage(named: "caper-\(item.2)") ?? caperResourceBundle.image(forResource: "caper-\(item.2)"))?.copy() as? NSImage {
                icon.size = NSSize(width: 16, height: 16); icon.isTemplate = true
                button.image = icon
            }
            tabs.addArrangedSubview(button); categories.append((item.0, button))
        }
        railDivider.wantsLayer = true; railDivider.translatesAutoresizingMaskIntoConstraints = false
        railDivider.widthAnchor.constraint(equalToConstant: 1).isActive = true
        railDivider.heightAnchor.constraint(equalToConstant: 16).isActive = true
        railDivider.isHidden = true
        tabs.addArrangedSubview(railDivider)

        if custom {
            let addButton = AppKitKitButton("", kind: .plain) { [weak self] in self?.addEmoji() }
            addButton.imagePosition = .imageOnly; addButton.minimumHeight = 30
            addButton.setAccessibilityLabel("Add emoji"); addButton.toolTip = "Add emoji"
            addButton.setAccessibilityIdentifier("reaction-picker-add-emoji")
            if let plus = (NSImage(named: "caper-plus") ?? caperResourceBundle.image(forResource: "caper-plus"))?.copy() as? NSImage {
                plus.size = NSSize(width: 15, height: 15); plus.isTemplate = true
                addButton.image = plus
            }
            addButton.widthAnchor.constraint(equalToConstant: 30).isActive = true
            addButton.isHidden = true
            self.add = addButton
            tabs.addArrangedSubview(addButton)
        }

        let tabScroll = NSScrollView(); tabScroll.drawsBackground = false
        tabScroll.hasHorizontalScroller = false; tabScroll.hasVerticalScroller = false
        tabScroll.documentView = tabs
        tabScroll.translatesAutoresizingMaskIntoConstraints = false
        railTrack.addSubview(tabScroll)
        dock.addSubview(railTrack)
        NSLayoutConstraint.activate([
            tabScroll.leadingAnchor.constraint(equalTo: railTrack.leadingAnchor, constant: 3),
            tabScroll.trailingAnchor.constraint(equalTo: railTrack.trailingAnchor, constant: -3),
            tabScroll.topAnchor.constraint(equalTo: railTrack.topAnchor, constant: 3),
            tabScroll.bottomAnchor.constraint(equalTo: railTrack.bottomAnchor, constant: -3),
            tabScroll.heightAnchor.constraint(equalToConstant: 30),
            tabs.topAnchor.constraint(equalTo: tabScroll.contentView.topAnchor),
            tabs.leadingAnchor.constraint(equalTo: tabScroll.contentView.leadingAnchor),
            tabs.heightAnchor.constraint(equalToConstant: 30),
            railTrack.leadingAnchor.constraint(equalTo: dock.leadingAnchor, constant: 10),
            railTrack.trailingAnchor.constraint(equalTo: dock.trailingAnchor, constant: -10),
            railTrack.topAnchor.constraint(equalTo: dock.topAnchor, constant: 6),
            railTrack.bottomAnchor.constraint(equalTo: dock.bottomAnchor, constant: -8),
        ])

        view.addSubview(searchRow); view.addSubview(canvas); view.addSubview(dock)
        NSLayoutConstraint.activate([
            searchRow.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 10),
            searchRow.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -10),
            searchRow.topAnchor.constraint(equalTo: view.topAnchor, constant: 10),
            canvas.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: -1),
            canvas.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: 1),
            canvas.topAnchor.constraint(equalTo: searchRow.bottomAnchor, constant: 10),
            canvas.bottomAnchor.constraint(equalTo: dock.topAnchor),
            dock.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            dock.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            dock.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        applyTheme()
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyTheme() }
        }
        if custom {
            // Show the last list at once and refresh it each time a picker opens.
            let catalog = CustomEmojiCatalog.shared
            let here = self.spaceID
            catalog.refresh()
            observation.start(reading: { (catalog.withEmoji(in: here), catalog.canAdd(in: here)) }) { [weak self] spaces, canAdd in
                self?.showSpaces(spaces, canAdd: canAdd)
            }
        } else {
            reload()
        }
    }
    override func viewDidAppear() { super.viewDidAppear(); view.window?.makeFirstResponder(search) }
    override func viewWillDisappear() {
        super.viewWillDisappear()
        semanticTask?.cancel(); semanticTask = nil
        observation.stop()
    }
    func controlTextDidChange(_ notification: Notification) {
        scheduleSemanticSearch()
        reload()
    }
    private func scheduleSemanticSearch() {
        semanticTask?.cancel(); semanticTask = nil
        let term = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard custom, !spaces.isEmpty, term.count >= 2, let api = CustomEmojiCatalog.shared.api else {
            if !semanticIDs.isEmpty { semanticQuery = ""; semanticIDs = [] }
            return
        }
        let space = spaceID
        semanticTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(200))
            guard !Task.isCancelled else { return }
            let ids = (try? await api.searchCustomEmojis(query: term, spaceId: space)) ?? []
            guard let self, !Task.isCancelled else { return }
            let currentTerm = self.search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard currentTerm == term else { return }
            self.semanticQuery = term
            self.semanticIDs = ids
            self.reload()
        }
    }
    @objc private func gridScrolled() {
        for item in grid.visibleItems() { (item as? AppKitEmojiItem)?.syncHover() }
    }

    private func tab(id: String, name: String) -> AppKitKitButton {
        let button = AppKitKitButton("", kind: .plain) { [weak self] in
            self?.category = id; self?.search.stringValue = ""; self?.reload()
        }
        button.imagePosition = .imageOnly
        button.minimumHeight = 30; button.setAccessibilityLabel(name)
        button.setAccessibilityIdentifier("emoji-category-\(id)"); button.toolTip = name
        button.widthAnchor.constraint(equalToConstant: 32).isActive = true
        return button
    }

    /// One tab per space with emoji, drawn with its icon or initial.
    private func showSpaces(_ spaces: [EmojiSpace], canAdd: Bool) {
        self.canAdd = canAdd
        add?.isHidden = !canAdd
        railDivider.isHidden = spaces.isEmpty && !canAdd
        if spaces != self.spaces {
            self.spaces = spaces
            for entry in categories where entry.id.hasPrefix("space:") { entry.button.removeFromSuperview() }
            categories.removeAll { $0.id.hasPrefix("space:") }
            let insertBase = tabs.arrangedSubviews.firstIndex(of: railDivider).map { $0 + 1 } ?? tabs.arrangedSubviews.count
            for (offset, space) in spaces.enumerated() {
                let id = NativeEmojiPickerCatalog.spaceCategory(space)
                let button = tab(id: id, name: space.name)
                let icon = AppKitAvatar(corner: ProfilePicturePolicy.cornerRadius(side: 20))
                icon.update(name: space.name, avatarId: nil, picture: space.iconPicture)
                let holder = AppKitPickerPassthrough(); holder.translatesAutoresizingMaskIntoConstraints = false
                icon.translatesAutoresizingMaskIntoConstraints = false
                holder.addSubview(icon); button.addSubview(holder)
                NSLayoutConstraint.activate([
                    holder.centerXAnchor.constraint(equalTo: button.centerXAnchor), holder.centerYAnchor.constraint(equalTo: button.centerYAnchor),
                    holder.widthAnchor.constraint(equalToConstant: 20), holder.heightAnchor.constraint(equalToConstant: 20),
                    icon.leadingAnchor.constraint(equalTo: holder.leadingAnchor), icon.trailingAnchor.constraint(equalTo: holder.trailingAnchor),
                    icon.topAnchor.constraint(equalTo: holder.topAnchor), icon.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
                ])
                tabs.insertArrangedSubview(button, at: insertBase + offset)
                categories.append((id, button))
            }
        }
        reload()
    }

    private func reload() {
        let term = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let searching = !term.isEmpty
        // A space whose emoji were all removed falls back to the first category.
        if !categories.contains(where: { $0.id == category }) { category = "smileys_people" }
        choices = NativeEmojiPickerCatalog.choices(
            query: search.stringValue,
            category: category,
            spaces: spaces,
            semanticIDs: semanticQuery == term ? semanticIDs : []
        )
        for (id, button) in categories {
            let selected = !searching && category == id
            button.state = selected ? .on : .off; button.setAccessibilityValue(selected ? "Selected" : "Not selected")
            button.showsSelection = selected
        }
        heading.stringValue = NativeEmojiPickerCatalog.heading(searching: searching, category: category, spaces: spaces)
        inlineAdd.isHidden = !(custom && canAdd && !searching && category.hasPrefix("space:"))
        empty.isHidden = !choices.isEmpty
        grid.reloadData(); scroll.contentView.scroll(to: .zero); scroll.reflectScrolledClipView(scroll.contentView)
        DispatchQueue.main.async { [weak self] in self?.gridScrolled() }
    }

    /// Closes the picker and opens the form over the window, with the message's space chosen.
    private func addEmoji() {
        let window = view.window, spaceID = NativeEmojiPickerCatalog.addSpace(here: self.spaceID, category: category)
        close()
        DispatchQueue.main.async { AppKitAddEmoji.present(spaceID: spaceID, over: window) }
    }

    func collectionView(_ collectionView: NSCollectionView, numberOfItemsInSection section: Int) -> Int { choices.count }
    func collectionView(_ collectionView: NSCollectionView, itemForRepresentedObjectAt indexPath: IndexPath) -> NSCollectionViewItem {
        let item = collectionView.makeItem(withIdentifier: NSUserInterfaceItemIdentifier("emoji"), for: indexPath) as! AppKitEmojiItem
        item.configure(choices[indexPath.item], select: select)
        return item
    }
}

@MainActor private final class AppKitEmojiItem: NSCollectionViewItem {
    private var pick: (() -> Void)?
    private lazy var button = AppKitKitButton("", kind: .plain) { [weak self] in self?.pick?() }
    private lazy var picture: AppKitReactionEmoji = {
        let picture = AppKitReactionEmoji(side: 30, textSize: 8)
        let holder = AppKitPickerPassthrough(); holder.translatesAutoresizingMaskIntoConstraints = false
        picture.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(picture); button.addSubview(holder)
        NSLayoutConstraint.activate([
            holder.centerXAnchor.constraint(equalTo: button.centerXAnchor), holder.centerYAnchor.constraint(equalTo: button.centerYAnchor),
            holder.widthAnchor.constraint(equalToConstant: 40), holder.heightAnchor.constraint(equalToConstant: 30),
            picture.centerXAnchor.constraint(equalTo: holder.centerXAnchor), picture.centerYAnchor.constraint(equalTo: holder.centerYAnchor),
            picture.widthAnchor.constraint(lessThanOrEqualTo: holder.widthAnchor), picture.heightAnchor.constraint(equalToConstant: 30),
        ])
        return picture
    }()
    override func loadView() { view = button }
    func syncHover() { button.syncHover() }
    func configure(_ choice: NativeEmojiChoice, select: @escaping (String) -> Void) {
        _ = view
        // No title: AppKitKitButton redraws it over the emoji on hover, as on
        // the category tabs. The name stays the label and tooltip (web's title).
        button.imagePosition = .imageOnly
        button.setAccessibilityIdentifier(choice.identifier)
        switch choice {
        case .standard(let entry):
            button.image = EmojiArtwork.image(for: entry).map { NSImage(cgImage: $0, size: NSSize(width: 30, height: 30)) }
            if button.subviews.contains(where: { $0 is AppKitPickerPassthrough }) { picture.isHidden = true }
        case .custom(let custom):
            button.image = nil
            picture.isHidden = false
            picture.show(custom.key, custom: custom)
        }
        button.setAccessibilityLabel(choice.label); button.toolTip = choice.label
        let emoji = choice.emoji
        pick = { select(emoji) }
    }
}
#elseif os(iOS)
import UIKit

struct NativeReactionPickerBridge: UIViewControllerRepresentable {
    let title: String
    let embedded: Bool
    let close: () -> Void
    let select: (String) -> Void
    func makeUIViewController(context: Context) -> UIKitReactionPicker {
        UIKitReactionPicker(title: title, embedded: embedded, close: close, select: select)
    }
    func updateUIViewController(_ controller: UIKitReactionPicker, context: Context) {}
}

@MainActor final class UIKitReactionPicker: UIViewController, UICollectionViewDataSource, UITextFieldDelegate {
    private let select: (String) -> Void
    private let close: () -> Void
    private let embedded: Bool
    /// A reaction picker: also your spaces' custom emoji, and Add emoji.
    private let custom: Bool
    private let searchWell = UIView()
    private let search = UITextField()
    private let clearSearch = UIButton(type: .system)
    private var dismissButton: UIButton?
    private let canvas = UIView()
    private let canvasTopBorder = UIView()
    private let heading = UILabel()
    private lazy var inlineAdd = makeInlineAddButton()
    private let emptyBox = UIStackView()
    private let empty = UIKitMessageDialog.label("No emoji found. Try another search.")
    private lazy var emptyAdd = makeInlineAddButton()
    private let grid: UICollectionView
    private let gridLayout: UICollectionViewFlowLayout
    private let dock = UIView()
    private let dockTopBorder = UIView()
    private let railTrack = UIView()
    private let tabs = UIStackView()
    private let railDivider = UIView()
    private var add: UIButton?
    private var category = "smileys_people"
    private var choices: [NativeEmojiChoice] = []
    private var categories: [(id: String, button: UIButton, indicator: UIView)] = []
    private var spaces: [EmojiSpace] = []
    private var canAdd = false
    private var semanticQuery = ""
    private var semanticRequestedTerm = ""
    private var semanticIDs: [String] = []
    private var semanticTask: Task<Void, Never>?
    private var observing = false
    private var didAutoFocus = false
    private var lastGridWidth: CGFloat = 0

    /// The message's space, where Add emoji adds when you may.
    private let spaceID: String?

    init(title: String = "Add reaction", embedded: Bool = false, custom: Bool = false, spaceID: String? = nil,
         close: @escaping () -> Void, select: @escaping (String) -> Void) {
        self.select = select; self.close = close; self.embedded = embedded; self.custom = custom; self.spaceID = spaceID
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: 44, height: 44); layout.minimumInteritemSpacing = 2; layout.minimumLineSpacing = 2
        layout.sectionInset = UIEdgeInsets(top: 2, left: 10, bottom: 12, right: 10)
        gridLayout = layout
        grid = UICollectionView(frame: .zero, collectionViewLayout: layout)
        super.init(nibName: nil, bundle: nil); self.title = title
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private static let wellFill = CaperTheme.themed(0x090A0C, 0xE9EBF0)
    private static let activeTabFill = CaperTheme.themed(0x252832, 0xFFFFFF)
    private static let addFill = CaperTheme.themed(0x172314, 0xEAF1E5)
    private static let addBorder = CaperTheme.themed(0x3F612C, 0xA1BE8D)
    private static let addTint = CaperTheme.themed(0xB9D9A3, 0x264215)

    private func syncLayerColors() {
        searchWell.layer.borderColor = (search.isFirstResponder ? CaperTheme.UI.terracottaBright : CaperTheme.UI.borderSubtle).cgColor
        dismissButton?.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        railTrack.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        add?.layer.borderColor = Self.addBorder.cgColor
        inlineAdd.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        emptyAdd.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
    }

    private func makeInlineAddButton() -> UIButton {
        var config = UIButton.Configuration.plain()
        config.title = "Add emoji"
        config.image = UIKitVoiceControls.icon("plus", size: 13)
        config.imagePadding = 4
        config.contentInsets = NSDirectionalEdgeInsets(top: 4, leading: 10, bottom: 4, trailing: 10)
        config.baseForegroundColor = CaperTheme.UI.text
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var attributes = incoming
            attributes.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(for: UIFont(name: "Figtree-SemiBold", size: 12) ?? .systemFont(ofSize: 12, weight: .semibold))
            return attributes
        }
        let button = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in self?.addEmoji() })
        button.backgroundColor = CaperTheme.UI.raised
        button.layer.cornerRadius = 13
        button.layer.borderWidth = 1
        button.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        button.translatesAutoresizingMaskIntoConstraints = false
        return button
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = CaperTheme.UI.raised; overrideUserInterfaceStyle = CaperTheme.interfaceStyle
        view.accessibilityIdentifier = "reaction-picker"

        // Top recessed search well + compact circular close button.
        searchWell.backgroundColor = Self.wellFill
        searchWell.layer.cornerRadius = CaperTheme.Radius.control
        searchWell.layer.borderWidth = 1
        searchWell.translatesAutoresizingMaskIntoConstraints = false

        let searchIcon = UIImageView(image: UIKitVoiceControls.icon("search", size: 15))
        searchIcon.tintColor = CaperTheme.UI.muted
        searchIcon.contentMode = .scaleAspectFit
        searchIcon.translatesAutoresizingMaskIntoConstraints = false

        search.placeholder = "Search emoji"; search.accessibilityLabel = search.placeholder
        search.accessibilityIdentifier = "reaction-picker-search"; search.borderStyle = .none
        search.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 15) ?? .systemFont(ofSize: 15))
        search.textColor = CaperTheme.UI.text
        search.tintColor = CaperTheme.UI.terracottaBright
        search.attributedPlaceholder = NSAttributedString(string: "Search emoji", attributes: [.foregroundColor: CaperTheme.UI.muted])
        search.autocorrectionType = .no; search.autocapitalizationType = .none; search.returnKeyType = .search
        search.delegate = self
        search.addTarget(self, action: #selector(reload), for: .editingChanged)
        search.translatesAutoresizingMaskIntoConstraints = false

        clearSearch.setImage(UIKitVoiceControls.icon("x", size: 11), for: .normal)
        clearSearch.tintColor = CaperTheme.UI.text
        clearSearch.backgroundColor = CaperTheme.UI.borderSubtle
        clearSearch.layer.cornerRadius = 11
        clearSearch.accessibilityLabel = "Clear search"
        clearSearch.isHidden = true
        clearSearch.translatesAutoresizingMaskIntoConstraints = false
        clearSearch.addAction(UIAction { [weak self] _ in
            self?.search.text = ""; self?.reload()
        }, for: .touchUpInside)

        searchWell.addSubview(searchIcon); searchWell.addSubview(search); searchWell.addSubview(clearSearch)
        NSLayoutConstraint.activate([
            searchWell.heightAnchor.constraint(greaterThanOrEqualToConstant: 40),
            searchIcon.leadingAnchor.constraint(equalTo: searchWell.leadingAnchor, constant: 11),
            searchIcon.centerYAnchor.constraint(equalTo: searchWell.centerYAnchor),
            searchIcon.widthAnchor.constraint(equalToConstant: 16), searchIcon.heightAnchor.constraint(equalToConstant: 16),
            search.leadingAnchor.constraint(equalTo: searchIcon.trailingAnchor, constant: 8),
            search.trailingAnchor.constraint(equalTo: clearSearch.leadingAnchor, constant: -6),
            search.topAnchor.constraint(equalTo: searchWell.topAnchor, constant: 6),
            search.bottomAnchor.constraint(equalTo: searchWell.bottomAnchor, constant: -6),
            clearSearch.trailingAnchor.constraint(equalTo: searchWell.trailingAnchor, constant: -9),
            clearSearch.centerYAnchor.constraint(equalTo: searchWell.centerYAnchor),
            clearSearch.widthAnchor.constraint(equalToConstant: 22), clearSearch.heightAnchor.constraint(equalToConstant: 22),
        ])

        let searchRow = UIStackView(arrangedSubviews: [searchWell])
        searchRow.axis = .horizontal; searchRow.spacing = 8; searchRow.alignment = .center
        searchRow.translatesAutoresizingMaskIntoConstraints = false
        if !embedded {
            let dismissButton = UIButton(type: .system)
            dismissButton.setImage(UIKitVoiceControls.icon("x", size: 15), for: .normal)
            dismissButton.tintColor = CaperTheme.UI.muted
            dismissButton.backgroundColor = CaperTheme.hoverWash
            dismissButton.layer.cornerRadius = 18
            dismissButton.layer.borderWidth = 1
            dismissButton.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
            dismissButton.accessibilityLabel = "Cancel"
            dismissButton.accessibilityIdentifier = "reaction-picker-close"
            dismissButton.translatesAutoresizingMaskIntoConstraints = false
            dismissButton.addAction(UIAction { [weak self] _ in self?.close() }, for: .touchUpInside)
            NSLayoutConstraint.activate([
                dismissButton.widthAnchor.constraint(equalToConstant: 36),
                dismissButton.heightAnchor.constraint(equalToConstant: 36),
            ])
            self.dismissButton = dismissButton
            searchRow.addArrangedSubview(dismissButton)
        }

        // Middle recessed grid canvas.
        canvas.backgroundColor = CaperTheme.UI.conversation
        canvas.translatesAutoresizingMaskIntoConstraints = false
        canvasTopBorder.backgroundColor = CaperTheme.UI.borderSubtle
        canvasTopBorder.translatesAutoresizingMaskIntoConstraints = false

        heading.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(for: UIFont(name: "Figtree-SemiBold", size: 12) ?? .systemFont(ofSize: 12, weight: .semibold))
        heading.adjustsFontForContentSizeCategory = true
        heading.textColor = CaperTheme.UI.muted
        heading.translatesAutoresizingMaskIntoConstraints = false

        inlineAdd.isHidden = true
        emptyAdd.isHidden = true
        let headerRow = UIStackView(arrangedSubviews: [heading, UIView(), inlineAdd])
        headerRow.axis = .horizontal; headerRow.spacing = 8; headerRow.alignment = .center
        headerRow.translatesAutoresizingMaskIntoConstraints = false

        empty.accessibilityIdentifier = "reaction-picker-empty"
        empty.textColor = CaperTheme.UI.muted; empty.textAlignment = .center
        emptyBox.axis = .vertical; emptyBox.spacing = 10; emptyBox.alignment = .center
        emptyBox.addArrangedSubview(empty); emptyBox.addArrangedSubview(emptyAdd)
        emptyBox.isHidden = true; emptyBox.translatesAutoresizingMaskIntoConstraints = false

        grid.backgroundColor = .clear; grid.dataSource = self; grid.keyboardDismissMode = .interactive
        grid.accessibilityIdentifier = "reaction-picker-grid"
        grid.register(UIKitEmojiCell.self, forCellWithReuseIdentifier: "emoji")
        grid.translatesAutoresizingMaskIntoConstraints = false

        canvas.addSubview(canvasTopBorder); canvas.addSubview(headerRow); canvas.addSubview(emptyBox); canvas.addSubview(grid)
        NSLayoutConstraint.activate([
            canvasTopBorder.leadingAnchor.constraint(equalTo: canvas.leadingAnchor),
            canvasTopBorder.trailingAnchor.constraint(equalTo: canvas.trailingAnchor),
            canvasTopBorder.topAnchor.constraint(equalTo: canvas.topAnchor),
            canvasTopBorder.heightAnchor.constraint(equalToConstant: 1.0 / UIScreen.main.scale),
            headerRow.leadingAnchor.constraint(equalTo: canvas.leadingAnchor, constant: 14),
            headerRow.trailingAnchor.constraint(equalTo: canvas.trailingAnchor, constant: -14),
            headerRow.topAnchor.constraint(equalTo: canvasTopBorder.bottomAnchor, constant: 8),
            emptyBox.leadingAnchor.constraint(equalTo: canvas.leadingAnchor, constant: 16),
            emptyBox.trailingAnchor.constraint(equalTo: canvas.trailingAnchor, constant: -16),
            emptyBox.topAnchor.constraint(equalTo: headerRow.bottomAnchor, constant: 24),
            grid.leadingAnchor.constraint(equalTo: canvas.leadingAnchor),
            grid.trailingAnchor.constraint(equalTo: canvas.trailingAnchor),
            grid.topAnchor.constraint(equalTo: headerRow.bottomAnchor, constant: 4),
            grid.bottomAnchor.constraint(equalTo: canvas.bottomAnchor),
        ])

        // Bottom compact monochrome Lucide category dock riding directly above the keyboard.
        dock.backgroundColor = CaperTheme.UI.raised
        dock.translatesAutoresizingMaskIntoConstraints = false
        dockTopBorder.backgroundColor = CaperTheme.UI.borderSubtle
        dockTopBorder.translatesAutoresizingMaskIntoConstraints = false

        railTrack.backgroundColor = Self.wellFill
        railTrack.layer.cornerRadius = 11
        railTrack.layer.borderWidth = 1
        railTrack.translatesAutoresizingMaskIntoConstraints = false

        for item in NativeEmojiPickerCatalog.categories {
            let (button, indicator) = tab(id: item.0, name: item.1)
            button.setImage(UIKitVoiceControls.icon(item.2, size: 16), for: .normal)
            tabs.addArrangedSubview(button); categories.append((item.0, button, indicator))
        }
        railDivider.backgroundColor = CaperTheme.UI.borderSubtle
        railDivider.translatesAutoresizingMaskIntoConstraints = false
        railDivider.widthAnchor.constraint(equalToConstant: 1).isActive = true
        railDivider.heightAnchor.constraint(equalToConstant: 16).isActive = true
        railDivider.isHidden = true
        tabs.addArrangedSubview(railDivider)

        if custom {
            let addButton = UIButton(type: .system)
            addButton.setImage(UIKitVoiceControls.icon("plus", size: 15), for: .normal)
            addButton.tintColor = Self.addTint
            addButton.backgroundColor = Self.addFill
            addButton.layer.cornerRadius = CaperTheme.Radius.item
            addButton.layer.borderWidth = 1
            addButton.layer.borderColor = Self.addBorder.cgColor
            addButton.accessibilityLabel = "Add emoji"
            addButton.accessibilityIdentifier = "reaction-picker-add-emoji"
            addButton.translatesAutoresizingMaskIntoConstraints = false
            addButton.widthAnchor.constraint(equalToConstant: 32).isActive = true
            addButton.heightAnchor.constraint(equalToConstant: 32).isActive = true
            addButton.addAction(UIAction { [weak self] _ in self?.addEmoji() }, for: .touchUpInside)
            addButton.isHidden = true
            self.add = addButton
            tabs.addArrangedSubview(addButton)
        }

        tabs.spacing = 2; tabs.alignment = .center; tabs.translatesAutoresizingMaskIntoConstraints = false
        let tabScroll = UIScrollView(); tabScroll.showsHorizontalScrollIndicator = false
        tabScroll.translatesAutoresizingMaskIntoConstraints = false
        tabScroll.addSubview(tabs)
        railTrack.addSubview(tabScroll)
        dock.addSubview(dockTopBorder); dock.addSubview(railTrack)
        NSLayoutConstraint.activate([
            dockTopBorder.leadingAnchor.constraint(equalTo: dock.leadingAnchor),
            dockTopBorder.trailingAnchor.constraint(equalTo: dock.trailingAnchor),
            dockTopBorder.topAnchor.constraint(equalTo: dock.topAnchor),
            dockTopBorder.heightAnchor.constraint(equalToConstant: 1.0 / UIScreen.main.scale),
            railTrack.leadingAnchor.constraint(equalTo: dock.leadingAnchor, constant: 10),
            railTrack.trailingAnchor.constraint(equalTo: dock.trailingAnchor, constant: -10),
            railTrack.topAnchor.constraint(equalTo: dockTopBorder.bottomAnchor, constant: 6),
            railTrack.bottomAnchor.constraint(equalTo: dock.bottomAnchor, constant: -8),
            railTrack.heightAnchor.constraint(equalToConstant: 38),
            tabScroll.leadingAnchor.constraint(equalTo: railTrack.leadingAnchor, constant: 3),
            tabScroll.trailingAnchor.constraint(equalTo: railTrack.trailingAnchor, constant: -3),
            tabScroll.topAnchor.constraint(equalTo: railTrack.topAnchor, constant: 3),
            tabScroll.bottomAnchor.constraint(equalTo: railTrack.bottomAnchor, constant: -3),
            tabs.leadingAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.leadingAnchor),
            tabs.trailingAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.trailingAnchor),
            tabs.topAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.topAnchor),
            tabs.bottomAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.bottomAnchor),
            tabs.heightAnchor.constraint(equalTo: tabScroll.frameLayoutGuide.heightAnchor),
        ])

        view.addSubview(searchRow); view.addSubview(canvas); view.addSubview(dock)
        let topPadding: CGFloat = embedded ? 6 : 14
        NSLayoutConstraint.activate([
            searchRow.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 12),
            searchRow.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -12),
            searchRow.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: topPadding),
            canvas.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            canvas.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            canvas.topAnchor.constraint(equalTo: searchRow.bottomAnchor, constant: 10),
            canvas.bottomAnchor.constraint(equalTo: dock.topAnchor),
            dock.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            dock.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            dock.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        syncLayerColors()
        if custom {
            // Show the last list at once and refresh it each time a picker opens.
            CustomEmojiCatalog.shared.refresh()
            observing = true; observe()
        } else {
            reload()
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !embedded && !didAutoFocus {
            didAutoFocus = true
            search.becomeFirstResponder()
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        syncLayerColors()
        let available = grid.bounds.width - gridLayout.sectionInset.left - gridLayout.sectionInset.right
        guard available > 0, abs(available - lastGridWidth) > 0.5 else { return }
        lastGridWidth = available
        let columns: CGFloat = available >= 310 ? 7 : 6
        let cell = floor((available - (columns - 1) * gridLayout.minimumInteritemSpacing) / columns)
        if cell >= 36 {
            gridLayout.itemSize = CGSize(width: cell, height: cell)
        }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed || presentingViewController == nil {
            semanticTask?.cancel(); semanticTask = nil
            observing = false
        }
    }

    func textFieldDidBeginEditing(_ textField: UITextField) { syncLayerColors() }
    func textFieldDidEndEditing(_ textField: UITextField) { syncLayerColors() }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        textField.resignFirstResponder()
        return true
    }

    private func observe() {
        guard observing else { return }
        let catalog = CustomEmojiCatalog.shared
        let here = self.spaceID
        withObservationTracking { showSpaces(catalog.withEmoji(in: here), canAdd: catalog.canAdd(in: here)) } onChange: { [weak self] in
            Task { @MainActor in self?.observe() }
        }
    }
    override var keyCommands: [UIKeyCommand]? { [UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancel))] }
    @objc private func cancel() { close() }

    private func tab(id: String, name: String) -> (UIButton, UIView) {
        let button = UIButton(type: .system)
        button.accessibilityLabel = name; button.accessibilityIdentifier = "emoji-category-\(id)"
        button.layer.cornerRadius = CaperTheme.Radius.item
        button.addAction(UIAction { [weak self] _ in
            self?.category = id; self?.search.text = ""; self?.reload()
        }, for: .touchUpInside)
        button.translatesAutoresizingMaskIntoConstraints = false
        button.widthAnchor.constraint(equalToConstant: 34).isActive = true
        button.heightAnchor.constraint(equalToConstant: 32).isActive = true
        let indicator = UIView()
        indicator.backgroundColor = CaperTheme.UI.terracottaBright
        indicator.layer.cornerRadius = 1
        indicator.isUserInteractionEnabled = false
        indicator.isHidden = true
        indicator.translatesAutoresizingMaskIntoConstraints = false
        button.addSubview(indicator)
        NSLayoutConstraint.activate([
            indicator.centerXAnchor.constraint(equalTo: button.centerXAnchor),
            indicator.bottomAnchor.constraint(equalTo: button.bottomAnchor, constant: -2),
            indicator.widthAnchor.constraint(equalToConstant: 12),
            indicator.heightAnchor.constraint(equalToConstant: 2),
        ])
        return (button, indicator)
    }

    /// One tab per space with emoji, drawn with its icon or initial.
    private func showSpaces(_ spaces: [EmojiSpace], canAdd: Bool) {
        self.canAdd = canAdd
        add?.isHidden = !canAdd
        railDivider.isHidden = spaces.isEmpty && !canAdd
        if spaces != self.spaces {
            self.spaces = spaces
            for entry in categories where entry.id.hasPrefix("space:") { entry.button.removeFromSuperview() }
            categories.removeAll { $0.id.hasPrefix("space:") }
            let insertBase = tabs.arrangedSubviews.firstIndex(of: railDivider).map { $0 + 1 } ?? tabs.arrangedSubviews.count
            for (offset, space) in spaces.enumerated() {
                let id = NativeEmojiPickerCatalog.spaceCategory(space)
                let (button, indicator) = tab(id: id, name: space.name)
                let icon = UIKitAvatar(side: 20, corner: ProfilePicturePolicy.cornerRadius(side: 20))
                icon.show(name: space.name, avatarID: nil, picture: space.iconPicture)
                icon.isUserInteractionEnabled = false
                button.addSubview(icon)
                NSLayoutConstraint.activate([icon.centerXAnchor.constraint(equalTo: button.centerXAnchor),
                                             icon.centerYAnchor.constraint(equalTo: button.centerYAnchor)])
                tabs.insertArrangedSubview(button, at: insertBase + offset)
                categories.append((id, button, indicator))
            }
        }
        reload()
    }

    private func scheduleSemanticSearch(for term: String) {
        guard custom, !spaces.isEmpty, term.count >= 2, let api = CustomEmojiCatalog.shared.api else {
            semanticTask?.cancel(); semanticTask = nil
            semanticRequestedTerm = ""
            if !semanticIDs.isEmpty { semanticQuery = ""; semanticIDs = [] }
            return
        }
        if semanticRequestedTerm == term { return }
        semanticRequestedTerm = term
        semanticTask?.cancel()
        let space = spaceID
        semanticTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(200))
            guard !Task.isCancelled else { return }
            let ids = (try? await api.searchCustomEmojis(query: term, spaceId: space)) ?? []
            guard let self, !Task.isCancelled else { return }
            self.semanticTask = nil
            let currentTerm = (self.search.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard currentTerm == term else { return }
            self.semanticQuery = term
            self.semanticIDs = ids
            self.reload()
        }
    }

    @objc private func reload() {
        let query = search.text ?? ""
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let searching = !term.isEmpty
        if semanticQuery != term {
            scheduleSemanticSearch(for: term)
        }
        clearSearch.isHidden = query.isEmpty
        // A space whose emoji were all removed falls back to the first category.
        if !categories.contains(where: { $0.id == category }) { category = "smileys_people" }
        choices = NativeEmojiPickerCatalog.choices(
            query: query,
            category: category,
            spaces: spaces,
            semanticIDs: semanticQuery == term ? semanticIDs : []
        )
        for (id, button, indicator) in categories {
            let selected = !searching && category == id
            button.backgroundColor = selected ? Self.activeTabFill : .clear
            button.tintColor = selected ? CaperTheme.UI.text : CaperTheme.UI.muted
            indicator.isHidden = !selected
            button.accessibilityTraits = selected ? [.button, .selected] : .button
        }
        heading.text = NativeEmojiPickerCatalog.heading(searching: searching, category: category, spaces: spaces)
        inlineAdd.isHidden = !(custom && canAdd && !searching && category.hasPrefix("space:"))
        emptyAdd.isHidden = !(custom && canAdd)
        emptyBox.isHidden = !choices.isEmpty; grid.reloadData(); grid.setContentOffset(.zero, animated: false)
    }

    /// Closes the picker and opens the form, with the message's space chosen.
    private func addEmoji() {
        let spaceID = NativeEmojiPickerCatalog.addSpace(here: self.spaceID, category: category)
        guard let presenter = presentingViewController else { return }
        dismiss(animated: false) {
            presenter.present(UIKitHosting.addEmoji(spaceID: spaceID), animated: !CaperAccessibility.reduceMotion)
        }
    }

    func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int { choices.count }
    func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
        let cell = collectionView.dequeueReusableCell(withReuseIdentifier: "emoji", for: indexPath) as! UIKitEmojiCell
        cell.configure(choices[indexPath.item], select: select); return cell
    }
}

@MainActor private final class UIKitEmojiCell: UICollectionViewCell {
    private let button = UIButton(type: .system)
    private let picture = UIKitReactionEmoji(side: 30, textSize: 8)
    private var pick: (() -> Void)?
    override init(frame: CGRect) {
        super.init(frame: frame)
        button.translatesAutoresizingMaskIntoConstraints = false; contentView.addSubview(button)
        picture.translatesAutoresizingMaskIntoConstraints = false; contentView.addSubview(picture)
        NSLayoutConstraint.activate([
            button.leadingAnchor.constraint(equalTo: contentView.leadingAnchor), button.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            button.topAnchor.constraint(equalTo: contentView.topAnchor), button.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            picture.centerXAnchor.constraint(equalTo: contentView.centerXAnchor), picture.centerYAnchor.constraint(equalTo: contentView.centerYAnchor),
            picture.widthAnchor.constraint(equalTo: contentView.widthAnchor), picture.heightAnchor.constraint(equalToConstant: 30),
        ])
        button.addAction(UIAction { [weak self] _ in self?.pick?() }, for: .touchUpInside)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func configure(_ choice: NativeEmojiChoice, select: @escaping (String) -> Void) {
        switch choice {
        case .standard(let entry):
            button.setImage(EmojiArtwork.image(for: entry).map {
                UIImage(cgImage: $0, scale: CGFloat($0.width) / 30, orientation: .up).withRenderingMode(.alwaysOriginal)
            }, for: .normal)
            picture.isHidden = true
        case .custom(let custom):
            button.setImage(nil, for: .normal)
            picture.isHidden = false
            picture.show(custom.key, custom: custom)
        }
        button.accessibilityIdentifier = choice.identifier
        button.accessibilityLabel = choice.label
        let emoji = choice.emoji
        pick = { select(emoji) }
    }
}
#endif
