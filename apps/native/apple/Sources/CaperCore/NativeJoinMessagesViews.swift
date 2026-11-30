import Foundation
import Observation

/// Web's JoinMessageSettings: where "joined the space" messages go, or Off.
/// Only public channels, since everyone in the space should see them. A
/// choice saves at once and shows any error inline.
@MainActor @Observable final class NativeJoinMessages {
    static let heading = "Join messages"
    static let guidance = "Say hello when someone joins: a quiet line in this channel that never notifies anyone or counts as unread."
    static let label = "Post in"

    let model: AppModel
    private let spaceID: String?
    private let epoch: Int
    var pending = false
    var error: String?
    init(model: AppModel) { self.model = model; spaceID = model.detail?.space.id; epoch = model.accountEpoch }
    var live: Bool { model.accountEpoch == epoch && model.detail?.space.id == spaceID && model.can(Permission.manageSpace) }
    /// Off, then each public channel as "#name".
    var options: [(id: String?, label: String)] {
        var result: [(id: String?, label: String)] = [(nil, "Off")]
        for channel in model.detail?.channels ?? [] where !channel.private { result.append((channel.id, "#\(channel.name)")) }
        return result
    }
    /// The option the space uses now; Off when its channel is no longer public.
    var selectedIndex: Int {
        guard let id = model.detail?.joinChannelId else { return 0 }
        return options.firstIndex { $0.id == id } ?? 0
    }
    func choose(_ index: Int) {
        let options = options
        guard live, !pending, options.indices.contains(index), index != selectedIndex else { return }
        pending = true; error = nil
        Task {
            defer { pending = false }
            do { try await model.setJoinChannel(options[index].id) }
            catch is CancellationError {} catch { if live { self.error = FriendlyError.message(for: error) } }
        }
    }
}

#if os(macOS)
import AppKit

/// Manage space's "Join messages" section.
@MainActor final class AppKitJoinMessages: NSStackView {
    private let state: NativeJoinMessages
    private let observation = AppKitObservation()
    private let channel = AppKitCaperSelect()
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    init(state: NativeJoinMessages) {
        self.state = state; super.init(frame: .zero); orientation = .vertical; spacing = 10; alignment = .leading
        channel.onSelect = { [weak self] index in self?.state.choose(index) }
        channel.setAccessibilityLabel(NativeJoinMessages.label); channel.setAccessibilityIdentifier("join-messages-channel")
        for view in [AppKitKit.label(NativeJoinMessages.heading, size: 14, weight: .bold),
                     AppKitKit.label(NativeJoinMessages.guidance, size: 12, color: AppKitKit.muted),
                     AppKitKit.label(NativeJoinMessages.label, size: 12, weight: .bold), channel, error] as [NSView] {
            addArrangedSubview(view); AppKitKit.fillWidth(view, of: self)
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }) } else { observation.stop() }
    }
    private func render() {
        let names = state.options.map(\.label)
        if channel.items != names { channel.items = names }
        channel.selectedIndex = state.selectedIndex
        channel.isEnabled = !state.pending
        error.stringValue = state.error ?? ""; error.isHidden = state.error == nil
    }
}
#elseif os(iOS)
import UIKit

/// Manage space's "Join messages" section.
@MainActor final class UIKitJoinMessages: UIStackView {
    private let state: NativeJoinMessages
    private let error = UIKitMessageDialog.label("", error: true)
    private var channel: UIButton!
    private var generation = 0
    init(state: NativeJoinMessages) {
        self.state = state; super.init(frame: .zero); axis = .vertical; spacing = 10
        channel = UIKitMessageDialog.button(NativeJoinMessages.label) {}; channel.showsMenuAsPrimaryAction = true
        channel.accessibilityIdentifier = "join-messages-channel"
        [UIKitMessageDialog.label(NativeJoinMessages.heading, size: 14, bold: true), UIKitMessageDialog.label(NativeJoinMessages.guidance),
         UIKitMessageDialog.label(NativeJoinMessages.label, bold: true), channel, error].forEach(addArrangedSubview)
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func didMoveToWindow() {
        super.didMoveToWindow(); generation += 1
        if window != nil { observe(generation) }
    }
    private func observe(_ token: Int) {
        guard token == generation, window != nil else { return }
        withObservationTracking { render() } onChange: { [weak self] in Task { @MainActor in self?.observe(token) } }
    }
    private func render() {
        let options = state.options, selected = state.selectedIndex
        channel.configuration?.title = options[selected].label
        channel.accessibilityLabel = NativeJoinMessages.label; channel.accessibilityValue = options[selected].label
        channel.isEnabled = !state.pending
        channel.menu = UIMenu(children: options.enumerated().map { index, option in
            UIAction(title: option.label, state: index == selected ? .on : .off) { [state] _ in state.choose(index) }
        })
        error.text = state.error; error.isHidden = state.error == nil
    }
}
#endif
