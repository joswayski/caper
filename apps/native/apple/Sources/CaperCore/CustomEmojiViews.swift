import Foundation
import Observation
import UniformTypeIdentifiers

// Custom emoji views for both apps (docs/media.md, "Custom emoji"): a
// reaction's emoji, the Add emoji form and Manage space → Emoji. State lives
// in CustomEmoji.swift.

#if os(macOS)
import AppKit

/// A reaction's emoji: Caper's artwork (or the glyph) for a standard emoji,
/// or a space's custom emoji drawn whole (aspect-fit, transparent, square
/// corners) from its picture, animating like profile pictures and holding
/// the first frame under Reduce Motion. A custom emoji shows its `:name:`
/// until the picture loads, and when it can't; `changed` reports the switch,
/// since the text is wider than the picture. Decorative: hosts label it.
@MainActor public final class AppKitReactionEmoji: NSView {
    private let pictureLayer = CALayer()
    private let text = NSTextField(labelWithString: "")
    private let side: CGFloat
    private let textSize: CGFloat
    private var emoji = ""
    private var custom: CustomEmoji?
    private var artwork: CGImage?
    private var frames: ProfilePictureFrames?
    private var loading: Task<Void, Never>?
    private var requestKey: String?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.showPicture() }
    /// The picture loaded: the view's size changed.
    public var changed: (() -> Void)?

    public override var isFlipped: Bool { true }

    public init(side: CGFloat = 18, textSize: CGFloat = 12) {
        self.side = side; self.textSize = textSize
        super.init(frame: .zero)
        wantsLayer = true
        pictureLayer.contentsGravity = .resizeAspect
        pictureLayer.masksToBounds = false
        layer?.addSublayer(pictureLayer)
        text.font = AppKitKit.font(textSize, weight: .bold)
        text.textColor = AppKitKit.text
        text.lineBreakMode = .byTruncatingTail
        text.alignment = .center
        addSubview(text)
        setAccessibilityElement(false); text.setAccessibilityElement(false)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(motionChanged),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit {
        loading?.cancel()
        NSWorkspace.shared.notificationCenter.removeObserver(self)
    }

    /// Whether a picture (artwork or a loaded custom emoji) shows rather than text.
    public var hasPicture: Bool { frames?.images.first != nil || artwork != nil }
    /// `:name:` for a custom emoji, otherwise the emoji itself.
    public var label: String { CustomEmojiRules.label(emoji, custom: custom) }

    public func show(_ emoji: String, custom: CustomEmoji?) {
        guard emoji != self.emoji || custom != self.custom || (artwork == nil && frames == nil && requestKey == nil) else { return }
        self.emoji = emoji; self.custom = custom
        loading?.cancel(); loading = nil; requestKey = nil; frames = nil
        let isCustom = CustomEmojiRules.isCustom(emoji)
        artwork = isCustom ? nil : EmojiArtwork.entry(for: emoji).flatMap(EmojiArtwork.image(for:))
        text.stringValue = isCustom ? CustomEmojiRules.label(emoji, custom: custom) : emoji
        text.font = isCustom ? AppKitKit.font(textSize, weight: .bold) : .systemFont(ofSize: side * 0.85)
        loadPicture()
        showPicture()
        invalidateIntrinsicContentSize()
    }

    /// Already decoded frames, such as the Add emoji preview.
    func show(frames: ProfilePictureFrames?) {
        guard !emoji.isEmpty || frames !== self.frames else { return }
        loading?.cancel(); loading = nil; requestKey = nil; emoji = ""; custom = nil; artwork = nil
        self.frames = frames
        text.stringValue = ""
        showPicture(); invalidateIntrinsicContentSize()
    }

    public override var intrinsicContentSize: NSSize {
        if hasPicture || text.stringValue.isEmpty { return NSSize(width: side, height: side) }
        let size = text.intrinsicContentSize
        return NSSize(width: ceil(size.width), height: max(side, ceil(size.height)))
    }

    public override func hitTest(_ point: NSPoint) -> NSView? { nil }

    public override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        pictureLayer.frame = bounds
        CATransaction.commit()
        let height = ceil(text.intrinsicContentSize.height)
        text.frame = NSRect(x: 0, y: (bounds.height - height) / 2, width: bounds.width, height: height)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        if window != nil {
            loadPicture()
            showPicture()
        } else {
            loading?.cancel(); loading = nil
            frames = nil; requestKey = nil
            pictureLayer.removeAnimation(forKey: "frames")
            pictureLayer.contents = nil
        }
    }
    // A hidden view or ancestor (such as the conversation while browsing)
    // keeps the first frame, like a covered window.
    public override func viewDidHide() { super.viewDidHide(); pictureLayer.removeAnimation(forKey: "frames") }
    public override func viewDidUnhide() { super.viewDidUnhide(); animateFrames() }

    private func loadPicture() {
        guard let custom, custom.picture != nil else { return }
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let pixels = CustomEmojiPictures.pixelSize(points: side, scale: scale)
        let key = "\(custom.emojiAsset):\(pixels):\(custom.emojiUrl ?? "")"
        guard requestKey != key else { return }
        requestKey = key
        if let hit = CustomEmojiPictures.cached(custom, pixelSize: pixels) { frames = hit; return }
        loading?.cancel()
        loading = Task { [weak self] in
            let loaded = await CustomEmojiPictures.load(custom, pixelSize: pixels)
            guard !Task.isCancelled, let self, self.requestKey == key, let loaded else { return }
            self.frames = loaded
            self.showPicture(); self.invalidateIntrinsicContentSize(); self.changed?()
        }
    }

    @objc private func motionChanged() { showPicture() }

    private func showPicture() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        pictureLayer.removeAnimation(forKey: "frames")
        pictureLayer.contents = frames?.images.first ?? artwork
        pictureLayer.isHidden = pictureLayer.contents == nil
        text.isHidden = !pictureLayer.isHidden
        animateFrames()
        CATransaction.commit()
    }

    private func animateFrames() {
        pictureLayer.removeAnimation(forKey: "frames")
        guard let frames, frames.animated, visibility.visible, !isHiddenOrHasHiddenAncestor,
              !CaperAccessibility.reduceMotion else { return }
        let total = frames.durations.reduce(0, +)
        guard total > 0 else { return }
        var elapsed = 0.0
        let animation = CAKeyframeAnimation(keyPath: "contents")
        animation.values = frames.images
        animation.keyTimes = frames.durations.map { duration in
            defer { elapsed += duration }
            return NSNumber(value: elapsed / total)
        } + [1]
        animation.calculationMode = .discrete
        animation.duration = total
        animation.repeatCount = .infinity
        pictureLayer.add(animation, forKey: "frames")
    }
}

/// A square on the recessed well fill showing the prepared emoji.
@MainActor private final class AppKitEmojiPreview: NSView {
    let picture = AppKitReactionEmoji(side: 76)
    private let placeholder = NSImageView()
    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.backgroundColor = CaperThemeStore.frameColor.cgColor
        layer?.borderWidth = 1; layer?.borderColor = AppKitKit.border.cgColor
        placeholder.image = NSImage(systemSymbolName: "photo.badge.plus", accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 24, weight: .regular))
        placeholder.contentTintColor = AppKitKit.muted
        translatesAutoresizingMaskIntoConstraints = false
        for view in [picture, placeholder] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false; addSubview(view)
            NSLayoutConstraint.activate([view.centerXAnchor.constraint(equalTo: centerXAnchor), view.centerYAnchor.constraint(equalTo: centerYAnchor)])
        }
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: 96), heightAnchor.constraint(equalToConstant: 96),
            picture.widthAnchor.constraint(equalToConstant: 76), picture.heightAnchor.constraint(equalToConstant: 76),
        ])
        setAccessibilityElement(true); setAccessibilityRole(.image)
        setAccessibilityLabel("Preview")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func show(_ frames: ProfilePictureFrames?) {
        picture.show(frames: frames); picture.isHidden = frames == nil; placeholder.isHidden = frames != nil
    }
}

/// The Add emoji form, as a sheet over the window (web's AddEmojiDialog).
@MainActor final class AppKitAddEmoji: AppKitSettingsDialog, NSTextFieldDelegate {
    private let state: NativeAddEmoji
    private let preview = AppKitEmojiPreview()
    private let name = AppKitKitField()
    private let spaces = NSPopUpButton(frame: .zero, pullsDown: false)
    private let spaceHeading = AppKitKit.label("Space", size: 12, weight: .semibold, color: AppKitKit.muted)
    private let failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var choose: AppKitKitButton!, cancel: AppKitKitButton!, save: AppKitKitButton!
    private var started = false
    private var shownSpaceKey = ""
    private var shownDescriptionKey = ""
    private var iconTasks: [String: Task<Void, Never>] = [:]
    override var dismissDisabled: Bool { state.stage == .saving }
    override var initialFocus: NSView? { choose }

    /// Opens the form as a sheet on `window`, optionally with a space chosen.
    static func present(spaceID: String? = nil, over window: NSWindow?) {
        // A picker's popover window hangs off the main window; so may a sheet.
        var host = window
        while let parent = host?.parent ?? host?.sheetParent { host = parent }
        guard let window = host, window.attachedSheet == nil else { return }
        let sheet = NSWindow()
        let form = AppKitAddEmoji(spaceID: spaceID) { [weak sheet] in
            guard let sheet else { return }; sheet.sheetParent?.endSheet(sheet); sheet.orderOut(nil)
        }
        form.widthAnchor.constraint(equalToConstant: 460).isActive = true
        sheet.contentView = form; form.layoutSubtreeIfNeeded()
        sheet.setContentSize(NSSize(width: 460, height: min(640, max(380, ceil(form.fittingSize.height)))))
        window.beginSheet(sheet)
        sheet.makeFirstResponder(form.initialFocus)
    }

    init(spaceID: String?, close: @escaping () -> Void) {
        var dismiss: () -> Void = {}
        state = NativeAddEmoji(spaceID: spaceID) { dismiss() }
        super.init(title: "Add emoji", detail: "Everyone in the space can react with it in that space.",
                   closeLabel: "Close Add emoji", identifier: "add-emoji", close: { dismiss() })
        dismiss = { [weak self] in
            self?.cancelIconLoads()
            self?.state.stop()
            close()
        }
        choose = AppKitKitButton("Choose picture") { [weak self] in self?.pick() }
        choose.setAccessibilityIdentifier("add-emoji-choose")
        cancel = AppKitKitButton("Cancel") { [weak self] in if self?.dismissDisabled == false { dismiss() } }
        cancel.keyEquivalent = "\u{1b}"
        save = AppKitKitButton("Save", kind: .primary) { [state] in state.save() }
        save.setAccessibilityIdentifier("add-emoji-save")
        name.placeholderString = "party_parrot"; name.delegate = self
        name.setAccessibilityLabel("Emoji name"); name.setAccessibilityIdentifier("add-emoji-name")
        spaces.target = self; spaces.action = #selector(spaceChosen)
        spaces.setAccessibilityLabel("Add it to")
        let pictureCard = NSView()
        pictureCard.wantsLayer = true
        pictureCard.layer?.backgroundColor = CaperThemeStore.conversationColor.cgColor
        pictureCard.layer?.cornerRadius = CaperTheme.Radius.card
        pictureCard.layer?.borderWidth = 1; pictureCard.layer?.borderColor = AppKitKit.border.cgColor
        let pictureHint = AppKitKit.label("Square images with transparent backgrounds work best. Larger images are resized automatically.",
                                          size: 11, color: AppKitKit.muted)
        let pictureMeta = AppKitKit.stack([pictureHint, choose], spacing: 10)
        let pictureRow = NSStackView(views: [preview, pictureMeta]); pictureRow.spacing = 16; pictureRow.alignment = .centerY
        pictureRow.translatesAutoresizingMaskIntoConstraints = false
        pictureCard.addSubview(pictureRow)
        NSLayoutConstraint.activate([
            pictureRow.leadingAnchor.constraint(equalTo: pictureCard.leadingAnchor, constant: 14),
            pictureRow.trailingAnchor.constraint(equalTo: pictureCard.trailingAnchor, constant: -14),
            pictureRow.topAnchor.constraint(equalTo: pictureCard.topAnchor, constant: 14),
            pictureRow.bottomAnchor.constraint(equalTo: pictureCard.bottomAnchor, constant: -14),
        ])
        let colon = { () -> NSTextField in AppKitKit.label(":", size: 16, weight: .bold, color: AppKitKit.muted, wraps: false) }
        let open = colon(), shut = colon()
        open.setAccessibilityElement(false); shut.setAccessibilityElement(false)
        // The colons sit inside the field: the row draws its fill and border.
        let nameRow = NSStackView(views: [open, name, shut]); nameRow.spacing = 0; nameRow.alignment = .centerY
        nameRow.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
        nameRow.wantsLayer = true; nameRow.layer?.cornerRadius = CaperTheme.Radius.control; nameRow.layer?.borderWidth = 1
        name.outline = nameRow
        name.setContentHuggingPriority(.init(1), for: .horizontal)
        open.setContentCompressionResistancePriority(.required, for: .horizontal)
        shut.setContentCompressionResistancePriority(.required, for: .horizontal)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let actions = NSStackView(views: [spacer, cancel, save]); actions.spacing = 8
        failure.isHidden = true
        setRows([AppKitKit.label("Picture", size: 12, weight: .semibold, color: AppKitKit.muted),
                 pictureCard, AppKitKit.label("Name", size: 12, weight: .semibold, color: AppKitKit.muted),
                 nameRow, spaceHeading, spaces, failure, actions])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !started {
            started = true; state.start()
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
        } else if window == nil, started {
            observation.stop()
            cancelIconLoads()
        }
    }

    private func cancelIconLoads() {
        iconTasks.values.forEach { $0.cancel() }
        iconTasks.removeAll()
    }

    private func spaceIconImage(_ space: EmojiSpace, side: CGFloat, scale: CGFloat) -> (NSImage, Bool) {
        let pixels = ProfilePicturePolicy.displayPixelSize(points: side, scale: scale)
        var cachedCG: CGImage?
        if let picture = space.iconPicture {
            let key = ProfilePictureLoader.key(asset: picture.asset, pixelSize: pixels)
            cachedCG = ProfilePictureLoader.shared.cached(key)?.images.first
            if cachedCG == nil, iconTasks[key] == nil {
                iconTasks[key] = Task { [weak self] in
                    let frames = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: pixels)
                    guard !Task.isCancelled, let self else { return }
                    self.iconTasks.removeValue(forKey: key)
                    if frames != nil { self.render() }
                }
            }
        }
        let corner = ProfilePicturePolicy.cornerRadius(side: side)
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            let path = NSBezierPath(roundedRect: rect, xRadius: corner, yRadius: corner)
            path.addClip()
            if let cg = cachedCG, let ctx = NSGraphicsContext.current?.cgContext {
                let iw = CGFloat(cg.width), ih = CGFloat(cg.height)
                let fillScale = max(rect.width / max(iw, 1), rect.height / max(ih, 1))
                let drawSize = CGSize(width: iw * fillScale, height: ih * fillScale)
                let drawRect = CGRect(x: rect.midX - drawSize.width / 2, y: rect.midY - drawSize.height / 2,
                                      width: drawSize.width, height: drawSize.height)
                ctx.draw(cg, in: drawRect)
            } else {
                AppKitKit.raised.setFill(); path.fill()
                AppKitKit.border.setStroke(); path.lineWidth = 1; path.stroke()
                let initial = String(space.name.prefix(1)).uppercased()
                let style = NSMutableParagraphStyle(); style.alignment = .center
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: AppKitKit.font(side * 0.56, weight: .bold),
                    .foregroundColor: AppKitKit.text,
                    .paragraphStyle: style,
                ]
                let textHeight = (initial as NSString).size(withAttributes: attrs).height
                let textRect = NSRect(x: 0, y: (rect.height - textHeight) / 2, width: rect.width, height: textHeight)
                (initial as NSString).draw(in: textRect, withAttributes: attrs)
            }
            return true
        }
        image.isTemplate = false
        return (image, cachedCG != nil)
    }

    func controlTextDidChange(_ notification: Notification) {
        state.name = CustomEmojiRules.typedName(name.stringValue); state.error = nil
        if name.stringValue != state.name { name.stringValue = state.name }
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard selector == #selector(NSResponder.insertNewline(_:)) else { return false }
        if state.canSave { state.save() }
        return true
    }

    @objc private func spaceChosen() {
        let allowed = state.allowed
        if allowed.indices.contains(spaces.indexOfSelectedItem) { state.spaceID = allowed[spaces.indexOfSelectedItem].id }
    }

    private func render() {
        preview.show(state.preview)
        if name.stringValue != state.name { name.stringValue = state.name }
        let busy = state.busy, saving = state.stage == .saving
        choose.title = state.chooseTitle; choose.isEnabled = !busy
        name.isEnabled = !saving; spaces.isEnabled = !saving
        cancel.isEnabled = !saving; header.close.isEnabled = !saving
        save.title = state.saveTitle; save.isEnabled = state.canSave
        let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        if let target = state.targetSpace {
            let iconSide: CGFloat = 15
            let (icon, loaded) = spaceIconImage(target, side: iconSide, scale: scale)
            let descKey = "\(target.id):\(target.name):\(target.emojiSharing):\(loaded)"
            if shownDescriptionKey != descKey {
                shownDescriptionKey = descKey
                let baseFont = AppKitKit.font(12, weight: .regular)
                let muted: [NSAttributedString.Key: Any] = [
                    .font: baseFont,
                    .foregroundColor: AppKitKit.muted,
                ]
                let bold: [NSAttributedString.Key: Any] = [
                    .font: AppKitKit.font(12, weight: .semibold),
                    .foregroundColor: AppKitKit.text,
                ]
                let attachment = NSTextAttachment()
                attachment.image = icon
                attachment.bounds = CGRect(x: 0, y: ((baseFont.capHeight - iconSide) / 2).rounded(), width: iconSide, height: iconSide)
                let scope = target.emojiSharing ? " can react with it, anywhere in Caper." : " can react with it in this space."
                let text = NSMutableAttributedString(string: "Everyone in ", attributes: muted)
                text.append(NSAttributedString(attachment: attachment))
                text.append(NSAttributedString(string: "\u{00A0}\(target.name)", attributes: bold))
                text.append(NSAttributedString(string: scope, attributes: muted))
                header.detailLabel?.attributedStringValue = text
                header.detailLabel?.setAccessibilityValue("Everyone in \(target.name)\(scope)")
            }
        } else {
            let shared = state.chosen?.emojiSharing == true
            let genericKey = shared ? "generic:shared" : "generic:local"
            if shownDescriptionKey != genericKey {
                shownDescriptionKey = genericKey
                header.detailLabel?.stringValue = shared
                    ? "Everyone in the space can react with it, anywhere in Caper."
                    : "Everyone in the space can react with it in that space."
                header.detailLabel?.setAccessibilityValue(nil)
            }
        }
        let allowed = state.allowed
        let showChooser = state.showsSpaceChooser
        spaceHeading.isHidden = !showChooser; spaces.isHidden = !showChooser
        if showChooser {
            let rendered = allowed.map { space -> (EmojiSpace, NSImage, Bool) in
                let (icon, loaded) = spaceIconImage(space, side: 16, scale: scale)
                return (space, icon, loaded)
            }
            let nextKey = rendered.map { "\($0.0.id):\($0.0.name):\($0.2)" }.joined(separator: "|")
            if shownSpaceKey != nextKey {
                shownSpaceKey = nextKey
                spaces.removeAllItems()
                for (space, icon, _) in rendered {
                    let item = NSMenuItem(title: space.name, action: nil, keyEquivalent: "")
                    item.image = icon
                    spaces.menu?.addItem(item)
                }
            }
            if let chosen = state.chosen, let index = allowed.firstIndex(where: { $0.id == chosen.id }) { spaces.selectItem(at: index) }
        }
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
    }

    private func pick() {
        guard !state.busy else { return }
        let panel = NSOpenPanel(); panel.allowedContentTypes = [.image]; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        panel.begin { [weak self] response in
            guard let self, response == .OK, let url = panel.url else { return }
            self.state.picked(filename: url.lastPathComponent)
            self.state.choose { try await Task.detached { try PictureFile.read(url) }.value }
        }
    }
}

/// Manage space → Emoji (web's SpaceEmojiSettings).
@MainActor final class AppKitSpaceEmoji: NSStackView, NSTextFieldDelegate {
    private let state: NativeSpaceEmoji
    private let observation = AppKitObservation()
    private let guide = AppKitKit.label("Custom emoji that members can react with in this space.", size: 12, color: AppKitKit.muted)
    private let sharingRow = NSStackView()
    private let sharingSwitch = AppKitKitSwitch()
    private let list = AppKitKit.stack([], spacing: 6)
    private let failure = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private var add: AppKitKitButton!
    private var shape: String?
    private weak var field: AppKitKitField?

    init(model: AppModel, spaceID: String) {
        state = NativeSpaceEmoji(model: model, spaceID: spaceID)
        super.init(frame: .zero); orientation = .vertical; spacing = 10; alignment = .leading
        add = AppKitKitButton("Add emoji", icon: "plus") { [weak self] in
            guard let self else { return }; AppKitAddEmoji.present(spaceID: self.state.spaceID, over: self.window)
        }
        add.setAccessibilityIdentifier("space-emoji-add")
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let header = NSStackView(views: [AppKitKit.label("Emoji", size: 14, weight: .bold, wraps: false), spacer, add]); header.spacing = 8
        let sharingLabel = AppKitKit.label("Let members use this space’s emoji in other spaces and DMs", size: 12, color: AppKitKit.text)
        sharingLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        sharingSwitch.target = self; sharingSwitch.action = #selector(toggleSharing)
        sharingSwitch.setAccessibilityLabel("Let members use this space’s emoji in other spaces and DMs")
        sharingSwitch.setAccessibilityIdentifier("space-emoji-sharing")
        sharingRow.orientation = .horizontal; sharingRow.spacing = 12; sharingRow.alignment = .centerY
        let sharingSpacer = NSView(); sharingSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        sharingRow.addArrangedSubview(sharingLabel); sharingRow.addArrangedSubview(sharingSpacer); sharingRow.addArrangedSubview(sharingSwitch)
        sharingRow.isHidden = true
        failure.isHidden = true
        for view in [header, guide, sharingRow, failure, list] as [NSView] {
            addArrangedSubview(view); AppKitKit.fillWidth(view, of: self)
        }
        setAccessibilityIdentifier("space-emoji-settings")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func toggleSharing() {
        state.setSharing(sharingSwitch.isOn)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }) }
        else { observation.stop() }
    }

    func controlTextDidChange(_ notification: Notification) {
        guard let field else { return }
        state.draft = CustomEmojiRules.typedName(field.stringValue)
        if field.stringValue != state.draft { field.stringValue = state.draft }
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard let id = state.editing, let emoji = state.list?.emojis.first(where: { $0.id == id }) else { return false }
        if selector == #selector(NSResponder.insertNewline(_:)) { state.rename(emoji); return true }
        if selector == #selector(NSResponder.cancelOperation(_:)) { state.cancelRename(); return true }
        return false
    }

    private func render() {
        state.sync()
        add.isHidden = state.list?.canCreate != true
        let sharing = state.list?.emojiSharing == true
        guide.stringValue = sharing
            ? "Custom emoji that members can react with anywhere in Caper."
            : "Custom emoji that members can react with in this space."
        sharingRow.isHidden = state.list?.canManage != true
        sharingSwitch.isOn = sharing
        sharingSwitch.isEnabled = !state.pending
        failure.stringValue = state.error ?? ""; failure.isHidden = state.error == nil
        let emojis = state.list?.emojis ?? []
        let next = "\(state.list == nil)|\(emojis.map { "\($0.id):\($0.emoji.name):\($0.emoji.emojiAsset):\(state.editable($0))" })|\(state.editing ?? "")|\(state.pending)"
        guard next != shape else { return }
        shape = next
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if state.list != nil, emojis.isEmpty {
            let empty = AppKitKit.label("No custom emoji yet.", size: 12, color: AppKitKit.muted)
            list.addArrangedSubview(empty); AppKitKit.fillWidth(empty, of: list)
        }
        for emoji in emojis {
            let row = row(emoji); list.addArrangedSubview(row); AppKitKit.fillWidth(row, of: list)
        }
    }

    private func row(_ item: SpaceEmoji) -> NSView {
        let picture = AppKitReactionEmoji(side: 32, textSize: 11)
        picture.show(item.emoji.key, custom: item.emoji)
        picture.translatesAutoresizingMaskIntoConstraints = false
        picture.widthAnchor.constraint(equalToConstant: 32).isActive = true
        picture.heightAnchor.constraint(equalToConstant: 32).isActive = true
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        var views: [NSView] = [picture]
        if state.editing == item.id {
            let field = AppKitKitField(height: 32); field.stringValue = state.draft; field.delegate = self
            field.setAccessibilityLabel("New name for \(item.emoji.label)")
            field.setContentHuggingPriority(.init(1), for: .horizontal)
            self.field = field
            let save = AppKitKitButton("Save") { [state] in state.rename(item) }; save.isEnabled = !state.pending
            save.setAccessibilityLabel("Save name")
            let cancel = AppKitKitButton("Cancel") { [state] in state.cancelRename() }
            cancel.setAccessibilityLabel("Cancel rename")
            views += [field, save, cancel]
            DispatchQueue.main.async { [weak field] in field?.window?.makeFirstResponder(field) }
        } else {
            let meta = AppKitKit.stack([AppKitKit.label(item.emoji.label, size: 13, weight: .bold, wraps: false),
                                        AppKitKit.label(item.addedBy, size: 11, color: AppKitKit.muted, wraps: false)], spacing: 1)
            meta.setAccessibilityElement(true); meta.setAccessibilityRole(.staticText)
            meta.setAccessibilityLabel("\(item.emoji.label), \(item.addedBy)")
            views += [meta, spacer]
            if state.editable(item) {
                let rename = AppKitKitButton("Rename") { [state] in state.startRename(item) }
                rename.setAccessibilityLabel("Rename \(item.emoji.label)"); rename.isEnabled = !state.pending
                let remove = AppKitKitButton("Remove", kind: .destructive) { [weak self] in self?.confirmRemove(item) }
                remove.setAccessibilityLabel("Remove \(item.emoji.label)"); remove.isEnabled = !state.pending
                views += [rename, remove]
            }
        }
        let row = NSStackView(views: views); row.spacing = 10; row.alignment = .centerY
        row.setAccessibilityIdentifier("space-emoji-\(item.id)")
        return row
    }

    private func confirmRemove(_ item: SpaceEmoji) {
        guard !state.pending, let window else { return }
        let alert = NSAlert(); alert.messageText = "Remove \(item.emoji.label)?"
        alert.informativeText = "It leaves the pickers. Reactions that already use it keep showing it."
        alert.addButton(withTitle: "Cancel"); alert.addButton(withTitle: "Remove")
        alert.beginSheetModal(for: window) { [state] response in
            if response == .alertSecondButtonReturn { state.remove(item) }
        }
    }
}
#elseif os(iOS)
import PhotosUI
import UIKit

/// A reaction's emoji: Caper's artwork (or the glyph) for a standard emoji,
/// or a space's custom emoji drawn whole (aspect-fit, transparent, square
/// corners) from its picture, animating like profile pictures and holding
/// the first frame under Reduce Motion. A custom emoji shows its `:name:`
/// until the picture loads, and when it can't; `changed` reports the switch,
/// since the text is wider than the picture. Decorative: hosts label it.
@MainActor public final class UIKitReactionEmoji: UIView {
    private let imageView = UIImageView()
    private let text = UILabel()
    /// Set before `show`, which sizes the picture it loads to it.
    public var side: CGFloat { didSet { if side != oldValue { invalidateIntrinsicContentSize(); setNeedsLayout() } } }
    private let textFont: UIFont
    private var emoji = ""
    private var custom: CustomEmoji?
    private var artwork: CGImage?
    private var frames: ProfilePictureFrames?
    private var loading: Task<Void, Never>?
    private var requestKey: String?
    /// The picture loaded: the view's size changed.
    public var changed: (() -> Void)?

    public init(side: CGFloat = 18, textSize: CGFloat = 11) {
        self.side = side
        textFont = UIFont(name: "Figtree-Bold", size: textSize) ?? .boldSystemFont(ofSize: textSize)
        super.init(frame: .zero)
        imageView.contentMode = .scaleAspectFit
        imageView.clipsToBounds = false
        text.font = textFont
        text.textColor = UIColor(CaperTheme.text); text.textAlignment = .center
        text.lineBreakMode = .byTruncatingTail
        addSubview(imageView); addSubview(text)
        isAccessibilityElement = false; isUserInteractionEnabled = false
        // Returning from the background replays an animation iOS dropped there.
        for name in [UIApplication.willEnterForegroundNotification, UIAccessibility.reduceMotionStatusDidChangeNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(motionChanged), name: name, object: nil)
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public var hasPicture: Bool { frames?.images.first != nil || artwork != nil }
    /// `:name:` for a custom emoji, otherwise the emoji itself.
    public var label: String { CustomEmojiRules.label(emoji, custom: custom) }
    /// The width it takes in a row: the picture's side, or the text's width.
    public var slotWidth: CGFloat {
        hasPicture || text.text?.isEmpty != false ? side : min(160, ceil(text.intrinsicContentSize.width))
    }

    public func show(_ emoji: String, custom: CustomEmoji?) {
        guard emoji != self.emoji || custom != self.custom || (artwork == nil && frames == nil && requestKey == nil) else { return }
        self.emoji = emoji; self.custom = custom
        loading?.cancel(); loading = nil; requestKey = nil; frames = nil
        let isCustom = CustomEmojiRules.isCustom(emoji)
        artwork = isCustom ? nil : EmojiArtwork.entry(for: emoji).flatMap(EmojiArtwork.image(for:))
        text.text = isCustom ? CustomEmojiRules.label(emoji, custom: custom) : emoji
        text.font = isCustom ? textFont : .systemFont(ofSize: side * 0.85)
        loadPicture()
        showPicture()
        invalidateIntrinsicContentSize(); setNeedsLayout()
    }

    /// Already decoded frames, such as the Add emoji preview.
    func show(frames: ProfilePictureFrames?) {
        guard !emoji.isEmpty || frames !== self.frames else { return }
        loading?.cancel(); loading = nil; requestKey = nil; emoji = ""; custom = nil; artwork = nil
        self.frames = frames; text.text = nil
        showPicture(); invalidateIntrinsicContentSize()
    }

    public override var intrinsicContentSize: CGSize { CGSize(width: slotWidth, height: side) }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let square = min(side, bounds.width, bounds.height)
        imageView.frame = CGRect(x: (bounds.width - square) / 2, y: (bounds.height - square) / 2, width: square, height: square)
        text.frame = bounds
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            loadPicture()
            showPicture()
        } else {
            loading?.cancel(); loading = nil
            frames = nil; requestKey = nil
            imageView.image = nil
        }
    }

    private var scale: CGFloat { window?.screen.scale ?? UIScreen.main.scale }

    private func loadPicture() {
        guard let custom, custom.picture != nil else { return }
        let pixels = CustomEmojiPictures.pixelSize(points: side, scale: scale)
        let key = "\(custom.emojiAsset):\(pixels):\(custom.emojiUrl ?? "")"
        guard requestKey != key else { return }
        requestKey = key
        if let hit = CustomEmojiPictures.cached(custom, pixelSize: pixels) { frames = hit; return }
        loading?.cancel()
        loading = Task { [weak self] in
            let loaded = await CustomEmojiPictures.load(custom, pixelSize: pixels)
            guard !Task.isCancelled, let self, self.requestKey == key, let loaded else { return }
            self.frames = loaded
            self.showPicture(); self.invalidateIntrinsicContentSize(); self.setNeedsLayout(); self.changed?()
        }
    }

    @objc private func motionChanged() { showPicture() }

    private func showPicture() {
        if let frames, let first = frames.images.first {
            if frames.animated, !CaperAccessibility.reduceMotion {
                imageView.image = UIImage.animatedImage(with: frames.images.map { UIImage(cgImage: $0, scale: scale, orientation: .up) },
                                                        duration: frames.durations.reduce(0, +))
            } else {
                imageView.image = UIImage(cgImage: first, scale: scale, orientation: .up)
            }
        } else {
            imageView.image = artwork.map { UIImage(cgImage: $0) }
        }
        imageView.isHidden = imageView.image == nil
        text.isHidden = !imageView.isHidden
    }
}

/// A square on the recessed well fill showing the prepared emoji.
@MainActor private final class UIKitEmojiPreview: UIView {
    private static let wellFill = CaperTheme.themed(0x090A0C, 0xE9EBF0)
    private let picture = UIKitReactionEmoji(side: 76)
    private let placeholder = UIImageView(image: UIImage(systemName: "photo.badge.plus",
        withConfiguration: UIImage.SymbolConfiguration(pointSize: 24, weight: .regular)))
    init() {
        super.init(frame: .zero)
        backgroundColor = Self.wellFill
        layer.cornerRadius = CaperTheme.Radius.control; layer.cornerCurve = .continuous; layer.borderWidth = 1
        layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        placeholder.tintColor = CaperTheme.UI.muted
        translatesAutoresizingMaskIntoConstraints = false
        for view in [picture, placeholder] as [UIView] {
            view.translatesAutoresizingMaskIntoConstraints = false; addSubview(view)
            NSLayoutConstraint.activate([view.centerXAnchor.constraint(equalTo: centerXAnchor), view.centerYAnchor.constraint(equalTo: centerYAnchor)])
        }
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: 96), heightAnchor.constraint(equalToConstant: 96),
            picture.widthAnchor.constraint(equalToConstant: 76), picture.heightAnchor.constraint(equalToConstant: 76),
        ])
        isAccessibilityElement = true; accessibilityTraits = .image
        accessibilityLabel = "Preview"
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func layoutSubviews() {
        super.layoutSubviews()
        layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
    }
    func show(_ frames: ProfilePictureFrames?) {
        picture.show(frames: frames); picture.isHidden = frames == nil; placeholder.isHidden = frames != nil
    }
}

private final class UIKitEmojiWeakController { weak var value: UIViewController? }

extension UIKitHosting {
    /// The Add emoji form as a sheet, optionally with a space chosen.
    public static func addEmoji(spaceID: String? = nil) -> UIViewController {
        let box = UIKitEmojiWeakController()
        let host = UIKitAddEmoji(spaceID: spaceID) { box.value?.dismiss(animated: false) }
        box.value = host
        sheet(host, background: CaperTheme.raised)
        host.sheetPresentationController?.detents = [.large()]
        return host
    }
}

/// One selectable space row inside `UIKitAddEmoji`'s grouped space chooser.
@MainActor private final class UIKitSpaceChoiceRow: UIControl {
    let spaceID: String
    private let avatar = UIKitAvatar(side: 24, corner: ProfilePicturePolicy.cornerRadius(side: 24))
    private let titleLabel = UIKitMessageDialog.label("", size: 14, bold: false)
    private let checkCircle = UIView()
    private let checkMark = UIImageView(image: UIImage(systemName: "checkmark",
        withConfiguration: UIImage.SymbolConfiguration(pointSize: 10, weight: .bold)))
    private var isChosen = false

    init(space: EmojiSpace, select: @escaping () -> Void) {
        self.spaceID = space.id
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(greaterThanOrEqualToConstant: 48).isActive = true
        avatar.show(name: space.name, avatarID: nil, picture: space.iconPicture)
        avatar.isUserInteractionEnabled = false
        titleLabel.text = space.name; titleLabel.numberOfLines = 1; titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.isUserInteractionEnabled = false
        checkCircle.translatesAutoresizingMaskIntoConstraints = false
        checkCircle.isUserInteractionEnabled = false
        checkCircle.layer.cornerRadius = 10; checkCircle.layer.borderWidth = 1
        checkMark.translatesAutoresizingMaskIntoConstraints = false
        checkMark.tintColor = CaperTheme.UI.terracottaBright
        checkCircle.addSubview(checkMark)
        NSLayoutConstraint.activate([
            checkCircle.widthAnchor.constraint(equalToConstant: 20), checkCircle.heightAnchor.constraint(equalToConstant: 20),
            checkMark.centerXAnchor.constraint(equalTo: checkCircle.centerXAnchor),
            checkMark.centerYAnchor.constraint(equalTo: checkCircle.centerYAnchor),
        ])
        let row = UIStackView(arrangedSubviews: [avatar, titleLabel, checkCircle])
        row.spacing = 10; row.alignment = .center; row.isUserInteractionEnabled = false
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            row.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -10),
        ])
        isAccessibilityElement = true
        accessibilityLabel = space.name
        addAction(UIAction { _ in select() }, for: .touchUpInside)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var isHighlighted: Bool {
        didSet { updateColors() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateColors()
    }

    func update(selected: Bool, enabled: Bool) {
        isChosen = selected
        isEnabled = enabled
        checkMark.isHidden = !selected
        titleLabel.textColor = selected ? CaperTheme.UI.text : CaperTheme.UI.muted
        accessibilityTraits = selected ? [.button, .selected] : [.button]
        updateColors()
    }

    private func updateColors() {
        backgroundColor = isChosen
            ? CaperTheme.UI.terracottaBright.withAlphaComponent(0.14)
            : (isHighlighted ? CaperTheme.UI.raised : .clear)
        checkCircle.layer.borderColor = (isChosen ? CaperTheme.UI.terracottaBright : CaperTheme.UI.borderSubtle).cgColor
        checkCircle.backgroundColor = isChosen ? CaperTheme.UI.terracottaBright.withAlphaComponent(0.16) : .clear
    }
}

/// The Add emoji form (web's AddEmojiDialog).
@MainActor final class UIKitAddEmoji: UIKitMessageDialog, PHPickerViewControllerDelegate, UIDocumentPickerDelegate {
    private static let wellFill = CaperTheme.themed(0x090A0C, 0xE9EBF0)
    private let state: NativeAddEmoji
    private let descriptionLabel = UIKitMessageDialog.label("Everyone in the space can react with it in that space.")
    private let preview = UIKitEmojiPreview()
    private let pictureCard = UIView()
    private let name = UIKitMessageDialog.workspaceField("party_parrot", label: "Emoji name")
    private let spaceHeading = UIKitMessageDialog.label("Space", size: 12, bold: true)
    private let spacesCardContainer = UIView()
    private let spacesCard = UIStackView()
    private var spaceRows: [UIKitSpaceChoiceRow] = []
    private var shownSpaceIDs: [String] = []
    private var shownDescriptionKey = ""
    private var iconTasks: [String: Task<Void, Never>] = [:]
    private let failure = UIKitMessageDialog.label("", error: true)
    private var choose: UIButton!, cancel: UIButton!, save: UIButton!
    override var dismissDisabled: Bool { state.stage == .saving }

    init(spaceID: String?, close: @escaping () -> Void) {
        state = NativeAddEmoji(spaceID: spaceID, close: close)
        super.init(title: "Add emoji", close: close)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        body.accessibilityIdentifier = "add-emoji"
        choose = Self.button("Choose picture") {}
        choose.accessibilityIdentifier = "add-emoji-choose"; choose.showsMenuAsPrimaryAction = true
        choose.menu = UIMenu(children: [
            UIAction(title: "Photo Library", image: UIImage(systemName: "photo.on.rectangle")) { [weak self] _ in self?.choosePhoto() },
            UIAction(title: "Files", image: UIImage(systemName: "folder")) { [weak self] _ in self?.chooseFile() },
        ])
        name.backgroundColor = Self.wellFill
        name.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        name.tintColor = CaperTheme.UI.terracottaBright
        name.autocapitalizationType = .none; name.autocorrectionType = .no; name.spellCheckingType = .no
        name.accessibilityIdentifier = "add-emoji-name"; name.returnKeyType = .done
        name.addAction(UIAction { [weak self] _ in guard let self else { return }; self.state.name = CustomEmojiRules.typedName(self.name.text ?? ""); self.state.error = nil
            if self.name.text != self.state.name { self.name.text = self.state.name }
        }, for: .editingChanged)
        name.addAction(UIAction { [weak self] _ in if self?.state.canSave == true { self?.state.save() } }, for: .editingDidEndOnExit)
        spacesCardContainer.backgroundColor = CaperTheme.UI.conversation
        spacesCardContainer.layer.cornerRadius = CaperTheme.Radius.card; spacesCardContainer.layer.cornerCurve = .continuous
        spacesCardContainer.layer.borderWidth = 1; spacesCardContainer.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        spacesCardContainer.clipsToBounds = true
        spacesCard.axis = .vertical; spacesCard.spacing = 0; spacesCard.translatesAutoresizingMaskIntoConstraints = false
        spacesCardContainer.addSubview(spacesCard)
        NSLayoutConstraint.activate([
            spacesCard.leadingAnchor.constraint(equalTo: spacesCardContainer.leadingAnchor),
            spacesCard.trailingAnchor.constraint(equalTo: spacesCardContainer.trailingAnchor),
            spacesCard.topAnchor.constraint(equalTo: spacesCardContainer.topAnchor),
            spacesCard.bottomAnchor.constraint(equalTo: spacesCardContainer.bottomAnchor),
        ])
        cancel = Self.button("Cancel") { [weak self] in if let self, !self.dismissDisabled { self.close() } }
        save = Self.button("Save", primary: true) { [state] in state.save() }
        save.accessibilityIdentifier = "add-emoji-save"

        // Unified ceramic preview card matching the reaction picker's depth tiers.
        pictureCard.backgroundColor = CaperTheme.UI.conversation
        pictureCard.layer.cornerRadius = CaperTheme.Radius.card; pictureCard.layer.cornerCurve = .continuous
        pictureCard.layer.borderWidth = 1; pictureCard.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        let hint = Self.label("Square images with transparent backgrounds work best. Larger images are resized automatically.", size: 11)
        hint.textColor = CaperTheme.UI.muted
        let meta = UIStackView(arrangedSubviews: [hint, choose])
        meta.axis = .vertical; meta.spacing = 10; meta.alignment = .leading
        let pictureRow = UIStackView(arrangedSubviews: [preview, meta])
        pictureRow.spacing = 16; pictureRow.alignment = .center
        pictureRow.translatesAutoresizingMaskIntoConstraints = false
        pictureCard.addSubview(pictureRow)
        NSLayoutConstraint.activate([
            pictureRow.leadingAnchor.constraint(equalTo: pictureCard.leadingAnchor, constant: 14),
            pictureRow.trailingAnchor.constraint(equalTo: pictureCard.trailingAnchor, constant: -14),
            pictureRow.topAnchor.constraint(equalTo: pictureCard.topAnchor, constant: 14),
            pictureRow.bottomAnchor.constraint(equalTo: pictureCard.bottomAnchor, constant: -14),
        ])

        // The colons sit inside the field, around the name.
        let open = Self.label(":", size: 16, bold: true), shut = Self.label(":", size: 16, bold: true)
        for colon in [open, shut] {
            colon.textColor = CaperTheme.UI.muted; colon.isAccessibilityElement = false
            colon.textAlignment = .center; colon.widthAnchor.constraint(equalToConstant: 22).isActive = true
        }
        name.leftView = open; name.leftViewMode = .always
        name.rightView = shut; name.rightViewMode = .always
        let actions = UIStackView(arrangedSubviews: [cancel, save]); actions.spacing = 8; actions.distribution = .fillEqually
        failure.isHidden = true
        descriptionLabel.textColor = CaperTheme.UI.muted
        let pictureLabel = Self.label("Picture", size: 12, bold: true); pictureLabel.textColor = CaperTheme.UI.muted
        let nameLabel = Self.label("Name", size: 12, bold: true); nameLabel.textColor = CaperTheme.UI.muted
        spaceHeading.textColor = CaperTheme.UI.muted
        [descriptionLabel, pictureLabel, pictureCard, nameLabel, name, spaceHeading, spacesCardContainer, failure, actions].forEach(body.addArrangedSubview)
        state.start()
        observe()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        pictureCard.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        name.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
        spacesCardContainer.layer.borderColor = CaperTheme.UI.borderSubtle.cgColor
    }

    override func stop() {
        super.stop()
        iconTasks.values.forEach { $0.cancel() }
        iconTasks.removeAll()
        state.stop()
    }

    private func spaceIconImage(_ space: EmojiSpace, side: CGFloat) -> (UIImage, Bool) {
        let scale = view.window?.screen.scale ?? UIScreen.main.scale
        let pixels = ProfilePicturePolicy.displayPixelSize(points: side, scale: scale)
        var cachedCG: CGImage?
        if let picture = space.iconPicture {
            let key = ProfilePictureLoader.key(asset: picture.asset, pixelSize: pixels)
            cachedCG = ProfilePictureLoader.shared.cached(key)?.images.first
            if cachedCG == nil, iconTasks[key] == nil {
                iconTasks[key] = Task { [weak self] in
                    let frames = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: pixels)
                    guard !Task.isCancelled, let self else { return }
                    self.iconTasks.removeValue(forKey: key)
                    if frames != nil { self.render() }
                }
            }
        }
        let corner = ProfilePicturePolicy.cornerRadius(side: side)
        let renderer = UIGraphicsImageRenderer(size: CGSize(width: side, height: side))
        let image = renderer.image { _ in
            let rect = CGRect(x: 0, y: 0, width: side, height: side)
            let path = UIBezierPath(roundedRect: rect, cornerRadius: corner)
            path.addClip()
            if let cg = cachedCG {
                let ui = UIImage(cgImage: cg)
                let fillScale = max(rect.width / max(ui.size.width, 1), rect.height / max(ui.size.height, 1))
                let drawSize = CGSize(width: ui.size.width * fillScale, height: ui.size.height * fillScale)
                let drawRect = CGRect(x: rect.midX - drawSize.width / 2, y: rect.midY - drawSize.height / 2,
                                      width: drawSize.width, height: drawSize.height)
                ui.draw(in: drawRect)
            } else {
                CaperTheme.UI.raised.setFill(); path.fill()
                CaperTheme.UI.borderSubtle.setStroke(); path.lineWidth = 1; path.stroke()
                let initial = String(space.name.prefix(1)).uppercased()
                let style = NSMutableParagraphStyle(); style.alignment = .center
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: UIFont.systemFont(ofSize: side * 0.56, weight: .bold),
                    .foregroundColor: CaperTheme.UI.text,
                    .paragraphStyle: style,
                ]
                let textHeight = (initial as NSString).size(withAttributes: attrs).height
                let textRect = CGRect(x: 0, y: (rect.height - textHeight) / 2, width: rect.width, height: textHeight)
                (initial as NSString).draw(in: textRect, withAttributes: attrs)
            }
        }
        return (image, cachedCG != nil)
    }

    override func render() {
        preview.show(state.preview)
        if name.text != state.name { name.text = state.name }
        let saving = state.stage == .saving
        choose.configuration?.title = state.chooseTitle; choose.isEnabled = !state.busy
        name.isEnabled = !saving; cancel.isEnabled = !saving
        save.configuration?.title = state.saveTitle; save.isEnabled = state.canSave
        isModalInPresentation = saving || state.picture != nil
        if let target = state.targetSpace {
            let iconSide: CGFloat = 16
            let (icon, loaded) = spaceIconImage(target, side: iconSide)
            let descKey = "\(target.id):\(target.name):\(target.emojiSharing):\(loaded)"
            if shownDescriptionKey != descKey {
                shownDescriptionKey = descKey
                let baseFont = descriptionLabel.font ?? UIFont.systemFont(ofSize: 12)
                let boldFont = UIFontMetrics(forTextStyle: .body).scaledFont(
                    for: UIFont(name: "Figtree-Bold", size: 12) ?? UIFont.systemFont(ofSize: 12, weight: .semibold)
                )
                let muted: [NSAttributedString.Key: Any] = [
                    .font: baseFont,
                    .foregroundColor: CaperTheme.UI.muted,
                ]
                let bold: [NSAttributedString.Key: Any] = [
                    .font: boldFont,
                    .foregroundColor: CaperTheme.UI.text,
                ]
                let attachment = NSTextAttachment()
                attachment.image = icon
                attachment.bounds = CGRect(x: 0, y: ((baseFont.capHeight - iconSide) / 2).rounded(), width: iconSide, height: iconSide)
                let scope = target.emojiSharing ? " can react with it, anywhere in Caper." : " can react with it in this space."
                let text = NSMutableAttributedString(string: "Everyone in ", attributes: muted)
                text.append(NSAttributedString(attachment: attachment))
                text.append(NSAttributedString(string: "\u{00A0}\(target.name)", attributes: bold))
                text.append(NSAttributedString(string: scope, attributes: muted))
                descriptionLabel.attributedText = text
                descriptionLabel.accessibilityLabel = "Everyone in \(target.name)\(scope)"
            }
        } else {
            let shared = state.chosen?.emojiSharing == true
            let genericKey = shared ? "generic:shared" : "generic:local"
            if shownDescriptionKey != genericKey {
                shownDescriptionKey = genericKey
                descriptionLabel.attributedText = nil
                descriptionLabel.text = shared
                    ? "Everyone in the space can react with it, anywhere in Caper."
                    : "Everyone in the space can react with it in that space."
                descriptionLabel.textColor = CaperTheme.UI.muted
                descriptionLabel.accessibilityLabel = nil
            }
        }
        let allowed = state.allowed, chosen = state.chosen
        let showChooser = state.showsSpaceChooser
        spaceHeading.isHidden = !showChooser; spacesCardContainer.isHidden = !showChooser
        if showChooser {
            let ids = allowed.map(\.id)
            if shownSpaceIDs != ids {
                shownSpaceIDs = ids
                spacesCard.arrangedSubviews.forEach { spacesCard.removeArrangedSubview($0); $0.removeFromSuperview() }
                spaceRows = []
                for (index, space) in allowed.enumerated() {
                    if index > 0 {
                        let divider = UIView()
                        divider.backgroundColor = CaperTheme.UI.borderSubtle
                        divider.translatesAutoresizingMaskIntoConstraints = false
                        divider.heightAnchor.constraint(equalToConstant: 1).isActive = true
                        spacesCard.addArrangedSubview(divider)
                    }
                    let row = UIKitSpaceChoiceRow(space: space) { [state] in state.spaceID = space.id }
                    spacesCard.addArrangedSubview(row)
                    spaceRows.append(row)
                }
            }
            for row in spaceRows {
                row.update(selected: row.spaceID == chosen?.id, enabled: !saving)
            }
        }
        failure.text = state.error; failure.isHidden = state.error == nil
    }

    private func choosePhoto() {
        guard !state.busy else { return }
        var configuration = PHPickerConfiguration()
        configuration.selectionLimit = 1; configuration.filter = .images; configuration.preferredAssetRepresentationMode = .current
        let picker = PHPickerViewController(configuration: configuration); picker.delegate = self
        present(picker, animated: !CaperAccessibility.reduceMotion)
    }

    private func chooseFile() {
        guard !state.busy else { return }
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.image], asCopy: true)
        picker.allowsMultipleSelection = false; picker.delegate = self
        present(picker, animated: !CaperAccessibility.reduceMotion)
    }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: false)
        guard let provider = results.first?.itemProvider else { return }
        state.picked(filename: provider.suggestedName ?? "")
        state.choose { try await Self.load(provider) }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let url = urls.first else { return }
        state.picked(filename: url.lastPathComponent)
        state.choose { try await Task.detached { try PictureFile.read(url) }.value }
    }

    /// The picked photo's original bytes (a GIF keeps its frames).
    private nonisolated static func load(_ provider: NSItemProvider) async throws -> Data {
        guard let type = provider.registeredTypeIdentifiers.first(where: { UTType($0)?.conforms(to: .image) == true }) else {
            throw PictureError.unreadable
        }
        return try await withCheckedThrowingContinuation { continuation in
            _ = provider.loadDataRepresentation(forTypeIdentifier: type) { data, error in
                if let data { continuation.resume(returning: data) }
                else { continuation.resume(throwing: error ?? PictureError.unreadable) }
            }
        }
    }
}

/// Manage space → Emoji (web's SpaceEmojiSettings).
@MainActor final class UIKitSpaceEmoji: UIStackView, UITextFieldDelegate {
    private let state: NativeSpaceEmoji
    private let present: (UIViewController) -> Void
    private let descriptionLabel = UIKitMessageDialog.label("Custom emoji that members can react with in this space.")
    private let sharingRow = UIStackView()
    private let sharingSwitch = UISwitch()
    private let list = UIStackView()
    private let failure = UIKitMessageDialog.label("", error: true)
    private var add: UIButton!
    private var generation = 0
    private var shape: String?

    init(model: AppModel, spaceID: String, present: @escaping (UIViewController) -> Void) {
        state = NativeSpaceEmoji(model: model, spaceID: spaceID); self.present = present
        super.init(frame: .zero); axis = .vertical; spacing = 10
        add = UIKitMessageDialog.button("Add emoji", icon: "plus") { [weak self] in
            guard let self else { return }; self.present(UIKitHosting.addEmoji(spaceID: self.state.spaceID))
        }
        add.accessibilityIdentifier = "space-emoji-add"; add.setContentHuggingPriority(.required, for: .horizontal)
        let header = UIStackView(arrangedSubviews: [UIKitMessageDialog.label("Emoji", size: 14, bold: true), add])
        header.spacing = 8; header.alignment = .center
        list.axis = .vertical; list.spacing = 8
        failure.isHidden = true
        descriptionLabel.textColor = UIColor(CaperTheme.muted)
        let sharingLabel = UIKitMessageDialog.label("Let members use this space’s emoji in other spaces and DMs", size: 13)
        sharingSwitch.onTintColor = UIColor(CaperTheme.terracotta)
        sharingSwitch.accessibilityLabel = "Let members use this space’s emoji in other spaces and DMs"
        sharingSwitch.accessibilityIdentifier = "space-emoji-sharing"
        sharingSwitch.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.state.setSharing(self.sharingSwitch.isOn)
        }, for: .valueChanged)
        sharingRow.axis = .horizontal; sharingRow.spacing = 12; sharingRow.alignment = .center
        sharingRow.addArrangedSubview(sharingLabel); sharingRow.addArrangedSubview(sharingSwitch)
        sharingRow.isHidden = true
        [header, descriptionLabel, sharingRow, failure, list].forEach(addArrangedSubview)
        accessibilityIdentifier = "space-emoji-settings"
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
        state.sync()
        add.isHidden = state.list?.canCreate != true
        let sharing = state.list?.emojiSharing == true
        descriptionLabel.text = sharing
            ? "Custom emoji that members can react with anywhere in Caper."
            : "Custom emoji that members can react with in this space."
        sharingRow.isHidden = state.list?.canManage != true
        if sharingSwitch.isOn != sharing { sharingSwitch.setOn(sharing, animated: false) }
        sharingSwitch.isEnabled = !state.pending
        failure.text = state.error; failure.isHidden = state.error == nil
        let emojis = state.list?.emojis ?? []
        let next = "\(state.list == nil)|\(emojis.map { "\($0.id):\($0.emoji.name):\($0.emoji.emojiAsset):\(state.editable($0))" })|\(state.editing ?? "")|\(state.pending)"
        guard next != shape else { return }
        shape = next
        list.arrangedSubviews.forEach { list.removeArrangedSubview($0); $0.removeFromSuperview() }
        if state.list != nil, emojis.isEmpty {
            let empty = UIKitMessageDialog.label("No custom emoji yet."); empty.textColor = UIColor(CaperTheme.muted)
            list.addArrangedSubview(empty)
        }
        for emoji in emojis { list.addArrangedSubview(row(emoji)) }
    }

    private func row(_ item: SpaceEmoji) -> UIView {
        let picture = UIKitReactionEmoji(side: 32)
        picture.show(item.emoji.key, custom: item.emoji)
        picture.translatesAutoresizingMaskIntoConstraints = false
        picture.widthAnchor.constraint(equalToConstant: 40).isActive = true
        picture.heightAnchor.constraint(equalToConstant: 32).isActive = true
        let row = UIStackView(arrangedSubviews: [picture]); row.spacing = 10; row.alignment = .center
        row.accessibilityIdentifier = "space-emoji-\(item.id)"
        if state.editing == item.id {
            let field = UIKitMessageDialog.workspaceField(item.emoji.name, label: "New name for \(item.emoji.label)")
            field.text = state.draft; field.autocapitalizationType = .none; field.autocorrectionType = .no
            field.returnKeyType = .done
            field.addAction(UIAction { [weak self, weak field] _ in
                guard let self, let field else { return }
                self.state.draft = CustomEmojiRules.typedName(field.text ?? "")
                if field.text != self.state.draft { field.text = self.state.draft }
            }, for: .editingChanged)
            field.addAction(UIAction { [state] _ in state.rename(item) }, for: .editingDidEndOnExit)
            let save = UIKitMessageDialog.button("Save") { [state] in state.rename(item) }
            save.accessibilityLabel = "Save name"; save.isEnabled = !state.pending
            let cancel = UIKitMessageDialog.button("Cancel") { [state] in state.cancelRename() }
            cancel.accessibilityLabel = "Cancel rename"
            [save, cancel].forEach { $0.setContentHuggingPriority(.required, for: .horizontal) }
            [field, save, cancel].forEach(row.addArrangedSubview)
            DispatchQueue.main.async { [weak field] in field?.becomeFirstResponder() }
            return row
        }
        let title = UIKitMessageDialog.label(item.emoji.label, size: 13, bold: true)
        let by = UIKitMessageDialog.label(item.addedBy, size: 11); by.textColor = UIColor(CaperTheme.muted)
        let meta = UIStackView(arrangedSubviews: [title, by]); meta.axis = .vertical; meta.spacing = 1
        meta.isAccessibilityElement = true; meta.accessibilityLabel = "\(item.emoji.label), \(item.addedBy)"
        row.addArrangedSubview(meta)
        if state.editable(item) {
            let actions = UIButton(type: .system)
            actions.setImage(UIImage(systemName: "ellipsis.circle"), for: .normal)
            actions.tintColor = UIColor(CaperTheme.muted)
            actions.accessibilityLabel = "Change \(item.emoji.label)"; actions.isEnabled = !state.pending
            actions.showsMenuAsPrimaryAction = true
            actions.menu = UIMenu(children: [
                UIAction(title: "Rename", image: UIImage(systemName: "pencil")) { [state] _ in state.startRename(item) },
                UIAction(title: "Remove", image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in self?.confirmRemove(item) },
            ])
            actions.setContentHuggingPriority(.required, for: .horizontal)
            actions.widthAnchor.constraint(equalToConstant: 44).isActive = true
            actions.heightAnchor.constraint(equalToConstant: 44).isActive = true
            row.addArrangedSubview(actions)
        }
        return row
    }

    private func confirmRemove(_ item: SpaceEmoji) {
        guard !state.pending else { return }
        let alert = UIAlertController(title: "Remove \(item.emoji.label)?",
                                      message: "It leaves the pickers. Reactions that already use it keep showing it.", preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
        alert.addAction(UIAlertAction(title: "Remove", style: .destructive) { [state] _ in state.remove(item) })
        present(alert)
    }
}
#endif
