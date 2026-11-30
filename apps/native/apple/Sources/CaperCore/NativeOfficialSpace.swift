#if os(macOS)
import AppKit

/// The "Official" pill (web's OfficialBadge): a check seal and the word in
/// the botanical accent on neutral chrome. The server marks the space; no
/// owner can claim it.
@MainActor enum AppKitOfficialBadge {
    static func pill() -> NSView {
        let icon = NSImageView()
        icon.image = NSImage(systemSymbolName: OfficialSpace.symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 11, weight: .semibold))
        icon.contentTintColor = AppKitKit.terracottaBright
        let label = AppKitKit.label(OfficialSpace.badge, size: 11, weight: .bold, color: AppKitKit.terracottaBright, wraps: false)
        let pill = NSStackView(views: [icon, label]); pill.orientation = .horizontal; pill.spacing = 4
        pill.edgeInsets = NSEdgeInsets(top: 3, left: 8, bottom: 3, right: 8)
        pill.wantsLayer = true
        pill.layer?.cornerRadius = CaperTheme.Radius.pill; pill.layer?.borderWidth = 1
        pill.layer?.borderColor = AppKitKit.border.cgColor; pill.layer?.backgroundColor = AppKitKit.raised.cgColor
        pill.setContentHuggingPriority(.required, for: .horizontal)
        pill.toolTip = OfficialSpace.badgeHelp
        icon.setAccessibilityElement(false); label.setAccessibilityElement(false)
        pill.setAccessibilityElement(true); pill.setAccessibilityRole(.staticText)
        pill.setAccessibilityLabel(OfficialSpace.badgeHelp)
        return pill
    }
}

/// The one-time offer to join the official Caper space (web's
/// OfficialSpaceOffer). Join space or Not now answers it on every device;
/// closing it any other way answers nothing, so it shows again next launch.
@MainActor final class AppKitOfficialSpaceOffer: NSView, AppKitDialogContent {
    private let model: AppModel
    private let close: () -> Void
    private let header: AppKitDialogHeader
    private let error = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var notNow: AppKitKitButton!
    private var join: AppKitKitButton!
    private(set) var dismissDisabled = false
    var initialFocus: NSView? { join }

    init(model: AppModel, offer: OfficialSpaceOffer, space: Space, close: @escaping () -> Void) {
        self.model = model; self.close = close
        var dismiss: () -> Void = {}
        header = AppKitDialogHeader(title: OfficialSpace.title, closeLabel: "Close") { dismiss() }
        super.init(frame: .zero)
        setAccessibilityIdentifier("official-space-offer")
        dismiss = { [weak self] in if self?.dismissDisabled == false { close() } }
        let icon = AppKitAvatar(corner: 16)
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.widthAnchor.constraint(equalToConstant: 56).isActive = true; icon.heightAnchor.constraint(equalToConstant: 56).isActive = true
        icon.update(name: space.name, avatarId: nil, picture: space.iconPicture)
        icon.setAccessibilityElement(false)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let top = NSStackView(views: [icon, AppKitOfficialBadge.pill(), spacer]); top.orientation = .horizontal; top.spacing = 12; top.alignment = .centerY
        let heading = AppKitKit.label(OfficialSpace.heading(space), size: 17, weight: .bold)
        heading.isSelectable = true
        let about = AppKitKit.label(OfficialSpace.body, size: 13)
        let mention = AppKitKit.label("", size: 13)
        let text = NSMutableAttributedString(string: OfficialSpace.mentionLead, attributes: [.font: AppKitKit.font(13), .foregroundColor: AppKitKit.text])
        text.append(NSAttributedString(string: OfficialSpace.teamName, attributes: [.font: AppKitKit.font(13, weight: .bold), .foregroundColor: AppKitKit.text]))
        text.append(NSAttributedString(string: OfficialSpace.mentionTail, attributes: [.font: AppKitKit.font(13), .foregroundColor: AppKitKit.text]))
        mention.attributedStringValue = text
        var rows: [NSView] = [top, heading, about, mention]
        if let members = OfficialSpace.members(offer.memberCount ?? 0) { rows.append(AppKitKit.label(members, size: 12, color: AppKitKit.muted)) }
        notNow = AppKitKitButton("Not now") { [weak self] in self?.respond(joining: false) }
        notNow.setAccessibilityIdentifier("official-space-not-now")
        join = AppKitKitButton("Join space", kind: .primary) { [weak self] in self?.respond(joining: true) }
        join.setAccessibilityIdentifier("official-space-join")
        join.keyEquivalent = "\r"
        error.isHidden = true
        let gap = NSView(); gap.setContentHuggingPriority(.init(1), for: .horizontal)
        let buttons = NSStackView(views: [gap, notNow, join]); buttons.orientation = .horizontal; buttons.spacing = 8
        rows += [error, buttons]
        let body = AppKitKit.stack(rows, spacing: 14)
        for row in rows { AppKitKit.fillWidth(row, of: body) }
        addSubview(header); addSubview(body)
        NSLayoutConstraint.activate([
            header.leadingAnchor.constraint(equalTo: leadingAnchor), header.trailingAnchor.constraint(equalTo: trailingAnchor),
            header.topAnchor.constraint(equalTo: topAnchor),
            body.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            body.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            body.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 18),
            body.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -22),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func respond(joining: Bool) {
        guard !dismissDisabled else { return }
        dismissDisabled = true; error.isHidden = true
        notNow.isEnabled = false; join.isEnabled = false; header.close.isEnabled = false
        if joining { join.title = "Joining…" } else { notNow.title = "Saving…" }
        Task { [weak self, model, close] in
            do {
                if joining { try await model.joinOfficialSpace() } else { try await model.dismissOfficialSpace() }
                close()
            } catch {
                self?.error.stringValue = FriendlyError.message(for: error); self?.error.isHidden = false
            }
            guard let self else { return }
            self.dismissDisabled = false
            self.notNow.title = "Not now"; self.join.title = "Join space"
            self.notNow.isEnabled = true; self.join.isEnabled = true; self.header.close.isEnabled = true
        }
    }
}
#elseif os(iOS)
import UIKit

/// The "Official" pill (web's OfficialBadge): a check seal and the word in
/// the botanical accent on neutral chrome.
@MainActor enum UIKitOfficialBadge {
    static func pill() -> UIView {
        let icon = UIImageView(image: UIImage(systemName: OfficialSpace.symbol,
                                              withConfiguration: UIImage.SymbolConfiguration(pointSize: 11, weight: .semibold)))
        icon.tintColor = UIColor(CaperTheme.terracottaBright)
        let label = UILabel(); label.text = OfficialSpace.badge
        label.font = UIFont(name: "Figtree-Bold", size: 11) ?? .boldSystemFont(ofSize: 11)
        label.textColor = UIColor(CaperTheme.terracottaBright)
        let pill = UIStackView(arrangedSubviews: [icon, label]); pill.spacing = 4; pill.alignment = .center
        pill.isLayoutMarginsRelativeArrangement = true
        pill.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 3, leading: 8, bottom: 3, trailing: 8)
        pill.backgroundColor = UIColor(CaperTheme.raised)
        pill.layer.cornerRadius = CaperTheme.Radius.pill; pill.layer.borderWidth = 1; pill.layer.borderColor = UIColor(CaperTheme.border).cgColor
        pill.setContentHuggingPriority(.required, for: .horizontal)
        pill.isAccessibilityElement = true; pill.accessibilityLabel = OfficialSpace.badgeHelp
        return pill
    }
}

/// The one-time offer to join the official Caper space (web's
/// OfficialSpaceOffer). Join space or Not now answers it on every device;
/// closing it any other way answers nothing, so it shows again next launch.
@MainActor final class UIKitOfficialSpaceOffer: UIKitMessageDialog {
    private let model: AppModel
    private let offer: OfficialSpaceOffer
    private let space: Space
    private let status = UIKitMessageDialog.label("", error: true)
    private var notNow: UIButton!
    private var join: UIButton!
    /// true while joining, false while saving Not now.
    private var pending: Bool?
    override var dismissDisabled: Bool { pending != nil }

    init(model: AppModel, offer: OfficialSpaceOffer, space: Space, close: @escaping () -> Void) {
        self.model = model; self.offer = offer; self.space = space
        super.init(title: OfficialSpace.title, close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad()
        view.accessibilityIdentifier = "official-space-offer"
        let icon = UIKitAvatar(side: 56, corner: 16)
        icon.show(name: space.name, avatarID: nil, picture: space.iconPicture)
        let top = UIStackView(arrangedSubviews: [icon, UIKitOfficialBadge.pill(), UIView()]); top.spacing = 12; top.alignment = .center
        let font = { (bold: Bool) in UIFontMetrics(forTextStyle: .body).scaledFont(for:
            UIFont(name: bold ? "Figtree-Bold" : "Figtree-Regular", size: 13) ?? .systemFont(ofSize: 13)) }
        let mention = Self.label("", size: 13)
        let text = NSMutableAttributedString(string: OfficialSpace.mentionLead, attributes: [.font: font(false), .foregroundColor: UIColor(CaperTheme.text)])
        text.append(NSAttributedString(string: OfficialSpace.teamName, attributes: [.font: font(true), .foregroundColor: UIColor(CaperTheme.text)]))
        text.append(NSAttributedString(string: OfficialSpace.mentionTail, attributes: [.font: font(false), .foregroundColor: UIColor(CaperTheme.text)]))
        mention.attributedText = text
        var rows: [UIView] = [top, Self.label(OfficialSpace.heading(space), size: 17, bold: true), Self.label(OfficialSpace.body, size: 13), mention]
        if let members = OfficialSpace.members(offer.memberCount ?? 0) {
            let count = Self.label(members); count.textColor = UIColor(CaperTheme.muted); rows.append(count)
        }
        notNow = Self.button("Not now") { [weak self] in self?.respond(joining: false) }
        notNow.accessibilityIdentifier = "official-space-not-now"
        join = Self.button("Join space", primary: true) { [weak self] in self?.respond(joining: true) }
        join.accessibilityIdentifier = "official-space-join"
        let actions = UIStackView(arrangedSubviews: [notNow, join]); actions.spacing = 8; actions.distribution = .fillEqually
        rows += [status, actions]
        rows.forEach(body.addArrangedSubview)
        render()
    }
    override var preferredFocusEnvironments: [UIFocusEnvironment] {
        if let join { return [join] }
        return super.preferredFocusEnvironments
    }
    override func render() {
        join.configuration?.title = pending == true ? "Joining…" : "Join space"
        notNow.configuration?.title = pending == false ? "Saving…" : "Not now"
        join.isEnabled = pending == nil; notNow.isEnabled = pending == nil
        status.isHidden = status.text?.isEmpty != false
        isModalInPresentation = pending != nil
        updateDismissGuard(); parent?.view.setNeedsLayout()
    }
    private func respond(joining: Bool) {
        guard pending == nil else { return }
        pending = joining; status.text = nil; render()
        let model = model
        Task { [weak self] in
            do {
                if joining { try await model.joinOfficialSpace() } else { try await model.dismissOfficialSpace() }
                self?.pending = nil; self?.close()
            } catch {
                self?.pending = nil; self?.status.text = FriendlyError.message(for: error); self?.render()
            }
        }
    }
}
#endif
