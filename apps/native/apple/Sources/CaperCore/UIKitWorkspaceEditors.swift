#if os(iOS)
import UIKit

@MainActor final class UIKitSpaceEditor: UIKitMessageDialog {
    private let state: NativeSpaceEditing
    private let channelID: String?
    private let joinInvite: () -> Void
    private let name = UIKitMessageDialog.workspaceField("Gaming nights", label: "Space name")
    private let people = UIKitPeopleField(identifier: "space-invite-username", listIdentifier: "space-invite-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let membership = UIStackView()
    private let results = UIKitMessageDialog.label(""), failure = UIKitMessageDialog.label("", error: true), limit = UIKitMessageDialog.label("You have reached your space limit.")
    private var save: UIButton!, invite: UIButton!, join: UIButton!
    private var shownMembers: [Member] = [], shownInvitations: [Member] = []
    private var memberPending: Bool?
    override var dismissDisabled: Bool { state.creating }
    init(model: AppModel, managing: Bool, inviteOnly: Bool = false, channelID: String? = nil, close: @escaping () -> Void, joinInvite: @escaping () -> Void) {
        state = NativeSpaceEditing(model: model, managing: managing, inviteOnly: inviteOnly, close: close)
        self.channelID = channelID; self.joinInvite = joinInvite; super.init(title: state.title, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); body.superview?.accessibilityIdentifier = "space-settings-scroll"
        name.text = state.name; name.addAction(UIAction { [weak self] _ in guard let self else { return }; self.state.name = self.name.text ?? ""; self.state.error = nil }, for: .editingChanged)
        save = Self.button(state.managing ? "Save name" : "Create space", primary: !state.managing) { [state] in state.save() }
        invite = Self.button("Invite") { [state] in state.invite() }
        people.changed = { [state] in state.username = $0 }; people.submit = { [state] in state.invite() }
        people.heightChanged = { [weak self] in self?.parent?.view.setNeedsLayout() }
        // Each section shows for the bits that use it (docs/media.md, "Space permissions").
        let model = state.model
        if !state.inviteOnly, !state.managing || state.canRename { [Self.label("Space name", bold: true), name, save!].forEach(body.addArrangedSubview) }
        if state.managing {
            if !state.inviteOnly, model.detail?.space.demo != true, state.canRename {
                body.addArrangedSubview(UIKitSpaceIcon(model: model, present: { [weak self] in self?.present($0, animated: false) }))
            }
            // Custom emoji: no bit here; the emoji API reports canCreate/canManage itself.
            if !state.inviteOnly, let space = model.detail?.space, space.demo != true {
                body.addArrangedSubview(UIKitSpaceEmoji(model: model, spaceID: space.id, present: { [weak self] in self?.present($0, animated: false) }))
            }
            if model.canSeeInvitations {
                let links = UIKitInviteLinks(state: NativeInviteLinks(model: model, showsDefault: state.inviteOnly, channelID: channelID), present: { [weak self] in self?.present($0, animated: false) })
                body.addArrangedSubview(links)
            }
            if !state.inviteOnly {
                if model.can(Permission.viewSettings) || model.can(Permission.manageInvites) {
                    body.addArrangedSubview(UIKitVanityLink(state: NativeVanityLink(model: model), present: { [weak self] in self?.present($0, animated: false) }))
                }
                if model.can(Permission.manageSpace) { body.addArrangedSubview(UIKitJoinMessages(state: NativeJoinMessages(model: model))) }
                if model.detail?.space.demo != true, model.can(Permission.manageRoles) || model.can(Permission.viewSettings) {
                    body.addArrangedSubview(UIKitSpaceRoles(state: NativeSpaceRoles(model: model)))
                }
                if model.detail?.space.demo != true, model.can(Permission.viewAuditLog) {
                    body.addArrangedSubview(UIKitAuditLog(state: NativeAuditLog(model: model)))
                }
            }
            membership.axis = .vertical; membership.spacing = 12
            body.addArrangedSubview(membership)
            if state.canInvite { [Self.label("Invite by username", size: 14, bold: true), people, invite!, results].forEach(body.addArrangedSubview) }
            // Only the owner deletes the space.
            if !state.inviteOnly, model.isOwner {
                body.addArrangedSubview(Self.label("Delete this space and all its channels for every member."))
                body.addArrangedSubview(Self.button("Delete space", icon: "trash") { [weak self] in
                    guard let self, !self.state.pending else { return }
                    self.confirm("Delete space", detail: "Delete \(self.state.model.detail?.space.name ?? "space") for everyone? All its channels and their messages will disappear from the space. This cannot be undone.", action: "Delete space") { [state] in
                        try await state.model.deleteCurrentSpace(); state.close()
                    }
                })
            }
        } else {
            join = Self.button("Join with invite link", action: joinInvite); join.accessibilityIdentifier = "join-invite-link"
            [limit, Self.label("Have an invite link?"), join!].forEach(body.addArrangedSubview)
        }
        body.addArrangedSubview(failure); observe(); Task { [state] in await state.load() }
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); if !state.managing { name.becomeFirstResponder() } }
    override func render() {
        guard state.current else { close(); return }
        save.isEnabled = state.canSave; save.configuration?.title = state.pending ? (state.managing ? "Saving…" : "Creating…") : state.managing ? "Save name" : "Create space"
        join?.isEnabled = !state.pending; limit.isHidden = state.model.limits == nil || state.model.canCreateSpace
        people.candidates = state.candidates; if people.text != state.username { people.setText(state.username) }
        invite.isEnabled = !state.pending && WorkspaceValidation.usernameError(state.username) == nil
        results.text = state.memberError ?? state.memberStatus; results.textColor = UIColor(state.memberError == nil ? CaperTheme.muted : CaperTheme.error); results.isHidden = results.text == nil
        failure.text = state.error; failure.isHidden = state.error == nil
        if !state.pending, state.refocusMember { state.refocusMember = false; people.field.becomeFirstResponder() }
        let members = state.model.detail?.members ?? [], invitations = state.model.pendingMembers
        guard memberPending == nil || shownMembers != members || shownInvitations != invitations || memberPending != state.pending else { return }
        shownMembers = members; shownInvitations = invitations; memberPending = state.pending
        membership.arrangedSubviews.forEach { membership.removeArrangedSubview($0); $0.removeFromSuperview() }
        let model = state.model
        if model.canSeeInvitations {
            membership.addArrangedSubview(Self.label("Pending invitations  \(invitations.count)", size: 14, bold: true))
            for member in invitations {
                membership.addArrangedSubview(Self.workspaceMember(member, action: model.can(Permission.manageInvites) ? "Cancel" : nil, enabled: !state.pending) { [state] in state.run { try await state.model.cancelSpaceInvitation(member) } })
            }
        }
        if !state.inviteOnly {
            let heading = Self.label("Members  \(members.count)", size: 14, bold: true); heading.accessibilityLabel = "Members \(members.count)"; heading.accessibilityIdentifier = "space-members-heading"
            membership.addArrangedSubview(heading)
            for member in members {
                // Remove members needs a rank above theirs; nobody removes the owner.
                membership.addArrangedSubview(Self.workspaceMember(member, action: model.canRemove(member) ? "Remove" : nil, enabled: !state.pending,
                                                                   color: model.detail?.roleColor(of: member),
                                                                   roles: NativeMemberRoles.shows(model, member: member) ? UIKitMemberRoles.menu(model, member: member) : nil) { [weak self, state] in
                    self?.confirm("Remove \(member.displayName)?", detail: "They’ll lose access to \(state.name ?? "this space") and its channels. You can invite them again later.", action: "Remove") { try await state.model.removeSpaceMember(member) }
                })
            }
        }
    }
    private func confirm(_ title: String, detail: String, action: String, perform: @escaping () async throws -> Void) {
        guard !state.pending else { return }
        confirmWorkspaceAction(title, detail: detail, action: action) { [state] in
            guard state.current else { throw CancellationError() }; try await perform()
        }
    }
}

@MainActor final class UIKitChannelEditor: UIKitMessageDialog, UITextFieldDelegate {
    private let state: NativeChannelEditing
    private let name = UIKitMessageDialog.workspaceField("project-updates", label: "Channel name")
    private let privacy = UISwitch(), privacyDetail = UIKitMessageDialog.label("")
    private let categoryHeading = UIKitMessageDialog.label("Category", bold: true)
    private var categoryPicker: UIButton!
    private let membership = UIStackView(), members = UIStackView(), invitations = UIStackView()
    private let people = UIKitPeopleField(identifier: "channel-invite-username", listIdentifier: "channel-member-suggestions", normalize: WorkspaceValidation.normalizeUsername)
    private let failure = UIKitMessageDialog.label("", error: true), memberFailure = UIKitMessageDialog.label("", error: true), memberStatus = UIKitMessageDialog.label("")
    private let memberHeading = UIKitMessageDialog.label("Members", size: 14, bold: true), pendingHeading = UIKitMessageDialog.label("", size: 14, bold: true)
    private var saveBar: UIStackView?
    private var save: UIButton!, reset: UIButton!, delete: UIButton!, invite: UIButton!, retry: UIButton!
    private var shownMembers: [Member] = [], shownInvitations: [Member] = []
    private var memberEnabled: Bool?
    override var dismissDisabled: Bool { state.creating }
    /// `category` preselects one for a new channel ("Create channel in …").
    init(model: AppModel, channel: Channel?, category: String? = nil, close: @escaping () -> Void) {
        state = NativeChannelEditing(model: model, channel: channel, category: category, close: close)
        super.init(title: channel == nil ? "Create a channel" : "Channel settings", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); body.superview?.accessibilityIdentifier = "channel-settings-scroll"
        name.text = state.name; name.delegate = self; name.autocapitalizationType = .none; name.autocorrectionType = .no
        name.addAction(UIAction { [weak self] _ in self?.nameChanged() }, for: .editingChanged)
        privacy.accessibilityLabel = "Private channel"; privacy.onTintColor = UIColor(CaperTheme.terracotta)
        privacy.addAction(UIAction { [weak self] _ in guard let self else { return }; self.state.privateChannel = self.privacy.isOn }, for: .valueChanged)
        let toggle = UIStackView(arrangedSubviews: [Self.label("Private channel", size: 13, bold: true), privacy]); toggle.spacing = 10
        categoryPicker = Self.button("No category") {}; categoryPicker.showsMenuAsPrimaryAction = true
        categoryPicker.accessibilityLabel = "Category"; categoryPicker.accessibilityIdentifier = "channel-category"
        save = Self.button("Create channel", primary: true) { [state] in state.save() }; reset = Self.button("Reset") { [state] in state.reset() }
        delete = Self.button("Delete channel", icon: "trash") { [weak self] in
            guard let self, let channel = self.state.channel else { return }
            self.confirm("Delete channel", detail: "Delete #\(channel.name) for everyone? This channel and its messages will disappear from the space. This cannot be undone.", action: "Delete channel") { [state] in
                try await state.model.deleteChannel(channel); state.close()
            }
        }
        invite = Self.button("Invite") { [state] in state.invite() }; retry = Self.button("Retry loading members") { [state] in Task { await state.loadMembers() } }
        people.changed = { [state] in state.username = $0 }; people.submit = { [state] in state.invite() }; people.heightChanged = { [weak self] in self?.parent?.view.setNeedsLayout() }
        for stack in [membership, members, invitations] { stack.axis = .vertical; stack.spacing = 12 }
        [memberHeading, memberFailure, retry!, people, invite!, memberStatus, members, pendingHeading, invitations].forEach(membership.addArrangedSubview)
        // Name, privacy, category and Delete need Manage channels; Permissions
        // shows with View settings or Manage roles (docs/media.md, "Space permissions").
        let manages = state.channel == nil || state.canManage
        if manages {
            [Self.label("Channel name", bold: true), name, Self.label("Channels are where conversations happen around a topic. Use a name that is easy to find and understand."),
             categoryHeading, categoryPicker!, toggle, privacyDetail].forEach(body.addArrangedSubview)
        }
        [failure, membership].forEach(body.addArrangedSubview)
        if let channel = state.channel, state.model.can(Permission.viewSettings) || state.model.can(Permission.manageRoles) {
            body.addArrangedSubview(UIKitChannelPermissions(state: NativeChannelPermissions(model: state.model, channel: channel)))
        }
        if manages { [delete!, save!].forEach(body.addArrangedSubview) }
        observe(); Task { [state] in await state.loadMembers() }
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); if state.channel == nil { name.becomeFirstResponder() } }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool { state.save(); return false }
    private func nameChanged() {
        guard name.markedTextRange == nil else { return }
        state.name = WorkspaceValidation.normalizeChannelName(name.text ?? ""); if name.text != state.name { name.text = state.name }; state.error = nil
    }
    override func render() {
        guard state.current else { close(); return }
        if name.text != state.name, name.markedTextRange == nil { name.text = state.name }
        privacy.isOn = state.privateChannel
        // Web's CategorySelect: only once the space has categories.
        let choices = ChannelCategories.choices(state.categories), chosen = state.category
        categoryHeading.isHidden = state.categories.isEmpty; categoryPicker.isHidden = state.categories.isEmpty
        categoryPicker.isEnabled = !state.pending
        categoryPicker.configuration?.title = choices.first { $0.id == chosen }?.title ?? "No category"
        categoryPicker.accessibilityValue = categoryPicker.configuration?.title
        categoryPicker.menu = UIMenu(children: choices.map { choice in
            UIAction(title: choice.title, state: choice.id == chosen ? .on : .off) { [state] _ in state.categoryID = choice.id; state.error = nil }
        })
        privacyDetail.text = state.privateChannel ? "Only you and the people you add can view or join." : "Anyone in \(state.model.detail?.space.name ?? "this space") can view or join this channel."
        setTitle(state.channel == nil ? "Create a channel" : "Channel settings")
        if state.channel != nil, saveBar == nil {
            body.removeArrangedSubview(save); save.removeFromSuperview()
            let actions = UIStackView(arrangedSubviews: [reset, save]); actions.spacing = 8
            let bar = UIStackView(arrangedSubviews: [Self.label("You have unsaved changes."), actions]); bar.axis = .vertical; bar.spacing = 8
            bar.isLayoutMarginsRelativeArrangement = true; bar.layoutMargins = UIEdgeInsets(top: 12, left: 16, bottom: 12, right: 16)
            bar.backgroundColor = UIColor(CaperTheme.raised); bar.accessibilityIdentifier = "channel-save-bar"
            setFooter(bar); saveBar = bar; idealHeight = 600
        }
        saveBar?.isHidden = !state.dirty
        save.configuration?.title = state.pending ? (state.channel == nil ? "Creating…" : "Saving…") : state.channel == nil ? "Create channel" : "Save changes"
        save.isEnabled = state.canSave; reset.isEnabled = !state.pending
        delete.isHidden = state.channel == nil; delete.isEnabled = !state.pending
        failure.text = state.error; failure.isHidden = state.error == nil; membership.isHidden = state.channel?.private != true || !state.canSeeGrants
        // Private-channel grants: Manage roles adds and removes people.
        people.isHidden = !state.canGrant; invite.isHidden = !state.canGrant
        people.candidates = state.candidates; people.editable = !state.loadingMembers && state.membersError == nil
        if people.text != state.username { people.setText(state.username) }
        invite.isEnabled = people.editable && !state.pending && WorkspaceValidation.usernameError(state.username) == nil
        memberHeading.text = state.loadingMembers ? "Loading members…" : "Members \(state.members.count)"
        memberFailure.text = state.membersError ?? state.memberError; memberFailure.isHidden = memberFailure.text == nil
        retry.isHidden = state.membersError == nil; retry.isEnabled = !state.loadingMembers
        memberStatus.text = state.memberStatus; memberStatus.isHidden = state.memberStatus == nil; pendingHeading.text = "Pending invitations  \(state.invitations.count)"
        if !state.pending, state.refocusMember { state.refocusMember = false; people.field.becomeFirstResponder() }
        let next = state.members.map { state.model.profiled($0) }, pending = state.invitations.map { state.model.profiled($0) }
        let enabled = !state.pending && !state.loadingMembers && state.membersError == nil
        guard shownMembers != next || shownInvitations != pending || memberEnabled != enabled else { return }
        shownMembers = next; shownInvitations = pending; memberEnabled = enabled
        for stack in [members, invitations] { stack.arrangedSubviews.forEach { stack.removeArrangedSubview($0); $0.removeFromSuperview() } }
        for member in next {
            members.addArrangedSubview(Self.workspaceMember(member, action: member.owner || !state.canGrant ? nil : "Remove", enabled: enabled,
                                                            color: state.model.detail?.roleColor(of: member)) { [weak self, state] in
                self?.confirm("Remove \(member.displayName) from #\(state.channel?.name ?? "channel")?", detail: "They’ll lose access to this private channel. You can add them again later.", action: "Remove") { try await state.remove(member) }
            })
        }
        for member in pending { invitations.addArrangedSubview(Self.workspaceMember(member, action: state.canGrant ? "Cancel" : nil, enabled: enabled) { [state] in state.run { try await state.remove(member) } }) }
    }
    private func confirm(_ title: String, detail: String, action: String, perform: @escaping () async throws -> Void) {
        guard !state.pending else { return }
        confirmWorkspaceAction(title, detail: detail, action: action) { [state] in
            guard state.current else { throw CancellationError() }; try await perform()
        }
    }
}

/// Web's CategoryDialog: a name, an optional emoji from the reaction picker,
/// and in edit mode Delete category behind a confirmation.
@MainActor final class UIKitCategoryEditor: UIKitMessageDialog, UITextFieldDelegate {
    private let state: NativeCategoryEditing
    private let name = UIKitMessageDialog.workspaceField("Projects", label: "Category name")
    private let failure = UIKitMessageDialog.label("", error: true)
    private var emoji: UIButton!, removeEmoji: UIButton!, save: UIButton!, delete: UIButton?
    override var dismissDisabled: Bool { state.pending }
    init(model: AppModel, category: ChannelCategory?, close: @escaping () -> Void) {
        state = NativeCategoryEditing(model: model, category: category, close: close); super.init(title: state.title, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); body.superview?.accessibilityIdentifier = "category-settings-scroll"
        name.text = state.name; name.delegate = self; name.accessibilityIdentifier = "category-name"
        name.addAction(UIAction { [weak self] _ in guard let self else { return }; self.state.name = String((self.name.text ?? "").prefix(50)) }, for: .editingChanged)
        emoji = Self.button("Add emoji") { [weak self] in self?.chooseEmoji() }; emoji.accessibilityIdentifier = "category-emoji"
        removeEmoji = Self.button("Remove emoji", icon: "xmark") { [state] in state.emoji = nil }
        let emojiRow = UIStackView(arrangedSubviews: [emoji, removeEmoji]); emojiRow.spacing = 8; emojiRow.distribution = .fillEqually
        save = Self.button(state.saveLabel, primary: true) { [state] in state.save() }
        [Self.label("Group related channels under a heading in the sidebar."), Self.label("Category name", bold: true), name, emojiRow, failure, save!].forEach(body.addArrangedSubview)
        if let category = state.category {
            let delete = Self.button("Delete category", icon: "trash") { [weak self] in
                guard let self, !self.state.pending else { return }
                self.confirmWorkspaceAction("Delete category", detail: "Delete \(category.name)? \(ChannelCategories.deleteDetail)", action: "Delete category") { [state] in
                    try await state.delete(); state.close()
                }
            }
            [Self.label("Delete category", size: 14, bold: true), Self.label("Its channels stay in the space, listed without a category."), delete].forEach(body.addArrangedSubview)
            self.delete = delete
        }
        observe()
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); name.becomeFirstResponder() }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool { state.save(); return false }
    private func chooseEmoji() {
        guard !state.pending, presentedViewController == nil else { return }
        let close: () -> Void = { [weak self] in self?.presentedViewController?.dismiss(animated: false) }
        let picker = UIKitReactionPicker(title: state.emoji == nil ? "Add emoji" : "Change emoji", close: close) { [state] in state.emoji = $0; close() }
        UIKitHosting.sheet(picker, background: CaperTheme.surface)
        present(picker, animated: !CaperAccessibility.reduceMotion)
    }
    override func render() {
        guard state.current else { close(); return }
        if name.text != state.name, name.markedTextRange == nil { name.text = state.name }
        emoji.configuration?.title = state.emoji == nil ? "Add emoji" : "Change emoji"
        emoji.configuration?.image = state.emoji.flatMap(UIKitReactions.artwork(_:)).map { UIImage(cgImage: $0, scale: CGFloat($0.width) / 20, orientation: .up) }
        emoji.configuration?.imagePlacement = .leading; emoji.configuration?.imagePadding = 6
        emoji.accessibilityValue = state.emoji
        emoji.isEnabled = !state.pending
        removeEmoji.isHidden = state.emoji == nil; removeEmoji.isEnabled = !state.pending
        removeEmoji.accessibilityLabel = state.emoji.map { "Remove emoji \($0)" }
        save.configuration?.title = state.saveLabel; save.isEnabled = state.canSave
        delete?.isEnabled = !state.pending
        failure.text = state.error; failure.isHidden = state.error == nil
    }
}

extension UIKitMessageDialog {
    fileprivate func confirmWorkspaceAction(_ title: String, detail: String, action: String, perform: @escaping () async throws -> Void) {
        guard presentedViewController == nil else { return }
        let confirmation = UIKitConfirmationDialog(title: title, detail: detail, action: action,
            pendingLabel: action.hasPrefix("Delete") ? "Deleting…" : "Removing…",
            close: { [weak self] in self?.presentedViewController?.dismiss(animated: false) }, perform: perform)
        UIKitHosting.sheet(confirmation, background: CaperTheme.surface)
        present(confirmation, animated: false)
    }
    static func workspaceField(_ placeholder: String, label: String) -> UITextField {
        let field = UITextField(); field.placeholder = placeholder; field.accessibilityLabel = label; field.borderStyle = .roundedRect
        field.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 14) ?? .systemFont(ofSize: 14)); field.adjustsFontForContentSizeCategory = true
        field.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true; return field
    }
    /// `color`: the member's highest colored role; `roles`: their Roles checkboxes, as a menu button.
    static func workspaceMember(_ member: Member, action: String?, enabled: Bool, color: Int? = nil, roles: UIMenu? = nil,
                                perform: @escaping () -> Void) -> UIView {
        let avatar = UIKitAvatar(side: 30); avatar.show(name: member.displayName, avatarID: member.avatarId, picture: member.avatarPicture)
        let title = label(member.displayName, size: 12, bold: true)
        if let color { title.textColor = UIColor(caperRGB: color) }
        let names = UIStackView(arrangedSubviews: [title, label("@\(member.username)\(member.owner ? " · Owner" : "")", size: 11)])
        names.axis = .vertical; names.spacing = 1
        let row = UIStackView(arrangedSubviews: [avatar, names]); row.spacing = 10; row.alignment = .center
        if let roles {
            let button = button(NativeMemberRoles.title) {}; button.showsMenuAsPrimaryAction = true; button.menu = roles
            button.isEnabled = enabled; button.accessibilityLabel = "Roles for \(member.displayName)"
            button.setContentHuggingPriority(.required, for: .horizontal); row.addArrangedSubview(button)
        }
        if let action { let button = button(action, action: perform); button.isEnabled = enabled; button.setContentHuggingPriority(.required, for: .horizontal); row.addArrangedSubview(button) }
        return row
    }
}
#endif
