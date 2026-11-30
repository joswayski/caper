import Foundation
#if os(iOS)
import SwiftUI
import UIKit
#elseif os(macOS)
import AppKit
#endif

// Scheduled messages' native surfaces (docs/media.md, "Scheduled messages >
// Clients"): the clock button's Schedule message menu, the list behind the bar
// above the composer, the custom time dialog and Delete's confirmation. The
// rules and wording come from `ScheduleTime`, `ScheduleMenu` and `ChatModel`.

@MainActor enum ScheduleActions {
    /// Runs one list action; a refusal shows where the conversation's errors do.
    static func run(_ chat: ChatModel, _ work: @escaping () async throws -> Void) {
        Task { @MainActor in
            do { try await work() } catch { chat.error = FriendlyError.message(for: error) }
        }
    }

    /// Whether a rescheduled message was picked in the DM recipient's zone, so the dialog starts there.
    static func recipientTime(target: ScheduleTarget, rescheduling message: ScheduledMessage?) -> Bool {
        guard let message else { return target.recipientTime() }
        let zones = ScheduleMenu.build(now: Date(), viewer: .current, zones: target.zones(), recipientTime: true)
        return zones.recipientZone?.identifier == message.timeZone
    }

    static let deleteTitle = "Delete scheduled message?"
    static let deleteDetail = "It won’t be sent."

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

    /// The bar's list: a row per message (a reply or forward's context, its
    /// text or file count, then when it sends or why it was not sent) with
    /// Send now, Reschedule, Edit and Delete.
    public static func listMenu(chat: ChatModel, reschedule: @escaping (ScheduledMessage) -> Void,
                                delete: @escaping (ScheduledMessage) -> Void) -> [UIMenuElement] {
        let now = Date(), zone = TimeZone.current
        return chat.scheduledHere.map { message -> UIMenuElement in
            var actions: [UIMenuElement] = [
                UIAction(title: "Send now", image: UIImage(systemName: "paperplane")) { _ in
                    ScheduleActions.run(chat) { try await chat.sendScheduledNow(message) }
                },
                UIAction(title: "Reschedule", image: UIImage(systemName: "clock")) { _ in reschedule(message) },
            ]
            if chat.canEditScheduled(message) {
                actions.append(UIAction(title: "Edit", image: UIImage(systemName: "pencil")) { _ in
                    ScheduleActions.run(chat) { try await chat.editScheduled(message) }
                })
            }
            actions.append(UIAction(title: "Delete", image: UIImage(systemName: "trash"), attributes: .destructive) { _ in delete(message) })
            // A reply or forward's context heads the row, its text under it.
            let heading = ScheduleTime.rowHeading(message)
            let row = UIMenu(title: heading.title, children: actions)
            let detail = ScheduleTime.rowDetail(message, now: now, in: zone)
            row.subtitle = heading.preview.map { "\($0)\n\(detail)" } ?? detail
            return row
        }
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
        let confirmation = UIKitConfirmationDialog(title: ScheduleActions.deleteTitle, detail: ScheduleActions.deleteDetail, action: "Delete",
                                                   pendingLabel: "Deleting…",
                                                   close: { [weak presenter] in presenter?.presentedViewController?.dismiss(animated: false) },
                                                   perform: { try await chat.deleteScheduled(message) })
        UIKitHosting.sheet(confirmation, background: CaperTheme.surface)
        presenter.present(confirmation, animated: false)
    }
}

/// Schedule message: the zone's long name, a DM recipient's time and the
/// Your time / their time switch, the spread notice, a date and time, then
/// Cancel and Schedule message. A past time is refused in place.
@MainActor final class UIKitScheduleDialog: UIKitMessageDialog {
    private let target: ScheduleTarget
    private let message: ScheduledMessage?
    private var recipientTime: Bool
    private let picker = UIDatePicker()
    private let zoneLabel = UIKitMessageDialog.label("")
    private let heading = UIKitMessageDialog.label("", size: 13, bold: true)
    private let notice = UIKitMessageDialog.label("")
    private let other = UIKitMessageDialog.label("")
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
        zoneLabel.textColor = CaperTheme.UI.muted
        notice.textColor = CaperTheme.UI.muted
        other.textColor = CaperTheme.UI.muted
        body.addArrangedSubview(zoneLabel)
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
        body.addArrangedSubview(notice)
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
        body.addArrangedSubview(other)
        body.addArrangedSubview(status)
        let cancel = Self.button("Cancel") { [weak self] in if self?.pending == false { self?.close() } }
        let submit = Self.button(actionTitle, primary: true) { [weak self] in self?.run() }
        submit.accessibilityIdentifier = "schedule-message-submit"
        self.submit = submit
        let actions = UIStackView(arrangedSubviews: [cancel, submit]); actions.spacing = 8
        body.addArrangedSubview(actions)
        zoneChanged()
    }

    /// The picked zone drives the picker, its subtitle and the other side's time.
    private func zoneChanged() {
        let current = menu()
        picker.timeZone = current.zone
        zoneLabel.text = ScheduleTime.zoneSubtitle(current.zone, at: picker.date)
        heading.text = current.heading; heading.isHidden = current.heading == nil
        notice.text = current.notice; notice.isHidden = current.notice == nil
        render()
    }

    override func render() {
        let side = menu().otherSide(ScheduleActions.minute(picker.date), viewer: .current)
        other.text = side; other.isHidden = side == nil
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
        if let notice = menu.notice { items.append(.note(notice)) }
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
        items.append(.action("Custom time…", identifier: "schedule-custom-time", custom))
        return items
    }

    /// The bar's list (see `UIKitSchedule.listMenu`).
    public static func listItems(chat: ChatModel, reschedule: @escaping (ScheduledMessage) -> Void,
                                 delete: @escaping (ScheduledMessage) -> Void) -> [CaperMenuItem] {
        let now = Date(), zone = TimeZone.current
        return chat.scheduledHere.map { message -> CaperMenuItem in
            var actions: [CaperMenuItem] = [.note(ScheduleTime.rowDetail(message, now: now, in: zone))]
            actions.append(.action("Send now") { ScheduleActions.run(chat) { try await chat.sendScheduledNow(message) } })
            actions.append(.action("Reschedule") { reschedule(message) })
            if chat.canEditScheduled(message) {
                actions.append(.action("Edit") { ScheduleActions.run(chat) { try await chat.editScheduled(message) } })
            }
            actions.append(.action("Delete", destructive: true) { delete(message) })
            // A reply or forward's context heads the row, its text under it.
            let heading = ScheduleTime.rowHeading(message)
            return CaperMenuItem(title: heading.title, detail: heading.preview, kind: .submenu(actions))
        }
    }

    /// Custom time… (or Reschedule for `message`) as a sheet on `parent`'s window.
    public static func presentCustomTime(chat: ChatModel, rescheduling message: ScheduledMessage? = nil, in parent: NSView) {
        let target: ScheduleTarget = if let message { .rescheduling(message, chat: chat) } else { .composer(chat) }
        presentCustomTime(target: target, rescheduling: message, in: parent)
    }

    /// Custom time… for any target, such as the forward picker's forward.
    static func presentCustomTime(target: ScheduleTarget, rescheduling message: ScheduledMessage? = nil, in parent: NSView) {
        present(in: parent, width: 420) { close in AppKitScheduleDialog(target: target, message: message, close: close) }
    }

    /// Delete asks first.
    public static func presentDelete(chat: ChatModel, message: ScheduledMessage, in parent: NSView) {
        present(in: parent, width: 500) { close in
            AppKitConfirmationDialog(title: ScheduleActions.deleteTitle, detail: ScheduleActions.deleteDetail, action: "Delete",
                                     close: close, perform: { try await chat.deleteScheduled(message) })
        }
    }

    /// As the workspace's confirmations: a sheet sized to its content, starting on its initial focus.
    private static func present(in parent: NSView, width: CGFloat, _ make: (@escaping () -> Void) -> AppKitDialogContent) {
        guard let window = parent.window, window.attachedSheet == nil else { return }
        let sheet = NSWindow()
        let content = make({ [weak sheet] in
            guard let sheet else { return }
            sheet.sheetParent?.endSheet(sheet); sheet.orderOut(nil)
        })
        let fitted = min(width, max(1, window.contentLayoutRect.width - 32))
        content.widthAnchor.constraint(equalToConstant: fitted).isActive = true
        sheet.contentView = content; content.layoutSubtreeIfNeeded()
        sheet.setContentSize(NSSize(width: fitted, height: ceil(content.fittingSize.height)))
        sheet.initialFirstResponder = content.initialFocus
        window.beginSheet(sheet)
        if let focus = content.initialFocus { sheet.makeFirstResponder(focus) }
    }
}

/// A labelled input as web's `.chat-schedule-fields`: a caption over a
/// bordered field holding a text-style date picker, in place of AppKit's
/// bezeled calendar and stepper.
@MainActor private final class AppKitScheduleField: NSStackView {
    private let picker: NSDatePicker
    private let box = NSView()
    private var themeObserver: NSObjectProtocol?

    init(_ caption: String, picker: NSDatePicker, elements: NSDatePicker.ElementFlags, accessory: NSView? = nil) {
        self.picker = picker
        super.init(frame: .zero)
        orientation = .vertical; alignment = .leading; spacing = 6
        translatesAutoresizingMaskIntoConstraints = false
        picker.datePickerStyle = .textField
        picker.datePickerElements = elements
        picker.isBezeled = false; picker.isBordered = false; picker.drawsBackground = false
        picker.focusRingType = .none
        picker.font = AppKitKit.font(14, weight: .medium)
        picker.setAccessibilityLabel(caption)
        picker.translatesAutoresizingMaskIntoConstraints = false
        box.wantsLayer = true
        box.layer?.cornerRadius = CaperTheme.Radius.control; box.layer?.borderWidth = 1
        box.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(picker)
        var constraints = [
            box.heightAnchor.constraint(equalToConstant: 42),
            picker.leadingAnchor.constraint(equalTo: box.leadingAnchor, constant: 10),
            picker.centerYAnchor.constraint(equalTo: box.centerYAnchor),
        ]
        if let accessory {
            accessory.translatesAutoresizingMaskIntoConstraints = false
            box.addSubview(accessory)
            constraints += [
                accessory.trailingAnchor.constraint(equalTo: box.trailingAnchor, constant: -10),
                accessory.centerYAnchor.constraint(equalTo: box.centerYAnchor),
                picker.trailingAnchor.constraint(lessThanOrEqualTo: accessory.leadingAnchor, constant: -6),
            ]
        } else {
            constraints.append(picker.trailingAnchor.constraint(lessThanOrEqualTo: box.trailingAnchor, constant: -10))
        }
        NSLayoutConstraint.activate(constraints)
        let label = AppKitKit.label(caption, size: 12, color: AppKitKit.muted)
        label.setAccessibilityElement(false)
        addArrangedSubview(label); addArrangedSubview(box)
        AppKitKit.fillWidth(box, of: self)
        applyTheme()
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyTheme() }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
    }

    private func applyTheme() {
        picker.textColor = AppKitKit.text
        box.layer?.backgroundColor = AppKitKit.composer.cgColor
        box.layer?.borderColor = AppKitKit.border.cgColor
    }
}

/// Schedule message on the Mac (see `UIKitScheduleDialog`): Date and Time
/// fields side by side as on web, in the picked zone, with a month calendar
/// in a popover from the date field.
@MainActor final class AppKitScheduleDialog: NSView, AppKitDialogContent {
    private let target: ScheduleTarget
    private let message: ScheduledMessage?
    private let close: () -> Void
    private let header: AppKitDialogHeader
    private var recipientTime: Bool
    private let day = NSDatePicker()
    private let clock = NSDatePicker()
    private let calendar = NSDatePicker()
    private var calendarPopover: NSPopover?
    private let heading = AppKitKit.label("", size: 13, weight: .bold)
    private let notice = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let other = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var cancel: AppKitKitButton!
    private var submit: AppKitKitButton!
    private(set) var dismissDisabled = false
    var initialFocus: NSView? { clock }
    private var actionTitle: String { message == nil ? "Schedule message" : "Reschedule" }

    init(target: ScheduleTarget, message: ScheduledMessage?, close: @escaping () -> Void) {
        self.target = target; self.message = message; self.close = close
        recipientTime = ScheduleActions.recipientTime(target: target, rescheduling: message)
        var dismiss: () -> Void = {}
        header = AppKitDialogHeader(title: message == nil ? "Schedule message" : "Reschedule message", detail: " ") { dismiss() }
        super.init(frame: .zero)
        dismiss = { [weak self] in if self?.dismissDisabled == false { close() } }
        setAccessibilityIdentifier("schedule-message-dialog")
        let current = menu()
        var rows: [NSView] = [heading]
        if let theirs = current.recipientTimeLabel {
            let control = NSSegmentedControl(labels: [current.yourTimeLabel, theirs], trackingMode: .selectOne,
                                             target: self, action: #selector(zoneSwitched(_:)))
            control.selectedSegment = recipientTime ? 1 : 0
            control.setAccessibilityIdentifier("schedule-zone-switch")
            rows.append(control)
        }
        let now = Date()
        let start = message?.sendDate.flatMap { $0 > now ? $0 : nil }
            ?? ScheduleTime.time(hour: 9, daysAfter: 1, from: now, in: current.zone) ?? now.addingTimeInterval(3600)
        let pick = NSButton(image: NSImage(systemSymbolName: "calendar", accessibilityDescription: "Choose a date") ?? NSImage(),
                            target: self, action: #selector(showCalendar(_:)))
        pick.isBordered = false
        pick.contentTintColor = AppKitKit.muted
        pick.setAccessibilityIdentifier("schedule-calendar")
        let dateField = AppKitScheduleField("Date", picker: day, elements: .yearMonthDay, accessory: pick)
        let timeField = AppKitScheduleField("Time", picker: clock, elements: .hourMinute)
        day.setAccessibilityIdentifier("schedule-date")
        clock.setAccessibilityIdentifier("schedule-time")
        // The reader's 12- or 24-hour clock; Automatic keeps the system's.
        if CaperDates.timeFormat != .auto { clock.locale = CaperDates.clockLocale() }
        calendar.datePickerStyle = .clockAndCalendar
        calendar.datePickerElements = .yearMonthDay
        calendar.isBezeled = false; calendar.isBordered = false; calendar.drawsBackground = false
        calendar.setAccessibilityLabel("Date")
        calendar.target = self; calendar.action = #selector(calendarPicked(_:))
        for picker in [day, clock] {
            picker.dateValue = start
            picker.target = self; picker.action = #selector(pickerChanged(_:))
        }
        // Date takes three fifths of the row and Time two, as web's grid.
        let fields = NSStackView(views: [dateField, timeField])
        fields.orientation = .horizontal; fields.alignment = .top; fields.spacing = 10; fields.distribution = .fill
        fields.translatesAutoresizingMaskIntoConstraints = false
        dateField.widthAnchor.constraint(equalTo: timeField.widthAnchor, multiplier: 1.5).isActive = true
        error.isHidden = true
        rows += [fields, other, notice, error]
        cancel = AppKitKitButton("Cancel") { [weak self] in if self?.dismissDisabled == false { close() } }
        cancel.keyEquivalent = "\u{1b}"
        submit = AppKitKitButton(actionTitle, kind: .primary) { [weak self] in self?.run() }
        submit.setAccessibilityIdentifier("schedule-message-submit")
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let buttons = NSStackView(views: [spacer, cancel, submit]); buttons.orientation = .horizontal; buttons.spacing = 8
        rows.append(buttons)
        let body = AppKitKit.stack(rows, spacing: 12)
        for row in [heading, fields, other, notice, error, buttons] { AppKitKit.fillWidth(row, of: body) }
        addSubview(header); addSubview(body)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: leadingAnchor), header.trailingAnchor.constraint(equalTo: trailingAnchor),
            header.topAnchor.constraint(equalTo: topAnchor),
            body.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            body.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            body.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 22),
            body.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -22),
        ])
        zoneChanged()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func menu() -> ScheduleMenu {
        ScheduleMenu.build(now: Date(), viewer: .current, zones: target.zones(), recipientTime: recipientTime)
    }

    /// The date from the calendar and the time from the field, in the picked zone.
    private var picked: Date {
        ScheduleActions.minute(ScheduleTime.combine(day: day.dateValue, time: clock.dateValue, in: menu().zone) ?? clock.dateValue)
    }

    @objc private func zoneSwitched(_ sender: NSSegmentedControl) {
        // The same moment, shown in the other zone.
        let date = picked
        recipientTime = sender.selectedSegment == 1
        target.setRecipientTime(recipientTime)
        zoneChanged()
        day.dateValue = date; clock.dateValue = date
        render()
    }

    @objc private func pickerChanged(_ sender: NSDatePicker) {
        error.isHidden = true
        render()
    }

    /// The month calendar, in a popover under the date field's button.
    @objc private func showCalendar(_ sender: NSButton) {
        if calendarPopover?.isShown == true { calendarPopover?.close(); return }
        calendar.dateValue = day.dateValue
        calendar.removeFromSuperview()
        calendar.translatesAutoresizingMaskIntoConstraints = false
        let holder = NSView()
        holder.addSubview(calendar)
        NSLayoutConstraint.activate([
            calendar.leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: 10),
            calendar.trailingAnchor.constraint(equalTo: holder.trailingAnchor, constant: -10),
            calendar.topAnchor.constraint(equalTo: holder.topAnchor, constant: 10),
            calendar.bottomAnchor.constraint(equalTo: holder.bottomAnchor, constant: -10),
        ])
        let controller = NSViewController()
        controller.view = holder
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = controller
        popover.show(relativeTo: sender.bounds, of: sender, preferredEdge: .maxY)
        calendarPopover = popover
    }

    /// A day picked (or the month stepped) in the calendar fills the date field.
    @objc private func calendarPicked(_ sender: NSDatePicker) {
        day.dateValue = sender.dateValue
        pickerChanged(day)
    }

    private func zoneChanged() {
        let current = menu(), now = Date()
        for picker in [day, clock, calendar] { picker.timeZone = current.zone }
        for picker in [day, calendar] {
            picker.minDate = ScheduleTime.calendar(current.zone).startOfDay(for: now)
            picker.maxDate = ScheduleTime.latest(from: now)
        }
        header.detailLabel?.stringValue = ScheduleTime.zoneSubtitle(current.zone, at: picked)
        heading.stringValue = current.heading ?? ""; heading.isHidden = current.heading == nil
        notice.stringValue = current.notice ?? ""; notice.isHidden = current.notice == nil
        render()
    }

    private func render() {
        let side = menu().otherSide(picked, viewer: .current)
        other.stringValue = side ?? ""; other.isHidden = side == nil
        submit.title = dismissDisabled ? (message == nil ? "Scheduling…" : "Saving…") : actionTitle
        submit.isEnabled = !dismissDisabled; cancel.isEnabled = !dismissDisabled; header.close.isEnabled = !dismissDisabled
    }

    private func run() {
        guard !dismissDisabled else { return }
        let date = picked, zone = menu().zone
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
#endif
