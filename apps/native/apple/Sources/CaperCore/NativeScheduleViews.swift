import Foundation
#if os(iOS)
import SwiftUI
import UIKit
#elseif os(macOS)
import AppKit
import SwiftUI
#endif

// Scheduled messages' native surfaces (docs/media.md, "Scheduled messages >
// Clients"): the clock button's Schedule message menu, the list under the bar
// above the composer, the custom time dialog, Edit, and the confirmations of
// Delete and Send now. The rules and wording come from `ScheduleTime`,
// `ScheduleMenu` and `ChatModel`.

/// Edit's text, shared by its field and Save; `changed` follows typing.
@MainActor final class ScheduledEditDraft {
    var text: String { didSet { changed?() } }
    var changed: (() -> Void)?
    init(_ text: String) { self.text = text }
}

@MainActor enum ScheduleActions {
    /// Send now. In a one-to-one DM whose recipient has Do Not Disturb on,
    /// `confirm` asks first with the notice instead; a refusal shows where
    /// the conversation's errors do.
    static func sendNow(_ chat: ChatModel, _ message: ScheduledMessage, confirm: @escaping (String) -> Void) {
        Task { @MainActor in
            await chat.loadConversationTimeZones()
            if let notice = chat.sendNowNotice(message) { confirm(notice); return }
            do { try await chat.sendScheduledNow(message) } catch { chat.error = FriendlyError.message(for: error) }
        }
    }

    /// What the list's rows show, so they are rebuilt only when it changes.
    static func signature(_ list: [ScheduledMessage], now: Date = Date(), zone: TimeZone = .current) -> [String] {
        list.map { message in
            [message.id, ScheduleTime.rowContext(message) ?? "", ScheduleTime.rowText(message) ?? "",
             ScheduleTime.rowDetail(message, now: now, in: zone)].joined(separator: "\u{1}")
        }
    }

    static let sendNowTitle = "Send now?"
    static let editTitle = "Edit scheduled message"
    static let editDetail = "It keeps its time."

    /// Whether a rescheduled message was picked in the DM recipient's zone, so the dialog starts there.
    static func recipientTime(target: ScheduleTarget, rescheduling message: ScheduledMessage?) -> Bool {
        guard let message else { return target.recipientTime() }
        let zones = ScheduleMenu.build(now: Date(), viewer: .current, zones: target.zones(), recipientTime: true)
        return zones.recipientZone?.identifier == message.timeZone
    }

    static let deleteTitle = "Delete scheduled message?"

    /// Minute precision: pickers can carry seconds from when they were set.
    static func minute(_ date: Date) -> Date {
        Date(timeIntervalSinceReferenceDate: (date.timeIntervalSinceReferenceDate / 60).rounded(.down) * 60)
    }
}

/// What a Schedule message menu and its custom time dialog act on: the
/// conversation composer's message, a listed message being rescheduled, or
/// the forward picker's forward. Each brings who it reaches by time zone,
/// its Your time / their time switch and what picking a time does.
@MainActor struct ScheduleTarget {
    /// Who it reaches by time zone, once loaded.
    let zones: @MainActor @Sendable () -> ConversationTimeZones?
    /// The switch's choice: true picks the DM recipient's zone.
    let recipientTime: @MainActor @Sendable () -> Bool
    let setRecipientTime: @MainActor @Sendable (Bool) -> Void
    /// Schedules (or moves) it for a time picked in a zone; errors show in place.
    let schedule: @MainActor @Sendable (Date, TimeZone) async throws -> Void
    /// A preset's refusal, shown where this target's errors show.
    let failed: @MainActor @Sendable (Error) -> Void

    /// The conversation composer's message; refusals show where the conversation's errors do.
    static func composer(_ chat: ChatModel) -> ScheduleTarget {
        ScheduleTarget(zones: { chat.conversationTimeZones }, recipientTime: { chat.scheduleInRecipientZone },
                       setRecipientTime: { chat.scheduleInRecipientZone = $0 },
                       schedule: { date, zone in try await chat.schedule(at: date, zone: zone) },
                       failed: { chat.error = FriendlyError.message(for: $0) })
    }

    /// A listed message, moved to the picked time.
    static func rescheduling(_ message: ScheduledMessage, chat: ChatModel) -> ScheduleTarget {
        ScheduleTarget(zones: { chat.conversationTimeZones }, recipientTime: { chat.scheduleInRecipientZone },
                       setRecipientTime: { chat.scheduleInRecipientZone = $0 },
                       schedule: { date, zone in try await chat.reschedule(message, to: date, zone: zone) },
                       failed: { chat.error = FriendlyError.message(for: $0) })
    }

    /// The menu (and dialog) for this target, now.
    func menu() -> ScheduleMenu {
        ScheduleMenu.build(now: Date(), viewer: .current, zones: zones(), recipientTime: recipientTime())
    }

    /// A preset picked: schedules it, a refusal shown by `failed`.
    func run(_ date: Date, zone: TimeZone) {
        Task { @MainActor in
            do { try await self.schedule(date, zone) } catch { self.failed(error) }
        }
    }
}

#if os(iOS)
/// The iPhone's Schedule message menu, list, dialog and confirmation.
@MainActor public enum UIKitSchedule {
    /// The clock button's menu: what time it is for a DM recipient across
    /// zones and the Your time / their time switch, the spread notice, the
    /// presets and Custom time…. `toggled` refreshes the open menu after the switch.
    public static func scheduleMenu(chat: ChatModel, toggled: @escaping () -> Void, custom: @escaping () -> Void) -> [UIMenuElement] {
        scheduleMenu(target: .composer(chat), toggled: toggled, custom: custom)
    }

    /// The menu for any target, such as the forward picker's forward.
    static func scheduleMenu(target: ScheduleTarget, toggled: @escaping () -> Void, custom: @escaping () -> Void) -> [UIMenuElement] {
        let menu = target.menu()
        var elements: [UIMenuElement] = []
        let notes: [UIMenuElement] = [menu.heading, menu.notice].compactMap { $0 }.map { note -> UIMenuElement in
            UIAction(title: note, attributes: .disabled) { _ in }
        }
        if !notes.isEmpty { elements.append(UIMenu(options: .displayInline, children: notes)) }
        if let theirs = menu.recipientTimeLabel {
            let mine = UIAction(title: menu.yourTimeLabel, attributes: .keepsMenuPresented, state: menu.usesRecipientZone ? .off : .on) { _ in
                target.setRecipientTime(false); toggled()
            }
            let other = UIAction(title: theirs, attributes: .keepsMenuPresented, state: menu.usesRecipientZone ? .on : .off) { _ in
                target.setRecipientTime(true); toggled()
            }
            elements.append(UIMenu(options: [.displayInline, .singleSelection], children: [mine, other]))
        }
        var choices: [UIMenuElement] = menu.choices.map { choice -> UIMenuElement in
            UIAction(title: choice.title, subtitle: choice.detail) { _ in target.run(choice.date, zone: menu.zone) }
        }
        choices.append(UIAction(title: "Custom time…", image: UIImage(systemName: "calendar")) { _ in custom() })
        elements.append(UIMenu(options: .displayInline, children: choices))
        return elements
    }

    /// The list under the bar: a row per message (a reply or forward's
    /// context, its text on up to two lines, then when it sends or why it was
    /// not sent) and a menu of Send now, Reschedule, Edit and Delete, whose
    /// dialogs open over `presenter`.
    static func listRows(chat: ChatModel, from presenter: UIViewController) -> [UIView] {
        let now = Date(), zone = TimeZone.current
        return chat.scheduledHere.map { message -> UIView in
            var lines: [UIView] = []
            if let context = ScheduleTime.rowContext(message) {
                let label = UIKitMessageDialog.label(context, size: 11, bold: true)
                label.textColor = CaperTheme.UI.muted
                lines.append(label)
            }
            if let text = ScheduleTime.rowText(message) {
                let label = UIKitMessageDialog.label(text, size: 13)
                label.numberOfLines = 2; label.lineBreakMode = .byTruncatingTail
                lines.append(label)
            }
            let detail = UIKitMessageDialog.label(ScheduleTime.rowDetail(message, now: now, in: zone), size: 11, error: message.isFailed)
            if !message.isFailed { detail.textColor = CaperTheme.UI.muted }
            lines.append(detail)
            let text = UIStackView(arrangedSubviews: lines)
            text.axis = .vertical; text.spacing = 2
            var config = UIButton.Configuration.plain()
            config.image = UIImage(systemName: "ellipsis.circle")
            config.baseForegroundColor = CaperTheme.UI.muted
            let more = UIButton(configuration: config)
            more.accessibilityLabel = "Scheduled message actions"
            more.showsMenuAsPrimaryAction = true
            more.menu = UIMenu(children: rowActions(chat: chat, message: message, from: presenter))
            more.setContentHuggingPriority(.required, for: .horizontal)
            more.setContentCompressionResistancePriority(.required, for: .horizontal)
            more.widthAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
            let row = UIStackView(arrangedSubviews: [text, more])
            row.alignment = .center; row.spacing = 8
            row.accessibilityIdentifier = "scheduled-message-row"
            return row
        }
    }

    /// One row's Send now, Reschedule, Edit and Delete.
    private static func rowActions(chat: ChatModel, message: ScheduledMessage, from presenter: UIViewController) -> [UIMenuElement] {
        [
            UIAction(title: "Send now", image: UIImage(systemName: "paperplane")) { [weak presenter] _ in
                ScheduleActions.sendNow(chat, message) { notice in
                    guard let presenter else { return }
                    presentSendNow(chat: chat, message: message, notice: notice, from: presenter)
                }
            },
            UIAction(title: "Reschedule", image: UIImage(systemName: "clock")) { [weak presenter] _ in
                Task { @MainActor in
                    await chat.loadConversationTimeZones()
                    guard let presenter else { return }
                    presentCustomTime(chat: chat, rescheduling: message, from: presenter)
                }
            },
            UIAction(title: "Edit", image: UIImage(systemName: "pencil")) { [weak presenter] _ in
                guard let presenter else { return }
                presentEdit(chat: chat, message: message, from: presenter)
            },
            UIAction(title: "Delete", image: UIImage(systemName: "trash"), attributes: .destructive) { [weak presenter] _ in
                guard let presenter else { return }
                presentDelete(chat: chat, message: message, from: presenter)
            },
        ]
    }

    /// Edit: the text in a field with Cancel and Save, as a sheet over `presenter`.
    static func presentEdit(chat: ChatModel, message: ScheduledMessage, from presenter: UIViewController) {
        guard presenter.presentedViewController == nil else { return }
        let dialog = UIKitScheduledEditDialog(chat: chat, message: message, close: { [weak presenter] in
            presenter?.presentedViewController?.dismiss(animated: true)
        })
        UIKitHosting.sheet(dialog, background: CaperTheme.raised)
        presenter.present(dialog, animated: true)
    }

    /// Send now asks first when the DM recipient has Do Not Disturb on.
    static func presentSendNow(chat: ChatModel, message: ScheduledMessage, notice: String, from presenter: UIViewController) {
        guard presenter.presentedViewController == nil else { return }
        let confirmation = UIKitConfirmationDialog(title: ScheduleActions.sendNowTitle, detail: notice, action: "Send now",
                                                   pendingLabel: "Sending…",
                                                   close: { [weak presenter] in presenter?.presentedViewController?.dismiss(animated: false) },
                                                   perform: { try await chat.sendScheduledNow(message) })
        UIKitHosting.sheet(confirmation, background: CaperTheme.surface)
        presenter.present(confirmation, animated: false)
    }

    /// Custom time… (or Reschedule for `message`) as a sheet over `presenter`.
    public static func presentCustomTime(chat: ChatModel, rescheduling message: ScheduledMessage? = nil, from presenter: UIViewController) {
        let target: ScheduleTarget = if let message { .rescheduling(message, chat: chat) } else { .composer(chat) }
        presentCustomTime(target: target, rescheduling: message, from: presenter)
    }

    /// Custom time… for any target, such as the forward picker's forward.
    static func presentCustomTime(target: ScheduleTarget, rescheduling message: ScheduledMessage? = nil, from presenter: UIViewController) {
        guard presenter.presentedViewController == nil else { return }
        let dialog = UIKitScheduleDialog(target: target, message: message, close: { [weak presenter] in
            presenter?.presentedViewController?.dismiss(animated: true)
        })
        UIKitHosting.sheet(dialog, background: CaperTheme.raised)
        // The inline calendar needs the full sheet.
        dialog.sheetPresentationController?.detents = [.large()]
        presenter.present(dialog, animated: true)
    }

    /// Delete asks first.
    public static func presentDelete(chat: ChatModel, message: ScheduledMessage, from presenter: UIViewController) {
        guard presenter.presentedViewController == nil else { return }
        let confirmation = UIKitConfirmationDialog(title: ScheduleActions.deleteTitle, detail: ScheduleTime.deleteNotice(message, now: Date(), in: .current), action: "Delete",
                                                   pendingLabel: "Deleting…",
                                                   close: { [weak presenter] in presenter?.presentedViewController?.dismiss(animated: false) },
                                                   perform: { try await chat.deleteScheduled(message) })
        UIKitHosting.sheet(confirmation, background: CaperTheme.surface)
        presenter.present(confirmation, animated: false)
    }
}

/// Schedule message: a DM recipient's time and switch (when across zones),
/// the inline calendar & time picker, and a Local time for others card, then
/// Cancel and Schedule message. A past time is refused in place.
@MainActor final class UIKitScheduleDialog: UIKitMessageDialog {
    private let target: ScheduleTarget
    private let message: ScheduledMessage?
    private var recipientTime: Bool
    private let picker = UIDatePicker()
    private let heading = UIKitMessageDialog.label("", size: 13, bold: true)
    private let localsCard = UIView()
    private let localsHeadLeft = UIKitMessageDialog.label("", size: 12, bold: true)
    private let localsHeadRight = UIKitMessageDialog.label("", size: 12)
    private let localsRows = UIStackView()
    private let localsMore = UIKitMessageDialog.label("", size: 11)
    private let fallbackNotice = UIKitMessageDialog.label("")
    private let status = UIKitMessageDialog.label("", error: true)
    private var submit: UIButton?
    private var pending = false
    override var dismissDisabled: Bool { pending }
    private var actionTitle: String { message == nil ? "Schedule message" : "Reschedule" }

    init(target: ScheduleTarget, message: ScheduledMessage?, close: @escaping () -> Void) {
        self.target = target; self.message = message
        recipientTime = ScheduleActions.recipientTime(target: target, rescheduling: message)
        super.init(title: message == nil ? "Schedule message" : "Reschedule message", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func menu() -> ScheduleMenu {
        ScheduleMenu.build(now: Date(), viewer: .current, zones: target.zones(), recipientTime: recipientTime)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.accessibilityIdentifier = "schedule-message-dialog"
        let current = menu()
        fallbackNotice.textColor = CaperTheme.UI.muted
        body.addArrangedSubview(heading)
        if let theirs = current.recipientTimeLabel {
            let control = UISegmentedControl(items: [current.yourTimeLabel, theirs])
            control.selectedSegmentIndex = recipientTime ? 1 : 0
            control.accessibilityIdentifier = "schedule-zone-switch"
            control.addAction(UIAction { [weak self, weak control] _ in
                guard let self, let control else { return }
                self.recipientTime = control.selectedSegmentIndex == 1
                self.target.setRecipientTime(self.recipientTime)
                self.zoneChanged()
            }, for: .valueChanged)
            body.addArrangedSubview(control)
        }
        picker.datePickerMode = .dateAndTime
        picker.preferredDatePickerStyle = .inline
        picker.tintColor = CaperTheme.UI.text
        picker.accessibilityIdentifier = "schedule-date-time"
        // The reader's 12- or 24-hour clock; Automatic keeps the system's.
        if CaperDates.timeFormat != .auto { picker.locale = CaperDates.clockLocale() }
        let now = Date()
        picker.minimumDate = now
        picker.maximumDate = ScheduleTime.latest(from: now)
        let start = message?.sendDate.flatMap { $0 > now ? $0 : nil }
            ?? ScheduleTime.time(hour: 9, daysAfter: 1, from: now, in: current.zone) ?? now.addingTimeInterval(3600)
        picker.date = start
        picker.addAction(UIAction { [weak self] _ in
            self?.status.text = nil
            self?.render()
        }, for: .valueChanged)
        body.addArrangedSubview(picker)

        // Local time for others card.
        localsCard.backgroundColor = CaperTheme.UI.surface
        localsCard.layer.cornerRadius = CaperTheme.Radius.control
        localsCard.layer.borderWidth = 1
        localsCard.layer.borderColor = CaperTheme.UI.border.cgColor
        localsHeadLeft.textColor = CaperTheme.UI.muted
        localsHeadRight.textColor = CaperTheme.UI.muted
        localsHeadRight.setContentHuggingPriority(.required, for: .horizontal)
        localsHeadRight.setContentCompressionResistancePriority(.required, for: .horizontal)
        let head = UIStackView(arrangedSubviews: [localsHeadLeft, localsHeadRight])
        head.axis = .horizontal; head.alignment = .center; head.spacing = 8
        localsRows.axis = .vertical; localsRows.spacing = 6
        localsMore.textColor = CaperTheme.UI.muted
        let cardStack = UIStackView(arrangedSubviews: [head, localsRows, localsMore])
        cardStack.axis = .vertical; cardStack.spacing = 8
        cardStack.translatesAutoresizingMaskIntoConstraints = false
        localsCard.addSubview(cardStack)
        NSLayoutConstraint.activate([
            cardStack.leadingAnchor.constraint(equalTo: localsCard.leadingAnchor, constant: 12),
            cardStack.trailingAnchor.constraint(equalTo: localsCard.trailingAnchor, constant: -12),
            cardStack.topAnchor.constraint(equalTo: localsCard.topAnchor, constant: 10),
            cardStack.bottomAnchor.constraint(equalTo: localsCard.bottomAnchor, constant: -10),
        ])
        body.addArrangedSubview(localsCard)
        body.addArrangedSubview(fallbackNotice)
        body.addArrangedSubview(status)
        let cancel = Self.button("Cancel") { [weak self] in if self?.pending == false { self?.close() } }
        let submit = Self.button(actionTitle, primary: true) { [weak self] in self?.run() }
        submit.accessibilityIdentifier = "schedule-message-submit"
        self.submit = submit
        let actions = UIStackView(arrangedSubviews: [cancel, submit]); actions.spacing = 8
        body.addArrangedSubview(actions)
        zoneChanged()
    }

    /// The picked zone drives the picker and the other side's local times.
    private func zoneChanged() {
        let current = menu()
        picker.timeZone = current.zone
        heading.text = current.heading; heading.isHidden = current.heading == nil
        render()
    }

    override func render() {
        let current = menu()
        let picked = ScheduleActions.minute(picker.date)
        let entries = current.localTimes(for: picked, viewer: .current)
        localsRows.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if entries.isEmpty {
            localsCard.isHidden = true
            fallbackNotice.text = current.notice
            fallbackNotice.isHidden = current.notice == nil
        } else {
            localsCard.isHidden = false
            fallbackNotice.isHidden = true
            if current.recipientZone != nil {
                localsHeadLeft.text = current.usesRecipientZone ? "Your local time" : "Their local time"
                localsHeadRight.text = nil
                localsHeadRight.isHidden = true
            } else {
                localsHeadLeft.text = "Local time for others"
                if current.otherZoneCount >= 2 {
                    localsHeadRight.text = "\(current.otherZoneCount) other time zones"
                    localsHeadRight.isHidden = false
                } else {
                    localsHeadRight.text = nil
                    localsHeadRight.isHidden = true
                }
            }
            for entry in entries {
                let name = UIKitMessageDialog.label(entry.label, size: 13)
                name.textColor = CaperTheme.UI.muted
                name.numberOfLines = 1; name.lineBreakMode = .byTruncatingTail
                name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
                let time = UILabel()
                time.text = entry.time
                time.font = .monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
                time.textColor = CaperTheme.UI.text
                time.setContentHuggingPriority(.required, for: .horizontal)
                time.setContentCompressionResistancePriority(.required, for: .horizontal)
                let row = UIStackView(arrangedSubviews: [name, time])
                row.axis = .horizontal; row.alignment = .firstBaseline; row.spacing = 12
                localsRows.addArrangedSubview(row)
            }
            let extra = current.recipientZone == nil ? max(0, current.otherZoneCount - entries.count) : 0
            localsMore.text = extra > 0 ? "+\(extra) more \(extra == 1 ? "time zone" : "time zones")" : nil
            localsMore.isHidden = extra == 0
        }
        status.isHidden = status.text?.isEmpty != false
        submit?.configuration?.title = pending ? (message == nil ? "Scheduling…" : "Saving…") : actionTitle
        submit?.isEnabled = !pending
        updateDismissGuard()
    }

    private func run() {
        guard !pending else { return }
        let date = ScheduleActions.minute(picker.date), zone = menu().zone
        if let problem = ScheduleTime.problem(date, now: Date()) { status.text = problem; render(); return }
        pending = true; status.text = nil; render()
        Task { [weak self, target] in
            do {
                try await target.schedule(date, zone)
                self?.pending = false
                self?.close()
            } catch {
                self?.pending = false
                self?.status.text = FriendlyError.message(for: error)
                self?.render()
            }
        }
    }
}

/// The list under the scheduled bar: as tall as its rows, up to `cap`, then it scrolls.
@MainActor final class UIKitScheduledListScroll: UIScrollView {
    var cap: CGFloat = 220
    override var contentSize: CGSize {
        didSet { if oldValue.height != contentSize.height { invalidateIntrinsicContentSize() } }
    }
    override var intrinsicContentSize: CGSize {
        CGSize(width: UIView.noIntrinsicMetric, height: min(contentSize.height, cap))
    }
}

/// Edit: the scheduled message's text in a field with Cancel and Save. It
/// keeps its time; Escape cancels and Command-Return saves.
@MainActor final class UIKitScheduledEditDialog: UIKitMessageDialog {
    private let chat: ChatModel
    private let message: ScheduledMessage
    private let draft: ScheduledEditDraft
    private var composer: NativeDialogComposer!
    private let status = UIKitMessageDialog.label("", error: true)
    private var save: UIButton?
    private var cancel: UIButton?
    private var pending = false
    override var dismissDisabled: Bool { pending }

    init(chat: ChatModel, message: ScheduledMessage, close: @escaping () -> Void) {
        self.chat = chat; self.message = message; draft = ScheduledEditDraft(message.text)
        super.init(title: ScheduleActions.editTitle, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.accessibilityIdentifier = "scheduled-edit-dialog"
        let draft = self.draft
        composer = NativeDialogComposer(text: Binding(get: { draft.text }, set: { draft.text = $0 }),
                                        placeholder: "Message", identifier: "scheduled-edit-text", height: 150)
        draft.changed = { [weak self] in self?.render() }
        let note = Self.label(ScheduleActions.editDetail)
        note.textColor = CaperTheme.UI.muted
        let cancel = Self.button("Cancel") { [weak self] in if self?.pending == false { self?.close() } }
        let save = Self.button("Save", primary: true) { [weak self] in self?.run() }
        save.accessibilityIdentifier = "scheduled-edit-save"
        self.cancel = cancel; self.save = save
        let actions = UIStackView(arrangedSubviews: [cancel, save]); actions.spacing = 8; actions.distribution = .fillEqually
        for row in [note, composer!, status, actions] as [UIView] { body.addArrangedSubview(row) }
        render()
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); composer.focus() }
    override var keyCommands: [UIKeyCommand]? {
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancelEdit))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape, UIKeyCommand(input: "\r", modifierFlags: .command, action: #selector(saveEdit))]
    }
    @objc private func cancelEdit() { if !pending { close() } }
    @objc private func saveEdit() { run() }

    override func render() {
        save?.isEnabled = !pending && message.canSave(text: draft.text)
        save?.configuration?.title = pending ? "Saving…" : "Save"
        cancel?.isEnabled = !pending
        status.isHidden = status.text?.isEmpty != false
        updateDismissGuard()
    }

    private func run() {
        guard !pending, message.canSave(text: draft.text) else { return }
        pending = true; status.text = nil; composer.update(editable: false); render()
        let text = draft.text
        Task { [weak self, chat, message] in
            do {
                try await chat.editScheduled(message, text: text)
                self?.pending = false
                self?.close()
            } catch {
                self?.pending = false
                self?.status.text = FriendlyError.message(for: error)
                self?.composer.update(editable: true)
                self?.render()
            }
        }
    }
}
#endif

#if os(macOS)
/// The Mac's Schedule message menu, list, dialog and confirmation.
@MainActor public enum AppKitSchedule {
    /// The clock button's menu (see `UIKitSchedule.scheduleMenu`). `reopen`
    /// shows it again after the Your time / their time switch.
    public static func menuItems(chat: ChatModel, reopen: @escaping () -> Void, custom: @escaping () -> Void) -> [CaperMenuItem] {
        menuItems(target: .composer(chat), reopen: reopen, custom: custom)
    }

    /// The menu for any target, such as the forward picker's forward.
    static func menuItems(target: ScheduleTarget, reopen: @escaping () -> Void, custom: @escaping () -> Void) -> [CaperMenuItem] {
        let menu = target.menu()
        var items: [CaperMenuItem] = [.note("Schedule message")]
        if let heading = menu.heading { items.append(.note(heading)) }
        if let theirs = menu.recipientTimeLabel {
            items.append(.separator)
            items.append(.action(menu.yourTimeLabel, selected: !menu.usesRecipientZone, identifier: "schedule-your-time") {
                target.setRecipientTime(false); reopen()
            })
            items.append(.action(theirs, selected: menu.usesRecipientZone, identifier: "schedule-their-time") {
                target.setRecipientTime(true); reopen()
            })
        }
        items.append(.separator)
        for choice in menu.choices {
            items.append(.action(choice.title, detail: choice.detail) { target.run(choice.date, zone: menu.zone) })
        }
        items.append(.separator)
        items.append(.action("Custom time…", identifier: "schedule-custom-time", custom))
        if let notice = menu.notice {
            items.append(.separator)
            items.append(.note(notice))
        }
        return items
    }

    /// Edit: the text in a field with Cancel and Save, as a sheet on `parent`'s window.
    static func presentEdit(chat: ChatModel, message: ScheduledMessage, in parent: NSView) {
        present(in: parent, width: 500) { close in AppKitScheduledEditDialog(chat: chat, message: message, close: close) }
    }

    /// Send now asks first when the DM recipient has Do Not Disturb on.
    static func presentSendNow(chat: ChatModel, message: ScheduledMessage, notice: String, in parent: NSView) {
        present(in: parent, width: 500) { close in
            AppKitConfirmationDialog(title: ScheduleActions.sendNowTitle, detail: notice, action: "Send now", pendingLabel: "Sending…",
                                     close: close, perform: { try await chat.sendScheduledNow(message) })
        }
    }

    /// Custom time… (or Reschedule for `message`) as a sheet on `parent`'s window.
    public static func presentCustomTime(chat: ChatModel, rescheduling message: ScheduledMessage? = nil, in parent: NSView) {
        let target: ScheduleTarget = if let message { .rescheduling(message, chat: chat) } else { .composer(chat) }
        presentCustomTime(target: target, rescheduling: message, in: parent)
    }

    /// Custom time… for any target, such as the forward picker's forward.
    static func presentCustomTime(target: ScheduleTarget, rescheduling message: ScheduledMessage? = nil, in parent: NSView) {
        present(in: parent, width: 396) { close in AppKitScheduleDialog(target: target, message: message, close: close) }
    }

    /// Delete asks first.
    public static func presentDelete(chat: ChatModel, message: ScheduledMessage, in parent: NSView) {
        present(in: parent, width: 500) { close in
            AppKitConfirmationDialog(title: ScheduleActions.deleteTitle, detail: ScheduleTime.deleteNotice(message, now: Date(), in: .current), action: "Delete",
                                     close: close, perform: { try await chat.deleteScheduled(message) })
        }
    }

    private static weak var activeFrame: AppKitDialogFrame?

    /// A workspace dialog frame overlaid on `parent`'s window, so Escape and
    /// clicking the dimmed backdrop outside the card both close it.
    private static func present(in parent: NSView, width: CGFloat, _ make: (@escaping () -> Void) -> AppKitDialogContent) {
        guard let window = parent.window, let host = window.contentView, activeFrame == nil else { return }
        weak var previousFocus = window.firstResponder
        var frameRef: AppKitDialogFrame?
        let dismiss: () -> Void = { [weak window] in
            guard let frame = frameRef else { return }
            frameRef = nil
            if activeFrame === frame { activeFrame = nil }
            frame.removeFromSuperview()
            if let previous = previousFocus { window?.makeFirstResponder(previous) }
        }
        let content = make(dismiss)
        let frame = AppKitDialogFrame(content: content, width: width, requestClose: dismiss)
        frameRef = frame
        activeFrame = frame
        frame.translatesAutoresizingMaskIntoConstraints = false
        host.addSubview(frame)
        NSLayoutConstraint.activate([
            frame.leadingAnchor.constraint(equalTo: host.leadingAnchor),
            frame.trailingAnchor.constraint(equalTo: host.trailingAnchor),
            frame.topAnchor.constraint(equalTo: host.topAnchor),
            frame.bottomAnchor.constraint(equalTo: host.bottomAnchor),
        ])
        host.layoutSubtreeIfNeeded()
        window.makeFirstResponder(content.initialFocus ?? frame)
    }
}

/// Calendar day in a specific zone, independent of wall clock hours.
private struct ScheduleDay: Equatable, Comparable {
    let year: Int
    let month: Int
    let day: Int

    var key: Int { year * 10_000 + month * 100 + day }
    static func < (lhs: ScheduleDay, rhs: ScheduleDay) -> Bool { lhs.key < rhs.key }

    static func from(_ date: Date, in zone: TimeZone) -> ScheduleDay {
        let comps = ScheduleTime.calendar(zone).dateComponents([.year, .month, .day], from: date)
        return ScheduleDay(year: comps.year ?? 2026, month: comps.month ?? 1, day: comps.day ?? 1)
    }

    func addingDays(_ delta: Int) -> ScheduleDay {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let noon = cal.date(from: DateComponents(year: year, month: month, day: day, hour: 12)) ?? Date()
        let moved = cal.date(byAdding: .day, value: delta, to: noon) ?? noon
        let comps = cal.dateComponents([.year, .month, .day], from: moved)
        return ScheduleDay(year: comps.year ?? year, month: comps.month ?? month, day: comps.day ?? day)
    }

    static func daysInMonth(year: Int, month: Int) -> Int {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let start = cal.date(from: DateComponents(year: year, month: month, day: 1, hour: 12)) ?? Date()
        return cal.range(of: .day, in: .month, for: start)?.count ?? 30
    }

    /// 0 = Sunday … 6 = Saturday.
    static func firstWeekday(year: Int, month: Int) -> Int {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let start = cal.date(from: DateComponents(year: year, month: month, day: 1, hour: 12)) ?? Date()
        return (cal.component(.weekday, from: start) - 1 + 7) % 7
    }

    static func shiftMonth(year: Int, month: Int, delta: Int) -> (year: Int, month: Int) {
        let total = year * 12 + (month - 1) + delta
        return (total / 12, (total % 12) + 1)
    }
}

/// Custom Caper two-choice segmented pill (Your time | Bob's time, or AM | PM)
/// with mathematically centered labels and Obsidian/Paper theme reactivity.
@MainActor private final class AppKitScheduleSegmentedPill: NSControl {
    private let options: [String]
    private var _selectedIndex: Int
    private let cornerRadius: CGFloat
    private let fontSize: CGFloat
    private let controlHeight: CGFloat
    private var hoveredIndex: Int?
    private var tracking: NSTrackingArea?
    private var themeObserver: NSObjectProtocol?
    var onChange: ((Int) -> Void)?

    var selectedIndex: Int {
        get { _selectedIndex }
        set {
            let clamped = max(0, min(options.count - 1, newValue))
            guard clamped != _selectedIndex else { return }
            _selectedIndex = clamped
            setAccessibilityValue(options[clamped])
            needsDisplay = true
        }
    }

    init(options: [String], selectedIndex: Int = 0, height: CGFloat = 34, fontSize: CGFloat = 12,
         cornerRadius: CGFloat = CaperTheme.Radius.control, onChange: ((Int) -> Void)? = nil) {
        self.options = options
        self._selectedIndex = max(0, min(options.count - 1, selectedIndex))
        self.controlHeight = height
        self.fontSize = fontSize
        self.cornerRadius = cornerRadius
        self.onChange = onChange
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        focusRingType = .none
        setAccessibilityRole(.radioGroup)
        if options.indices.contains(_selectedIndex) { setAccessibilityValue(options[_selectedIndex]) }
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.needsDisplay = true }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) } }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { isEnabled }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: controlHeight) }
    private var focused: Bool { window?.firstResponder === self && window?.isKeyWindow == true }

    private func segmentRect(at index: Int) -> NSRect {
        let pad: CGFloat = 3
        let inner = bounds.insetBy(dx: pad, dy: pad)
        let w = inner.width / CGFloat(max(1, options.count))
        return NSRect(x: inner.minX + CGFloat(index) * w, y: inner.minY, width: w, height: inner.height)
    }

    override func draw(_ dirtyRect: NSRect) {
        let track = bounds.insetBy(dx: 0.5, dy: 0.5)
        let trackPath = NSBezierPath(roundedRect: track, xRadius: cornerRadius, yRadius: cornerRadius)
        AppKitKit.composer.setFill()
        trackPath.fill()
        (focused ? AppKitKit.terracotta : AppKitKit.border).setStroke()
        trackPath.lineWidth = focused ? 1.5 : 1
        trackPath.stroke()

        let pillRadius = max(4, cornerRadius - 3)
        for (index, label) in options.enumerated() {
            let rect = segmentRect(at: index)
            let isSelected = index == _selectedIndex
            if isSelected {
                let pill = NSBezierPath(roundedRect: rect, xRadius: pillRadius, yRadius: pillRadius)
                AppKitKit.raised.setFill()
                pill.fill()
            } else if hoveredIndex == index {
                let pill = NSBezierPath(roundedRect: rect, xRadius: pillRadius, yRadius: pillRadius)
                AppKitKit.hoverWash.setFill()
                pill.fill()
            }
            let style = NSMutableParagraphStyle()
            style.alignment = .center
            style.lineBreakMode = .byTruncatingTail
            let font = AppKitKit.font(fontSize, weight: isSelected ? .semibold : .medium)
            let attr = NSAttributedString(string: label, attributes: [
                .font: font,
                .foregroundColor: isSelected ? AppKitKit.text : AppKitKit.muted,
                .paragraphStyle: style,
            ])
            let textHeight = ceil(font.ascender - font.descender)
            let textRect = NSRect(x: rect.minX + 6, y: rect.midY - textHeight / 2,
                                  width: max(0, rect.width - 12), height: textHeight + 2)
            attr.draw(with: textRect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        }
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled, !options.isEmpty else { return }
        let p = convert(event.locationInWindow, from: nil)
        let idx = max(0, min(options.count - 1, Int((p.x - 3) / max(1, (bounds.width - 6) / CGFloat(options.count)))))
        if idx != _selectedIndex {
            selectedIndex = idx
            onChange?(idx)
        }
    }

    override func keyDown(with event: NSEvent) {
        guard isEnabled, options.count > 1 else { super.keyDown(with: event); return }
        switch event.keyCode {
        case 123, 124, 49: // left, right, space
            let next = (_selectedIndex + 1) % options.count
            selectedIndex = next
            onChange?(next)
        default: super.keyDown(with: event)
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area); tracking = area
    }

    override func mouseMoved(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        let idx = max(0, min(options.count - 1, Int((p.x - 3) / max(1, (bounds.width - 6) / CGFloat(options.count)))))
        if hoveredIndex != idx { hoveredIndex = idx; needsDisplay = true }
    }

    override func mouseExited(with event: NSEvent) {
        if hoveredIndex != nil { hoveredIndex = nil; needsDisplay = true }
    }

    override func resetCursorRects() { if isEnabled { addCursorRect(bounds, cursor: .pointingHand) } }
    override func becomeFirstResponder() -> Bool { needsDisplay = true; return super.becomeFirstResponder() }
    override func resignFirstResponder() -> Bool { needsDisplay = true; return super.resignFirstResponder() }
}

/// Custom-drawn 7×6 month calendar grid: mathematically centered tabular day
/// numbers, chalk-white selected pill, botanical green today dot, zero focus glow.
@MainActor private final class AppKitCalendarGridView: NSView {
    private static let weekdays = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
    private static let headerHeight: CGFloat = 24
    private static let rowHeight: CGFloat = 32
    private static let rows = 6

    struct Cell {
        let day: ScheduleDay
        let outside: Bool
        let selectable: Bool
    }

    var selected: ScheduleDay { didSet { needsDisplay = true } }
    var today: ScheduleDay { didSet { needsDisplay = true } }
    var minDay: ScheduleDay { didSet { rebuildCells() } }
    var maxDay: ScheduleDay { didSet { rebuildCells() } }
    var displayedYear: Int { didSet { rebuildCells() } }
    var displayedMonth: Int { didSet { rebuildCells() } }
    var onSelect: ((ScheduleDay) -> Void)?
    var onStepMonth: ((Int) -> Void)?

    private var cells: [Cell] = []
    private var hoveredIndex: Int?
    private var tracking: NSTrackingArea?
    private var themeObserver: NSObjectProtocol?

    init(selected: ScheduleDay, today: ScheduleDay, minDay: ScheduleDay, maxDay: ScheduleDay) {
        self.selected = selected
        self.today = today
        self.minDay = minDay
        self.maxDay = maxDay
        self.displayedYear = selected.year
        self.displayedMonth = selected.month
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        focusRingType = .none
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("Calendar")
        setAccessibilityIdentifier("schedule-date")
        rebuildCells()
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.needsDisplay = true }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) } }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override var intrinsicContentSize: NSSize {
        NSSize(width: NSView.noIntrinsicMetric, height: Self.headerHeight + CGFloat(Self.rows) * Self.rowHeight)
    }
    private var focused: Bool { window?.firstResponder === self && window?.isKeyWindow == true }

    private func rebuildCells() {
        let startWeekday = ScheduleDay.firstWeekday(year: displayedYear, month: displayedMonth)
        let currentCount = ScheduleDay.daysInMonth(year: displayedYear, month: displayedMonth)
        let prev = ScheduleDay.shiftMonth(year: displayedYear, month: displayedMonth, delta: -1)
        let prevCount = ScheduleDay.daysInMonth(year: prev.year, month: prev.month)
        let next = ScheduleDay.shiftMonth(year: displayedYear, month: displayedMonth, delta: 1)
        var built: [Cell] = []
        built.reserveCapacity(42)
        if startWeekday > 0 {
            for i in stride(from: startWeekday - 1, through: 0, by: -1) {
                let d = ScheduleDay(year: prev.year, month: prev.month, day: prevCount - i)
                built.append(Cell(day: d, outside: true, selectable: d >= minDay && d <= maxDay))
            }
        }
        for dNum in 1...currentCount {
            let d = ScheduleDay(year: displayedYear, month: displayedMonth, day: dNum)
            built.append(Cell(day: d, outside: false, selectable: d >= minDay && d <= maxDay))
        }
        var trailing = 1
        while built.count < 42 {
            let d = ScheduleDay(year: next.year, month: next.month, day: trailing)
            built.append(Cell(day: d, outside: true, selectable: d >= minDay && d <= maxDay))
            trailing += 1
        }
        cells = built
        hoveredIndex = nil
        needsDisplay = true
    }

    private func cellRect(at index: Int) -> NSRect {
        let col = index % 7
        let row = index / 7
        let colW = bounds.width / 7
        return NSRect(x: CGFloat(col) * colW, y: Self.headerHeight + CGFloat(row) * Self.rowHeight,
                      width: colW, height: Self.rowHeight)
    }

    private func indexAt(_ point: NSPoint) -> Int? {
        guard point.y >= Self.headerHeight, point.x >= 0, point.x < bounds.width else { return nil }
        let col = Int(point.x / max(1, bounds.width / 7))
        let row = Int((point.y - Self.headerHeight) / Self.rowHeight)
        guard col >= 0, col < 7, row >= 0, row < Self.rows else { return nil }
        let idx = row * 7 + col
        return cells.indices.contains(idx) ? idx : nil
    }

    override func draw(_ dirtyRect: NSRect) {
        let colW = bounds.width / 7
        let weekdayFont = AppKitKit.font(11.5, weight: .semibold)
        let weekdayH = ceil(weekdayFont.ascender - weekdayFont.descender)
        for (col, title) in Self.weekdays.enumerated() {
            let attr = NSAttributedString(string: title, attributes: [
                .font: weekdayFont,
                .foregroundColor: AppKitKit.muted,
            ])
            let size = attr.size()
            let cx = CGFloat(col) * colW + colW / 2
            let cy = Self.headerHeight / 2
            attr.draw(at: NSPoint(x: round(cx - size.width / 2), y: round(cy - weekdayH / 2)))
        }

        for (index, cell) in cells.enumerated() {
            let rect = cellRect(at: index)
            let pillRect = rect.insetBy(dx: 4, dy: 2)
            let isSelected = cell.day == selected
            let isToday = cell.day == today
            let isHovered = hoveredIndex == index && cell.selectable

            if isSelected {
                let pill = NSBezierPath(roundedRect: pillRect, xRadius: CaperTheme.Radius.item, yRadius: CaperTheme.Radius.item)
                AppKitKit.action.setFill()
                pill.fill()
                if focused {
                    AppKitKit.terracotta.setStroke()
                    let ring = NSBezierPath(roundedRect: pillRect.insetBy(dx: -1.5, dy: -1.5),
                                            xRadius: CaperTheme.Radius.item + 1.5, yRadius: CaperTheme.Radius.item + 1.5)
                    ring.lineWidth = 1.5
                    ring.stroke()
                }
            } else if isHovered {
                let pill = NSBezierPath(roundedRect: pillRect, xRadius: CaperTheme.Radius.item, yRadius: CaperTheme.Radius.item)
                AppKitKit.hoverWash.setFill()
                pill.fill()
            }

            let weight: NSFont.Weight = isSelected || isToday ? .bold : .medium
            let font = NSFont.monospacedDigitSystemFont(ofSize: 13, weight: weight)
            let color: NSColor
            if isSelected {
                color = AppKitKit.onAction
            } else if !cell.selectable {
                color = AppKitKit.muted.withAlphaComponent(0.24)
            } else if isToday {
                color = AppKitKit.terracottaBright
            } else if cell.outside {
                color = AppKitKit.muted.withAlphaComponent(0.55)
            } else {
                color = AppKitKit.text
            }
            let attr = NSAttributedString(string: "\(cell.day.day)", attributes: [
                .font: font,
                .foregroundColor: color,
            ])
            let size = attr.size()
            let textY = round(rect.midY - size.height / 2)
            attr.draw(at: NSPoint(x: round(rect.midX - size.width / 2), y: textY))

            if isToday && !isSelected {
                let dot = NSRect(x: round(rect.midX - 2), y: round(pillRect.maxY - 5), width: 4, height: 4)
                AppKitKit.terracottaBright.setFill()
                NSBezierPath(ovalIn: dot).fill()
            }
        }
    }

    override func mouseDown(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        guard let idx = indexAt(p), cells[idx].selectable else { return }
        onSelect?(cells[idx].day)
    }

    override func keyDown(with event: NSEvent) {
        let delta: Int?
        switch event.keyCode {
        case 123: delta = -1
        case 124: delta = 1
        case 126: delta = -7
        case 125: delta = 7
        default: delta = nil
        }
        guard let delta else { super.keyDown(with: event); return }
        let candidate = selected.addingDays(delta)
        if candidate >= minDay && candidate <= maxDay { onSelect?(candidate) }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area); tracking = area
    }

    override func mouseMoved(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        let idx = indexAt(p).flatMap { cells[$0].selectable ? $0 : nil }
        if hoveredIndex != idx {
            hoveredIndex = idx
            needsDisplay = true
            (idx != nil ? NSCursor.pointingHand : NSCursor.arrow).set()
        }
    }

    override func mouseExited(with event: NSEvent) {
        if hoveredIndex != nil {
            hoveredIndex = nil
            needsDisplay = true
            NSCursor.arrow.set()
        }
    }

    override func becomeFirstResponder() -> Bool { needsDisplay = true; return super.becomeFirstResponder() }
    override func resignFirstResponder() -> Bool { needsDisplay = true; return super.resignFirstResponder() }
}

/// Complete inline month calendar (header bar + navigation + 7×6 grid).
@MainActor private final class AppKitScheduleCalendar: NSView {
    private let monthLabel = AppKitKit.label("", size: 14, weight: .semibold)
    private var todayButton: AppKitKitButton!
    private var prevButton: AppKitKitButton!
    private var nextButton: AppKitKitButton!
    private let grid: AppKitCalendarGridView
    var onSelect: ((ScheduleDay) -> Void)?

    var selected: ScheduleDay {
        get { grid.selected }
        set {
            grid.selected = newValue
            if grid.displayedYear != newValue.year || grid.displayedMonth != newValue.month {
                grid.displayedYear = newValue.year
                grid.displayedMonth = newValue.month
            }
            updateHeader()
        }
    }

    init(selected: ScheduleDay, today: ScheduleDay, minDay: ScheduleDay, maxDay: ScheduleDay) {
        grid = AppKitCalendarGridView(selected: selected, today: today, minDay: minDay, maxDay: maxDay)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityIdentifier("schedule-calendar")

        todayButton = AppKitKitButton("Today", kind: .secondary) { [weak self] in
            guard let self else { return }
            self.grid.displayedYear = self.grid.today.year
            self.grid.displayedMonth = self.grid.today.month
            self.grid.selected = self.grid.today
            self.updateHeader()
            self.onSelect?(self.grid.today)
        }
        todayButton.minimumHeight = 28
        prevButton = AppKitKitButton("", kind: .secondary, icon: "chevron.left") { [weak self] in self?.stepMonth(-1) }
        prevButton.imagePosition = .imageOnly
        prevButton.setAccessibilityLabel("Previous month")
        prevButton.minimumHeight = 28
        nextButton = AppKitKitButton("", kind: .secondary, icon: "chevron.right") { [weak self] in self?.stepMonth(1) }
        nextButton.imagePosition = .imageOnly
        nextButton.setAccessibilityLabel("Next month")
        nextButton.minimumHeight = 28

        NSLayoutConstraint.activate([
            prevButton.widthAnchor.constraint(equalToConstant: 28),
            prevButton.heightAnchor.constraint(equalToConstant: 28),
            nextButton.widthAnchor.constraint(equalToConstant: 28),
            nextButton.heightAnchor.constraint(equalToConstant: 28),
        ])

        grid.onSelect = { [weak self] day in
            guard let self else { return }
            self.selected = day
            self.onSelect?(day)
        }

        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let nav = NSStackView(views: [monthLabel, spacer, todayButton, prevButton, nextButton])
        nav.orientation = .horizontal; nav.alignment = .centerY; nav.spacing = 6
        nav.translatesAutoresizingMaskIntoConstraints = false

        let stack = AppKitKit.stack([nav, grid], spacing: 8)
        AppKitKit.fillWidth(nav, of: stack)
        AppKitKit.fillWidth(grid, of: stack)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        updateHeader()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func updateBounds(today: ScheduleDay, minDay: ScheduleDay, maxDay: ScheduleDay) {
        grid.today = today
        grid.minDay = minDay
        grid.maxDay = maxDay
        updateHeader()
    }

    private func stepMonth(_ delta: Int) {
        let next = ScheduleDay.shiftMonth(year: grid.displayedYear, month: grid.displayedMonth, delta: delta)
        grid.displayedYear = next.year
        grid.displayedMonth = next.month
        updateHeader()
    }

    private func updateHeader() {
        let formatter = DateFormatter()
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.setLocalizedDateFormatFromTemplate("yMMMM")
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        let mid = cal.date(from: DateComponents(year: grid.displayedYear, month: grid.displayedMonth, day: 15, hour: 12)) ?? Date()
        monthLabel.stringValue = formatter.string(from: mid)

        let cur = grid.displayedYear * 12 + (grid.displayedMonth - 1)
        let minM = grid.minDay.year * 12 + (grid.minDay.month - 1)
        let maxM = grid.maxDay.year * 12 + (grid.maxDay.month - 1)
        prevButton.isEnabled = cur > minM
        nextButton.isEnabled = cur < maxM
        todayButton.isHidden = grid.displayedYear == grid.today.year && grid.displayedMonth == grid.today.month
    }
}

/// Vertically and horizontally centered single-line cell for time number inputs.
private final class AppKitCenteredNumberCell: NSTextFieldCell {
    private static let metrics = NSLayoutManager()
    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        var area = super.drawingRect(forBounds: rect.insetBy(dx: 4, dy: 0))
        let line = ceil(Self.metrics.defaultLineHeight(for: font ?? .monospacedDigitSystemFont(ofSize: 14, weight: .semibold)))
        if area.height > line { area.origin.y += floor((area.height - line) / 2); area.size.height = line }
        return area
    }
    private func editorFrame(_ rect: NSRect) -> NSRect {
        let area = drawingRect(forBounds: rect)
        return area.width > 0 && area.height > 0 ? area : rect
    }
    override func edit(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, event: NSEvent?) {
        super.edit(withFrame: editorFrame(rect), in: controlView, editor: textObj, delegate: delegate, event: event)
    }
    override func select(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?,
                         start selStart: Int, length selLength: Int) {
        super.select(withFrame: editorFrame(rect), in: controlView, editor: textObj, delegate: delegate,
                     start: selStart, length: selLength)
    }
}

/// Centered monospaced numeric field for Hour or Minute: supports direct
/// typing, Up/Down arrows, scroll wheel, and Return to submit.
@MainActor private final class AppKitTimeNumberField: NSTextField, NSTextFieldDelegate {
    var range: ClosedRange<Int>
    var zeroPad: Bool
    var onValueChanged: ((Int) -> Void)?
    var onStep: ((Int) -> Void)?
    var onSubmit: (() -> Void)?
    private var _numericValue: Int
    private var themeObserver: NSObjectProtocol?

    var numericValue: Int {
        get { _numericValue }
        set {
            _numericValue = min(range.upperBound, max(range.lowerBound, newValue))
            stringValue = formatted(_numericValue)
        }
    }

    override class var cellClass: AnyClass? {
        get { AppKitCenteredNumberCell.self }
        set {}
    }

    init(value: Int, range: ClosedRange<Int>, zeroPad: Bool, label: String, identifier: String) {
        self.range = range
        self.zeroPad = zeroPad
        self._numericValue = min(range.upperBound, max(range.lowerBound, value))
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isBezeled = false; isBordered = false; drawsBackground = false
        focusRingType = .none
        alignment = .center
        font = NSFont.monospacedDigitSystemFont(ofSize: 14, weight: .semibold)
        usesSingleLineMode = true; cell?.wraps = false; cell?.isScrollable = false
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.borderWidth = 1
        setAccessibilityLabel(label)
        setAccessibilityIdentifier(identifier)
        stringValue = formatted(_numericValue)
        delegate = self
        applyTheme()
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyTheme() }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) } }

    override var intrinsicContentSize: NSSize { NSSize(width: 48, height: 36) }

    private func formatted(_ value: Int) -> String {
        zeroPad ? String(format: "%02d", value) : "\(value)"
    }

    private func applyTheme() {
        textColor = AppKitKit.text
        layer?.backgroundColor = AppKitKit.composer.cgColor
        updateBorder()
    }

    private func updateBorder() {
        let active = currentEditor() != nil
        layer?.borderColor = (active ? AppKitKit.terracotta : AppKitKit.border).cgColor
        layer?.borderWidth = active ? 1.5 : 1
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        DispatchQueue.main.async { [weak self] in
            self?.updateBorder()
            self?.currentEditor()?.selectAll(nil)
        }
        return became
    }

    func controlTextDidChange(_ notification: Notification) {
        let digits = String(stringValue.filter(\.isNumber).prefix(2))
        if digits != stringValue { stringValue = digits }
        if let parsed = Int(digits), range.contains(parsed) {
            _numericValue = parsed
            onValueChanged?(parsed)
        }
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        let digits = stringValue.filter(\.isNumber)
        if let parsed = Int(digits) {
            let clamped = min(range.upperBound, max(range.lowerBound, parsed))
            if clamped != _numericValue {
                _numericValue = clamped
                onValueChanged?(clamped)
            }
        }
        stringValue = formatted(_numericValue)
        DispatchQueue.main.async { [weak self] in self?.updateBorder() }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.moveUp(_:)) {
            onStep?(1)
            return true
        }
        if commandSelector == #selector(NSResponder.moveDown(_:)) {
            onStep?(-1)
            return true
        }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            controlTextDidEndEditing(Notification(name: NSControl.textDidEndEditingNotification, object: self))
            onSubmit?()
            return true
        }
        return false
    }

    override func scrollWheel(with event: NSEvent) {
        guard isEnabled, abs(event.scrollingDeltaY) >= 1 else { super.scrollWheel(with: event); return }
        onStep?(event.scrollingDeltaY > 0 ? 1 : -1)
    }
}

/// Recessed card listing local delivery times for people in other time zones.
@MainActor private final class AppKitLocalTimesCard: NSView {
    private let headLeft = AppKitKit.label("", size: 11.5, weight: .semibold, color: AppKitKit.muted)
    private let headRight = AppKitKit.label("", size: 11.5, weight: .medium, color: AppKitKit.muted)
    private let rowsStack = AppKitKit.stack([], spacing: 6)
    private let moreLabel = AppKitKit.label("", size: 11, color: AppKitKit.muted)
    private var themeObserver: NSObjectProtocol?

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.borderWidth = 1

        headRight.setContentHuggingPriority(.required, for: .horizontal)
        headRight.setContentCompressionResistancePriority(.required, for: .horizontal)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let head = NSStackView(views: [headLeft, spacer, headRight])
        head.orientation = .horizontal; head.alignment = .centerY; head.spacing = 8
        head.translatesAutoresizingMaskIntoConstraints = false

        let stack = AppKitKit.stack([head, rowsStack, moreLabel], spacing: 8)
        AppKitKit.fillWidth(head, of: stack)
        AppKitKit.fillWidth(rowsStack, of: stack)
        AppKitKit.fillWidth(moreLabel, of: stack)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            stack.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -10),
        ])
        applyTheme()
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyTheme() }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) } }

    private func applyTheme() {
        layer?.backgroundColor = AppKitKit.composer.cgColor
        layer?.borderColor = AppKitKit.border.cgColor
    }

    func update(title: String, countBadge: String?, entries: [ScheduleMenu.LocalTimeEntry], extraZones: Int) {
        headLeft.stringValue = title
        headRight.stringValue = countBadge ?? ""
        headRight.isHidden = countBadge == nil
        rowsStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for entry in entries {
            let name = AppKitKit.label(entry.label, size: 12.5, color: AppKitKit.muted, wraps: false)
            name.lineBreakMode = .byTruncatingTail
            name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let time = NSTextField(labelWithString: entry.time)
            time.font = NSFont.monospacedDigitSystemFont(ofSize: 12.5, weight: .semibold)
            time.textColor = AppKitKit.text
            time.setContentHuggingPriority(.required, for: .horizontal)
            time.setContentCompressionResistancePriority(.required, for: .horizontal)
            let row = NSStackView(views: [name, time])
            row.orientation = .horizontal; row.alignment = .firstBaseline; row.spacing = 12
            row.translatesAutoresizingMaskIntoConstraints = false
            rowsStack.addArrangedSubview(row)
            AppKitKit.fillWidth(row, of: rowsStack)
        }
        if extraZones > 0 {
            moreLabel.stringValue = "+\(extraZones) more \(extraZones == 1 ? "time zone" : "time zones")"
            moreLabel.isHidden = false
        } else {
            moreLabel.stringValue = ""
            moreLabel.isHidden = true
        }
    }
}

/// Schedule message on the Mac: bespoke inline month calendar, centered
/// tabular time inputs, and a Local time for others preview card.
@MainActor final class AppKitScheduleDialog: NSView, AppKitDialogContent {
    private let target: ScheduleTarget
    private let message: ScheduledMessage?
    private let close: () -> Void
    private let header: AppKitDialogHeader
    private var recipientTime: Bool
    private let is24h: Bool
    private var selectedDay: ScheduleDay
    private var hour24: Int
    private var minuteValue: Int
    private let heading = AppKitKit.label("", size: 12.5, weight: .medium, color: AppKitKit.muted)
    private var zoneSwitch: AppKitScheduleSegmentedPill?
    private let calendarView: AppKitScheduleCalendar
    private let hourField: AppKitTimeNumberField
    private let minuteField: AppKitTimeNumberField
    private var periodSwitch: AppKitScheduleSegmentedPill?
    private let localsCard = AppKitLocalTimesCard()
    private let fallbackNotice = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var cancel: AppKitKitButton!
    private var submit: AppKitKitButton!
    private(set) var dismissDisabled = false
    var initialFocus: NSView? { hourField }
    private var actionTitle: String { message == nil ? "Schedule message" : "Reschedule" }

    init(target: ScheduleTarget, message: ScheduledMessage?, close: @escaping () -> Void) {
        self.target = target; self.message = message; self.close = close
        recipientTime = ScheduleActions.recipientTime(target: target, rescheduling: message)
        is24h = CaperDates.timeFormat.resolved() == .h24
        var dismiss: () -> Void = {}
        header = AppKitDialogHeader(title: message == nil ? "Schedule message" : "Reschedule message", detail: nil) { dismiss() }

        let now = Date()
        let initialMenu = ScheduleMenu.build(now: now, viewer: .current, zones: target.zones(), recipientTime: recipientTime)
        let start = message?.sendDate.flatMap { $0 > now ? $0 : nil }
            ?? ScheduleTime.presets(now: now, zone: initialMenu.zone).first?.date
            ?? now.addingTimeInterval(3600)
        let cal = ScheduleTime.calendar(initialMenu.zone)
        let comps = cal.dateComponents([.year, .month, .day, .hour, .minute], from: start)
        let startDay = ScheduleDay(year: comps.year ?? 2026, month: comps.month ?? 1, day: comps.day ?? 1)
        let startHour = comps.hour ?? 9
        let startMinute = comps.minute ?? 0
        self.selectedDay = startDay
        self.hour24 = startHour
        self.minuteValue = startMinute

        let today = ScheduleDay.from(now, in: initialMenu.zone)
        let maxDay = ScheduleDay.from(ScheduleTime.latest(from: now), in: initialMenu.zone)
        calendarView = AppKitScheduleCalendar(selected: startDay, today: today, minDay: today, maxDay: maxDay)
        hourField = AppKitTimeNumberField(
            value: is24h ? startHour : (startHour % 12 == 0 ? 12 : startHour % 12),
            range: is24h ? 0...23 : 1...12,
            zeroPad: is24h,
            label: "Hour",
            identifier: "schedule-time"
        )
        minuteField = AppKitTimeNumberField(
            value: startMinute,
            range: 0...59,
            zeroPad: true,
            label: "Minute",
            identifier: "schedule-minute"
        )
        super.init(frame: .zero)
        dismiss = { [weak self] in if self?.dismissDisabled == false { close() } }
        setAccessibilityIdentifier("schedule-message-dialog")

        var rows: [NSView] = [heading]
        if let theirs = initialMenu.recipientTimeLabel {
            let pill = AppKitScheduleSegmentedPill(options: [initialMenu.yourTimeLabel, theirs],
                                                   selectedIndex: recipientTime ? 1 : 0,
                                                   height: 32, fontSize: 12,
                                                   cornerRadius: CaperTheme.Radius.pill) { [weak self] idx in
                self?.switchZone(toRecipient: idx == 1)
            }
            pill.setAccessibilityIdentifier("schedule-zone-switch")
            zoneSwitch = pill
            rows.append(pill)
        }

        calendarView.onSelect = { [weak self] day in
            guard let self else { return }
            self.selectedDay = day
            self.error.isHidden = true
            self.render()
        }
        rows.append(calendarView)

        let divider = AppKitKit.divider()
        rows.append(divider)

        // Single horizontal Time row: "Time" on left, centered [HH] : [MM] [AM|PM] on right.
        let timeTitle = AppKitKit.label("Time", size: 13, weight: .semibold)
        let colon = AppKitKit.label(":", size: 14, weight: .bold, color: AppKitKit.muted)
        let timeSpacer = NSView(); timeSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        var timeViews: [NSView] = [timeTitle, timeSpacer, hourField, colon, minuteField]
        if !is24h {
            let period = AppKitScheduleSegmentedPill(options: ["AM", "PM"],
                                                     selectedIndex: startHour >= 12 ? 1 : 0,
                                                     height: 36, fontSize: 12,
                                                     cornerRadius: CaperTheme.Radius.control) { [weak self] idx in
                guard let self else { return }
                let wantPm = idx == 1
                if (self.hour24 >= 12) != wantPm {
                    self.hour24 = (self.hour24 + 12) % 24
                    self.error.isHidden = true
                    self.render()
                }
            }
            period.widthAnchor.constraint(equalToConstant: 82).isActive = true
            period.setAccessibilityLabel("AM or PM")
            periodSwitch = period
            timeViews.append(period)
        }
        let timeRow = NSStackView(views: timeViews)
        timeRow.orientation = .horizontal; timeRow.alignment = .centerY; timeRow.spacing = 6
        timeRow.translatesAutoresizingMaskIntoConstraints = false
        if let periodSwitch { timeRow.setCustomSpacing(10, after: minuteField); _ = periodSwitch }

        hourField.onValueChanged = { [weak self] value in
            guard let self else { return }
            if self.is24h {
                self.hour24 = value
            } else {
                let pm = self.hour24 >= 12
                self.hour24 = (value % 12) + (pm ? 12 : 0)
            }
            self.error.isHidden = true
            self.render()
        }
        hourField.onStep = { [weak self] delta in
            guard let self else { return }
            self.hour24 = (self.hour24 + delta + 24) % 24
            self.syncTimeFields()
            self.error.isHidden = true
            self.render()
        }
        hourField.onSubmit = { [weak self] in self?.run() }

        minuteField.onValueChanged = { [weak self] value in
            guard let self else { return }
            self.minuteValue = value
            self.error.isHidden = true
            self.render()
        }
        minuteField.onStep = { [weak self] delta in
            guard let self else { return }
            self.minuteValue = (self.minuteValue + delta + 60) % 60
            self.syncTimeFields()
            self.error.isHidden = true
            self.render()
        }
        minuteField.onSubmit = { [weak self] in self?.run() }

        error.isHidden = true
        rows += [timeRow, localsCard, fallbackNotice, error]

        cancel = AppKitKitButton("Cancel") { [weak self] in if self?.dismissDisabled == false { close() } }
        cancel.keyEquivalent = "\u{1b}"
        submit = AppKitKitButton(actionTitle, kind: .primary) { [weak self] in self?.run() }
        submit.setAccessibilityIdentifier("schedule-message-submit")
        let btnSpacer = NSView(); btnSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let buttons = NSStackView(views: [btnSpacer, cancel, submit]); buttons.orientation = .horizontal; buttons.spacing = 8
        rows.append(buttons)

        let body = AppKitKit.stack(rows, spacing: 14)
        for row in rows { AppKitKit.fillWidth(row, of: body) }
        addSubview(header); addSubview(body)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: leadingAnchor), header.trailingAnchor.constraint(equalTo: trailingAnchor),
            header.topAnchor.constraint(equalTo: topAnchor),
            body.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 20),
            body.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -20),
            body.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 16),
            body.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -20),
        ])
        zoneChanged()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func menu() -> ScheduleMenu {
        ScheduleMenu.build(now: Date(), viewer: .current, zones: target.zones(), recipientTime: recipientTime)
    }

    private func syncTimeFields() {
        hourField.numericValue = is24h ? hour24 : (hour24 % 12 == 0 ? 12 : hour24 % 12)
        minuteField.numericValue = minuteValue
        periodSwitch?.selectedIndex = hour24 >= 12 ? 1 : 0
    }

    private func pickedDate(in zone: TimeZone) -> Date {
        let cal = ScheduleTime.calendar(zone)
        var comps = DateComponents()
        comps.year = selectedDay.year
        comps.month = selectedDay.month
        comps.day = selectedDay.day
        comps.hour = hour24
        comps.minute = minuteValue
        comps.second = 0
        return ScheduleActions.minute(cal.date(from: comps) ?? Date())
    }

    private func switchZone(toRecipient: Bool) {
        let oldZone = menu().zone
        let moment = pickedDate(in: oldZone)
        recipientTime = toRecipient
        target.setRecipientTime(recipientTime)
        let newZone = menu().zone
        let comps = ScheduleTime.calendar(newZone).dateComponents([.year, .month, .day, .hour, .minute], from: moment)
        selectedDay = ScheduleDay(year: comps.year ?? selectedDay.year, month: comps.month ?? selectedDay.month, day: comps.day ?? selectedDay.day)
        hour24 = comps.hour ?? hour24
        minuteValue = comps.minute ?? minuteValue
        syncTimeFields()
        zoneChanged()
    }

    private func zoneChanged() {
        let current = menu(), now = Date()
        let today = ScheduleDay.from(now, in: current.zone)
        let maxDay = ScheduleDay.from(ScheduleTime.latest(from: now), in: current.zone)
        calendarView.updateBounds(today: today, minDay: today, maxDay: maxDay)
        calendarView.selected = selectedDay
        heading.stringValue = current.heading ?? ""; heading.isHidden = current.heading == nil
        render()
    }

    private func render() {
        let current = menu()
        let moment = pickedDate(in: current.zone)
        let entries = current.localTimes(for: moment, viewer: .current)
        if entries.isEmpty {
            localsCard.isHidden = true
            fallbackNotice.stringValue = current.notice ?? ""
            fallbackNotice.isHidden = current.notice == nil
        } else {
            localsCard.isHidden = false
            fallbackNotice.isHidden = true
            let title: String
            let badge: String?
            let extra: Int
            if current.recipientZone != nil {
                title = current.usesRecipientZone ? "Your local time" : "Their local time"
                badge = nil
                extra = 0
            } else {
                title = "Local time for others"
                badge = current.otherZoneCount >= 2 ? "\(current.otherZoneCount) other time zones" : nil
                extra = max(0, current.otherZoneCount - entries.count)
            }
            localsCard.update(title: title, countBadge: badge, entries: entries, extraZones: extra)
        }
        submit.title = dismissDisabled ? (message == nil ? "Scheduling…" : "Saving…") : actionTitle
        submit.isEnabled = !dismissDisabled; cancel.isEnabled = !dismissDisabled; header.close.isEnabled = !dismissDisabled
    }

    private func run() {
        guard !dismissDisabled else { return }
        window?.makeFirstResponder(nil)
        let zone = menu().zone
        let date = pickedDate(in: zone)
        if let problem = ScheduleTime.problem(date, now: Date()) { show(problem); return }
        dismissDisabled = true; error.isHidden = true; render()
        Task { [weak self, target, close] in
            do {
                try await target.schedule(date, zone)
                self?.dismissDisabled = false
                close()
            } catch {
                self?.dismissDisabled = false
                self?.show(FriendlyError.message(for: error))
            }
        }
    }

    private func show(_ problem: String) {
        error.stringValue = problem; error.isHidden = false
        render()
    }
}

/// The list under the scheduled bar (see `UIKitSchedule.listRows`): each
/// message's context, its text on up to two lines, when it sends or why it
/// was not sent, then Send now, Reschedule, Edit and Delete. As tall as its
/// rows up to `cap`, then it scrolls.
@MainActor public final class AppKitScheduledList: NSView {
    private let chat: ChatModel
    private let stack = AppKitKit.stack([], spacing: 12)
    private let document = AppKitKitFlippedView()
    private let scroll = NSScrollView()
    private var stackWidth: NSLayoutConstraint!
    private var wrapping: [NSTextField] = []
    private var signature: [String] = []
    private let cap: CGFloat = 220
    public override var isFlipped: Bool { true }

    public init(chat: ChatModel) {
        self.chat = chat
        super.init(frame: .zero)
        setAccessibilityIdentifier("scheduled-messages-list")
        scroll.drawsBackground = false; scroll.hasVerticalScroller = true; scroll.autohidesScrollers = true
        scroll.documentView = document
        document.addSubview(stack)
        let width = stack.widthAnchor.constraint(equalToConstant: 1); stackWidth = width
        NSLayoutConstraint.activate([
            width, stack.leadingAnchor.constraint(equalTo: document.leadingAnchor), stack.topAnchor.constraint(equalTo: document.topAnchor),
        ])
        addSubview(scroll)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        scroll.frame = bounds
    }

    /// Rebuilds the rows when what they show changed; true when it did.
    @discardableResult public func update() -> Bool {
        let now = Date(), zone = TimeZone.current, list = chat.scheduledHere
        let next = ScheduleActions.signature(list, now: now, zone: zone)
        guard next != signature else { return false }
        signature = next
        stack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        wrapping = []
        for message in list {
            let row = self.row(message, now: now, zone: zone)
            stack.addArrangedSubview(row)
            AppKitKit.fillWidth(row, of: stack)
        }
        return true
    }

    /// The rows' height at `width`, up to `cap`.
    public func height(for width: CGFloat) -> CGFloat {
        guard !signature.isEmpty else { return 0 }
        let width = max(1, width)
        stackWidth.constant = width
        for label in wrapping { label.preferredMaxLayoutWidth = width }
        stack.layoutSubtreeIfNeeded()
        let height = ceil(stack.fittingSize.height)
        document.setFrameSize(NSSize(width: width, height: height))
        return min(height, cap)
    }

    private func row(_ message: ScheduledMessage, now: Date, zone: TimeZone) -> NSView {
        var lines: [NSView] = []
        if let context = ScheduleTime.rowContext(message) {
            lines.append(AppKitKit.label(context, size: 11, weight: .bold, color: AppKitKit.muted, wraps: false))
        }
        if let text = ScheduleTime.rowText(message) {
            let label = AppKitKit.label(text, size: 13)
            label.maximumNumberOfLines = 2
            label.lineBreakMode = .byWordWrapping
            label.cell?.truncatesLastVisibleLine = true
            wrapping.append(label); lines.append(label)
        }
        let detail = AppKitKit.label(ScheduleTime.rowDetail(message, now: now, in: zone), size: 11,
                                     color: message.isFailed ? AppKitKit.error : AppKitKit.muted)
        wrapping.append(detail); lines.append(detail)
        let buttons = NSStackView(views: [
            AppKitKitButton("Send now", kind: .plain) { [weak self] in self?.sendNow(message) },
            AppKitKitButton("Reschedule", kind: .plain) { [weak self] in self?.reschedule(message) },
            AppKitKitButton("Edit", kind: .plain) { [weak self] in self?.edit(message) },
            AppKitKitButton("Delete", kind: .plain) { [weak self] in self?.delete(message) },
        ])
        buttons.orientation = .horizontal; buttons.spacing = 4
        let row = AppKitKit.stack(lines + [buttons as NSView], spacing: 2)
        row.setAccessibilityIdentifier("scheduled-message-row")
        for line in lines { AppKitKit.fillWidth(line, of: row) }
        return row
    }

    private func sendNow(_ message: ScheduledMessage) {
        let chat = self.chat
        ScheduleActions.sendNow(chat, message) { [weak self] notice in
            guard let self else { return }
            AppKitSchedule.presentSendNow(chat: chat, message: message, notice: notice, in: self)
        }
    }

    private func reschedule(_ message: ScheduledMessage) {
        let chat = self.chat
        Task { @MainActor [weak self] in
            await chat.loadConversationTimeZones()
            guard let self else { return }
            AppKitSchedule.presentCustomTime(chat: chat, rescheduling: message, in: self)
        }
    }

    private func edit(_ message: ScheduledMessage) { AppKitSchedule.presentEdit(chat: chat, message: message, in: self) }
    private func delete(_ message: ScheduledMessage) { AppKitSchedule.presentDelete(chat: chat, message: message, in: self) }
}

/// Edit on the Mac (see `UIKitScheduledEditDialog`): the text in a field with
/// Cancel and Save. Return saves and Escape cancels; it keeps its time.
@MainActor final class AppKitScheduledEditDialog: NSView, AppKitDialogContent {
    private let chat: ChatModel
    private let message: ScheduledMessage
    private let draft: ScheduledEditDraft
    private let close: () -> Void
    private let header: AppKitDialogHeader
    private var composer: NativeDialogComposer!
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var cancel: AppKitKitButton!
    private var save: AppKitKitButton!
    private var focused = false
    private(set) var dismissDisabled = false

    init(chat: ChatModel, message: ScheduledMessage, close: @escaping () -> Void) {
        let draft = ScheduledEditDraft(message.text)
        self.chat = chat; self.message = message; self.draft = draft; self.close = close
        var dismiss: () -> Void = {}
        header = AppKitDialogHeader(title: ScheduleActions.editTitle, detail: ScheduleActions.editDetail) { dismiss() }
        super.init(frame: .zero)
        dismiss = { [weak self] in if self?.dismissDisabled == false { close() } }
        setAccessibilityIdentifier("scheduled-edit-dialog")
        let composer = NativeDialogComposer(text: Binding(get: { draft.text }, set: { draft.text = $0 }), placeholder: "Message",
                                            identifier: "scheduled-edit-text", height: 120, submit: { [weak self] in self?.run() })
        self.composer = composer
        draft.changed = { [weak self] in self?.render() }
        cancel = AppKitKitButton("Cancel") { [weak self] in if self?.dismissDisabled == false { close() } }
        cancel.keyEquivalent = "\u{1b}"
        save = AppKitKitButton("Save", kind: .primary) { [weak self] in self?.run() }
        save.setAccessibilityIdentifier("scheduled-edit-save")
        error.isHidden = true
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let buttons = NSStackView(views: [spacer, cancel, save]); buttons.orientation = .horizontal; buttons.spacing = 8
        let body = AppKitKit.stack([composer, error, buttons], spacing: 12)
        for row in [composer, error, buttons] as [NSView] { AppKitKit.fillWidth(row, of: body) }
        addSubview(header); addSubview(body)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: leadingAnchor), header.trailingAnchor.constraint(equalTo: trailingAnchor),
            header.topAnchor.constraint(equalTo: topAnchor),
            body.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            body.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            body.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 22),
            body.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -22),
        ])
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil, !focused else { return }
        focused = true
        DispatchQueue.main.async { [weak self] in self?.composer.focus() }
    }

    private func render() {
        save.isEnabled = !dismissDisabled && message.canSave(text: draft.text)
        save.title = dismissDisabled ? "Saving…" : "Save"
        cancel.isEnabled = !dismissDisabled; header.close.isEnabled = !dismissDisabled
    }

    private func run() {
        guard !dismissDisabled, message.canSave(text: draft.text) else { return }
        dismissDisabled = true; error.isHidden = true; composer.update(editable: false); render()
        let text = draft.text
        Task { [weak self, chat, message, close] in
            do {
                try await chat.editScheduled(message, text: text)
                self?.dismissDisabled = false
                close()
            } catch {
                self?.dismissDisabled = false
                self?.error.stringValue = FriendlyError.message(for: error)
                self?.error.isHidden = false
                self?.composer.update(editable: true)
                self?.render()
            }
        }
    }
}
#endif
