#if os(macOS)
import AppKit

@MainActor final class AppKitSpaceEditor: AppKitSettingsDialog, NSTextFieldDelegate {
    private let state: NativeSpaceEditing
    private let name = AppKitKitField()
    private let people = AppKitPeopleField(placeholder: "Exact username", identifier: "space-invite-username", listIdentifier: "space-invite-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let membership = AppKitKit.stack([], spacing: 12)
    private let results = AppKitKit.label("", size: 12), failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let limit = AppKitSettingsDialog.note("You have reached your space limit.")
    private var save: AppKitKitButton!, invite: AppKitKitButton!, join: AppKitKitButton?
    private var shownMembers: [Member] = [], shownInvitations: [Member] = [], shownRoles: [SpaceRole] = []
    private var memberPending: Bool?
    private var started = false
    private var icon: AppKitSpaceIcon?
    override var dismissDisabled: Bool { state.creating }
    init(model: AppModel, managing: Bool, inviteOnly: Bool = false, channelID: String? = nil, close: @escaping () -> Void, joinInvite: @escaping () -> Void) {
        state = NativeSpaceEditing(model: model, managing: managing, inviteOnly: inviteOnly, close: close)
        super.init(title: state.title, detail: inviteOnly ? model.detail?.space.name ?? "" : managing ? "What you can change here follows your roles in this space." : "",
            closeLabel: "Close", identifier: "space-editor", close: close)
        subviews.compactMap { $0 as? NSScrollView }.first?.setAccessibilityIdentifier("space-settings-scroll")
        name.stringValue = state.name; name.placeholderString = "Gaming nights"; name.delegate = self
        name.setAccessibilityLabel("Space name")
        save = AppKitKitButton(managing ? "Save name" : "Create space", kind: managing ? .secondary : .primary) { [state] in state.save() }
        save.steadyTitles = managing ? ["Save name", "Saving…"] : ["Create space", "Creating…"]
        invite = AppKitKitButton("Invite") { [state] in state.invite() }
        people.changed = { [state] in state.username = $0 }; people.submit = { [state] in state.invite() }
        var rows: [NSView] = []
        // Each section shows for the bits that use it (docs/media.md, "Space permissions").
        if !inviteOnly, !managing || state.canRename { rows += [Self.heading("Space name"), name, save] }
        if managing {
            if !inviteOnly, model.detail?.space.demo != true, state.canRename {
                let icon = AppKitSpaceIcon(model: model); self.icon = icon; rows += [AppKitKit.divider(), icon]
            }
            // Custom emoji: no bit here; the emoji API reports canCreate/canManage itself.
            if !inviteOnly, let space = model.detail?.space, space.demo != true {
                rows += [AppKitKit.divider(), AppKitSpaceEmoji(model: model, spaceID: space.id)]
            }
            if model.canSeeInvitations {
                rows += [AppKitInviteLinks(state: NativeInviteLinks(model: model, showsDefault: inviteOnly, channelID: channelID)), AppKitKit.divider()]
            }
            if !inviteOnly {
                if model.can(Permission.viewSettings) || model.can(Permission.manageInvites) {
                    rows += [AppKitVanityLink(state: NativeVanityLink(model: model)), AppKitKit.divider()]
                }
                if model.can(Permission.manageSpace) { rows += [AppKitJoinMessages(state: NativeJoinMessages(model: model)), AppKitKit.divider()] }
                if model.detail?.space.demo != true, model.can(Permission.manageRoles) || model.can(Permission.viewSettings) {
                    rows += [AppKitSpaceRoles(state: NativeSpaceRoles(model: model)), AppKitKit.divider()]
                }
                if model.detail?.space.demo != true, model.can(Permission.viewAuditLog) {
                    rows += [AppKitAuditLog(state: NativeAuditLog(model: model)), AppKitKit.divider()]
                }
            }
            rows.append(membership)
            if state.canInvite { rows += [Self.heading("Invite by username"), people, invite, results] }
            // Only the owner deletes the space.
            if !inviteOnly, model.isOwner {
                rows += [AppKitKit.divider(), Self.heading("Delete space"), Self.note("Delete this space and all its channels for every member."),
                    AppKitKitButton("Delete space", kind: .destructive, icon: "trash") { [weak self] in
                        self?.confirm("Delete space", detail: "Delete \(model.detail?.space.name ?? "space") for everyone? All its channels and their messages will disappear from the space. This cannot be undone.", action: "Delete space") {
                            try await model.deleteCurrentSpace(); close()
                        }
                    }]
            }
        } else {
            rows.append(limit)
            let join = AppKitKitButton("Join with invite link", action: joinInvite); join.setAccessibilityIdentifier("join-invite-link")
            self.join = join
            rows += [AppKitKit.divider(), Self.note("Have an invite link?"), join]
        }
        rows.append(failure); setRows(rows); if managing { preferHeight(600) }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true; observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }); Task { [state] in await state.load() }
            if !state.managing { window?.makeFirstResponder(name) }
        } else if window == nil, started { observation.stop() }
    }
    func controlTextDidChange(_ notification: Notification) { state.name = name.stringValue; state.error = nil }
    private func render() {
        guard state.current else { state.close(); return }
        header.close.isEnabled = !state.creating; save.isEnabled = state.canSave
        save.title = state.pending ? (state.managing ? "Saving…" : "Creating…") : state.managing ? "Save name" : "Create space"
        join?.isEnabled = !state.pending; limit.isHidden = state.model.limits == nil || state.model.canCreateSpace
        people.candidates = state.candidates
        if people.text != state.username { people.setText(state.username) }
        invite.isEnabled = !state.pending && WorkspaceValidation.usernameError(state.username) == nil
        results.stringValue = state.memberError ?? state.memberStatus ?? ""; results.textColor = state.memberError == nil ? AppKitKit.muted : AppKitKit.error
        results.isHidden = results.stringValue.isEmpty
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
        if !state.pending, state.refocusMember { state.refocusMember = false; window?.makeFirstResponder(people.field) }
        let members = state.model.detail?.members ?? [], invitations = state.model.pendingMembers, roles = state.model.detail?.roles ?? []
        guard shownMembers != members || shownInvitations != invitations || shownRoles != roles || memberPending != state.pending else { return }
        shownMembers = members; shownInvitations = invitations; shownRoles = roles; memberPending = state.pending
        membership.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let model = state.model
        if model.canSeeInvitations {
            add(Self.heading("Pending invitations  \(invitations.count)"))
            for member in invitations {
                add(memberRow(member, action: model.can(Permission.manageInvites) ? "Cancel" : nil) { [state] in state.run { try await state.model.cancelSpaceInvitation(member) } })
            }
        }
        if !state.inviteOnly {
            let heading = Self.heading("Members  \(members.count)"); heading.setAccessibilityLabel("Members \(members.count)"); heading.setAccessibilityIdentifier("space-members-heading"); add(heading)
            for member in members {
                // Remove members needs a rank above theirs; nobody removes the owner.
                add(memberRow(member, action: model.canRemove(member) ? "Remove" : nil, roles: NativeMemberRoles.shows(model, member: member)) { [weak self] in
                    self?.confirm("Remove \(member.displayName)?", detail: "They’ll lose access to \(self?.state.name ?? "this space") and its channels. You can invite them again later.", action: "Remove") { [weak self] in
                        guard let self, self.state.current else { throw CancellationError() }; try await self.state.model.removeSpaceMember(member)
                    }
                })
            }
        }
    }
    private func add(_ view: NSView) { membership.addArrangedSubview(view); AppKitKit.fillWidth(view, of: membership) }
    private func memberRow(_ member: Member, action: String?, roles: Bool = false, perform: @escaping () -> Void) -> NSView {
        let model = state.model
        let openRoles: ((NSView) -> Void)? = roles ? { anchor in _ = CaperMenu.show(AppKitRoleMenuItem.memberRoles(model, member: member), below: anchor) } : nil
        return appKitWorkspaceMember(member, action: action, enabled: !state.pending, color: model.detail?.roleColor(of: member),
                                     roles: openRoles, perform: perform)
    }
    private func confirm(_ title: String, detail: String, action: String, perform: @escaping () async throws -> Void) {
        guard !state.pending else { return }
        appKitConfirmWorkspaceAction(in: self, title: title, detail: detail, action: action) { [state] in
            guard state.current else { throw CancellationError() }; try await perform()
        }
    }
}

@MainActor final class AppKitChannelEditor: AppKitSettingsDialog, NSTextFieldDelegate {
    private let state: NativeChannelEditing
    private let name = AppKitKitField(), failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let membership = AppKitKit.stack([], spacing: 12), members = AppKitKit.stack([], spacing: 8), invitations = AppKitKit.stack([], spacing: 8)
    private let people = AppKitPeopleField(placeholder: "Exact username", identifier: "channel-invite-username", listIdentifier: "channel-member-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let memberStatus = AppKitKit.label("", size: 12), memberFailure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let memberHeading = AppKitKit.label("Members", size: 14, weight: .bold), pendingHeading = AppKitKit.label("", size: 14, weight: .bold)
    private let privacyDetail = AppKitSettingsDialog.note("")
    private let categoryHeading = AppKitSettingsDialog.heading("Category"), categorySelect = AppKitCaperSelect()
    private var saveBar: NSStackView?
    private var privacy: AppKitKitSwitchRow!, invite: AppKitKitButton!, retry: AppKitKitButton!, save: AppKitKitButton!, reset: AppKitKitButton!, delete: AppKitKitButton!
    private var started = false
    private var shownMembers: [Member] = [], shownInvitations: [Member] = []
    private var memberEnabled: Bool?
    override var dismissDisabled: Bool { state.creating }
    /// `category` preselects one for a new channel ("Create channel in …").
    init(model: AppModel, channel: Channel?, category: String? = nil, close: @escaping () -> Void) {
        state = NativeChannelEditing(model: model, channel: channel, category: category, close: close)
        super.init(title: channel == nil ? "Create a channel" : "Channel settings", detail: "", closeLabel: "Close", identifier: "channel-editor", close: close)
        subviews.compactMap { $0 as? NSScrollView }.first?.setAccessibilityIdentifier("channel-settings-scroll")
        name.stringValue = state.name; name.placeholderString = "project-updates"; name.delegate = self
        name.setAccessibilityLabel("Channel name")
        privacy = AppKitKitSwitchRow(title: "Private channel", detail: nil, identifier: "channel-private") { [state] in state.privateChannel = $0 }
        categorySelect.onSelect = { [state] index in
            let choices = ChannelCategories.choices(state.categories)
            guard choices.indices.contains(index) else { return }; state.categoryID = choices[index].id; state.error = nil
        }
        categorySelect.setAccessibilityLabel("Category"); categorySelect.setAccessibilityIdentifier("channel-category")
        invite = AppKitKitButton("Invite") { [state] in state.invite() }; people.changed = { [state] in state.username = $0 }; people.submit = { [state] in state.invite() }
        retry = AppKitKitButton("Retry loading members") { [state] in Task { await state.loadMembers() } }
        save = AppKitKitButton("Create channel", kind: .primary) { [state] in state.save() }
        save.steadyTitles = ["Create channel", "Creating…", "Save changes", "Saving…"]
        reset = AppKitKitButton("Reset") { [state] in state.reset() }
        delete = AppKitKitButton("Delete channel", kind: .destructive, icon: "trash") { [weak self] in
            guard let self, let channel = self.state.channel else { return }
            self.confirm("Delete channel", detail: "Delete #\(channel.name) for everyone? This channel and its messages will disappear from the space. This cannot be undone.", action: "Delete channel") {
                try await model.deleteChannel(channel); close()
            }
        }
        for row in [memberHeading, memberFailure, retry!, people, invite!, memberStatus, members, pendingHeading, invitations] as [NSView] {
            membership.addArrangedSubview(row); AppKitKit.fillWidth(row, of: membership)
        }
        // Name, privacy, category and Delete need Manage channels; Permissions
        // shows with View settings or Manage roles (docs/media.md, "Space permissions").
        var rows: [NSView] = []
        if channel == nil || state.canManage {
            rows += [Self.heading("Channel name"), name, Self.note("Channels are where conversations happen around a topic. Use a name that is easy to find and understand."),
                     categoryHeading, categorySelect, privacy, privacyDetail]
        }
        rows += [failure, membership]
        if let channel, model.can(Permission.viewSettings) || model.can(Permission.manageRoles) {
            rows += [AppKitKit.divider(), AppKitChannelPermissions(state: NativeChannelPermissions(model: model, channel: channel)), AppKitKit.divider()]
        }
        if channel == nil || state.canManage { rows += [delete, save] }
        setRows(rows)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true; observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }); Task { [state] in await state.loadMembers() }
            if state.channel == nil { window?.makeFirstResponder(name) }
        } else if window == nil, started { observation.stop() }
    }
    func controlTextDidChange(_ notification: Notification) {
        state.name = WorkspaceValidation.normalizeChannelName(name.stringValue); if name.stringValue != state.name { name.stringValue = state.name }; state.error = nil
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)) { state.save(); return true }; return false
    }
    private func render() {
        guard state.current else { state.close(); return }
        if name.stringValue != state.name { name.stringValue = state.name }
        privacy.isOn = state.privateChannel; header.close.isEnabled = !state.creating
        // Web's CategorySelect: only once the space has categories.
        let choices = ChannelCategories.choices(state.categories), titles = choices.map { $0.title }, chosen = state.category
        categoryHeading.isHidden = state.categories.isEmpty; categorySelect.isHidden = state.categories.isEmpty
        if categorySelect.items != titles { categorySelect.items = titles }
        categorySelect.selectedIndex = choices.firstIndex { $0.id == chosen } ?? 0; categorySelect.isEnabled = !state.pending
        privacyDetail.stringValue = state.privateChannel ? "Only you and the people you add can view or join." : "Anyone in \(state.model.detail?.space.name ?? "this space") can view or join this channel."
        header.titleLabel.stringValue = state.channel == nil ? "Create a channel" : "Channel settings"
        if state.channel != nil, saveBar == nil {
            save.removeFromSuperview()
            let actions = NSStackView(views: [reset, save]); actions.spacing = 8
            let bar = AppKitKit.stack([Self.note("You have unsaved changes."), actions], spacing: 8)
            bar.edgeInsets = NSEdgeInsets(top: 12, left: 22, bottom: 12, right: 22)
            bar.wantsLayer = true; bar.layer?.backgroundColor = AppKitKit.raised.cgColor
            bar.setAccessibilityIdentifier("channel-save-bar"); setFooter(bar); saveBar = bar; preferHeight(600)
        }
        saveBar?.isHidden = !state.dirty
        save.title = state.pending ? (state.channel == nil ? "Creating…" : "Saving…") : state.channel == nil ? "Create channel" : "Save changes"
        save.isEnabled = state.canSave; reset.isEnabled = !state.pending
        delete.isHidden = state.channel == nil; delete.isEnabled = !state.pending
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
        membership.isHidden = state.channel?.private != true || !state.canSeeGrants
        // Private-channel grants: Manage roles adds and removes people.
        people.isHidden = !state.canGrant; invite.isHidden = !state.canGrant
        people.candidates = state.candidates; people.editable = !state.loadingMembers && state.membersError == nil
        if people.text != state.username { people.setText(state.username) }
        invite.isEnabled = people.editable && !state.pending && WorkspaceValidation.usernameError(state.username) == nil
        memberHeading.stringValue = state.loadingMembers ? "Loading members…" : "Members \(state.members.count)"
        memberFailure.stringValue = state.membersError ?? state.memberError ?? ""; memberFailure.isHidden = memberFailure.stringValue.isEmpty
        retry.isHidden = state.membersError == nil; retry.isEnabled = !state.loadingMembers
        memberStatus.stringValue = state.memberStatus ?? ""; memberStatus.isHidden = state.memberStatus == nil
        pendingHeading.stringValue = "Pending invitations  \(state.invitations.count)"
        if !state.pending, state.refocusMember { state.refocusMember = false; window?.makeFirstResponder(people.field) }
        let profiled = state.members.map(state.model.profiled), pending = state.invitations.map(state.model.profiled)
        let enabled = !state.pending && !state.loadingMembers && state.membersError == nil
        guard shownMembers != profiled || shownInvitations != pending || memberEnabled != enabled else { return }
        shownMembers = profiled; shownInvitations = pending; memberEnabled = enabled
        for stack in [members, invitations] { stack.arrangedSubviews.forEach { $0.removeFromSuperview() } }
        for member in profiled {
            let row = appKitWorkspaceMember(member, action: member.owner || !state.canGrant ? nil : "Remove", enabled: enabled,
                                            color: state.model.detail?.roleColor(of: member)) { [weak self, state] in
                self?.confirm("Remove \(member.displayName) from #\(state.channel?.name ?? "channel")?", detail: "They’ll lose access to this private channel. You can add them again later.", action: "Remove") { try await state.remove(member) }
            }
            members.addArrangedSubview(row); AppKitKit.fillWidth(row, of: members)
        }
        for member in pending {
            let row = appKitWorkspaceMember(member, action: state.canGrant ? "Cancel" : nil, enabled: enabled) { [state] in state.run { try await state.remove(member) } }
            invitations.addArrangedSubview(row); AppKitKit.fillWidth(row, of: invitations)
        }
    }
    private func confirm(_ title: String, detail: String, action: String, perform: @escaping () async throws -> Void) {
        guard !state.pending else { return }
        appKitConfirmWorkspaceAction(in: self, title: title, detail: detail, action: action) { [state] in
            guard state.current else { throw CancellationError() }; try await perform()
        }
    }
}

/// Web's CategoryDialog: a name, an optional emoji from the reaction picker,
/// and in edit mode Delete category behind a confirmation.
@MainActor final class AppKitCategoryEditor: AppKitSettingsDialog, NSTextFieldDelegate, NSPopoverDelegate {
    private let state: NativeCategoryEditing
    private let name = AppKitKitField(), failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var emoji: AppKitKitButton!, removeEmoji: AppKitKitButton!, save: AppKitKitButton!, delete: AppKitKitButton?
    private var popover: NSPopover?
    private var started = false
    override var dismissDisabled: Bool { state.pending }
    override var initialFocus: NSView? { name }
    init(model: AppModel, category: ChannelCategory?, close: @escaping () -> Void) {
        state = NativeCategoryEditing(model: model, category: category, close: close)
        super.init(title: state.title, detail: "Group related channels under a heading in the sidebar.", closeLabel: "Close", identifier: "category-editor", close: close)
        name.stringValue = state.name; name.placeholderString = "Projects"; name.delegate = self
        name.setAccessibilityLabel("Category name"); name.setAccessibilityIdentifier("category-name")
        emoji = AppKitKitButton("Add emoji") { [weak self] in self?.chooseEmoji() }; emoji.setAccessibilityIdentifier("category-emoji")
        removeEmoji = AppKitKitButton("Remove emoji", icon: "xmark") { [state] in state.emoji = nil }
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let emojiRow = NSStackView(views: [emoji, removeEmoji, spacer]); emojiRow.spacing = 8
        save = AppKitKitButton(state.saveLabel, kind: .primary) { [state] in state.save() }
        var rows: [NSView] = [Self.heading("Category name"), name, emojiRow, failure, save]
        if let category {
            let delete = AppKitKitButton("Delete category", kind: .destructive, icon: "trash") { [weak self] in
                guard let self, !self.state.pending else { return }
                appKitConfirmWorkspaceAction(in: self, title: "Delete category", detail: "Delete \(category.name)? \(ChannelCategories.deleteDetail)", action: "Delete category") { [state] in
                    try await state.delete(); state.close()
                }
            }
            rows += [Self.heading("Delete category"), Self.note("Its channels stay in the space, listed without a category."), delete]
            self.delete = delete
        }
        setRows(rows)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true; observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }); window?.makeFirstResponder(name)
        } else if window == nil, started { observation.stop(); popover?.close() }
    }
    func controlTextDidChange(_ notification: Notification) {
        let text = String(name.stringValue.prefix(50)); if name.stringValue != text { name.stringValue = text }; state.name = text
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)) { state.save(); return true }; return false
    }
    private func chooseEmoji() {
        guard !state.pending, popover == nil else { return }
        let popover = NSPopover(); popover.behavior = .transient; popover.delegate = self
        let close: () -> Void = { [weak popover] in popover?.close() }
        popover.contentViewController = AppKitReactionPicker(title: state.emoji == nil ? "Add emoji" : "Change emoji", close: close) { [state] in state.emoji = $0; close() }
        self.popover = popover
        popover.show(relativeTo: emoji.bounds, of: emoji, preferredEdge: .maxY)
    }
    func popoverDidClose(_ notification: Notification) {
        (notification.object as? NSPopover)?.contentViewController = nil
        popover = nil
    }
    private func render() {
        guard state.current else { state.close(); return }
        if name.stringValue != state.name { name.stringValue = state.name }
        header.close.isEnabled = !state.pending
        emoji.image = state.emoji.flatMap(NativePresentation.emojiImage(_:)).map { NSImage(cgImage: $0, size: NSSize(width: 18, height: 18)) }
        emoji.imagePosition = .imageLeading; emoji.imageHugsTitle = true
        emoji.title = state.emoji == nil ? "Add emoji" : "Change emoji"; emoji.setAccessibilityValue(state.emoji)
        emoji.isEnabled = !state.pending
        removeEmoji.isHidden = state.emoji == nil; removeEmoji.isEnabled = !state.pending
        removeEmoji.setAccessibilityLabel(state.emoji.map { "Remove emoji \($0)" } ?? "Remove emoji")
        save.title = state.saveLabel; save.isEnabled = state.canSave
        delete?.isEnabled = !state.pending
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
    }
}

/// Keep the confirmation open through the request and any retryable failure.
@MainActor private func appKitConfirmWorkspaceAction(in parent: NSView, title: String, detail: String, action: String,
                                                    perform: @escaping () async throws -> Void) {
    guard let window = parent.window, window.attachedSheet == nil else { return }
    let sheet = NSWindow()
    let content = AppKitConfirmationDialog(title: title, detail: detail, action: action, close: { [weak sheet] in
        guard let sheet else { return }; sheet.sheetParent?.endSheet(sheet); sheet.orderOut(nil)
    }, perform: perform)
    let width = min(500, max(1, window.contentLayoutRect.width - 32))
    content.widthAnchor.constraint(equalToConstant: width).isActive = true
    sheet.contentView = content; content.layoutSubtreeIfNeeded()
    sheet.setContentSize(NSSize(width: width, height: ceil(content.fittingSize.height)))
    sheet.initialFirstResponder = content.initialFocus
    window.beginSheet(sheet)
    // A sheet doesn't apply initialFirstResponder; start on Cancel explicitly.
    if let focus = content.initialFocus { sheet.makeFirstResponder(focus) }
}

/// `color`: the member's highest colored role; `roles` opens their Roles checkboxes below the button.
@MainActor private func appKitWorkspaceMember(_ member: Member, action: String?, enabled: Bool, color: Int? = nil,
                                              roles: ((NSView) -> Void)? = nil, perform: @escaping () -> Void) -> NSView {
    let avatar = AppKitAvatar(); avatar.update(name: member.displayName, avatarId: member.avatarId, picture: member.avatarPicture)
    avatar.translatesAutoresizingMaskIntoConstraints = false; avatar.widthAnchor.constraint(equalToConstant: 30).isActive = true; avatar.heightAnchor.constraint(equalToConstant: 30).isActive = true
    let names = AppKitKit.stack([AppKitKit.label(member.displayName, size: 12, weight: .bold, color: color.map(NSColor.init(caperRGB:))),
                                 AppKitKit.label("@\(member.username)\(member.owner ? " · Owner" : "")", size: 11, color: AppKitKit.muted)], spacing: 1)
    let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
    let row = NSStackView(views: [avatar, names, spacer]); row.spacing = 10
    if let roles {
        weak var anchor: AppKitKitButton?
        let button = AppKitKitButton(NativeMemberRoles.title, icon: "person.badge.key") { if let anchor { roles(anchor) } }
        anchor = button; button.isEnabled = enabled; button.setAccessibilityLabel("Roles for \(member.displayName)")
        row.addArrangedSubview(button)
    }
    if let action { let button = AppKitKitButton(action, action: perform); button.isEnabled = enabled; row.addArrangedSubview(button) }
    return row
}
#endif
