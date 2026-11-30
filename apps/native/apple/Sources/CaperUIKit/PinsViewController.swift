import CaperCore
import SwiftUI
import UIKit

/// The channel's pinned messages (SwiftUI's PinnedMessagesView): cards with
/// the message and Go to message, newest pin first. Your pins are terracotta,
/// other people's faded gold.
final class PinsViewController: UIViewController, UICollectionViewDelegate {
    private let model: AppModel
    private var collection: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, String>!
    private var rows: [String: (state: MessageRowState, message: ChatMessage)] = [:]
    private let empty = UIStackView()
    private var emptyCaper: UIKitSquishyCaperView?
    private let error = UIKitStyle.label(size: 12, color: UIKitStyle.error)
    private let observer = ModelObserver()
    private let presentations = UIKitPresentations()
    /// Block from a pinned author's card: Pins closes, the conversation confirms.
    var requestBlock: ((BlockTarget) -> Void)?
    private lazy var rowHost: RowHost = {
        var host = RowHost(chat: model.chat, present: { [weak self] in self?.present($0, animated: false) }) { [weak self] message in
            guard let self else { return }
            let chat = self.model.chat
            self.dismiss(animated: true)
            Task { _ = await chat.onOpenForward?(message) }
        }
        // Holding a card or a chip, and +, as on the timeline.
        host.actions = { [weak self] id, picker in self?.openActions(id, picker: picker) }
        host.reactors = { [weak self] id, emoji in self?.presentations.reactors = .init(messageID: id, emoji: emoji) }
        let chat = model.chat
        host.openProfiles(model: model, controller: self, messages: { chat.displayedPins }) { [weak self] target in
            guard let self else { return }
            let request = self.requestBlock
            self.dismiss(animated: true) { request?(target) }
        }
        return host
    }()

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .pageSheet
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed { CaperFocus.presentationDidClose() }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.conversation
        view.accessibilityIdentifier = "pinned-messages"

        let bar = UIView()
        bar.translatesAutoresizingMaskIntoConstraints = false
        let title = UIKitStyle.label("Pins", size: 15, weight: .bold)
        title.accessibilityTraits = .header
        let close = IconButton(icon: "x", label: "Close pins", size: 18) { [weak self] in self?.dismiss(animated: true) }
        close.tintColor = UIKitStyle.muted
        close.accessibilityIdentifier = "close-pins"
        let rule = UIView()
        rule.backgroundColor = UIKitStyle.border
        rule.translatesAutoresizingMaskIntoConstraints = false
        [title, close, rule].forEach(bar.addSubview)
        view.addSubview(bar)

        error.numberOfLines = 0
        error.isHidden = true

        let squishy = UIKitSquishyCaperView()
        squishy.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            squishy.widthAnchor.constraint(equalToConstant: 120),
            squishy.heightAnchor.constraint(equalToConstant: 120),
        ])
        squishy.isActive = false
        squishy.onReportSquishes = { [weak model] squishes, flings in
            model?.reportSquishes(squishes: squishes, flings: flings)
        }
        emptyCaper = squishy
        let emptyTitle = UIKitStyle.label("No pinned messages", size: 17, weight: .bold)
        let emptyNote = UIKitStyle.label("Pinned messages in this channel will appear here.", size: 13, color: UIKitStyle.muted)
        emptyNote.numberOfLines = 0
        emptyNote.textAlignment = .center
        [squishy, emptyTitle, emptyNote].forEach(empty.addArrangedSubview)
        empty.axis = .vertical
        empty.alignment = .center
        empty.spacing = 6
        empty.translatesAutoresizingMaskIntoConstraints = false
        empty.isHidden = true
        view.addSubview(empty)

        let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(120))
        let section = NSCollectionLayoutSection(group: .vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)]))
        section.interGroupSpacing = 12
        section.contentInsets = NSDirectionalEdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12)
        collection = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout(section: section))
        collection.backgroundColor = .clear
        collection.delegate = self
        collection.register(PinCardCell.self, forCellWithReuseIdentifier: PinCardCell.reuse)
        dataSource = UICollectionViewDiffableDataSource(collectionView: collection) { [weak self] collection, path, id in
            let cell = collection.dequeueReusableCell(withReuseIdentifier: PinCardCell.reuse, for: path) as! PinCardCell
            guard let self, let row = self.rows[id] else { return cell }
            cell.host = self.rowHost
            cell.configure(row.state, mine: row.state.pinMine, jumping: self.model.chat.jumpingToMessage) { [weak self] in
                self?.goTo(row.message)
            }
            return cell
        }
        let column = UIStackView(arrangedSubviews: [error, collection])
        column.axis = .vertical
        column.spacing = 0
        column.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(column)

        NSLayoutConstraint.activate([
            bar.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            bar.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bar.heightAnchor.constraint(equalToConstant: 50),
            title.centerXAnchor.constraint(equalTo: bar.centerXAnchor),
            title.centerYAnchor.constraint(equalTo: bar.centerYAnchor),
            close.trailingAnchor.constraint(equalTo: bar.trailingAnchor, constant: -6),
            close.centerYAnchor.constraint(equalTo: bar.centerYAnchor),
            rule.leadingAnchor.constraint(equalTo: bar.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: bar.trailingAnchor),
            rule.bottomAnchor.constraint(equalTo: bar.bottomAnchor),
            rule.heightAnchor.constraint(equalToConstant: 1),
            column.topAnchor.constraint(equalTo: bar.bottomAnchor),
            column.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            column.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            column.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            empty.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            empty.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            empty.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -48),
        ])
        let host = UIKitNativePresentations(state: presentations, model: model) { [weak self] then in
            guard let self else { return then() }
            self.dismiss(animated: false, completion: then)
        }
        host.view.backgroundColor = .clear
        host.view.isUserInteractionEnabled = false
        host.view.frame = CGRect(x: 0, y: 0, width: 1, height: 1)
        addChild(host)
        view.insertSubview(host.view, at: 0)
        host.didMove(toParent: self)
        observer.start { [weak self] in self?.render() }
    }

    /// Tapping a card goes to its message, as SwiftUI's openMessage.
    func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        collectionView.deselectItem(at: indexPath, animated: false)
        guard let id = dataSource.itemIdentifier(for: indexPath), let row = rows[id] else { return }
        goTo(row.message)
    }

    private func openActions(_ id: String, picker: Bool) {
        let chat = model.chat
        guard let message = chat.displayedPins.first(where: { $0.id == id }) else { return }
        if picker {
            present(UIKitHosting.reactionPicker { emoji in
                Task { await chat.setReaction(messageID: id, emoji: emoji, active: true) }
            }, animated: true)
        } else {
            presentations.actions = message
        }
    }

    private func render() {
        let chat = model.chat
        let viewer = chat.currentAuthor?.id ?? model.account?.id
        let pins = chat.displayedPins
        var next: [String: (state: MessageRowState, message: ChatMessage)] = [:]
        for message in pins {
            next[message.id] = (MessageRowState(message: message, grouped: false, continued: false, viewerID: viewer, inPins: true), message)
        }
        let changed = pins.map(\.id).filter { rows[$0]?.state != next[$0]?.state }
        rows = next
        error.text = chat.jumpError.map { "  \($0)" }
        error.isHidden = chat.jumpError == nil
        empty.isHidden = !pins.isEmpty
        emptyCaper?.isActive = pins.isEmpty
        var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
        snapshot.appendSections([0])
        snapshot.appendItems(pins.map(\.id))
        snapshot.reconfigureItems(changed)
        dataSource.apply(snapshot, animatingDifferences: false)
        // The Go to message label follows the jump's progress.
        for case let cell as PinCardCell in collection.visibleCells { cell.setJumping(chat.jumpingToMessage) }
    }

    private func goTo(_ message: ChatMessage) {
        let chat = model.chat
        guard !chat.jumpingToMessage else { return }
        Task { [weak self] in
            if await chat.goToMessage(message) { self?.dismiss(animated: true) }
        }
    }
}

private final class PinCardCell: UICollectionViewCell {
    static let reuse = "pin"
    private let row = MessageRowView()
    private lazy var go = CaperButton("Go to message", kind: .compact, icon: "arrow-right", size: 12) { [weak self] in self?.action?() }
    private var action: (() -> Void)?
    var host: RowHost? {
        get { row.host }
        set { row.host = newValue }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.layer.cornerRadius = 8
        contentView.layer.cornerCurve = .continuous
        row.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(row)
        contentView.addSubview(go)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: contentView.topAnchor),
            row.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            row.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            go.topAnchor.constraint(equalTo: row.bottomAnchor),
            go.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -18),
            go.heightAnchor.constraint(equalToConstant: 44),
            go.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -12).withPriority(.init(999)),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(_ state: MessageRowState, mine: Bool, jumping: Bool, go action: @escaping () -> Void) {
        row.configure(state)
        self.action = action
        contentView.backgroundColor = mine ? UIKitStyle.terracotta.withAlphaComponent(0.12) : UIKitStyle.pinGold.withAlphaComponent(0.06)
        go.accessibilityIdentifier = "go-to-message-\(state.messageID)"
        accessibilityIdentifier = "pinned-message-\(state.messageID)"
        setJumping(jumping)
    }

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        row.prepareFitting(width: attributes.size.width)
        layOutAtFittingWidth(attributes)
        return super.preferredLayoutAttributesFitting(attributes)
    }

    func setJumping(_ jumping: Bool) {
        go.setTitle(jumping ? "Loading message…" : "Go to message")
        go.isEnabled = !jumping
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        row.prepareForReuse()
        action = nil
    }
}
