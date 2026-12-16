import Foundation
import Observation

// Space settings' Roles and Audit log sections, Channel settings' Permissions
// section and the member Roles checkboxes (docs/media.md, "Space
// permissions"). Each shares one state object between the AppKit and UIKit
// views below. Controls follow the bits the API sends; the server checks
// every change again (hierarchy, bits you hold).

/// Space settings' Roles: highest first, `@everyone` last. Roles below your
/// highest (the owner: all) are editable; the rest show read-only.
@MainActor @Observable final class NativeSpaceRoles {
    static let heading = "Roles"
    static let guidance = "Roles give people permissions in this space. You can change only roles below your highest role."
    static let nameLimit = 100

    let model: AppModel
    private let spaceID: String?
    private let epoch: Int
    var pending = false
    var error: String?
    /// The role open in the editor, by id.
    var editingID: String?
    var name = ""
    var color: Int?
    var bits: Int64 = 0
    init(model: AppModel) { self.model = model; spaceID = model.detail?.space.id; epoch = model.accountEpoch }

    var live: Bool {
        model.accountEpoch == epoch && model.detail?.space.id == spaceID
            && (model.can(Permission.manageRoles) || model.can(Permission.viewSettings))
    }
    var canManage: Bool { model.can(Permission.manageRoles) }
    var roles: [SpaceRole] { model.detail?.orderedRoles ?? [] }
    var editing: SpaceRole? { editingID.flatMap { id in roles.first { $0.id == id } } }
    func editable(_ role: SpaceRole) -> Bool { model.canEdit(role: role) }
    func memberCount(_ role: SpaceRole) -> Int? { model.detail?.memberCount(of: role) }
    /// "3 members", or nil when the roster is paged.
    func countLabel(_ role: SpaceRole) -> String? { memberCount(role).map { $0 == 1 ? "1 member" : "\($0) members" } }

    var dirty: Bool {
        guard let role = editing else { return false }
        return (!role.everyone && (name != role.name || color != role.color)) || bits != role.bits
    }
    var nameError: String? {
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if clean.isEmpty { return "Enter a role name." }
        return clean.count > Self.nameLimit ? "Use \(Self.nameLimit) characters or fewer." : nil
    }
    var canSave: Bool { live && !pending && dirty && editing.map(editable) == true && (editing?.everyone == true || nameError == nil) }

    func load() async { await model.loadViewerRoles() }

    func open(_ role: SpaceRole) {
        guard !pending else { return }
        editingID = role.id; name = role.name; color = role.color; bits = role.bits; error = nil
    }
    func closeEditor() { guard !pending else { return }; editingID = nil; error = nil }

    /// A toggle you may flip: an editable role, and a bit you hold yourself.
    func canToggle(_ permission: Int64) -> Bool {
        live && !pending && editing.map(editable) == true && model.canGrant(permission)
    }
    func set(_ permission: Int64, on: Bool) {
        guard canToggle(permission) else { return }
        bits = on ? bits | permission : bits & ~permission
    }

    /// A new role from `template` (nil: a blank one), opened for editing.
    func create(template: RoleTemplate?) {
        run { [self] in
            let role = try await model.createRole(name: template == nil ? "New role" : "", color: nil, permissions: nil, template: template?.key)
            open(role)
        }
    }
    func save() {
        guard canSave, let role = editing else { return }
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines), color = color, bits = bits
        run { [self] in
            let saved = try await model.updateRole(role, name: !role.everyone && name != role.name ? name : nil,
                                                   color: !role.everyone && color != role.color ? .some(color) : nil,
                                                   permissions: bits != role.bits ? bits : nil)
            if editingID == saved.id { self.name = saved.name; self.color = saved.color; self.bits = saved.bits }
        }
    }
    /// The confirmation's action.
    func delete(_ role: SpaceRole) async throws {
        guard live, editable(role), !role.everyone else { throw CancellationError() }
        try await model.deleteRole(role)
        if editingID == role.id { editingID = nil }
    }

    /// Up (-1) or down (+1) past a neighbour; both must be below your rank.
    func canMove(_ role: SpaceRole, by step: Int) -> Bool {
        let ordered = roles.filter { !$0.everyone }
        guard live, !pending, canManage, !role.everyone, let index = ordered.firstIndex(where: { $0.id == role.id }),
              ordered.indices.contains(index + step) else { return false }
        return editable(role) && editable(ordered[index + step])
    }
    func move(_ role: SpaceRole, by step: Int) {
        guard canMove(role, by: step) else { return }
        var ids = roles.filter { !$0.everyone }.map(\.id)
        guard let index = ids.firstIndex(of: role.id) else { return }
        ids.swapAt(index, index + step)
        run { [self] in try await model.reorderRoles(ids) }
    }

    func run(_ perform: @escaping () async throws -> Void) {
        guard live, !pending else { return }; pending = true; error = nil
        Task { defer { pending = false }; do { try await perform() } catch is CancellationError {} catch { if live { self.error = FriendlyError.message(for: error) } } }
    }
}

/// Space settings' Audit log: newest first, 50 at a time.
@MainActor @Observable final class NativeAuditLog {
    static let heading = "Audit log"
    static let guidance = "Joins, leaves, and changes to settings, channels, roles, invites and emoji."

    let model: AppModel
    private let spaceID: String?
    private let epoch: Int
    var entries: [AuditEntry] = []
    var next: String?
    var loading = false
    var loaded = false
    var error: String?
    var expanded: Set<String> = []
    var actionFilter = ""
    var channelFilter = ""
    @ObservationIgnored private var request = 0
    init(model: AppModel) { self.model = model; spaceID = model.detail?.space.id; epoch = model.accountEpoch }

    var live: Bool { model.accountEpoch == epoch && model.detail?.space.id == spaceID && model.can(Permission.viewAuditLog) }
    var channels: [Channel] { model.detail?.channels ?? [] }
    var isFiltered: Bool { !actionFilter.isEmpty || !channelFilter.isEmpty }

    func load() async {
        guard live, !loading, !loaded else { return }
        await fetch(before: nil)
    }
    func loadMore() async {
        guard live, !loading, let next else { return }
        await fetch(before: next)
    }
    func setActionFilter(_ action: String) {
        guard actionFilter != action else { return }
        actionFilter = action
        reload()
    }
    func setChannelFilter(_ channelID: String) {
        guard channelFilter != channelID else { return }
        channelFilter = channelID
        reload()
    }
    private func reload() {
        entries = []; next = nil; loaded = false; expanded = []
        Task { await fetch(before: nil) }
    }
    private func fetch(before: String?) async {
        request += 1
        let attempt = request
        let action = actionFilter.isEmpty ? nil : actionFilter
        let channelID = channelFilter.isEmpty ? nil : channelFilter
        loading = true; error = nil
        defer { if attempt == request { loading = false } }
        do {
            let page = try await model.auditLog(before: before, action: action, channelID: channelID)
            guard live, attempt == request else { return }
            let known = Set(entries.map(\.id))
            entries = before == nil ? page.entries : entries + page.entries.filter { !known.contains($0.id) }
            next = page.next; loaded = true
        } catch is CancellationError {} catch { if live, attempt == request { self.error = FriendlyError.message(for: error) } }
    }
    func toggle(_ entry: AuditEntry) {
        if expanded.contains(entry.id) { expanded.remove(entry.id) } else { expanded.insert(entry.id) }
    }
}

/// Channel settings' Permissions: one overwrite per target (`@everyone`
/// first, then roles, then members) with deny / inherit / allow per channel bit.
@MainActor @Observable final class NativeChannelPermissions {
    static let heading = "Permissions"
    static let guidance = "Change what @everyone, roles or people can do in this channel. Inherit uses their space roles."
    static let readOnly = "Make read-only"
    static let readOnlyDetail = "Only roles you allow to send messages can post here."

    let model: AppModel
    let channel: Channel
    private let spaceID: String?
    private let epoch: Int
    /// Saved overwrites, plus targets added here and not yet given a bit.
    var overwrites: [ChannelOverwrite] = []
    var selectedID: String?
    var loading = false
    var loaded = false
    var pending = false
    var error: String?
    init(model: AppModel, channel: Channel) {
        self.model = model; self.channel = channel; spaceID = model.detail?.space.id; epoch = model.accountEpoch
    }

    var live: Bool {
        model.accountEpoch == epoch && model.detail?.space.id == spaceID
            && (model.can(Permission.viewSettings) || model.can(Permission.manageRoles))
    }
    var canEdit: Bool { model.can(Permission.manageRoles) }
    private var everyone: SpaceRole? { model.detail?.everyoneRole }

    /// `@everyone` (even without an overwrite), then roles highest first, then members.
    var rows: [ChannelOverwrite] {
        var list = overwrites
        if let everyone, !list.contains(where: { $0.type == .role && $0.targetId == everyone.id }) {
            list.insert(ChannelOverwrite(type: .role, id: everyone.id, name: "@everyone"), at: 0)
        }
        let roles = model.detail?.roles ?? []
        func rank(_ row: ChannelOverwrite) -> (Int, Int, String) {
            if row.type == .member { return (2, 0, title(row).lowercased()) }
            if row.targetId == everyone?.id { return (0, 0, "") }
            return (1, -(roles.first { $0.id == row.targetId }?.position ?? 0), title(row).lowercased())
        }
        return list.sorted { rank($0) < rank($1) }
    }
    var selected: ChannelOverwrite? { rows.first { $0.id == selectedID } ?? rows.first }
    func isEveryone(_ row: ChannelOverwrite) -> Bool { row.type == .role && row.targetId == everyone?.id }

    func title(_ row: ChannelOverwrite) -> String {
        switch row.type {
        case .role:
            if isEveryone(row) { return "@everyone" }
            return model.detail?.roles.first { $0.id == row.targetId }?.name ?? row.name ?? "Role"
        case .member:
            return model.detail?.members.first { $0.id == row.targetId }?.displayName ?? row.name ?? "Member"
        }
    }
    /// "2 allowed · 1 denied", or "No changes".
    func summary(_ row: ChannelOverwrite) -> String {
        let allowed = SpacePermissions.channelPermissions.filter { row.state($0.value) == .allow }.count
        let denied = SpacePermissions.channelPermissions.filter { row.state($0.value) == .deny }.count
        var parts: [String] = []
        if allowed > 0 { parts.append("\(allowed) allowed") }
        if denied > 0 { parts.append("\(denied) denied") }
        return parts.isEmpty ? "No changes" : parts.joined(separator: " · ")
    }

    /// Roles and members without an overwrite yet, for Add.
    var addableRoles: [SpaceRole] {
        (model.detail?.orderedRoles ?? []).filter { role in !role.everyone && !overwrites.contains { $0.type == .role && $0.targetId == role.id } }
    }
    var addableMembers: [Member] {
        (model.detail?.members ?? []).filter { member in !member.owner && !overwrites.contains { $0.type == .member && $0.targetId == member.id } }
    }

    func canSet(_ permission: Int64) -> Bool { live && canEdit && !pending && model.canGrant(permission) }

    func load() async {
        guard live, !loading else { return }
        loading = true; error = nil; defer { loading = false }
        do {
            let loaded = try await model.channelOverwrites(channel)
            guard live else { return }
            // Targets added here and not saved yet stay listed.
            let added = overwrites.filter { row in row.allowBits == 0 && row.denyBits == 0 && !loaded.contains { $0.id == row.id } }
            overwrites = loaded + added; self.loaded = true
        } catch is CancellationError {} catch { if live { self.error = FriendlyError.message(for: error) } }
    }

    func select(_ row: ChannelOverwrite) { selectedID = row.id }
    func add(role: SpaceRole) {
        guard canEdit else { return }
        let row = ChannelOverwrite(type: .role, id: role.id, name: role.name)
        if !overwrites.contains(where: { $0.id == row.id }) { overwrites.append(row) }
        selectedID = row.id
    }
    func add(member: Member) {
        guard canEdit else { return }
        let row = ChannelOverwrite(type: .member, id: member.id, name: member.displayName)
        if !overwrites.contains(where: { $0.id == row.id }) { overwrites.append(row) }
        selectedID = row.id
    }

    func set(_ permission: Int64, to state: OverwriteState) {
        guard canSet(permission), let row = selected, row.state(permission) != state else { return }
        save(row.setting(permission, to: state))
    }
    /// The Read-only preset: `@everyone` denied Send messages.
    func makeReadOnly() {
        guard canSet(Permission.sendMessages), let everyone else { return }
        let row = rows.first { isEveryone($0) } ?? ChannelOverwrite(type: .role, id: everyone.id, name: "@everyone")
        guard row.state(Permission.sendMessages) != .deny else { return }
        selectedID = row.id
        save(row.setting(Permission.sendMessages, to: .deny))
    }
    var isReadOnly: Bool { rows.first { isEveryone($0) }?.state(Permission.sendMessages) == .deny }

    private func save(_ next: ChannelOverwrite) {
        let channel = channel
        run { [self] in
            let saved = try await model.setChannelOverwrite(channel, next)
            let row = saved ?? next
            if let index = overwrites.firstIndex(where: { $0.id == row.id }) { overwrites[index] = row } else { overwrites.append(row) }
        }
    }
    /// The confirmation's action.
    func remove(_ row: ChannelOverwrite) async throws {
        guard live, canEdit, !isEveryone(row) else { throw CancellationError() }
        try await model.deleteChannelOverwrite(channel, row)
        overwrites.removeAll { $0.id == row.id }
        if selectedID == row.id { selectedID = nil }
    }

    func run(_ perform: @escaping () async throws -> Void) {
        guard live, !pending else { return }; pending = true; error = nil
        Task { defer { pending = false }; do { try await perform() } catch is CancellationError {} catch { if live { self.error = FriendlyError.message(for: error) } } }
    }
}

/// A member's Roles checkboxes (member menus and Space settings' members).
@MainActor enum NativeMemberRoles {
    static let title = "Roles"

    /// Roles you can give or take away, and whether `member` holds each.
    static func choices(_ model: AppModel, member: Member) -> [(role: SpaceRole, held: Bool)] {
        let held = Set(current(model, member))
        return model.assignableRoles.map { ($0, held.contains($0.id)) }
    }
    static func shows(_ model: AppModel, member: Member) -> Bool {
        guard model.can(Permission.manageRoles), model.detail?.space.demo != true, !model.assignableRoles.isEmpty,
              !member.owner, let detail = model.detail else { return false }
        return model.isOwner || detail.rank(roleIds: member.roleIds) < model.viewerRank
    }
    /// Gives or takes `role`; a failure shows as the workspace error.
    static func toggle(_ model: AppModel, member: Member, role: SpaceRole) {
        var ids = current(model, member)
        if let index = ids.firstIndex(of: role.id) { ids.remove(at: index) } else { ids.append(role.id) }
        let roleIds = ids
        Task {
            do { try await model.setMemberRoles(member, roleIds: roleIds) }
            catch is CancellationError {} catch { model.error = FriendlyError.message(for: error) }
        }
    }
    /// The member's roles as the open space knows them now.
    private static func current(_ model: AppModel, _ member: Member) -> [String] {
        model.detail?.members.first { $0.id == member.id }?.roleIds ?? member.roleIds ?? []
    }
}

#if os(macOS)
import AppKit

/// A role's color as a small round dot (none: an empty ring).
@MainActor private final class AppKitRoleDot: NSView {
    init(color: Int?, side: CGFloat = 10) {
        super.init(frame: .zero)
        wantsLayer = true; translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = side / 2
        if let color { layer?.backgroundColor = NSColor(caperRGB: color).cgColor }
        else { layer?.borderWidth = 1; layer?.borderColor = AppKitKit.border.cgColor }
        NSLayoutConstraint.activate([widthAnchor.constraint(equalToConstant: side), heightAnchor.constraint(equalToConstant: side)])
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}

/// A clickable color swatch for the role editor.
@MainActor private final class AppKitRoleSwatch: NSButton {
    private let handler: () -> Void
    let color: Int?
    init(color: Int?, action: @escaping () -> Void) {
        self.color = color; handler = action
        super.init(frame: .zero)
        title = ""; isBordered = false; bezelStyle = .regularSquare; wantsLayer = true
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = 11
        layer?.backgroundColor = color.map { NSColor(caperRGB: $0).cgColor } ?? AppKitKit.raised.cgColor
        target = self; self.action = #selector(fire)
        setAccessibilityLabel(color.map { "Color \(SpacePermissions.hex($0))" } ?? "No color")
        NSLayoutConstraint.activate([widthAnchor.constraint(equalToConstant: 22), heightAnchor.constraint(equalToConstant: 22)])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    @objc private func fire() { handler() }
    var chosen = false {
        didSet {
            layer?.borderWidth = chosen ? 2 : (color == nil ? 1 : 0)
            layer?.borderColor = (chosen ? AppKitKit.text : AppKitKit.border).cgColor
            setAccessibilityValue(chosen ? "Selected" : nil)
        }
    }
}

/// A menu item that runs a closure; `on` shows a checkmark.
@MainActor final class AppKitRoleMenuItem: NSMenuItem {
    private let handler: () -> Void
    init(_ title: String, on: Bool = false, enabled: Bool = true, action: @escaping () -> Void) {
        handler = action; super.init(title: title, action: #selector(fire), keyEquivalent: ""); target = self
        state = on ? .on : .off; isEnabled = enabled
        setAccessibilityLabel(title)
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    @objc private func fire() { handler() }

    /// The member's Roles checkboxes, as a menu.
    static func memberRoles(_ model: AppModel, member: Member) -> NSMenu {
        let menu = NSMenu(); menu.autoenablesItems = false
        for choice in NativeMemberRoles.choices(model, member: member) {
            menu.addItem(AppKitRoleMenuItem(choice.role.name, on: choice.held) { NativeMemberRoles.toggle(model, member: member, role: choice.role) })
        }
        return menu
    }
}

extension NSColor {
    public convenience init(caperRGB value: Int) {
        self.init(srgbRed: CGFloat((value >> 16) & 0xFF) / 255, green: CGFloat((value >> 8) & 0xFF) / 255,
                  blue: CGFloat(value & 0xFF) / 255, alpha: 1)
    }
}

/// Space settings' "Roles" section.
@MainActor final class AppKitSpaceRoles: NSStackView, NSTextFieldDelegate {
    private let state: NativeSpaceRoles
    private let observation = AppKitObservation()
    private let list = AppKitKit.stack([], spacing: 6)
    private let editor = AppKitKit.stack([], spacing: 10)
    private let editorTitle = AppKitKit.label("", size: 13, weight: .bold)
    private let name = AppKitKitField()
    private let nameError = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let readOnlyNote = AppKitKit.label("This role is at or above your highest role, so you can view it but not change it.", size: 12, color: AppKitKit.muted)
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var swatches: [AppKitRoleSwatch] = []
    private let customColor: NSColorWell = {
        let well = NSColorWell()
        well.supportsAlpha = false
        well.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            well.widthAnchor.constraint(equalToConstant: 24),
            well.heightAnchor.constraint(equalToConstant: 24),
        ])
        well.setAccessibilityLabel("Custom role color")
        well.setAccessibilityIdentifier("space-role-custom-color")
        return well
    }()
    private var toggles: [(PermissionInfo, AppKitKitSwitchRow)] = []
    private var create: AppKitKitButton!, save: AppKitKitButton!, cancel: AppKitKitButton!, delete: AppKitKitButton!
    private var shownKey = ""
    private var started = false
    init(state: NativeSpaceRoles) {
        self.state = state; super.init(frame: .zero); orientation = .vertical; spacing = 10; alignment = .leading
        create = AppKitKitButton("Create role", icon: "plus") { [weak self] in self?.showCreateMenu() }
        create.setAccessibilityIdentifier("space-role-create")
        name.placeholderString = "Role name"; name.delegate = self; name.setAccessibilityLabel("Role name"); name.setAccessibilityIdentifier("space-role-name")
        let swatchRow = NSStackView(); swatchRow.spacing = 8
        for color in SpacePermissions.roleColors {
            let swatch = AppKitRoleSwatch(color: color) { [weak self] in
                guard let self, self.state.editing.map(self.state.editable) == true, !self.state.pending else { return }
                self.state.color = color
            }
            swatches.append(swatch); swatchRow.addArrangedSubview(swatch)
        }
        customColor.target = self; customColor.action = #selector(pickCustomColor)
        swatchRow.addArrangedSubview(customColor)
        save = AppKitKitButton("Save role", kind: .primary) { [state] in state.save() }; save.setAccessibilityIdentifier("space-role-save")
        cancel = AppKitKitButton("Close") { [state] in state.closeEditor() }
        delete = AppKitKitButton("Delete role", kind: .destructive, icon: "trash") { [weak self] in self?.confirmDelete() }
        let actions = NSStackView(views: [save, cancel, delete]); actions.spacing = 8
        var editorRows: [NSView] = [editorTitle, readOnlyNote, AppKitKit.label("Name", size: 12, weight: .bold), name, nameError,
                                    AppKitKit.label("Color", size: 12, weight: .bold), swatchRow]
        for group in SpacePermissions.groups {
            editorRows.append(AppKitKit.label(group.title, size: 12, weight: .bold))
            for permission in group.permissions {
                let row = AppKitKitSwitchRow(title: permission.label, detail: permission.description, identifier: "role-permission-\(permission.key)") { [state] on in
                    state.set(permission.value, on: on)
                }
                toggles.append((permission, row)); editorRows.append(row)
            }
        }
        editorRows.append(actions)
        for row in editorRows { editor.addArrangedSubview(row); AppKitKit.fillWidth(row, of: editor) }
        swatchRow.translatesAutoresizingMaskIntoConstraints = false
        for view in [AppKitKit.label(NativeSpaceRoles.heading, size: 14, weight: .bold),
                     AppKitKit.label(NativeSpaceRoles.guidance, size: 12, color: AppKitKit.muted), list, create!, editor, error] as [NSView] {
            addArrangedSubview(view); AppKitKit.fillWidth(view, of: self)
        }
        setAccessibilityIdentifier("space-roles")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            if !started { started = true; Task { [state] in await state.load() } }
        } else { observation.stop() }
    }
    func controlTextDidChange(_ notification: Notification) {
        let text = String(name.stringValue.prefix(NativeSpaceRoles.nameLimit)); if name.stringValue != text { name.stringValue = text }
        state.name = text; state.error = nil
    }
    @objc private func pickCustomColor() {
        guard let role = state.editing, !role.everyone, state.editable(role), !state.pending else { return }
        guard let rgb = customColor.color.usingColorSpace(.sRGB) else { return }
        let r = min(255, max(0, Int((rgb.redComponent * 255).rounded())))
        let g = min(255, max(0, Int((rgb.greenComponent * 255).rounded())))
        let b = min(255, max(0, Int((rgb.blueComponent * 255).rounded())))
        let value = (r << 16) | (g << 8) | b
        state.color = value > 0 ? value : nil
    }
    private func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        create.isHidden = !state.canManage; create.isEnabled = !state.pending
        error.stringValue = state.error ?? ""; error.isHidden = state.error == nil
        renderList()
        guard let role = state.editing else { editor.isHidden = true; return }
        editor.isHidden = false
        let editable = state.editable(role)
        editorTitle.stringValue = editable ? "Edit \(role.title)" : role.title
        readOnlyNote.isHidden = editable
        if name.stringValue != state.name, name.currentEditor() == nil { name.stringValue = state.name }
        name.isEnabled = editable && !role.everyone && !state.pending
        let showsNameError = editable && !role.everyone && state.dirty && state.nameError != nil
        nameError.stringValue = state.nameError ?? ""; nameError.isHidden = !showsNameError
        for swatch in swatches {
            swatch.chosen = swatch.color == state.color
            swatch.isHidden = role.everyone
            swatch.isEnabled = editable && !role.everyone && !state.pending
        }
        customColor.isHidden = role.everyone
        customColor.isEnabled = editable && !role.everyone && !state.pending
        if let value = state.color {
            let target = NSColor(caperRGB: value)
            if customColor.color != target { customColor.color = target }
        }
        for (permission, row) in toggles {
            row.isOn = SpacePermissions.has(state.bits, permission.value)
            row.isEnabled = state.canToggle(permission.value)
        }
        save.isHidden = !editable; save.isEnabled = state.canSave
        save.title = state.pending ? "Saving…" : "Save role"
        delete.isHidden = !editable || role.everyone; delete.isEnabled = !state.pending
        cancel.isEnabled = !state.pending
    }
    private func renderList() {
        let roles = state.roles
        let key = roles.map { role in
            "\(role.id)|\(role.name)|\(role.color ?? -1)|\(state.countLabel(role) ?? "")|\(state.editable(role))|\(state.canMove(role, by: -1))|\(state.canMove(role, by: 1))"
        }.joined(separator: ",") + "#\(state.editingID ?? "")#\(state.pending)"
        guard key != shownKey else { return }
        shownKey = key
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for role in roles {
            let dot = AppKitRoleDot(color: role.color)
            let title = AppKitKit.label(role.title, size: 13, weight: .medium, color: role.color.map(NSColor.init(caperRGB:)), wraps: false)
            var texts: [NSView] = [dot, title]
            if let count = state.countLabel(role) { texts.append(AppKitKit.label(count, size: 11, color: AppKitKit.muted, wraps: false)) }
            let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
            let row = NSStackView(views: texts + [spacer]); row.spacing = 8
            if state.canManage, !role.everyone {
                let up = AppKitKitButton("", icon: "chevron.up") { [state] in state.move(role, by: -1) }
                up.setAccessibilityLabel("Move \(role.name) up"); up.isEnabled = state.canMove(role, by: -1)
                let down = AppKitKitButton("", icon: "chevron.down") { [state] in state.move(role, by: 1) }
                down.setAccessibilityLabel("Move \(role.name) down"); down.isEnabled = state.canMove(role, by: 1)
                row.addArrangedSubview(up); row.addArrangedSubview(down)
            }
            let open = AppKitKitButton(state.editable(role) ? "Edit" : "View") { [state] in state.open(role) }
            open.setAccessibilityLabel("\(state.editable(role) ? "Edit" : "View") \(role.title)"); open.isEnabled = !state.pending
            open.showsSelection = state.editingID == role.id
            row.addArrangedSubview(open)
            row.setAccessibilityIdentifier("space-role-\(role.id)")
            list.addArrangedSubview(row); AppKitKit.fillWidth(row, of: list)
        }
    }
    private func showCreateMenu() {
        guard state.canManage, !state.pending else { return }
        let menu = NSMenu(); menu.autoenablesItems = false
        menu.addItem(AppKitRoleMenuItem("Blank role") { [state] in state.create(template: nil) })
        for template in SpacePermissions.templates {
            menu.addItem(AppKitRoleMenuItem(template.name) { [state] in state.create(template: template) })
        }
        _ = CaperMenu.show(menu, below: create)
    }
    private func confirmDelete() {
        guard let role = state.editing, !state.pending, let window else { return }
        let alert = NSAlert(); alert.messageText = "Delete \(role.name)?"
        alert.informativeText = "Everyone with this role loses it, and its channel permissions go too. This cannot be undone."
        alert.addButton(withTitle: "Cancel"); alert.addButton(withTitle: "Delete role")
        alert.beginSheetModal(for: window) { [state] response in
            guard response == .alertSecondButtonReturn else { return }
            state.run { try await state.delete(role) }
        }
    }
}

/// Space settings' "Audit log" section.
@MainActor final class AppKitAuditLog: NSStackView {
    private let state: NativeAuditLog
    private let observation = AppKitObservation()
    private let categoryPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let channelPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let list = AppKitKit.stack([], spacing: 10)
    private let status = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var more: AppKitKitButton!
    private var shownKey = ""
    private var shownChannelsKey = ""
    private var started = false
    init(state: NativeAuditLog) {
        self.state = state; super.init(frame: .zero); orientation = .vertical; spacing = 10; alignment = .leading
        for item in AuditEntry.categories { categoryPopup.addItem(withTitle: item.label) }
        categoryPopup.target = self; categoryPopup.action = #selector(categoryChanged)
        categoryPopup.setAccessibilityLabel("Filter by event type")
        channelPopup.target = self; channelPopup.action = #selector(channelChanged)
        channelPopup.setAccessibilityLabel("Filter by channel")
        let filters = NSStackView(views: [categoryPopup, channelPopup])
        filters.orientation = .horizontal; filters.spacing = 8; filters.alignment = .centerY
        more = AppKitKitButton("Load more") { [state] in Task { await state.loadMore() } }
        for view in [AppKitKit.label(NativeAuditLog.heading, size: 14, weight: .bold),
                     AppKitKit.label(NativeAuditLog.guidance, size: 12, color: AppKitKit.muted), filters, list, status, error, more!] as [NSView] {
            addArrangedSubview(view); AppKitKit.fillWidth(view, of: self)
        }
        setAccessibilityIdentifier("space-audit-log")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    @objc private func categoryChanged() {
        let idx = categoryPopup.indexOfSelectedItem
        if AuditEntry.categories.indices.contains(idx) { state.setActionFilter(AuditEntry.categories[idx].key) }
    }
    @objc private func channelChanged() {
        let idx = channelPopup.indexOfSelectedItem
        if idx <= 0 { state.setChannelFilter("") }
        else if idx - 1 < state.channels.count { state.setChannelFilter(state.channels[idx - 1].id) }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            if !started { started = true; Task { [state] in await state.load() } }
        } else { observation.stop() }
    }
    private func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        let catIndex = AuditEntry.categories.firstIndex(where: { $0.key == state.actionFilter }) ?? 0
        if categoryPopup.indexOfSelectedItem != catIndex { categoryPopup.selectItem(at: catIndex) }
        categoryPopup.isEnabled = !state.loading
        let channels = state.channels
        channelPopup.isHidden = channels.isEmpty
        let chKey = channels.map { "\($0.id):\($0.name)" }.joined(separator: "|")
        if shownChannelsKey != chKey {
            shownChannelsKey = chKey
            channelPopup.removeAllItems()
            channelPopup.addItem(withTitle: "All channels")
            for ch in channels { channelPopup.addItem(withTitle: "#\(ch.name)") }
        }
        let chIndex = channels.firstIndex(where: { $0.id == state.channelFilter }).map { $0 + 1 } ?? 0
        if channelPopup.indexOfSelectedItem != chIndex { channelPopup.selectItem(at: chIndex) }
        channelPopup.isEnabled = !state.loading
        status.stringValue = state.loading ? "Loading…" : state.loaded && state.entries.isEmpty ? (state.isFiltered ? "No matching events." : "Nothing has changed yet.") : ""
        status.isHidden = status.stringValue.isEmpty
        error.stringValue = state.error ?? ""; error.isHidden = state.error == nil
        more.isHidden = state.next == nil; more.isEnabled = !state.loading
        more.title = state.loading ? "Loading…" : "Load more"
        let key = state.entries.map(\.id).joined(separator: ",") + "#" + state.expanded.sorted().joined(separator: ",")
        guard key != shownKey else { return }
        shownKey = key
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for entry in state.entries {
            var rows: [NSView] = [AppKitKit.label(entry.summary, size: 13, weight: .medium),
                                  AppKitKit.label(entry.time, size: 11, color: AppKitKit.muted)]
            if !entry.changes.isEmpty {
                let open = state.expanded.contains(entry.id)
                let toggle = AppKitKitButton(open ? "Hide changes" : "Show changes (\(entry.changes.count))", kind: .text) { [state] in state.toggle(entry) }
                rows.append(toggle)
                if open { rows.append(AppKitKit.label(entry.changeLines.joined(separator: "\n"), size: 12, color: AppKitKit.muted)) }
            }
            let item = AppKitKit.stack(rows, spacing: 3)
            item.setAccessibilityIdentifier("audit-entry-\(entry.id)")
            list.addArrangedSubview(item); AppKitKit.fillWidth(item, of: list)
        }
    }
}

/// Channel settings' "Permissions" section.
@MainActor final class AppKitChannelPermissions: NSStackView {
    private let state: NativeChannelPermissions
    private let observation = AppKitObservation()
    private let targets = AppKitKit.stack([], spacing: 6)
    private let bits = AppKitKit.stack([], spacing: 10)
    private let selectedTitle = AppKitKit.label("", size: 13, weight: .bold)
    private let status = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var controls: [(PermissionInfo, NSSegmentedControl)] = []
    private var readOnly: AppKitKitButton!, addRole: AppKitKitButton!, addMember: AppKitKitButton!, remove: AppKitKitButton!
    private var shownKey = ""
    private var started = false
    init(state: NativeChannelPermissions) {
        self.state = state; super.init(frame: .zero); orientation = .vertical; spacing = 10; alignment = .leading
        readOnly = AppKitKitButton(NativeChannelPermissions.readOnly, icon: "lock") { [state] in state.makeReadOnly() }
        readOnly.setAccessibilityIdentifier("channel-make-read-only")
        readOnly.toolTip = NativeChannelPermissions.readOnlyDetail
        addRole = AppKitKitButton("Add role", icon: "plus") { [weak self] in self?.showAddMenu(roles: true) }
        addMember = AppKitKitButton("Add member", icon: "plus") { [weak self] in self?.showAddMenu(roles: false) }
        remove = AppKitKitButton("Remove", kind: .destructive) { [weak self] in self?.confirmRemove() }
        let adds = NSStackView(views: [addRole, addMember]); adds.spacing = 8
        let header = NSStackView(views: [selectedTitle, remove]); header.spacing = 8
        for permission in SpacePermissions.channelPermissions {
            let control = NSSegmentedControl(labels: OverwriteState.allCases.map(\.label), trackingMode: .selectOne,
                                             target: self, action: #selector(segmentChanged(_:)))
            control.tag = permission.bit
            control.setAccessibilityLabel(permission.label); control.setAccessibilityIdentifier("channel-permission-\(permission.key)")
            let text = AppKitKit.stack([AppKitKit.label(permission.label, size: 13), AppKitKit.label(permission.description, size: 11, color: AppKitKit.muted)], spacing: 2)
            let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
            let row = NSStackView(views: [text, spacer, control]); row.spacing = 12
            controls.append((permission, control))
            bits.addArrangedSubview(row); AppKitKit.fillWidth(row, of: bits)
        }
        for view in [AppKitKit.label(NativeChannelPermissions.heading, size: 14, weight: .bold),
                     AppKitKit.label(NativeChannelPermissions.guidance, size: 12, color: AppKitKit.muted), readOnly!,
                     targets, adds, status, header, bits, error] as [NSView] {
            addArrangedSubview(view); AppKitKit.fillWidth(view, of: self)
        }
        setAccessibilityIdentifier("channel-permissions")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            if !started { started = true; Task { [state] in await state.load() } }
        } else { observation.stop() }
    }
    @objc private func segmentChanged(_ sender: NSSegmentedControl) {
        guard let permission = SpacePermissions.channelPermissions.first(where: { $0.bit == sender.tag }),
              let choice = OverwriteState(rawValue: sender.selectedSegment) else { return }
        state.set(permission.value, to: choice)
    }
    private func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        let editing = state.canEdit
        readOnly.isHidden = !editing; readOnly.isEnabled = !state.pending && !state.isReadOnly
        readOnly.title = state.isReadOnly ? "Read-only" : NativeChannelPermissions.readOnly
        addRole.isHidden = !editing; addRole.isEnabled = !state.pending && !state.addableRoles.isEmpty
        addMember.isHidden = !editing; addMember.isEnabled = !state.pending && !state.addableMembers.isEmpty
        status.stringValue = state.loading && !state.loaded ? "Loading permissions…" : state.pending ? "Saving…" : ""
        status.isHidden = status.stringValue.isEmpty
        error.stringValue = state.error ?? ""; error.isHidden = state.error == nil
        let rows = state.rows, selected = state.selected
        let key = rows.map { "\($0.id)|\(state.title($0))|\(state.summary($0))" }.joined(separator: ",") + "#\(selected?.id ?? "")#\(state.pending)"
        if key != shownKey {
            shownKey = key
            targets.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for row in rows {
                let button = AppKitKitButton("\(state.title(row))  ·  \(state.summary(row))") { [state] in state.select(row) }
                button.alignment = .left; button.showsSelection = row.id == selected?.id
                button.setAccessibilityIdentifier("channel-overwrite-\(row.id)")
                targets.addArrangedSubview(button); AppKitKit.fillWidth(button, of: targets)
            }
        }
        guard let selected else { selectedTitle.stringValue = ""; bits.isHidden = true; remove.isHidden = true; return }
        bits.isHidden = false
        selectedTitle.stringValue = state.title(selected)
        remove.isHidden = !editing || state.isEveryone(selected); remove.isEnabled = !state.pending
        for (permission, control) in controls {
            control.selectedSegment = selected.state(permission.value).rawValue
            control.isEnabled = state.canSet(permission.value)
        }
    }
    private func showAddMenu(roles: Bool) {
        guard state.canEdit, !state.pending else { return }
        let menu = NSMenu(); menu.autoenablesItems = false
        if roles {
            for role in state.addableRoles { menu.addItem(AppKitRoleMenuItem(role.name) { [state] in state.add(role: role) }) }
        } else {
            for member in state.addableMembers.prefix(200) {
                menu.addItem(AppKitRoleMenuItem("\(member.displayName) (@\(member.username))") { [state] in state.add(member: member) })
            }
        }
        _ = CaperMenu.show(menu, below: roles ? addRole : addMember)
    }
    private func confirmRemove() {
        guard let row = state.selected, !state.isEveryone(row), !state.pending, let window else { return }
        let alert = NSAlert(); alert.messageText = "Remove \(state.title(row))'s permissions?"
        alert.informativeText = "They go back to what their space roles allow in this channel."
        alert.addButton(withTitle: "Cancel"); alert.addButton(withTitle: "Remove")
        alert.beginSheetModal(for: window) { [state] response in
            guard response == .alertSecondButtonReturn else { return }
            state.run { try await state.remove(row) }
        }
    }
}
#elseif os(iOS)
import UIKit

extension UIColor {
    public convenience init(caperRGB value: Int) {
        self.init(red: CGFloat((value >> 16) & 0xFF) / 255, green: CGFloat((value >> 8) & 0xFF) / 255,
                  blue: CGFloat(value & 0xFF) / 255, alpha: 1)
    }
}

/// Observation for the plain UIKit sections below, as `UIKitJoinMessages`.
@MainActor class UIKitObservedSection: UIStackView {
    private var generation = 0
    override func didMoveToWindow() {
        super.didMoveToWindow(); generation += 1
        if window != nil { observe(generation); appeared() }
    }
    private func observe(_ token: Int) {
        guard token == generation, window != nil else { return }
        withObservationTracking { render() } onChange: { [weak self] in Task { @MainActor in self?.observe(token) } }
    }
    func render() {}
    func appeared() {}
    /// The nearest view controller, to present confirmations from.
    var hostController: UIViewController? {
        var responder: UIResponder? = self
        while let next = responder?.next { if let controller = next as? UIViewController { return controller }; responder = next }
        return nil
    }
    /// Re-lays out the dialog frame after the section changes size.
    func relayout() {
        var controller = hostController
        while let next = controller { if let frame = next as? UIKitWorkspaceFrame { frame.view.setNeedsLayout(); break }; controller = next.parent }
    }
    static func dot(_ color: Int?) -> UIView {
        let dot = UIView(); dot.translatesAutoresizingMaskIntoConstraints = false
        dot.layer.cornerRadius = 5
        if let color { dot.backgroundColor = UIColor(caperRGB: color) } else { dot.layer.borderWidth = 1; dot.layer.borderColor = UIColor(CaperTheme.border).cgColor }
        NSLayoutConstraint.activate([dot.widthAnchor.constraint(equalToConstant: 10), dot.heightAnchor.constraint(equalToConstant: 10)])
        dot.isAccessibilityElement = false
        return dot
    }
}

/// The member's Roles checkboxes, as a menu (member sheets and Space settings).
@MainActor enum UIKitMemberRoles {
    static func menu(_ model: AppModel, member: Member) -> UIMenu {
        UIMenu(title: NativeMemberRoles.title, children: NativeMemberRoles.choices(model, member: member).map { choice in
            UIAction(title: choice.role.name, state: choice.held ? .on : .off) { _ in NativeMemberRoles.toggle(model, member: member, role: choice.role) }
        })
    }
}

/// Space settings' "Roles" section.
@MainActor final class UIKitSpaceRoles: UIKitObservedSection {
    private let state: NativeSpaceRoles
    private let list = UIStackView(), editor = UIStackView()
    private let editorTitle = UIKitMessageDialog.label("", size: 14, bold: true)
    private let readOnlyNote = UIKitMessageDialog.label("This role is at or above your highest role, so you can view it but not change it.")
    private let name = UIKitMessageDialog.workspaceField("Role name", label: "Role name")
    private let nameError = UIKitMessageDialog.label("", error: true), error = UIKitMessageDialog.label("", error: true)
    private var swatches: [(Int?, UIButton)] = []
    private var toggles: [(PermissionInfo, UISwitch)] = []
    private var create: UIButton!, save: UIButton!, cancel: UIButton!, delete: UIButton!
    private var shownKey = ""
    private var started = false
    init(state: NativeSpaceRoles) {
        self.state = state; super.init(frame: .zero); axis = .vertical; spacing = 10
        for stack in [list, editor] { stack.axis = .vertical; stack.spacing = 10 }
        create = UIKitMessageDialog.button("Create role", icon: "plus") {}; create.showsMenuAsPrimaryAction = true
        create.accessibilityIdentifier = "space-role-create"
        create.menu = UIMenu(children: [UIAction(title: "Blank role") { [state] _ in state.create(template: nil) }]
            + SpacePermissions.templates.map { template in UIAction(title: template.name, subtitle: template.description) { [state] _ in state.create(template: template) } })
        name.accessibilityIdentifier = "space-role-name"
        name.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            let text = String((self.name.text ?? "").prefix(NativeSpaceRoles.nameLimit)); if self.name.text != text { self.name.text = text }
            self.state.name = text; self.state.error = nil
        }, for: .editingChanged)
        let swatchRow = UIStackView(); swatchRow.spacing = 8; swatchRow.alignment = .center
        for color in SpacePermissions.roleColors {
            let swatch = UIButton(type: .custom, primaryAction: UIAction { [weak self] _ in
                guard let self, self.state.editing.map(self.state.editable) == true, !self.state.pending else { return }
                self.state.color = color
            })
            swatch.translatesAutoresizingMaskIntoConstraints = false
            swatch.layer.cornerRadius = 15
            swatch.backgroundColor = color.map(UIColor.init(caperRGB:)) ?? UIColor(CaperTheme.raised)
            swatch.accessibilityLabel = color.map { "Color \(SpacePermissions.hex($0))" } ?? "No color"
            NSLayoutConstraint.activate([swatch.widthAnchor.constraint(equalToConstant: 30), swatch.heightAnchor.constraint(equalToConstant: 30)])
            swatches.append((color, swatch)); swatchRow.addArrangedSubview(swatch)
        }
        let swatchScroll = UIScrollView(); swatchScroll.showsHorizontalScrollIndicator = false
        swatchRow.translatesAutoresizingMaskIntoConstraints = false; swatchScroll.addSubview(swatchRow)
        NSLayoutConstraint.activate([
            swatchRow.leadingAnchor.constraint(equalTo: swatchScroll.contentLayoutGuide.leadingAnchor),
            swatchRow.trailingAnchor.constraint(equalTo: swatchScroll.contentLayoutGuide.trailingAnchor),
            swatchRow.topAnchor.constraint(equalTo: swatchScroll.contentLayoutGuide.topAnchor, constant: 4),
            swatchRow.bottomAnchor.constraint(equalTo: swatchScroll.contentLayoutGuide.bottomAnchor, constant: -4),
            swatchScroll.heightAnchor.constraint(equalTo: swatchRow.heightAnchor, constant: 8),
        ])
        save = UIKitMessageDialog.button("Save role", primary: true) { [state] in state.save() }; save.accessibilityIdentifier = "space-role-save"
        cancel = UIKitMessageDialog.button("Close") { [state] in state.closeEditor() }
        delete = UIKitMessageDialog.button("Delete role", icon: "trash") { [weak self] in self?.confirmDelete() }
        var rows: [UIView] = [editorTitle, readOnlyNote, UIKitMessageDialog.label("Name", bold: true), name, nameError,
                              UIKitMessageDialog.label("Color", bold: true), swatchScroll]
        for group in SpacePermissions.groups {
            rows.append(UIKitMessageDialog.label(group.title, size: 13, bold: true))
            for permission in group.permissions {
                let toggle = UISwitch(); toggle.onTintColor = UIColor(CaperTheme.terracotta)
                toggle.accessibilityLabel = permission.label; toggle.accessibilityHint = permission.description
                toggle.accessibilityIdentifier = "role-permission-\(permission.key)"
                toggle.addAction(UIAction { [weak self, weak toggle] _ in
                    guard let self, let toggle else { return }; self.state.set(permission.value, on: toggle.isOn)
                }, for: .valueChanged)
                let text = UIStackView(arrangedSubviews: [UIKitMessageDialog.label(permission.label, size: 13, bold: true), UIKitMessageDialog.label(permission.description, size: 11)])
                text.axis = .vertical; text.spacing = 2
                let row = UIStackView(arrangedSubviews: [text, toggle]); row.spacing = 10; row.alignment = .center
                toggle.setContentHuggingPriority(.required, for: .horizontal)
                toggles.append((permission, toggle)); rows.append(row)
            }
        }
        rows += [save!, cancel!, delete!]
        rows.forEach(editor.addArrangedSubview)
        [UIKitMessageDialog.label(NativeSpaceRoles.heading, size: 14, bold: true), UIKitMessageDialog.label(NativeSpaceRoles.guidance),
         list, create!, editor, error].forEach(addArrangedSubview)
        accessibilityIdentifier = "space-roles"
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func appeared() { if !started { started = true; Task { [state] in await state.load() } } }
    override func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        create.isHidden = !state.canManage; create.isEnabled = !state.pending
        error.text = state.error; error.isHidden = state.error == nil
        renderList()
        guard let role = state.editing else { if !editor.isHidden { editor.isHidden = true; relayout() }; return }
        if editor.isHidden { editor.isHidden = false; relayout() }
        let editable = state.editable(role)
        editorTitle.text = editable ? "Edit \(role.title)" : role.title
        readOnlyNote.isHidden = editable
        if name.text != state.name, !name.isFirstResponder { name.text = state.name }
        name.isEnabled = editable && !role.everyone && !state.pending
        nameError.text = state.nameError; nameError.isHidden = !(editable && !role.everyone && state.dirty && state.nameError != nil)
        for (color, swatch) in swatches {
            let chosen = color == state.color
            swatch.layer.borderWidth = chosen ? 2 : (color == nil ? 1 : 0)
            swatch.layer.borderColor = UIColor(chosen ? CaperTheme.text : CaperTheme.border).cgColor
            swatch.accessibilityTraits = chosen ? [.button, .selected] : .button
            swatch.isHidden = role.everyone
            swatch.isEnabled = editable && !role.everyone && !state.pending
        }
        for (permission, toggle) in toggles {
            toggle.isOn = SpacePermissions.has(state.bits, permission.value)
            toggle.isEnabled = state.canToggle(permission.value)
        }
        save.isHidden = !editable; save.isEnabled = state.canSave
        save.configuration?.title = state.pending ? "Saving…" : "Save role"
        delete.isHidden = !editable || role.everyone; delete.isEnabled = !state.pending
        cancel.isEnabled = !state.pending
    }
    private func renderList() {
        let roles = state.roles
        let key = roles.map { role in
            "\(role.id)|\(role.name)|\(role.color ?? -1)|\(state.countLabel(role) ?? "")|\(state.editable(role))|\(state.canMove(role, by: -1))|\(state.canMove(role, by: 1))"
        }.joined(separator: ",") + "#\(state.editingID ?? "")#\(state.pending)"
        guard key != shownKey else { return }
        shownKey = key
        list.arrangedSubviews.forEach { list.removeArrangedSubview($0); $0.removeFromSuperview() }
        for role in roles {
            let title = UIKitMessageDialog.label(role.title, size: 13, bold: true)
            if let color = role.color { title.textColor = UIColor(caperRGB: color) }
            let names = UIStackView(arrangedSubviews: [title]); names.axis = .vertical; names.spacing = 1
            if let count = state.countLabel(role) { names.addArrangedSubview(UIKitMessageDialog.label(count, size: 11)) }
            let row = UIStackView(arrangedSubviews: [Self.dot(role.color), names]); row.spacing = 10; row.alignment = .center
            var actions: [UIAction] = []
            actions.append(UIAction(title: state.editable(role) ? "Edit" : "View", image: UIImage(systemName: state.editable(role) ? "pencil" : "eye")) { [state] _ in state.open(role) })
            if state.canMove(role, by: -1) { actions.append(UIAction(title: "Move up", image: UIImage(systemName: "chevron.up")) { [state] _ in state.move(role, by: -1) }) }
            if state.canMove(role, by: 1) { actions.append(UIAction(title: "Move down", image: UIImage(systemName: "chevron.down")) { [state] _ in state.move(role, by: 1) }) }
            let open = UIKitMessageDialog.button(state.editable(role) ? "Edit" : "View") {}
            open.showsMenuAsPrimaryAction = actions.count > 1
            if actions.count > 1 { open.menu = UIMenu(children: actions) }
            else { open.addAction(UIAction { [state] _ in state.open(role) }, for: .primaryActionTriggered) }
            open.isEnabled = !state.pending
            open.accessibilityLabel = "\(state.editable(role) ? "Edit" : "View") \(role.title)"
            open.setContentHuggingPriority(.required, for: .horizontal)
            row.addArrangedSubview(open)
            row.accessibilityIdentifier = "space-role-\(role.id)"
            list.addArrangedSubview(row)
        }
        relayout()
    }
    private func confirmDelete() {
        guard let role = state.editing, !state.pending else { return }
        let alert = UIAlertController(title: "Delete \(role.name)?", message: "Everyone with this role loses it, and its channel permissions go too. This cannot be undone.", preferredStyle: .alert)
        let cancel = UIAlertAction(title: "Cancel", style: .cancel)
        alert.addAction(cancel)
        alert.addAction(UIAlertAction(title: "Delete role", style: .destructive) { [state] _ in state.run { try await state.delete(role) } })
        alert.preferredAction = cancel
        hostController?.present(alert, animated: !CaperAccessibility.reduceMotion)
    }
}

/// Space settings' "Audit log" section.
@MainActor final class UIKitAuditLog: UIKitObservedSection {
    private let state: NativeAuditLog
    private var categoryButton: UIButton!
    private var channelButton: UIButton!
    private let list = UIStackView()
    private let status = UIKitMessageDialog.label(""), error = UIKitMessageDialog.label("", error: true)
    private var more: UIButton!
    private var shownKey = ""
    private var started = false
    init(state: NativeAuditLog) {
        self.state = state; super.init(frame: .zero); axis = .vertical; spacing = 10
        categoryButton = UIKitMessageDialog.button("All events") {}
        categoryButton.showsMenuAsPrimaryAction = true
        categoryButton.accessibilityLabel = "Filter by event type"
        channelButton = UIKitMessageDialog.button("All channels") {}
        channelButton.showsMenuAsPrimaryAction = true
        channelButton.accessibilityLabel = "Filter by channel"
        let filters = UIStackView(arrangedSubviews: [categoryButton, channelButton])
        filters.axis = .horizontal; filters.spacing = 8; filters.distribution = .fillEqually
        list.axis = .vertical; list.spacing = 12
        more = UIKitMessageDialog.button("Load more") { [state] in Task { await state.loadMore() } }
        [UIKitMessageDialog.label(NativeAuditLog.heading, size: 14, bold: true), UIKitMessageDialog.label(NativeAuditLog.guidance),
         filters, list, status, error, more!].forEach(addArrangedSubview)
        accessibilityIdentifier = "space-audit-log"
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func appeared() { if !started { started = true; Task { [state] in await state.load() } } }
    override func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        let currentCat = AuditEntry.categories.first(where: { $0.key == state.actionFilter })?.label ?? "All events"
        categoryButton.configuration?.title = currentCat
        categoryButton.isEnabled = !state.loading
        categoryButton.menu = UIMenu(children: AuditEntry.categories.map { item in
            UIAction(title: item.label, state: state.actionFilter == item.key ? .on : .off) { [state] _ in
                state.setActionFilter(item.key)
            }
        })
        let channels = state.channels
        channelButton.isHidden = channels.isEmpty
        if !channels.isEmpty {
            let currentChannel = channels.first(where: { $0.id == state.channelFilter }).map { "#\($0.name)" } ?? "All channels"
            channelButton.configuration?.title = currentChannel
            channelButton.isEnabled = !state.loading
            var actions = [UIAction(title: "All channels", state: state.channelFilter.isEmpty ? .on : .off) { [state] _ in
                state.setChannelFilter("")
            }]
            actions += channels.map { ch in
                UIAction(title: "#\(ch.name)", state: state.channelFilter == ch.id ? .on : .off) { [state] _ in
                    state.setChannelFilter(ch.id)
                }
            }
            channelButton.menu = UIMenu(children: actions)
        }
        status.text = state.loading ? "Loading…" : state.loaded && state.entries.isEmpty ? (state.isFiltered ? "No matching events." : "Nothing has changed yet.") : nil
        status.isHidden = status.text == nil
        error.text = state.error; error.isHidden = state.error == nil
        more.isHidden = state.next == nil; more.isEnabled = !state.loading
        more.configuration?.title = state.loading ? "Loading…" : "Load more"
        let key = state.entries.map(\.id).joined(separator: ",") + "#" + state.expanded.sorted().joined(separator: ",")
        guard key != shownKey else { return }
        shownKey = key
        list.arrangedSubviews.forEach { list.removeArrangedSubview($0); $0.removeFromSuperview() }
        for entry in state.entries {
            let item = UIStackView(arrangedSubviews: [UIKitMessageDialog.label(entry.summary, size: 13, bold: true), UIKitMessageDialog.label(entry.time, size: 11)])
            item.axis = .vertical; item.spacing = 3; item.alignment = .leading
            if !entry.changes.isEmpty {
                let open = state.expanded.contains(entry.id)
                item.addArrangedSubview(UIKitMessageDialog.button(open ? "Hide changes" : "Show changes (\(entry.changes.count))") { [state] in state.toggle(entry) })
                if open { item.addArrangedSubview(UIKitMessageDialog.label(entry.changeLines.joined(separator: "\n"), size: 12)) }
            }
            item.accessibilityIdentifier = "audit-entry-\(entry.id)"
            list.addArrangedSubview(item)
        }
        relayout()
    }
}

/// Channel settings' "Permissions" section.
@MainActor final class UIKitChannelPermissions: UIKitObservedSection {
    private let state: NativeChannelPermissions
    private let targets = UIStackView(), bits = UIStackView()
    private let selectedTitle = UIKitMessageDialog.label("", size: 14, bold: true)
    private let status = UIKitMessageDialog.label(""), error = UIKitMessageDialog.label("", error: true)
    private var controls: [(PermissionInfo, UISegmentedControl)] = []
    private var readOnly: UIButton!, add: UIButton!, remove: UIButton!
    private var shownKey = ""
    private var started = false
    init(state: NativeChannelPermissions) {
        self.state = state; super.init(frame: .zero); axis = .vertical; spacing = 10
        for stack in [targets, bits] { stack.axis = .vertical; stack.spacing = 10 }
        readOnly = UIKitMessageDialog.button(NativeChannelPermissions.readOnly, icon: "lock") { [state] in state.makeReadOnly() }
        readOnly.accessibilityIdentifier = "channel-make-read-only"; readOnly.accessibilityHint = NativeChannelPermissions.readOnlyDetail
        add = UIKitMessageDialog.button("Add role or member", icon: "plus") {}; add.showsMenuAsPrimaryAction = true
        add.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            guard let self else { return completion([]) }
            let roles = self.state.addableRoles.map { role in UIAction(title: role.name) { [state = self.state] _ in state.add(role: role) } }
            let members = self.state.addableMembers.prefix(200).map { member in
                UIAction(title: member.displayName, subtitle: "@\(member.username)") { [state = self.state] _ in state.add(member: member) }
            }
            completion([UIMenu(title: "Roles", options: .displayInline, children: roles), UIMenu(title: "Members", options: .displayInline, children: Array(members))])
        }])
        remove = UIKitMessageDialog.button("Remove") { [weak self] in self?.confirmRemove() }
        for permission in SpacePermissions.channelPermissions {
            let control = UISegmentedControl(items: OverwriteState.allCases.map(\.label))
            control.accessibilityLabel = permission.label; control.accessibilityIdentifier = "channel-permission-\(permission.key)"
            control.addAction(UIAction { [weak self, weak control] _ in
                guard let self, let control, let choice = OverwriteState(rawValue: control.selectedSegmentIndex) else { return }
                self.state.set(permission.value, to: choice)
            }, for: .valueChanged)
            let row = UIStackView(arrangedSubviews: [UIKitMessageDialog.label(permission.label, size: 13, bold: true),
                                                     UIKitMessageDialog.label(permission.description, size: 11), control])
            row.axis = .vertical; row.spacing = 4
            controls.append((permission, control)); bits.addArrangedSubview(row)
        }
        let header = UIStackView(arrangedSubviews: [selectedTitle, remove]); header.spacing = 8; header.alignment = .center
        remove.setContentHuggingPriority(.required, for: .horizontal)
        [UIKitMessageDialog.label(NativeChannelPermissions.heading, size: 14, bold: true), UIKitMessageDialog.label(NativeChannelPermissions.guidance),
         readOnly!, targets, add!, status, header, bits, error].forEach(addArrangedSubview)
        accessibilityIdentifier = "channel-permissions"
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func appeared() { if !started { started = true; Task { [state] in await state.load() } } }
    override func render() {
        guard state.live else { isHidden = true; return }
        isHidden = false
        let editing = state.canEdit
        readOnly.isHidden = !editing; readOnly.isEnabled = !state.pending && !state.isReadOnly
        readOnly.configuration?.title = state.isReadOnly ? "Read-only" : NativeChannelPermissions.readOnly
        add.isHidden = !editing; add.isEnabled = !state.pending && !(state.addableRoles.isEmpty && state.addableMembers.isEmpty)
        status.text = state.loading && !state.loaded ? "Loading permissions…" : state.pending ? "Saving…" : nil
        status.isHidden = status.text == nil
        error.text = state.error; error.isHidden = state.error == nil
        let rows = state.rows, selected = state.selected
        let key = rows.map { "\($0.id)|\(state.title($0))|\(state.summary($0))" }.joined(separator: ",") + "#\(selected?.id ?? "")#\(state.pending)"
        if key != shownKey {
            shownKey = key
            targets.arrangedSubviews.forEach { targets.removeArrangedSubview($0); $0.removeFromSuperview() }
            for row in rows {
                let chosen = row.id == selected?.id
                let button = UIKitMessageDialog.button("\(state.title(row))  ·  \(state.summary(row))", icon: chosen ? "checkmark" : nil) { [state] in state.select(row) }
                button.contentHorizontalAlignment = .leading
                button.accessibilityTraits = chosen ? [.button, .selected] : .button
                button.accessibilityIdentifier = "channel-overwrite-\(row.id)"
                targets.addArrangedSubview(button)
            }
            relayout()
        }
        guard let selected else { selectedTitle.text = nil; bits.isHidden = true; remove.isHidden = true; return }
        bits.isHidden = false
        selectedTitle.text = state.title(selected)
        remove.isHidden = !editing || state.isEveryone(selected); remove.isEnabled = !state.pending
        for (permission, control) in controls {
            control.selectedSegmentIndex = selected.state(permission.value).rawValue
            control.isEnabled = state.canSet(permission.value)
        }
    }
    private func confirmRemove() {
        guard let row = state.selected, !state.isEveryone(row), !state.pending else { return }
        let alert = UIAlertController(title: "Remove \(state.title(row))'s permissions?", message: "They go back to what their space roles allow in this channel.", preferredStyle: .alert)
        let cancel = UIAlertAction(title: "Cancel", style: .cancel)
        alert.addAction(cancel)
        alert.addAction(UIAlertAction(title: "Remove", style: .destructive) { [state] _ in state.run { try await state.remove(row) } })
        alert.preferredAction = cancel
        hostController?.present(alert, animated: !CaperAccessibility.reduceMotion)
    }
}
#endif
