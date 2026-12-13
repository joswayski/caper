import Observation
import SwiftUI

/// Both native pickers use the same catalog and search order as autocomplete.
enum NativeEmojiPickerCatalog {
    static let categories = [
        ("smileys_people", "Smileys & people", "😀"), ("animals_nature", "Animals & nature", "🐱"),
        ("food_drink", "Food & drink", "🍔"), ("travel_places", "Travel & places", "🚌"),
        ("activities", "Activities", "⚽"), ("objects", "Objects", "👕"),
        ("symbols", "Symbols", "🎵"), ("flags", "Flags", "🏁"),
    ]
    static func choices(query: String, category: String) -> [EmojiCatalogEntry] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return EmojiArtwork.pickerChoices.filter {
            term.isEmpty ? $0.category == category
                : $0.name.lowercased().contains(term) || $0.keywords.lowercased().contains(term)
                    || $0.category.replacingOccurrences(of: "_", with: " ").contains(term)
        }
    }

    /// A space's category after the standard ones (reaction pickers only).
    static func spaceCategory(_ space: EmojiSpace) -> String { "space:\(space.id)" }

    /// The grid for `category`, or search results: matching custom emoji
    /// from `spaces` first, then standard emoji, as on web.
    static func choices(query: String, category: String, spaces: [EmojiSpace]) -> [NativeEmojiChoice] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if term.isEmpty, let space = spaces.first(where: { spaceCategory($0) == category }) {
            return space.emojis.map { .custom($0) }
        }
        let custom = term.isEmpty ? [] : spaces.flatMap(\.emojis).filter { CustomEmojiRules.matches($0, term: term) }
        return custom.map { .custom($0) } + choices(query: query, category: category).map { .standard($0) }
    }

    /// Where a reaction picker's Add emoji adds: the message's space
    /// (`here`), else the space whose `category` shows, whichever you may
    /// add to first.
    @MainActor static func addSpace(here: String?, category: String) -> String? {
        let shown = category.hasPrefix("space:") ? String(category.dropFirst("space:".count)) : nil
        let creatable = CustomEmojiCatalog.shared.creatable
        return [here, shown].compactMap { $0 }.first { id in creatable.contains { $0.id == id } }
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
    private let heading = AppKitKit.label("", size: 12)
    private let empty = AppKitKit.label("No emoji found. Try another search.")
    private let grid = NSCollectionView()
    private let scroll = NSScrollView()
    private let tabs = NSStackView()
    private var category = "smileys_people"
    private var choices: [NativeEmojiChoice] = []
    private var categories: [(id: String, button: AppKitKitButton)] = []
    private var spaces: [EmojiSpace] = []
    private var add: AppKitKitButton?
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
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
    }
    override func loadView() {
        view = NSView(); view.wantsLayer = true; view.layer?.backgroundColor = AppKitKit.surface.cgColor
        view.setAccessibilityIdentifier("reaction-picker"); view.setAccessibilityLabel(pickerTitle)
        let title = AppKitKit.label(pickerTitle, size: 14, weight: .bold)
        let cancel = AppKitKitButton("Cancel", action: close); cancel.keyEquivalent = "\u{1b}"
        let header = NSStackView(views: [title, NSView(), cancel]); header.spacing = 8
        tabs.orientation = .horizontal; tabs.spacing = 4; tabs.translatesAutoresizingMaskIntoConstraints = false
        for item in NativeEmojiPickerCatalog.categories {
            // The category name is the accessibility label and tooltip; as a
            // title AppKitKitButton would draw it over the emoji.
            let button = tab(id: item.0, name: item.1)
            if let entry = EmojiArtwork.entry(for: item.2), let image = EmojiArtwork.image(for: entry) {
                button.image = NSImage(cgImage: image, size: NSSize(width: 22, height: 22))
            }
            tabs.addArrangedSubview(button); categories.append((item.0, button))
        }
        // Space categories can outgrow the width; the row scrolls sideways.
        let tabScroll = NSScrollView(); tabScroll.drawsBackground = false
        tabScroll.hasHorizontalScroller = false; tabScroll.hasVerticalScroller = false
        tabScroll.documentView = tabs
        tabScroll.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            tabScroll.heightAnchor.constraint(equalToConstant: 40),
            tabs.topAnchor.constraint(equalTo: tabScroll.contentView.topAnchor),
            tabs.leadingAnchor.constraint(equalTo: tabScroll.contentView.leadingAnchor),
            tabs.heightAnchor.constraint(equalToConstant: 40),
        ])
        search.placeholderString = "Search emoji"; search.setAccessibilityLabel("Search emoji")
        search.setAccessibilityIdentifier("reaction-picker-search"); search.delegate = self
        empty.setAccessibilityIdentifier("reaction-picker-empty")
        let layout = NSCollectionViewFlowLayout()
        layout.itemSize = NSSize(width: 44, height: 44); layout.minimumInteritemSpacing = 8; layout.minimumLineSpacing = 8
        grid.collectionViewLayout = layout; grid.dataSource = self; grid.backgroundColors = [.clear]
        grid.register(AppKitEmojiItem.self, forItemWithIdentifier: NSUserInterfaceItemIdentifier("emoji"))
        scroll.setAccessibilityIdentifier("reaction-picker-grid")
        scroll.documentView = grid; scroll.hasVerticalScroller = true; scroll.drawsBackground = false
        // Only the cell under the pointer stays lit while the grid scrolls beneath it.
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(gridScrolled),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        var rows: [NSView] = [header, tabScroll, search, heading, empty, scroll]
        if custom {
            let add = AppKitKitButton("Add emoji", kind: .plain, icon: "plus") { [weak self] in self?.addEmoji() }
            add.setAccessibilityIdentifier("reaction-picker-add-emoji"); add.isHidden = true
            self.add = add; rows.append(add)
        }
        let stack = AppKitKit.stack(rows, spacing: 10)
        view.addSubview(stack)
        for child in rows { AppKitKit.fillWidth(child, of: stack) }
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -12),
            stack.topAnchor.constraint(equalTo: view.topAnchor, constant: 12),
            stack.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -12),
        ])
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.view.layer?.backgroundColor = AppKitKit.surface.cgColor }
        }
        if custom {
            // Show the last list at once and refresh it each time a picker opens.
            let catalog = CustomEmojiCatalog.shared
            catalog.refresh()
            observation.start(reading: { (catalog.withEmoji, catalog.canAdd) }) { [weak self] spaces, canAdd in
                self?.showSpaces(spaces, canAdd: canAdd)
            }
        } else {
            reload()
        }
    }
    override func viewDidAppear() { super.viewDidAppear(); view.window?.makeFirstResponder(search) }
    override func viewWillDisappear() { super.viewWillDisappear(); observation.stop() }
    func controlTextDidChange(_ notification: Notification) { reload() }
    @objc private func gridScrolled() {
        for item in grid.visibleItems() { (item as? AppKitEmojiItem)?.syncHover() }
    }

    private func tab(id: String, name: String) -> AppKitKitButton {
        let button = AppKitKitButton("", kind: .plain) { [weak self] in
            self?.category = id; self?.search.stringValue = ""; self?.reload()
        }
        button.imagePosition = .imageOnly
        button.minimumHeight = 40; button.setAccessibilityLabel(name)
        button.setAccessibilityIdentifier("emoji-category-\(id)"); button.toolTip = name
        button.widthAnchor.constraint(equalToConstant: 37).isActive = true
        return button
    }

    /// One tab per space with emoji, drawn with its icon or initial.
    private func showSpaces(_ spaces: [EmojiSpace], canAdd: Bool) {
        add?.isHidden = !canAdd
        if spaces != self.spaces {
            self.spaces = spaces
            for entry in categories where entry.id.hasPrefix("space:") { entry.button.removeFromSuperview() }
            categories.removeAll { $0.id.hasPrefix("space:") }
            for space in spaces {
                let id = NativeEmojiPickerCatalog.spaceCategory(space)
                let button = tab(id: id, name: space.name)
                let icon = AppKitAvatar(corner: ProfilePicturePolicy.cornerRadius(side: 22))
                icon.update(name: space.name, avatarId: nil, picture: space.iconPicture)
                let holder = AppKitPickerPassthrough(); holder.translatesAutoresizingMaskIntoConstraints = false
                icon.translatesAutoresizingMaskIntoConstraints = false
                holder.addSubview(icon); button.addSubview(holder)
                NSLayoutConstraint.activate([
                    holder.centerXAnchor.constraint(equalTo: button.centerXAnchor), holder.centerYAnchor.constraint(equalTo: button.centerYAnchor),
                    holder.widthAnchor.constraint(equalToConstant: 22), holder.heightAnchor.constraint(equalToConstant: 22),
                    icon.leadingAnchor.constraint(equalTo: holder.leadingAnchor), icon.trailingAnchor.constraint(equalTo: holder.trailingAnchor),
                    icon.topAnchor.constraint(equalTo: holder.topAnchor), icon.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
                ])
                tabs.addArrangedSubview(button); categories.append((id, button))
            }
        }
        reload()
    }

    private func reload() {
        let searching = !search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        // A space whose emoji were all removed falls back to the first category.
        if !categories.contains(where: { $0.id == category }) { category = "smileys_people" }
        choices = NativeEmojiPickerCatalog.choices(query: search.stringValue, category: category, spaces: spaces)
        for (id, button) in categories {
            let selected = !searching && category == id
            button.state = selected ? .on : .off; button.setAccessibilityValue(selected ? "Selected" : "Not selected")
            button.showsSelection = selected
        }
        heading.stringValue = NativeEmojiPickerCatalog.heading(searching: searching, category: category, spaces: spaces)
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

@MainActor final class UIKitReactionPicker: UIViewController, UICollectionViewDataSource {
    private let select: (String) -> Void
    private let close: () -> Void
    private let embedded: Bool
    /// A reaction picker: also your spaces' custom emoji, and Add emoji.
    private let custom: Bool
    private let search = UITextField()
    private let heading = UIKitMessageDialog.label("", bold: true)
    private let empty = UIKitMessageDialog.label("No emoji found. Try another search.")
    private let grid: UICollectionView
    private let tabs = UIStackView()
    private var add: UIButton?
    private var category = "smileys_people"
    private var choices: [NativeEmojiChoice] = []
    private var categories: [(id: String, button: UIButton)] = []
    private var spaces: [EmojiSpace] = []
    private var observing = false

    /// The message's space, where Add emoji adds when you may.
    private let spaceID: String?

    init(title: String = "Add reaction", embedded: Bool = false, custom: Bool = false, spaceID: String? = nil,
         close: @escaping () -> Void, select: @escaping (String) -> Void) {
        self.select = select; self.close = close; self.embedded = embedded; self.custom = custom; self.spaceID = spaceID
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: 44, height: 44); layout.minimumInteritemSpacing = 8; layout.minimumLineSpacing = 8
        grid = UICollectionView(frame: .zero, collectionViewLayout: layout)
        super.init(nibName: nil, bundle: nil); self.title = title
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(CaperTheme.surface); overrideUserInterfaceStyle = CaperTheme.interfaceStyle
        view.accessibilityIdentifier = "reaction-picker"
        let cancel = UIKitMessageDialog.button("Cancel", action: close)
        let header = UIKitMessageDialog.header(UIKitMessageDialog.label(title ?? "", size: 20, bold: true), cancel, spacing: 8)
        header.isHidden = embedded
        for item in NativeEmojiPickerCatalog.categories {
            let button = tab(id: item.0, name: item.1)
            if let entry = EmojiArtwork.entry(for: item.2), let image = EmojiArtwork.image(for: entry) {
                button.setImage(UIImage(cgImage: image, scale: CGFloat(image.width) / 22, orientation: .up).withRenderingMode(.alwaysOriginal), for: .normal)
            }
            tabs.addArrangedSubview(button); categories.append((item.0, button))
        }
        // Space categories can outgrow the width; the row scrolls sideways.
        tabs.spacing = 4; tabs.translatesAutoresizingMaskIntoConstraints = false
        let tabScroll = UIScrollView(); tabScroll.showsHorizontalScrollIndicator = false; tabScroll.addSubview(tabs)
        NSLayoutConstraint.activate([
            tabs.leadingAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.leadingAnchor),
            tabs.trailingAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.trailingAnchor),
            tabs.topAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.topAnchor),
            tabs.bottomAnchor.constraint(equalTo: tabScroll.contentLayoutGuide.bottomAnchor),
            tabs.heightAnchor.constraint(equalTo: tabScroll.frameLayoutGuide.heightAnchor),
            tabScroll.heightAnchor.constraint(equalToConstant: 44),
        ])
        search.placeholder = "Search emoji"; search.accessibilityLabel = search.placeholder
        search.accessibilityIdentifier = "reaction-picker-search"; search.borderStyle = .roundedRect
        search.autocorrectionType = .no; search.autocapitalizationType = .none
        search.addTarget(self, action: #selector(reload), for: .editingChanged)
        search.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        empty.accessibilityIdentifier = "reaction-picker-empty"
        grid.backgroundColor = .clear; grid.dataSource = self; grid.keyboardDismissMode = .interactive
        grid.accessibilityIdentifier = "reaction-picker-grid"
        grid.register(UIKitEmojiCell.self, forCellWithReuseIdentifier: "emoji")
        var rows: [UIView] = [header, tabScroll, search, heading, empty, grid]
        if custom {
            let add = UIKitMessageDialog.button("Add emoji", icon: "plus") { [weak self] in self?.addEmoji() }
            add.accessibilityIdentifier = "reaction-picker-add-emoji"; add.isHidden = true
            self.add = add; rows.append(add)
        }
        let stack = UIStackView(arrangedSubviews: rows)
        stack.axis = .vertical; stack.spacing = 10; stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -12),
            stack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            stack.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -12),
        ])
        if custom {
            // Show the last list at once and refresh it each time a picker opens.
            CustomEmojiCatalog.shared.refresh()
            observing = true; observe()
        } else {
            reload()
        }
    }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed || presentingViewController == nil { observing = false }
    }
    private func observe() {
        guard observing else { return }
        let catalog = CustomEmojiCatalog.shared
        withObservationTracking { showSpaces(catalog.withEmoji, canAdd: catalog.canAdd) } onChange: { [weak self] in
            Task { @MainActor in self?.observe() }
        }
    }
    override var keyCommands: [UIKeyCommand]? { [UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancel))] }
    @objc private func cancel() { close() }

    private func tab(id: String, name: String) -> UIButton {
        let button = UIButton(type: .system)
        button.accessibilityLabel = name; button.accessibilityIdentifier = "emoji-category-\(id)"
        button.addAction(UIAction { [weak self] _ in
            self?.category = id; self?.search.text = ""; self?.reload()
        }, for: .touchUpInside)
        button.widthAnchor.constraint(equalToConstant: 40).isActive = true
        return button
    }

    /// One tab per space with emoji, drawn with its icon or initial.
    private func showSpaces(_ spaces: [EmojiSpace], canAdd: Bool) {
        add?.isHidden = !canAdd
        if spaces != self.spaces {
            self.spaces = spaces
            for entry in categories where entry.id.hasPrefix("space:") { entry.button.removeFromSuperview() }
            categories.removeAll { $0.id.hasPrefix("space:") }
            for space in spaces {
                let id = NativeEmojiPickerCatalog.spaceCategory(space)
                let button = tab(id: id, name: space.name)
                let icon = UIKitAvatar(side: 24, corner: ProfilePicturePolicy.cornerRadius(side: 24))
                icon.show(name: space.name, avatarID: nil, picture: space.iconPicture)
                icon.isUserInteractionEnabled = false
                button.addSubview(icon)
                NSLayoutConstraint.activate([icon.centerXAnchor.constraint(equalTo: button.centerXAnchor),
                                             icon.centerYAnchor.constraint(equalTo: button.centerYAnchor)])
                tabs.addArrangedSubview(button); categories.append((id, button))
            }
        }
        reload()
    }

    @objc private func reload() {
        let query = search.text ?? "", searching = !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        // A space whose emoji were all removed falls back to the first category.
        if !categories.contains(where: { $0.id == category }) { category = "smileys_people" }
        choices = NativeEmojiPickerCatalog.choices(query: query, category: category, spaces: spaces)
        for (id, button) in categories {
            let selected = !searching && category == id
            button.backgroundColor = selected ? UIColor(CaperTheme.border) : .clear
            button.layer.cornerRadius = 8
            button.accessibilityTraits = selected ? [.button, .selected] : .button
        }
        heading.text = NativeEmojiPickerCatalog.heading(searching: searching, category: category, spaces: spaces)
        empty.isHidden = !choices.isEmpty; grid.reloadData(); grid.setContentOffset(.zero, animated: false)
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
