import Foundation
import Observation

/// The composer's backdrop over the end of its conversation (web's
/// `.chat-composer::before`). The timeline runs on under the typing row and
/// composer; the backdrop turns solid only `sink` points below the composer's
/// top edge, about its input's midline, and fades to clear over the `fade`
/// points above that: the conversation color alone, no blur material. The
/// conversation, and a hovered row, shows on beside the input's upper half,
/// so the input floats over it rather than on a slab. Rows passing under the
/// typing row and composer recede (`MessageRecede`), and while someone types
/// the typing row sits on its own solid band (`typingFade`).
public enum ComposerBackdrop {
    /// The eased band above the solid part.
    public static let fade: CGFloat = 32
    /// How far below the composer's top edge the backdrop turns solid.
    public static let sink: CGFloat = 22
    /// Web's stops: points down from the band's top, and the conversation color's opacity.
    public static let stops: [(offset: CGFloat, opacity: CGFloat)] = [(0, 0), (9, 0.3), (17, 0.62), (24, 0.86), (32, 1)]
    /// While someone types, the typing row sits on solid conversation color
    /// that eases in over `typingFade` points starting `typingAbove` points
    /// above the row and runs continuously down into the composer's solid zone
    /// (web's `.chat-typing::before`), so scrolled messages never bleed back
    /// through between the typing indicator and the composer pill.
    public static let typingFade: CGFloat = 10
    public static let typingAbove: CGFloat = 6
}

/// The draft's heading name, excerpt and reference; nil when there is no reply target.
/// A blocked author's message shows no name, excerpt or attachments.
@MainActor private func replyDraftState(_ chat: ChatModel, inThread: Bool) -> (reference: MessageReply, hidden: Bool, name: String, excerpt: String, mentions: [MessageMention])? {
    guard let root = inThread ? chat.threadRootID : "channel", let reply = chat.replyTargets[root] else { return nil }
    let hidden = chat.blockedAuthorIDs.contains(reply.author.id) && reply.author.id != chat.viewerID
    let text = reply.fullText ?? reply.text
    let excerpt = hidden ? "" : text.isEmpty
        ? VoiceMessage.excerptFallback(hasAttachments: reply.hasAttachments, hasVoice: reply.hasVoice, attachments: reply.attachments ?? []) : text
    return (reply, hidden, hidden ? "blocked message" : reply.author.name, excerpt, hidden ? [] : reply.mentions)
}

private func replyShelfVisuals(_ reference: MessageReply, hidden: Bool) -> (files: [ChatAttachment], gif: ChatGif?, viewerItems: [ChatAttachment]) {
    guard !hidden, reference.deleted != true else { return ([], nil, []) }
    let files = (reference.attachments ?? []).filter { $0.kind == .image || $0.kind == .video }
    var items = files.filter { !$0.unavailable && $0.status == .ready && $0.url != nil }
    if let gif = reference.gif, let adapted = gif.mediaViewerAttachment { items.append(adapted) }
    return (files, reference.gif, items)
}

private func replyFileBytes(_ size: Int) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file)
}

#if os(macOS)
import AppKit

/// Retains each accessory while the draft changes, including the voice retry
/// actions and staged files. Width is supplied by the native composer.
@MainActor final class AppKitComposerAccessories: NSStackView {
    var heightChanged: (() -> Void)?
    private let chat: ChatModel
    private let inThread: Bool
    private let onlyReply: Bool
    private let observation = AppKitObservation()
    private let notice = AppKitKit.label("", size: 11, color: AppKitKit.error)
    private let waiting = AppKitKit.label("Uploading… Your message sends when every file is ready.", size: 11, color: AppKitKit.muted)
    private let replyArrow = NSImageView()
    private let replyAvatar = AppKitAvatar()
    private let replyTitle = AppKitKit.label("", size: 12, wraps: false)
    private let replyText = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private let replyShelf = NSStackView()
    private let replyCard = NSStackView()
    private let reply = NSStackView()
    private var shelfLoads: [Task<Void, Never>] = []
    private var lastShelfKey: String?
    private var cancel: AppKitKitButton!
    private let files: AppKitStagedFiles
    private let voice: AppKitVoiceControls
    init(chat: ChatModel, inThread: Bool, onlyReply: Bool = false, preview: @escaping (AttachmentDraft) -> Void) {
        self.chat = chat; self.inThread = inThread; self.onlyReply = onlyReply
        files = AppKitStagedFiles { NativeStagedFile.chat(chat, inThread: inThread, preview: preview) }
        voice = AppKitVoiceControls(session: NativeVoiceSession { .chat(chat, inThread: inThread) }, kind: .notice)
        super.init(frame: .zero); orientation = .vertical; alignment = .leading; spacing = 8
        replyArrow.image = NSImage(systemSymbolName: "arrowshape.turn.up.left", accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 12, weight: .bold))
        replyArrow.contentTintColor = AppKitKit.terracottaBright
        NSLayoutConstraint.activate([
            replyArrow.widthAnchor.constraint(equalToConstant: 14), replyArrow.heightAnchor.constraint(equalToConstant: 14),
            replyAvatar.widthAnchor.constraint(equalToConstant: 16), replyAvatar.heightAnchor.constraint(equalToConstant: 16),
        ])
        replyText.maximumNumberOfLines = 2; replyText.lineBreakMode = .byWordWrapping
        replyText.cell?.truncatesLastVisibleLine = true
        cancel = AppKitKitButton("", kind: .plain) {
            if chat.isEditing(inThread: inThread) { chat.cancelEditing() }
            else if let root = inThread ? chat.threadRootID : "channel" { chat.replyTargets[root] = nil }
        }
        cancel.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 12, weight: .semibold))
        cancel.imagePosition = .imageOnly; cancel.contentTintColor = AppKitKit.muted; cancel.setAccessibilityLabel("Cancel reply"); cancel.toolTip = "Cancel reply"
        NSLayoutConstraint.activate([cancel.widthAnchor.constraint(equalToConstant: 24), cancel.heightAnchor.constraint(equalToConstant: 24)])
        let head = NSStackView(views: [replyArrow, replyAvatar, replyTitle, cancel])
        head.orientation = .horizontal; head.alignment = .centerY; head.spacing = 6
        replyTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        cancel.setContentHuggingPriority(.required, for: .horizontal)
        replyShelf.orientation = .vertical; replyShelf.alignment = .leading; replyShelf.spacing = 6
        // Recessed concentric quote card (12pt radius inside 20pt composer shell, 8pt inset; no side stripe).
        replyCard.orientation = .vertical; replyCard.alignment = .leading; replyCard.spacing = 3
        replyCard.edgeInsets = NSEdgeInsets(top: 7, left: 10, bottom: 8, right: 6)
        replyCard.wantsLayer = true; replyCard.layer?.backgroundColor = CaperThemeStore.conversationColor.cgColor
        replyCard.layer?.borderColor = AppKitKit.border.cgColor; replyCard.layer?.borderWidth = 1
        replyCard.layer?.cornerRadius = CaperTheme.Radius.composer - 8; replyCard.layer?.masksToBounds = true
        for view in [head, replyText, replyShelf] as [NSView] { replyCard.addArrangedSubview(view); AppKitKit.fillWidth(view, of: replyCard) }
        reply.orientation = .vertical; reply.alignment = .leading; reply.spacing = 0
        reply.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)
        reply.wantsLayer = true; reply.layer?.backgroundColor = AppKitKit.composer.cgColor
        reply.layer?.borderColor = AppKitKit.border.cgColor; reply.layer?.borderWidth = 1
        reply.layer?.cornerRadius = CaperTheme.Radius.composer; reply.layer?.masksToBounds = true
        reply.addArrangedSubview(replyCard); AppKitKit.fillWidth(replyCard, of: reply)
        if onlyReply { addArrangedSubview(reply); AppKitKit.fillWidth(reply, of: self) }
        else {
            for view in [notice, voice, waiting, files] as [NSView] { addArrangedSubview(view); AppKitKit.fillWidth(view, of: self) }
        }
        waiting.setAccessibilityIdentifier(inThread ? "thread-upload-wait" : "composer-upload-wait")
        files.heightChanged = { [weak self] in self?.heightChanged?() }
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { shelfLoads.forEach { $0.cancel() } }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }) }
        else { observation.stop(); shelfLoads.forEach { $0.cancel() } }
    }
    /// A wrapping label measures at its preferred width, so it gets the bar's
    /// text width before the surface asks for the fitting height.
    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        let width = max(1, newSize.width - 32)
        if onlyReply, replyText.preferredMaxLayoutWidth != width { replyText.preferredMaxLayoutWidth = width; invalidateIntrinsicContentSize() }
    }
    private func openMedia(_ request: MediaViewerRequest) {
        let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 820, height: 620),
                            styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        panel.title = request.items.indices.contains(request.start) ? request.items[request.start].name : "Media"
        let viewer = AppKitMediaViewer(request: request) { [weak panel] in panel?.close() }
        panel.contentViewController = viewer
        panel.center()
        panel.makeKeyAndOrderFront(nil)
    }
    private func rebuildShelf(_ reference: MessageReply, hidden: Bool) {
        shelfLoads.forEach { $0.cancel() }; shelfLoads = []
        replyShelf.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let (visuals, gif, viewerItems) = replyShelfVisuals(reference, hidden: hidden)
        let nonVisuals = hidden || reference.deleted == true ? [] : (reference.attachments ?? []).filter { $0.kind != .image && $0.kind != .video }
        let embeds = hidden || reference.deleted == true ? [] : (reference.embeds ?? [])
        if !visuals.isEmpty || gif != nil {
            let strip = NSStackView(); strip.orientation = .horizontal; strip.alignment = .centerY; strip.spacing = 6
            for file in visuals {
                let tile = AppKitKitButton("", kind: .plain) { [weak self] in
                    guard let self, let index = viewerItems.firstIndex(where: { $0.id == file.id }) else { return }
                    self.openMedia(MediaViewerRequest(items: viewerItems, start: index, chat: self.chat, hideSpoiler: { _ in }))
                }
                tile.wantsLayer = true; tile.layer?.cornerRadius = CaperTheme.Radius.item; tile.layer?.masksToBounds = true
                tile.layer?.backgroundColor = AppKitKit.raised.cgColor; tile.layer?.borderColor = AppKitKit.border.cgColor; tile.layer?.borderWidth = 1
                tile.imagePosition = .imageOnly; tile.imageScaling = .scaleProportionallyUpOrDown
                tile.image = NSImage(systemSymbolName: file.spoiler ? "eye.slash" : file.kind == .video ? "play.fill" : "doc", accessibilityDescription: nil)
                tile.isEnabled = !file.unavailable && file.status == .ready && file.url != nil
                tile.setAccessibilityLabel("View \(file.spoiler ? "spoiler attachment" : file.name)")
                NSLayoutConstraint.activate([tile.widthAnchor.constraint(equalToConstant: 52), tile.heightAnchor.constraint(equalToConstant: 52)])
                strip.addArrangedSubview(tile)
                if !file.spoiler && !file.unavailable && file.status == .ready,
                   file.previewUrl != nil || (file.kind == .image && !file.animated && file.contentType != "image/gif") {
                    shelfLoads.append(Task { [weak tile, chat] in
                        let value = await loadAttachmentImage(file, preview: true, chat: chat, maxPixelSize: 156).image
                        guard !Task.isCancelled, let value else { return }
                        tile?.image = NSImage(cgImage: value, size: NSSize(width: 52, height: 52))
                    })
                }
            }
            if let gif {
                let tile = AppKitKitButton("", kind: .plain) { [weak self] in
                    guard let self, !viewerItems.isEmpty else { return }
                    self.openMedia(MediaViewerRequest(items: viewerItems, start: viewerItems.count - 1, chat: nil, hideSpoiler: { _ in }))
                }
                tile.wantsLayer = true; tile.layer?.cornerRadius = CaperTheme.Radius.item; tile.layer?.masksToBounds = true
                tile.layer?.backgroundColor = AppKitKit.raised.cgColor; tile.layer?.borderColor = AppKitKit.border.cgColor; tile.layer?.borderWidth = 1
                tile.imagePosition = .imageOnly; tile.imageScaling = .scaleProportionallyUpOrDown
                tile.image = NSImage(systemSymbolName: "photo", accessibilityDescription: nil)
                tile.setAccessibilityLabel("View \(gif.kind.label)")
                NSLayoutConstraint.activate([tile.widthAnchor.constraint(equalToConstant: 52), tile.heightAnchor.constraint(equalToConstant: 52)])
                strip.addArrangedSubview(tile)
                if let urlString = gif.still ?? gif.webp ?? gif.gif, let url = URL(string: urlString) {
                    shelfLoads.append(Task { [weak tile] in
                        let value = try? await AttachmentImageLoader.shared.load(key: "gif:\(url.absoluteString)", url: url, maxPixelSize: 156)
                        guard !Task.isCancelled, let value else { return }
                        tile?.image = NSImage(cgImage: value, size: NSSize(width: 52, height: 52))
                    })
                }
            }
            replyShelf.addArrangedSubview(strip)
        }
        if !nonVisuals.isEmpty {
            let row = NSStackView(); row.orientation = .horizontal; row.alignment = .centerY; row.spacing = 6
            for file in nonVisuals {
                let playableVoice = file.voice && !file.spoiler && !file.unavailable && file.status == .ready && file.url != nil
                let title: String
                if file.spoiler { title = file.voice ? "Spoiler voice message" : "Spoiler attachment" }
                else if file.voice { title = file.durationMs.map { "Voice · \(VoiceDuration.format(ms: $0))" } ?? "Voice message" }
                else { title = file.size > 0 ? "\(file.name) · \(replyFileBytes(file.size))" : file.name }
                let chip = AppKitKitButton(title, kind: .plain) { [chat] in
                    if playableVoice { VoiceMessagePlayer.shared.toggle(file, chat: chat) }
                    else if !file.spoiler, !file.unavailable, let s = file.url, let url = URL(string: s) { NSWorkspace.shared.open(url) }
                }
                chip.image = NSImage(systemSymbolName: file.spoiler ? "eye.slash" : playableVoice ? "play.fill" : "doc.text", accessibilityDescription: nil)
                chip.imagePosition = .imageLeading
                chip.wantsLayer = true; chip.layer?.cornerRadius = CaperTheme.Radius.item; chip.layer?.backgroundColor = AppKitKit.raised.cgColor
                chip.layer?.borderColor = AppKitKit.border.cgColor; chip.layer?.borderWidth = 1
                chip.isEnabled = playableVoice || (!file.spoiler && !file.unavailable && file.url != nil)
                row.addArrangedSubview(chip)
            }
            replyShelf.addArrangedSubview(row)
        }
        for embed in embeds {
            let label = "\(embed.site.name) · \(embed.heading)"
            let chip = AppKitKitButton(label, kind: .plain) {
                if let url = LinkEmbeds.openableURL(embed.url) { NSWorkspace.shared.open(url) }
            }
            chip.image = NSImage(systemSymbolName: "arrow.up.right.square", accessibilityDescription: nil)
            chip.imagePosition = .imageTrailing
            chip.wantsLayer = true; chip.layer?.cornerRadius = CaperTheme.Radius.item; chip.layer?.backgroundColor = AppKitKit.raised.cgColor
            chip.layer?.borderColor = AppKitKit.border.cgColor; chip.layer?.borderWidth = 1
            replyShelf.addArrangedSubview(chip)
        }
        replyShelf.isHidden = replyShelf.arrangedSubviews.isEmpty
    }
    private func render() {
        if onlyReply {
            let edit = chat.editingSession(inThread: inThread)
            let state = edit == nil ? replyDraftState(chat, inThread: inThread) : nil
            replyArrow.contentTintColor = AppKitKit.terracottaBright
            replyCard.layer?.backgroundColor = CaperThemeStore.conversationColor.cgColor
            reply.layer?.backgroundColor = AppKitKit.composer.cgColor
            cancel.contentTintColor = AppKitKit.muted
            if let edit {
                replyArrow.image = NSImage(systemSymbolName: "pencil", accessibilityDescription: nil)?
                    .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 12, weight: .bold))
                replyAvatar.isHidden = true
                cancel.setAccessibilityLabel("Cancel editing")
                cancel.toolTip = "Cancel editing"
                cancel.isEnabled = !edit.saving
                let heading = NSMutableAttributedString()
                heading.append(NSAttributedString(string: "Editing message", attributes: [.font: AppKitKit.font(12, weight: .bold), .foregroundColor: AppKitKit.text]))
                let suffix = edit.saving ? " · Saving…" : " · Previous versions remain visible"
                heading.append(NSAttributedString(string: suffix, attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.muted]))
                replyTitle.attributedStringValue = heading
                if let error = edit.error {
                    replyText.attributedStringValue = NSAttributedString(string: error, attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.error])
                    replyText.isHidden = false
                } else if let replyTo = edit.message.replyTo {
                    let blocked = chat.blockedAuthorIDs.contains(replyTo.author.id) && replyTo.author.id != chat.viewerID
                    let line = NSMutableAttributedString(string: "Replying to ", attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.muted])
                    line.append(NSAttributedString(string: blocked ? "blocked message" : replyTo.author.name, attributes: [.font: AppKitKit.font(12, weight: .bold), .foregroundColor: AppKitKit.text]))
                    if !blocked {
                        let raw = (replyTo.fullText ?? replyTo.text).trimmingCharacters(in: .whitespacesAndNewlines)
                        let excerpt = !raw.isEmpty ? raw : (replyTo.gif != nil ? "GIF" : replyTo.hasAttachments == true ? "Attachment" : "Message")
                        line.append(NSAttributedString(string: " · \(excerpt)", attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.muted]))
                    }
                    replyText.attributedStringValue = line
                    replyText.isHidden = false
                } else {
                    replyText.stringValue = ""
                    replyText.isHidden = true
                }
                let shelfKey = "edit-shelf:\(edit.message.id):\(edit.error ?? ""):\(edit.gif?.slug ?? ""):\(edit.saving)"
                if shelfKey != lastShelfKey {
                    lastShelfKey = shelfKey
                    shelfLoads.forEach { $0.cancel() }; shelfLoads = []
                    replyShelf.arrangedSubviews.forEach { $0.removeFromSuperview() }
                    if let gif = edit.gif {
                        let kind = gif.kind == "sticker" ? "Sticker" : "GIF"
                        let title = gif.title.trimmingCharacters(in: .whitespacesAndNewlines)
                        let label = title.isEmpty ? "\(kind) ×" : "\(kind): \(title) ×"
                        let removeGif = AppKitKitButton(label, kind: .secondary) { [chat, inThread] in
                            chat.removeComposerEditGif(inThread: inThread)
                        }
                        removeGif.isEnabled = !edit.saving
                        removeGif.setAccessibilityLabel("Remove \(kind)")
                        replyShelf.addArrangedSubview(removeGif)
                    }
                    if edit.error != nil {
                        let reload = AppKitKitButton("Discard draft and load latest", kind: .secondary) { [chat, inThread] in
                            Task { await chat.reloadComposerEdit(inThread: inThread) }
                        }
                        reload.isEnabled = !edit.saving
                        replyShelf.addArrangedSubview(reload)
                    }
                    replyShelf.isHidden = replyShelf.arrangedSubviews.isEmpty
                }
                reply.isHidden = false
            } else if let state {
                replyArrow.image = NSImage(systemSymbolName: "arrowshape.turn.up.left", accessibilityDescription: nil)?
                    .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 12, weight: .bold))
                cancel.setAccessibilityLabel("Cancel reply")
                cancel.toolTip = "Cancel reply"
                cancel.isEnabled = true
                let join = !state.hidden && state.reference.isJoin
                replyAvatar.isHidden = state.hidden
                if !state.hidden {
                    replyAvatar.update(name: state.reference.author.name, avatarId: state.reference.author.avatarId, picture: state.reference.author.avatarPicture)
                }
                let heading = NSMutableAttributedString()
                if join {
                    heading.append(NSAttributedString(string: state.name, attributes: [.font: AppKitKit.font(12, weight: .bold), .foregroundColor: AppKitKit.text]))
                    let tail = state.reference.text.isEmpty ? "joined the space." : state.reference.text
                    heading.append(NSAttributedString(string: " \(tail)", attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.muted]))
                    replyText.stringValue = ""
                    replyText.isHidden = true
                } else {
                    heading.append(NSAttributedString(string: "Replying to ", attributes: [.font: AppKitKit.font(12), .foregroundColor: AppKitKit.muted]))
                    heading.append(NSAttributedString(string: state.name, attributes: [.font: AppKitKit.font(12, weight: .bold), .foregroundColor: AppKitKit.text]))
                    replyText.attributedStringValue = ReplyMentions.excerpt(state.excerpt, mentions: state.mentions, font: AppKitKit.font(12), color: AppKitKit.muted)
                    replyText.lineBreakMode = .byWordWrapping; replyText.cell?.truncatesLastVisibleLine = true
                    replyText.isHidden = state.excerpt.isEmpty
                }
                replyTitle.attributedStringValue = heading
                let key = "\(state.reference.id):\(state.hidden):\(state.reference.attachments?.count ?? 0):\(state.reference.gif?.slug ?? ""):\(state.reference.embeds?.count ?? 0)"
                if key != lastShelfKey {
                    lastShelfKey = key
                    rebuildShelf(state.reference, hidden: state.hidden)
                }
                reply.isHidden = false
            } else {
                lastShelfKey = nil
                replyShelf.isHidden = true
                reply.isHidden = true
            }
        } else {
            notice.stringValue = (inThread ? chat.threadAttachmentNotice : chat.attachmentNotice) ?? ""
            notice.isHidden = notice.stringValue.isEmpty
            waiting.stringValue = chat.isEditing(inThread: inThread)
                ? "Uploading… Your edit saves when every file is ready."
                : "Uploading… Your message sends when every file is ready."
            waiting.isHidden = !chat.uploadWaiting(inThread: inThread)
            files.isHidden = chat.attachmentFiles(inThread: inThread).isEmpty
            voice.render(); files.render()
        }
        invalidateIntrinsicContentSize(); heightChanged?()
    }
}

@MainActor final class AppKitComposerPreview: NSStackView {
    var heightChanged: (() -> Void)?
    private let chat: ChatModel
    private let inThread: Bool
    private let observation = AppKitObservation()
    private let card = NSStackView()
    private let site = AppKitKit.label("", size: 11, color: AppKitKit.muted, wraps: false)
    private let title = AppKitKit.label("", size: 13, weight: .medium, wraps: false)
    private let detail = AppKitKit.label("", size: 12, color: AppKitKit.muted, wraps: false)
    private let image = NSImageView()
    private var link: String?
    private var imageURL: String?
    private var load: Task<Void, Never>?
    private var imageLoad: Task<Void, Never>?
    init(chat: ChatModel, inThread: Bool) {
        self.chat = chat; self.inThread = inThread; super.init(frame: .zero)
        orientation = .vertical; alignment = .leading
        let text = AppKitKit.stack([site, title, detail], spacing: 2)
        image.imageScaling = .scaleProportionallyUpOrDown; image.setAccessibilityElement(false)
        image.wantsLayer = true; image.layer?.cornerRadius = CaperTheme.Radius.item; image.layer?.masksToBounds = true
        image.widthAnchor.constraint(equalToConstant: 56).isActive = true
        image.heightAnchor.constraint(equalToConstant: 56).isActive = true
        let remove = AppKitKitButton("", kind: .plain) { chat.removeComposerLinkPreview(inThread: inThread) }
        remove.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: nil); remove.imagePosition = .imageOnly
        remove.setAccessibilityLabel("Remove link preview"); remove.toolTip = "Remove link preview"
        card.orientation = .horizontal; card.alignment = .top; card.spacing = 10
        card.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)
        [image, text, remove].forEach(card.addArrangedSubview)
        card.wantsLayer = true; card.layer?.cornerRadius = CaperTheme.Radius.card; card.layer?.borderWidth = 1
        card.layer?.borderColor = AppKitKit.border.cgColor; card.layer?.backgroundColor = AppKitKit.raised.cgColor
        addArrangedSubview(card); AppKitKit.fillWidth(card, of: self)
        setAccessibilityIdentifier(inThread ? "thread-link-preview" : "composer-link-preview"); render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { load?.cancel(); imageLoad?.cancel() }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }) }
        else { observation.stop(); load?.cancel(); link = nil }
    }
    private func render() {
        let next = chat.draftPreviewLink(inThread: inThread)
        if next != link { link = next; load?.cancel(); load = Task { [chat, inThread] in await chat.loadComposerLinkPreview(inThread: inThread) } }
        let embed = chat.draftLinkPreview(inThread: inThread), wasHidden = card.isHidden
        card.isHidden = embed == nil
        site.stringValue = embed.map { $0.site.name == $0.site.domain ? $0.site.name : "\($0.site.name)  \($0.site.domain)" } ?? ""
        title.stringValue = embed?.heading ?? ""; detail.stringValue = embed?.firstText ?? ""; detail.isHidden = detail.stringValue.isEmpty
        image.isHidden = embed?.compactImage == nil
        if imageURL != embed?.compactImage {
            imageURL = embed?.compactImage; imageLoad?.cancel(); image.image = nil
            if let url = imageURL.flatMap(LinkEmbeds.openableURL) {
                imageLoad = Task { [weak self] in
                    let value = try? await AttachmentImageLoader.shared.load(key: "embed:168:\(url.absoluteString)", url: url, maxPixelSize: 168)
                    guard !Task.isCancelled else { return }
                    self?.image.image = value.map { NSImage(cgImage: $0, size: NSSize(width: 56, height: 56)) }
                }
            }
        }
        if wasHidden, !card.isHidden, !CaperAccessibility.reduceMotion {
            let entrance = CABasicAnimation(keyPath: "opacity"); entrance.fromValue = 0; entrance.toValue = 1
            entrance.duration = CaperMotion.base
            entrance.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
            card.layer?.add(entrance, forKey: "entrance")
        }
        invalidateIntrinsicContentSize(); heightChanged?()
    }
}
#elseif os(iOS)
import UIKit

@MainActor public final class UIKitNativeComposerAccessories: UIStackView {
    private let chat: ChatModel
    private let inThread: Bool
    private let notice = UIKitMessageDialog.label("", error: true)
    private let waiting = UIKitMessageDialog.label("Uploading… Your message sends when every file is ready.")
    private let present: UIKitHosting.Present
    private let replyArrow = UIImageView()
    private let replyAvatar = UIKitAvatar(side: 16)
    private let replyTitle = UIKitMessageDialog.label("", bold: true)
    private let replyText = UIKitMessageDialog.label("")
    private let replyShelf = UIStackView()
    private let replyCard = UIStackView()
    private let reply = UIStackView()
    private var cancelButton: UIButton?
    private var shelfLoads: [Task<Void, Never>] = []
    private var lastShelfKey: String?
    private let files: UIKitStagedFiles
    private let voice: UIKitVoiceControls
    private var active = false, generation = 0
    public init(chat: ChatModel, inThread: Bool = false, present: @escaping UIKitHosting.Present) {
        self.chat = chat; self.inThread = inThread; self.present = present
        files = UIKitStagedFiles {
            NativeStagedFile.chat(chat, inThread: inThread) { file in
                let holder = NativeComposerControllerBox()
                let close: () -> Void = { holder.value?.dismiss(animated: false) }
                let controller: UIViewController
                if let request = NativeStagedFile.editRequest(file, chat: chat, inThread: inThread) { controller = UIKitAttachmentEditor(request: request, close: close) }
                else { controller = UIKitFilePreview(url: file.localURL, close: close) }
                holder.value = controller; present(controller)
            }
        }
        voice = UIKitVoiceControls(session: NativeVoiceSession { .chat(chat, inThread: inThread) }, kind: .notice)
        super.init(frame: .zero); axis = .vertical; spacing = 8
        replyArrow.image = UIImage(systemName: "arrowshape.turn.up.left", withConfiguration: UIImage.SymbolConfiguration(pointSize: 12, weight: .bold))
        replyArrow.tintColor = UIColor(CaperTheme.terracottaBright)
        replyArrow.widthAnchor.constraint(equalToConstant: 14).isActive = true
        replyArrow.heightAnchor.constraint(equalToConstant: 14).isActive = true
        replyTitle.numberOfLines = 1; replyText.numberOfLines = 2
        let cancel = UIKitMessageDialog.button("×") {
            if chat.isEditing(inThread: inThread) { chat.cancelEditing() }
            else if let root = inThread ? chat.threadRootID : "channel" { chat.replyTargets[root] = nil }
        }
        cancel.accessibilityLabel = "Cancel reply"
        self.cancelButton = cancel
        cancel.widthAnchor.constraint(equalToConstant: 36).isActive = true
        let head = UIStackView(arrangedSubviews: [replyArrow, replyAvatar, replyTitle, cancel])
        head.axis = .horizontal; head.alignment = .center; head.spacing = 6
        replyShelf.axis = .vertical; replyShelf.spacing = 6
        replyCard.axis = .vertical; replyCard.spacing = 3
        replyCard.layoutMargins = UIEdgeInsets(top: 7, left: 10, bottom: 8, right: 4); replyCard.isLayoutMarginsRelativeArrangement = true
        replyCard.backgroundColor = UIColor(CaperTheme.conversation); replyCard.layer.cornerRadius = CaperTheme.Radius.composer - 8
        replyCard.layer.borderColor = UIColor(CaperTheme.border).cgColor; replyCard.layer.borderWidth = 1
        [head, replyText, replyShelf].forEach(replyCard.addArrangedSubview)
        reply.axis = .vertical; reply.layoutMargins = UIEdgeInsets(top: 8, left: 8, bottom: 8, right: 8); reply.isLayoutMarginsRelativeArrangement = true
        reply.backgroundColor = UIColor(CaperTheme.composer); reply.layer.cornerRadius = CaperTheme.Radius.composer
        reply.layer.borderColor = UIColor(CaperTheme.border).cgColor; reply.layer.borderWidth = 1
        reply.addArrangedSubview(replyCard)
        [reply, notice, voice, waiting, files].forEach(addArrangedSubview)
        waiting.accessibilityIdentifier = inThread ? "thread-upload-wait" : "composer-upload-wait"
        files.heightChanged = { [weak self] in self?.invalidateIntrinsicContentSize() }; render()
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { shelfLoads.forEach { $0.cancel() } }
    public override func didMoveToWindow() { super.didMoveToWindow(); active = window != nil; generation += 1; if active { observe(generation) } else { shelfLoads.forEach { $0.cancel() } } }
    private func observe(_ token: Int) { guard active, token == generation else { return }; withObservationTracking { render() } onChange: { [weak self] in Task { @MainActor in self?.observe(token) } } }
    private func rebuildShelf(_ reference: MessageReply, hidden: Bool) {
        shelfLoads.forEach { $0.cancel() }; shelfLoads = []
        replyShelf.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let (visuals, gif, viewerItems) = replyShelfVisuals(reference, hidden: hidden)
        let nonVisuals = hidden || reference.deleted == true ? [] : (reference.attachments ?? []).filter { $0.kind != .image && $0.kind != .video }
        let embeds = hidden || reference.deleted == true ? [] : (reference.embeds ?? [])
        if !visuals.isEmpty || gif != nil {
            let scroller = UIScrollView(); scroller.showsHorizontalScrollIndicator = false
            let strip = UIStackView(); strip.axis = .horizontal; strip.spacing = 6; strip.translatesAutoresizingMaskIntoConstraints = false
            scroller.addSubview(strip)
            NSLayoutConstraint.activate([
                strip.topAnchor.constraint(equalTo: scroller.topAnchor), strip.bottomAnchor.constraint(equalTo: scroller.bottomAnchor),
                strip.leadingAnchor.constraint(equalTo: scroller.leadingAnchor), strip.trailingAnchor.constraint(equalTo: scroller.trailingAnchor),
                scroller.heightAnchor.constraint(equalToConstant: 52),
            ])
            for file in visuals {
                let button = UIButton(type: .custom)
                button.clipsToBounds = true; button.layer.cornerRadius = CaperTheme.Radius.item
                button.layer.borderColor = UIColor(CaperTheme.border).cgColor; button.layer.borderWidth = 1
                button.backgroundColor = UIColor(CaperTheme.raised); button.tintColor = UIColor(CaperTheme.muted)
                button.imageView?.contentMode = .scaleAspectFill
                button.setImage(UIImage(systemName: file.spoiler ? "eye.slash" : file.kind == .video ? "play.fill" : "doc"), for: .normal)
                button.accessibilityLabel = "View \(file.spoiler ? "spoiler attachment" : file.name)"
                NSLayoutConstraint.activate([button.widthAnchor.constraint(equalToConstant: 52), button.heightAnchor.constraint(equalToConstant: 52)])
                let canOpen = !file.unavailable && file.status == .ready && file.url != nil
                button.isEnabled = canOpen
                if canOpen, let index = viewerItems.firstIndex(where: { $0.id == file.id }) {
                    button.addAction(UIAction { [weak self] _ in
                        guard let self else { return }
                        let holder = NativeComposerControllerBox()
                        let viewer = UIKitMediaViewer(request: MediaViewerRequest(items: viewerItems, start: index, chat: self.chat, hideSpoiler: { _ in })) {
                            holder.value?.dismiss(animated: true)
                        }
                        holder.value = viewer; self.present(viewer)
                    }, for: .touchUpInside)
                }
                strip.addArrangedSubview(button)
                if !file.spoiler && !file.unavailable && file.status == .ready,
                   file.previewUrl != nil || (file.kind == .image && !file.animated && file.contentType != "image/gif") {
                    shelfLoads.append(Task { [weak button, chat] in
                        let value = await loadAttachmentImage(file, preview: true, chat: chat, maxPixelSize: 156).image
                        guard !Task.isCancelled, let value else { return }
                        button?.setImage(UIImage(cgImage: value), for: .normal)
                    })
                }
            }
            if let gif {
                let button = UIButton(type: .custom)
                button.clipsToBounds = true; button.layer.cornerRadius = CaperTheme.Radius.item
                button.layer.borderColor = UIColor(CaperTheme.border).cgColor; button.layer.borderWidth = 1
                button.backgroundColor = UIColor(CaperTheme.raised); button.tintColor = UIColor(CaperTheme.muted)
                button.imageView?.contentMode = .scaleAspectFill
                button.setImage(UIImage(systemName: "photo"), for: .normal)
                button.accessibilityLabel = "View \(gif.kind.label)"
                NSLayoutConstraint.activate([button.widthAnchor.constraint(equalToConstant: 52), button.heightAnchor.constraint(equalToConstant: 52)])
                if !viewerItems.isEmpty {
                    button.addAction(UIAction { [weak self] _ in
                        guard let self else { return }
                        let holder = NativeComposerControllerBox()
                        let viewer = UIKitMediaViewer(request: MediaViewerRequest(items: viewerItems, start: viewerItems.count - 1, chat: nil, hideSpoiler: { _ in })) {
                            holder.value?.dismiss(animated: true)
                        }
                        holder.value = viewer; self.present(viewer)
                    }, for: .touchUpInside)
                }
                strip.addArrangedSubview(button)
                if let urlString = gif.still ?? gif.webp ?? gif.gif, let url = URL(string: urlString) {
                    shelfLoads.append(Task { [weak button] in
                        let value = try? await AttachmentImageLoader.shared.load(key: "gif:\(url.absoluteString)", url: url, maxPixelSize: 156)
                        guard !Task.isCancelled, let value else { return }
                        button?.setImage(UIImage(cgImage: value), for: .normal)
                    })
                }
            }
            replyShelf.addArrangedSubview(scroller)
        }
        for file in nonVisuals {
            let playableVoice = file.voice && !file.spoiler && !file.unavailable && file.status == .ready && file.url != nil
            let title = file.spoiler ? (file.voice ? "Spoiler voice message" : "Spoiler attachment")
                : file.voice ? (file.durationMs.map { "Voice · \(VoiceDuration.format(ms: $0))" } ?? "Voice message")
                : (file.size > 0 ? "\(file.name) · \(replyFileBytes(file.size))" : file.name)
            var config = UIButton.Configuration.plain()
            config.title = title; config.image = UIImage(systemName: file.spoiler ? "eye.slash" : playableVoice ? "play.fill" : "doc.text")
            config.imagePadding = 6; config.contentInsets = NSDirectionalEdgeInsets(top: 5, leading: 8, bottom: 5, trailing: 8)
            let chip = UIButton(configuration: config)
            chip.contentHorizontalAlignment = .leading; chip.tintColor = UIColor(CaperTheme.text)
            chip.backgroundColor = UIColor(CaperTheme.raised); chip.layer.cornerRadius = CaperTheme.Radius.item
            chip.layer.borderColor = UIColor(CaperTheme.border).cgColor; chip.layer.borderWidth = 1
            chip.isEnabled = playableVoice || (!file.spoiler && !file.unavailable && file.url != nil)
            chip.addAction(UIAction { [chat] _ in
                if playableVoice { VoiceMessagePlayer.shared.toggle(file, chat: chat) }
                else if !file.spoiler, !file.unavailable, let s = file.url, let url = URL(string: s) { UIApplication.shared.open(url) }
            }, for: .touchUpInside)
            replyShelf.addArrangedSubview(chip)
        }
        for embed in embeds {
            var config = UIButton.Configuration.plain()
            config.title = "\(embed.site.name) · \(embed.heading)"; config.image = UIImage(systemName: "arrow.up.right.square")
            config.imagePadding = 6; config.contentInsets = NSDirectionalEdgeInsets(top: 5, leading: 8, bottom: 5, trailing: 8)
            let chip = UIButton(configuration: config)
            chip.contentHorizontalAlignment = .leading; chip.tintColor = UIColor(CaperTheme.text)
            chip.backgroundColor = UIColor(CaperTheme.raised); chip.layer.cornerRadius = CaperTheme.Radius.item
            chip.layer.borderColor = UIColor(CaperTheme.border).cgColor; chip.layer.borderWidth = 1
            chip.addAction(UIAction { _ in
                if let url = LinkEmbeds.openableURL(embed.url) { UIApplication.shared.open(url) }
            }, for: .touchUpInside)
            replyShelf.addArrangedSubview(chip)
        }
        replyShelf.isHidden = replyShelf.arrangedSubviews.isEmpty
    }
    /// A row (the reply, a notice, the files) appearing fades in while the
    /// composer glides to its new height; one leaving fades as its room folds
    /// away. Hidden inside the glide, the stack keeps it drawn until it has.
    private func render() {
        let hidden = arrangedSubviews.map(\.isHidden)
        update()
        guard arrangedSubviews.map(\.isHidden) != hidden else { return }
        guard window != nil, !CaperAccessibility.reduceMotion else { return }
        var leaving: [UIView] = []
        for (row, was) in zip(arrangedSubviews, hidden) where was != row.isHidden {
            if row.isHidden { row.isHidden = false; leaving.append(row); continue }
            row.alpha = 0
            ComposerGlide.easeOut(CaperMotion.base) { row.alpha = 1 }.startAnimation()
        }
        ComposerGlide.animate(in: self, alongside: {
            for row in leaving { row.isHidden = true; row.alpha = 0 }
        }, completion: {
            for row in leaving where row.isHidden { row.alpha = 1 }
        })
    }
    private func update() {
        let edit = chat.editingSession(inThread: inThread)
        let state = edit == nil ? replyDraftState(chat, inThread: inThread) : nil
        if let edit {
            replyArrow.image = UIImage(systemName: "pencil", withConfiguration: UIImage.SymbolConfiguration(pointSize: 12, weight: .bold))
            replyAvatar.isHidden = true
            cancelButton?.accessibilityLabel = "Cancel editing"
            cancelButton?.isEnabled = !edit.saving
            let heading = NSMutableAttributedString()
            heading.append(NSAttributedString(string: "Editing message", attributes: [.font: replyTitle.font!, .foregroundColor: UIColor(CaperTheme.text)]))
            let suffix = edit.saving ? " · Saving…" : " · Previous versions remain visible"
            heading.append(NSAttributedString(string: suffix, attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.muted)]))
            replyTitle.attributedText = heading
            if let error = edit.error {
                replyText.attributedText = NSAttributedString(string: error, attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.error)])
                replyText.isHidden = false
            } else if let replyTo = edit.message.replyTo {
                let blocked = chat.blockedAuthorIDs.contains(replyTo.author.id) && replyTo.author.id != chat.viewerID
                let line = NSMutableAttributedString(string: "Replying to ", attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.muted)])
                line.append(NSAttributedString(string: blocked ? "blocked message" : replyTo.author.name, attributes: [.font: replyTitle.font!, .foregroundColor: UIColor(CaperTheme.text)]))
                if !blocked {
                    let raw = (replyTo.fullText ?? replyTo.text).trimmingCharacters(in: .whitespacesAndNewlines)
                    let excerpt = !raw.isEmpty ? raw : (replyTo.gif != nil ? "GIF" : replyTo.hasAttachments == true ? "Attachment" : "Message")
                    line.append(NSAttributedString(string: " · \(excerpt)", attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.muted)]))
                }
                replyText.attributedText = line
                replyText.isHidden = false
            } else {
                replyText.isHidden = true
            }
            let shelfKey = "edit-shelf:\(edit.message.id):\(edit.error ?? ""):\(edit.gif?.slug ?? ""):\(edit.saving)"
            if shelfKey != lastShelfKey {
                lastShelfKey = shelfKey
                shelfLoads.forEach { $0.cancel() }; shelfLoads = []
                replyShelf.arrangedSubviews.forEach { $0.removeFromSuperview() }
                if let gif = edit.gif {
                    let kind = gif.kind == "sticker" ? "Sticker" : "GIF"
                    let title = gif.title.trimmingCharacters(in: .whitespacesAndNewlines)
                    let label = title.isEmpty ? "\(kind) ×" : "\(kind): \(title) ×"
                    let removeGif = UIKitMessageDialog.button(label) { [chat, inThread] in
                        chat.removeComposerEditGif(inThread: inThread)
                    }
                    removeGif.isEnabled = !edit.saving
                    removeGif.accessibilityLabel = "Remove \(kind)"
                    replyShelf.addArrangedSubview(removeGif)
                }
                if edit.error != nil {
                    let reload = UIKitMessageDialog.button("Discard draft and load latest") { [chat, inThread] in
                        Task { await chat.reloadComposerEdit(inThread: inThread) }
                    }
                    reload.isEnabled = !edit.saving
                    replyShelf.addArrangedSubview(reload)
                }
                replyShelf.isHidden = replyShelf.arrangedSubviews.isEmpty
            }
            reply.isHidden = false
        } else if let state {
            replyArrow.image = UIImage(systemName: "arrowshape.turn.up.left", withConfiguration: UIImage.SymbolConfiguration(pointSize: 12, weight: .bold))
            cancelButton?.accessibilityLabel = "Cancel reply"
            cancelButton?.isEnabled = true
            let join = !state.hidden && state.reference.isJoin
            replyAvatar.isHidden = state.hidden
            if !state.hidden {
                replyAvatar.show(name: state.reference.author.name, avatarID: state.reference.author.avatarId, picture: state.reference.author.avatarPicture)
            }
            let heading = NSMutableAttributedString()
            if join {
                heading.append(NSAttributedString(string: state.name, attributes: [.font: replyTitle.font!, .foregroundColor: UIColor(CaperTheme.text)]))
                let tail = state.reference.text.isEmpty ? "joined the space." : state.reference.text
                heading.append(NSAttributedString(string: " \(tail)", attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.muted)]))
                replyText.isHidden = true
            } else {
                heading.append(NSAttributedString(string: "Replying to ", attributes: [.font: replyText.font!, .foregroundColor: UIColor(CaperTheme.muted)]))
                heading.append(NSAttributedString(string: state.name, attributes: [.font: replyTitle.font!, .foregroundColor: UIColor(CaperTheme.text)]))
                replyText.attributedText = ReplyMentions.excerpt(state.excerpt, mentions: state.mentions, font: replyText.font, color: UIColor(CaperTheme.muted))
                replyText.lineBreakMode = .byTruncatingTail
                replyText.isHidden = state.excerpt.isEmpty
            }
            replyTitle.attributedText = heading
            let key = "\(state.reference.id):\(state.hidden):\(state.reference.attachments?.count ?? 0):\(state.reference.gif?.slug ?? ""):\(state.reference.embeds?.count ?? 0)"
            if key != lastShelfKey {
                lastShelfKey = key
                rebuildShelf(state.reference, hidden: state.hidden)
            }
            reply.isHidden = false
        } else {
            lastShelfKey = nil
            replyShelf.isHidden = true
            reply.isHidden = true
        }
        notice.text = inThread ? chat.threadAttachmentNotice : chat.attachmentNotice; notice.isHidden = notice.text == nil
        waiting.text = chat.isEditing(inThread: inThread)
            ? "Uploading… Your edit saves when every file is ready."
            : "Uploading… Your message sends when every file is ready."
        waiting.isHidden = !chat.uploadWaiting(inThread: inThread); files.isHidden = chat.attachmentFiles(inThread: inThread).isEmpty
        voice.render(); files.render(); invalidateIntrinsicContentSize()
    }
}

private final class NativeComposerControllerBox { weak var value: UIViewController? }

@MainActor public final class UIKitNativeComposerPreview: UIStackView {
    private let chat: ChatModel
    private let inThread: Bool
    private let card = UIStackView()
    private let site = UIKitMessageDialog.label("", size: 11)
    private let title = UIKitMessageDialog.label("", size: 13)
    private let detail = UIKitMessageDialog.label("", size: 12)
    private let image = UIImageView()
    private var link: String?
    private var imageURL: String?
    private var load: Task<Void, Never>?
    private var imageLoad: Task<Void, Never>?
    private var active = false, generation = 0
    public init(chat: ChatModel, inThread: Bool = false) {
        self.chat = chat; self.inThread = inThread; super.init(frame: .zero)
        axis = .vertical
        [site, title, detail].forEach { $0.numberOfLines = 1 }
        let words = UIStackView(arrangedSubviews: [site, title, detail]); words.axis = .vertical; words.spacing = 2
        image.contentMode = .scaleAspectFill; image.clipsToBounds = true; image.layer.cornerRadius = CaperTheme.Radius.item
        image.widthAnchor.constraint(equalToConstant: 56).isActive = true; image.heightAnchor.constraint(equalToConstant: 56).isActive = true
        let remove = UIKitMessageDialog.button("×") { chat.removeComposerLinkPreview(inThread: inThread) }
        remove.accessibilityLabel = "Remove link preview"; remove.widthAnchor.constraint(equalToConstant: 44).isActive = true
        [image, words, remove].forEach(card.addArrangedSubview)
        card.alignment = .top; card.spacing = 10; card.isLayoutMarginsRelativeArrangement = true
        card.layoutMargins = UIEdgeInsets(top: 8, left: 8, bottom: 8, right: 4)
        card.backgroundColor = UIColor(CaperTheme.raised); card.layer.borderColor = UIColor(CaperTheme.border).cgColor
        card.layer.borderWidth = 1; card.layer.cornerRadius = CaperTheme.Radius.card
        addArrangedSubview(card); accessibilityIdentifier = inThread ? "thread-link-preview" : "composer-link-preview"; render()
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { load?.cancel(); imageLoad?.cancel() }
    public override func didMoveToWindow() {
        super.didMoveToWindow(); active = window != nil; generation += 1
        if active { observe(generation) } else { load?.cancel(); link = nil }
    }
    private func observe(_ token: Int) { guard active, token == generation else { return }; withObservationTracking { render() } onChange: { [weak self] in Task { @MainActor in self?.observe(token) } } }
    private func render() {
        let next = chat.draftPreviewLink(inThread: inThread)
        if next != link { link = next; load?.cancel(); load = Task { [chat, inThread] in await chat.loadComposerLinkPreview(inThread: inThread) } }
        let embed = chat.draftLinkPreview(inThread: inThread), wasHidden = card.isHidden
        card.isHidden = embed == nil
        site.text = embed.map { $0.site.name == $0.site.domain ? $0.site.name : "\($0.site.name)  \($0.site.domain)" }
        title.text = embed?.heading; detail.text = embed?.firstText; detail.isHidden = detail.text == nil
        image.isHidden = embed?.compactImage == nil
        if imageURL != embed?.compactImage {
            imageURL = embed?.compactImage; imageLoad?.cancel(); image.image = nil
            if let url = imageURL.flatMap(LinkEmbeds.openableURL) {
                imageLoad = Task { [weak self] in
                    let value = try? await AttachmentImageLoader.shared.load(key: "embed:168:\(url.absoluteString)", url: url, maxPixelSize: 168)
                    guard !Task.isCancelled else { return }; self?.image.image = value.map { UIImage(cgImage: $0) }
                }
            }
        }
        if wasHidden, !card.isHidden, !CaperAccessibility.reduceMotion {
            card.alpha = 0
            let animator = UIViewPropertyAnimator(duration: CaperMotion.base,
                controlPoint1: CGPoint(x: 0.16, y: 1), controlPoint2: CGPoint(x: 0.3, y: 1)) { self.card.alpha = 1 }
            animator.startAnimation()
        }
        invalidateIntrinsicContentSize()
    }
}
#endif
