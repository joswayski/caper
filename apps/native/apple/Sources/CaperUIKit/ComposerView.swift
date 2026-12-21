import CaperCore
import CoreText
import GameController
import SwiftUI
import UIKit

/// The conversation composer, as SwiftUI's phone layout draws it: one box
/// holding Attach (+), the native text view, Emojis/GIFs/Stickers and the
/// microphone, with Send beside it while there is something to send and
/// staged files and voice notices above.
/// The text view is the shipping composer's own TextKit 1 UITextView: Markdown
/// delimiters keep their source offsets but draw nothing, so formatting,
/// mention and link highlights, caret moves, deletion and copy match SwiftUI,
/// and dictation, marked text (Japanese, Chinese, Korean IMEs), autocorrect,
/// undo and VoiceOver's value, caret and selection stay native.
final class ComposerView: UIView, UITextViewDelegate, UIGestureRecognizerDelegate {
    let textView: ComposerTextView = {
        let storage = NSTextStorage()
        let layout = DraftLinkLayoutManager()
        storage.addLayoutManager(layout)
        let container = ComposerTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        let view = ComposerTextView(frame: .zero, textContainer: container)
        layout.delegate = view.composerGlyphs
        return view
    }()
    /// Attribute and selection fixes made here, not by the person typing.
    private var highlighting = false
    /// The text and mentions the draft was last highlighted for. Highlighting
    /// re-lays out the whole draft, and moving the caret (or the selection
    /// change that comes with each keystroke) changes neither. Any edit
    /// clears it, since replacing text resets its attributes even when the
    /// text comes out the same. A theme change builds a new composer.
    private var highlighted: (text: String, source: MentionSource)?
    /// The style web carries between typed keys (shared/messages/composer.rs).
    private var typing = ComposerTyping()
    /// The conversation the shown draft belongs to: another one never continues the typing style.
    private var conversation: String?
    private let placeholder = UIKitStyle.label(size: 14, color: UIKitStyle.muted)
    /// Over the box without Send messages: the channel's muted line instead of a composer.
    private let blockedNote = UIKitStyle.label(size: 13, color: UIKitStyle.muted)
    private let field = UIView()
    private let fieldSheen = CAGradientLayer()
    private let fieldTopRim = CAGradientLayer()
    private let fieldTopRimMask = CAShapeLayer()
    private let fieldBottomShade = CAGradientLayer()
    private let fieldBottomShadeMask = CAShapeLayer()
    private let fieldRow = UIStackView()
    /// Holds either `field` (idle/typing) or `recordingBar` (recording/preview) at full width.
    private let composerRow = UIStackView()
    /// Single trailing slot inside `field`: shows `microphone` when empty or `send` when there is content.
    private let trailingSlot = UIView()
    // As tall as the one-line row and the microphone's slot: the row aligns to
    // its bottom, so a shorter button would sit lower than the microphone.
    private lazy var attach = IconButton(icon: "plus", label: "Attach files", size: 18, side: 38, height: 42) { [weak self] in self?.attachTapped?() }
    private lazy var emoji = IconButton(icon: "smile", label: "Emojis, GIFs and stickers", size: 18, side: 36, height: 42) { [weak self] in self?.emojiTapped?() }
    private lazy var send = IconButton(icon: "send", label: "Send message", size: 15, side: 34) { [weak self] in
        guard let self, !self.sendLongPressed else { return }
        self.submit()
    }
    /// Opens the Schedule message picker (triggered from `+ → Schedule` or long-pressing Send).
    var scheduleTapped: (() -> Void)?
    private var canSchedule = false
    private var sendLongPressed = false
    private var hasDraftContent = false
    /// SwiftUI/UIKit leaves: staged files and voice notices; the microphone; its recording bar.
    private let accessories = HostedView()
    private let microphone = HostedView()
    /// `@` and `:` suggestions from the shared autocomplete, above the box.
    private let suggestions = ComposerSuggestionsList()
    /// Escape closes them until the draft or caret moves again.
    private var dismissed = false
    /// Bold, Italic and the other styles, above the box while text is selected.
    private let formatBar = ComposerFormatBar()
    /// Full-width recording/preview bar replacing `field` in-place while active.
    private let recordingBar = HostedView()
    private var showingRecording = false
    /// The draft's link card inside the box, and the length counter under it.
    private let linkPreview = HostedView()
    private let counter = UIKitStyle.label(size: 10, color: UIKitStyle.muted)
    private var fieldToBottom: NSLayoutConstraint!
    private var fieldToCounter: [NSLayoutConstraint] = []
    private var fieldRowTop: NSLayoutConstraint!
    private var linkPreviewBottom: NSLayoutConstraint!
    private var recordingHeight: NSLayoutConstraint!
    private var height: NSLayoutConstraint!
    /// Side-by-side iPad layout matches the 52pt account bar beside the conversation;
    /// phones keep the compact 42pt single-line composer.
    var wide = false {
        didSet {
            guard wide != oldValue else { return }
            let pad: CGFloat = wide ? 5 : 0
            fieldRowTop?.constant = pad
            linkPreviewBottom?.constant = -pad
            recordingHeight?.constant = wide ? 52 : 44
        }
    }
    /// The shared draft rendering sets Inrond 14 itself, as SwiftUI does.
    private let font = UIKitStyle.font(14, scaled: false)
    /// Text edits; the owner writes them to the model's draft.
    var changed: ((String) -> Void)?
    var submitted: (() -> Void)?
    var attachTapped: (() -> Void)?
    /// The attach drawer in the keyboard's place, and the last software keyboard's height it takes.
    private var drawer: UIViewController?
    /// Shared by every composer, so the first drawer of a later conversation matches too.
    private static var keyboardHeight: CGFloat = 0
    /// Over the field while the drawer is up: a tap brings the keyboard back
    /// without also opening the edit menu on the already-focused field.
    private lazy var keyboardCatcher: UIButton = {
        let button = UIButton(type: .custom)
        button.isAccessibilityElement = false
        button.translatesAutoresizingMaskIntoConstraints = false
        button.addAction(UIAction { [weak self] _ in self?.hideDrawer(keyboard: true) }, for: .touchUpInside)
        return button
    }()
    var showsDrawer: Bool { drawer != nil }
    /// The drawer's top edge in screen coordinates as it is dragged, nil once
    /// it's gone: the owner keeps the message box above it.
    var drawerMoved: ((CGFloat?) -> Void)?
    private var drawerTop: CGFloat?
    /// The docked drawer moved (nil: it's gone): remember its edge and let the owner follow.
    func drawerDidMove(_ top: CGFloat?) { drawerTop = top; drawerMoved?(top) }
    /// How much more height the box needs than a grown drawer leaves it: squeezed
    /// under the header (a staged file's row), or reaching past the drawer's edge.
    var drawerOverflow: CGFloat {
        guard drawer != nil, let drawerTop, let window else { return 0 }
        superview?.layoutIfNeeded()
        let wanted = systemLayoutSizeFitting(CGSize(width: bounds.width, height: UIView.layoutFittingCompressedSize.height),
                                             withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel).height
        return max(0, wanted - bounds.height) + convert(bounds, to: window.screen.coordinateSpace).maxY + 8 - drawerTop
    }
    var emojiTapped: (() -> Void)?
    /// Who `@` may suggest: the open conversation's context.
    weak var model: AppModel?

    init() {
        super.init(frame: .zero)
        _ = SoftwareKeyboard.observer
        translatesAutoresizingMaskIntoConstraints = false
        // No border or ring, as on web: the box sits on the conversation's
        // backdrop (`ComposerBackdropView`) with only its fill and radius.
        field.translatesAutoresizingMaskIntoConstraints = false
        field.backgroundColor = UIKitStyle.composer
        field.layer.cornerRadius = CaperTheme.Radius.composer
        field.layer.cornerCurve = .continuous
        field.clipsToBounds = true

        composerRow.axis = .vertical
        composerRow.spacing = 0
        composerRow.translatesAutoresizingMaskIntoConstraints = false
        addSubview(composerRow)

        textView.translatesAutoresizingMaskIntoConstraints = false
        textView.backgroundColor = .clear
        textView.font = font
        textView.textColor = UIKitStyle.text
        textView.tintColor = UIKitStyle.terracottaBright
        textView.keyboardAppearance = .default
        textView.textContainerInset = UIEdgeInsets(top: 12, left: 0, bottom: 12, right: 0)
        textView.textContainer.lineFragmentPadding = 5
        textView.showsHorizontalScrollIndicator = false
        textView.delegate = self
        // As on the shipping iPhone composer, Return adds a line; Send sends.
        textView.accessibilityHint = "Use the Send button when composing with the iPhone keyboard."
        textView.autocompleteActive = { [weak self] in self?.suggestions.match != nil }
        textView.handleKey = { [weak self] in self?.handle($0) }
        // A hardware keyboard's Tab moves on to emoji, Shift-Tab back to attach.
        textView.tabbed = { [weak self] forward in
            guard let self else { return }
            let target: UIButton = forward ? emoji : attach
            textView.resignFirstResponder()
            UIFocusSystem.focusSystem(for: self)?.requestFocusUpdate(to: target.isEnabled && !target.isHidden ? target : self)
        }
        textView.formatSelection = { [weak self] in self?.format($0) }
        // A new composer's first layout can measure the draft before the
        // stack gives the text view its width; measure again once it has one.
        textView.widthChanged = { [weak self] in self?.refresh() }
        let touchDown = TouchDownObserver(target: nil, action: nil)
        touchDown.cancelsTouchesInView = false
        touchDown.delaysTouchesEnded = false
        touchDown.touched = { [weak textView] in textView?.touched() }
        textView.addGestureRecognizer(touchDown)
        // Holding (or hovering) an emoji shows its :name:.
        let hold = UILongPressGestureRecognizer(target: textView, action: #selector(ComposerTextView.inspectEmojiHold(_:)))
        hold.minimumPressDuration = 0.5
        hold.allowableMovement = 10
        hold.cancelsTouchesInView = false
        hold.delegate = self
        textView.addGestureRecognizer(hold)
        textView.addGestureRecognizer(UIHoverGestureRecognizer(target: textView, action: #selector(ComposerTextView.inspectEmojiHover(_:))))
        suggestions.accepted = { [weak self] in self?.accept($0) }
        formatBar.format = { [weak self] in self?.format($0) }
        NotificationCenter.default.addObserver(self, selector: #selector(keyboardWillChange(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(sceneDeactivating(_:)), name: UIScene.willDeactivateNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(sceneActivated(_:)), name: UIScene.didActivateNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(screenshotTaken), name: UIApplication.userDidTakeScreenshotNotification, object: nil)
        textView.accessibilityIdentifier = "message-composer"
        // The text view's own label carries the prompt.
        placeholder.accessibilityElementsHidden = true
        placeholder.lineBreakMode = .byTruncatingTail
        let text = UIView()
        text.translatesAutoresizingMaskIntoConstraints = false
        text.addSubview(textView)
        text.addSubview(placeholder)

        for button in [attach, emoji] {
            button.tintColor = UIKitStyle.muted
            button.setContentHuggingPriority(.required, for: .horizontal)
        }
        attach.accessibilityIdentifier = "attach-files-button"
        // The drawer's newest thumbnails and GIFs are prepared from the touch,
        // not for every conversation that never opens it.
        attach.addAction(UIAction { _ in UIKitHosting.warmAttachGallery() }, for: .touchDown)
        emoji.accessibilityIdentifier = "composer-emoji"
        trailingSlot.translatesAutoresizingMaskIntoConstraints = false
        trailingSlot.setContentHuggingPriority(.required, for: .horizontal)
        trailingSlot.setContentCompressionResistancePriority(.required, for: .horizontal)
        microphone.setContentHuggingPriority(.required, for: .horizontal)
        microphone.clipsToBounds = false
        trailingSlot.addSubview(microphone)
        trailingSlot.addSubview(send)
        fieldRow.addArrangedSubview(attach)
        fieldRow.addArrangedSubview(text)
        fieldRow.addArrangedSubview(emoji)
        fieldRow.addArrangedSubview(trailingSlot)
        fieldRow.alignment = .bottom
        fieldRow.spacing = 0
        fieldRow.translatesAutoresizingMaskIntoConstraints = false
        field.addSubview(fieldRow)
        blockedNote.translatesAutoresizingMaskIntoConstraints = false
        blockedNote.numberOfLines = 0; blockedNote.textAlignment = .center; blockedNote.isHidden = true
        blockedNote.accessibilityIdentifier = "composer-no-permission"
        field.addSubview(blockedNote)
        NSLayoutConstraint.activate([
            blockedNote.leadingAnchor.constraint(equalTo: field.leadingAnchor, constant: 16),
            blockedNote.trailingAnchor.constraint(equalTo: field.trailingAnchor, constant: -16),
            blockedNote.centerYAnchor.constraint(equalTo: field.centerYAnchor),
        ])
        field.addSubview(linkPreview)
        counter.translatesAutoresizingMaskIntoConstraints = false
        // Inrond with tabular digits, as SwiftUI's .monospacedDigit().
        let base = UIKitStyle.font(10, scaled: false)
        counter.font = UIFont(descriptor: base.fontDescriptor.addingAttributes([.featureSettings: [[
            UIFontDescriptor.FeatureKey.type: kNumberSpacingType, UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
        ]]]), size: 10)
        counter.isHidden = true
        addSubview(counter)
        recordingBar.isHidden = true
        recordingBar.backgroundColor = .clear
        recordingBar.layer.cornerRadius = CaperTheme.Radius.composer
        recordingBar.layer.cornerCurve = .continuous
        recordingBar.clipsToBounds = true
        composerRow.addArrangedSubview(field)
        composerRow.addArrangedSubview(recordingBar)

        send.layer.cornerRadius = 17 // A 34pt circle nestled inside the unified composer pill.
        send.layer.borderWidth = 0
        send.accessibilityIdentifier = "send-message"
        // The paper plane's weight sits up and right of its box: nudge it to look centred.
        if let plane = send.image(for: .normal) {
            send.setImage(UIGraphicsImageRenderer(size: plane.size).image { _ in plane.draw(at: CGPoint(x: -1, y: 1)) }
                .withRenderingMode(.alwaysTemplate), for: .normal)
        }
        // Its own disabled image, so UIKit doesn't darken the glyph: disabled
        // reads as SwiftUI's muted icon on raised chrome.
        send.setImage(send.image(for: .normal), for: .disabled)
        let holdSchedule = UILongPressGestureRecognizer(target: self, action: #selector(handleSendLongPress(_:)))
        holdSchedule.minimumPressDuration = 0.5
        holdSchedule.cancelsTouchesInView = true
        send.addGestureRecognizer(holdSchedule)
        send.isHidden = true
        addSubview(accessories)
        // Behind the box, so staged files rise out from behind it as the composer glides open.
        sendSubviewToBack(accessories)
        addSubview(suggestions)
        addSubview(formatBar)

        height = textView.heightAnchor.constraint(equalToConstant: 42)
        fieldRowTop = fieldRow.topAnchor.constraint(equalTo: field.topAnchor, constant: wide ? 5 : 0)
        linkPreviewBottom = linkPreview.bottomAnchor.constraint(equalTo: field.bottomAnchor, constant: wide ? -5 : 0)
        recordingHeight = recordingBar.heightAnchor.constraint(equalToConstant: wide ? 52 : 44)
        NSLayoutConstraint.activate([
            accessories.topAnchor.constraint(equalTo: topAnchor, constant: 4),
            accessories.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            accessories.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            suggestions.topAnchor.constraint(equalTo: accessories.bottomAnchor),
            suggestions.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            suggestions.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            formatBar.topAnchor.constraint(equalTo: suggestions.bottomAnchor),
            formatBar.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            formatBar.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            composerRow.topAnchor.constraint(equalTo: formatBar.bottomAnchor, constant: 3),
            composerRow.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            composerRow.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            recordingHeight,
            fieldRow.leadingAnchor.constraint(equalTo: field.leadingAnchor, constant: 4),
            fieldRow.trailingAnchor.constraint(equalTo: field.trailingAnchor, constant: -4),
            fieldRowTop,
            linkPreview.topAnchor.constraint(equalTo: fieldRow.bottomAnchor),
            linkPreview.leadingAnchor.constraint(equalTo: field.leadingAnchor),
            linkPreview.trailingAnchor.constraint(equalTo: field.trailingAnchor),
            linkPreviewBottom,
            trailingSlot.widthAnchor.constraint(equalToConstant: 38),
            trailingSlot.heightAnchor.constraint(equalToConstant: 42),
            microphone.centerXAnchor.constraint(equalTo: trailingSlot.centerXAnchor),
            microphone.centerYAnchor.constraint(equalTo: trailingSlot.centerYAnchor),
            microphone.widthAnchor.constraint(equalToConstant: 36),
            microphone.heightAnchor.constraint(equalToConstant: 42),
            send.centerXAnchor.constraint(equalTo: trailingSlot.centerXAnchor),
            send.centerYAnchor.constraint(equalTo: trailingSlot.centerYAnchor),
            textView.leadingAnchor.constraint(equalTo: text.leadingAnchor),
            textView.trailingAnchor.constraint(equalTo: text.trailingAnchor),
            textView.topAnchor.constraint(equalTo: text.topAnchor),
            textView.bottomAnchor.constraint(equalTo: text.bottomAnchor),
            height,
            placeholder.leadingAnchor.constraint(equalTo: textView.leadingAnchor, constant: 5),
            placeholder.topAnchor.constraint(equalTo: textView.topAnchor, constant: 12),
            placeholder.trailingAnchor.constraint(lessThanOrEqualTo: textView.trailingAnchor),
        ])
        fieldToBottom = composerRow.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -8)
        fieldToBottom.isActive = true
        fieldToCounter = [
            counter.topAnchor.constraint(equalTo: composerRow.bottomAnchor, constant: 4),
            counter.centerXAnchor.constraint(equalTo: centerXAnchor),
            counter.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),
        ]
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func handleSendLongPress(_ gesture: UILongPressGestureRecognizer) {
        switch gesture.state {
        case .began:
            guard canSchedule else { return }
            sendLongPressed = true
            CaperHaptics.hold()
            scheduleTapped?()
        case .ended, .cancelled, .failed:
            DispatchQueue.main.async { [weak self] in self?.sendLongPressed = false }
        default:
            break
        }
    }

    /// `hasContent`: the composer holds something to send (`AppModel.composerHasContent`).
    /// Without it Send yields the single trailing slot inside the pill to the microphone.
    func configure(prompt: String, enabled: Bool, hasContent: Bool, canSend: Bool, sending: Bool, canAttach: Bool, attachReason: String?, canPickExpressions: Bool, editing: Bool = false) {
        placeholder.text = prompt
        textView.accessibilityLabel = prompt
        textView.isEditable = enabled
        if !enabled { suggestions.show(nil); formatBar.show(nil); textView.hideEmojiName() }
        send.isEnabled = enabled && canSend
        send.accessibilityLabel = editing ? "Save changes" : "Send message"
        send.accessibilityValue = sending ? (editing ? "Saving" : "Sending") : nil
        // Disabled steps back to raised neutral chrome, not IconButton's fade.
        send.alpha = 1
        send.backgroundColor = send.isEnabled ? UIKitStyle.action : UIKitStyle.raised
        send.tintColor = send.isEnabled ? UIKitStyle.onAction : UIKitStyle.muted
        attach.isEnabled = enabled && canAttach
        attach.accessibilityValue = attachReason
        emoji.isEnabled = enabled && canPickExpressions
        hasDraftContent = hasContent
        updateTrailingSlot(animateSend: hasContent)
    }

    /// Attach files hides without the channel's Attach files bit.
    func setAttachAllowed(_ allowed: Bool) { if attach.isHidden == allowed { attach.isHidden = !allowed } }

    /// Without Send messages (`note` non-nil) the box shows only this muted
    /// line: nothing to type into, attach or pick, read as one text.
    func showBlocked(_ note: String?) {
        let blocked = note != nil
        blockedNote.text = note
        guard blockedNote.isHidden == blocked else { return }
        blockedNote.isHidden = !blocked
        fieldRow.alpha = blocked ? 0 : 1
        fieldRow.isUserInteractionEnabled = !blocked
        fieldRow.accessibilityElementsHidden = blocked
        if blocked { textView.resignFirstResponder(); hasDraftContent = false; updateTrailingSlot(animateSend: false) }
    }

    /// Single trailing slot inside the pill: shows Send when there is content,
    /// otherwise the microphone when available, or collapses completely.
    private func updateTrailingSlot(animateSend: Bool) {
        let showSend = hasDraftContent
        let showMic = !showSend && microphone.content != nil && !showingRecording
        let wasHidden = send.isHidden
        let wasTrailingHidden = trailingSlot.isHidden
        if !showSend {
            send.layer.removeAllAnimations()
            send.transform = .identity
        }
        send.isHidden = !showSend
        microphone.isHidden = !showMic
        trailingSlot.isHidden = !showSend && !showMic
        if wasHidden != send.isHidden || wasTrailingHidden != trailingSlot.isHidden {
            heightDirty = true
        }
        if animateSend && showSend && wasHidden { SendArrival.play(send) }
    }

    /// Schedule lives inside `+ → Schedule` and long-pressing Send; no separate clock button.
    func showSchedule(_ shown: Bool, enabled: Bool) {
        canSchedule = shown && enabled
    }

    /// The channel or thread draft's link card.
    /// The retained native card observes the draft independently of typing.
    func showLinkPreview(_ content: UIView?) {
        linkPreview.show(content)
    }

    /// SwiftUI's "3,214 / 4,000" from 3,000 characters, warming near the limit.
    func showCount(_ count: Int) {
        let shown = count >= 3000
        guard shown || !counter.isHidden else { return }
        counter.text = "\(count.formatted()) / 4,000"
        counter.textColor = UIKitComposerCounter.color(count)
        counter.accessibilityLabel = "\(count.formatted()) of 4,000 characters"
        guard counter.isHidden == shown else { return }
        counter.isHidden = !shown
        if shown { fieldToBottom.isActive = false; NSLayoutConstraint.activate(fieldToCounter) }
        else { NSLayoutConstraint.deactivate(fieldToCounter); fieldToBottom.isActive = true }
    }

    /// Staged files and voice notices above the box, when there are any.
    /// The room for them glides open, clipped so they rise out of the box as
    /// they fade in. Closing, the rows fade and fold themselves away
    /// (`UIKitNativeComposerAccessories`), and the row leaves once they have.
    func showAccessories(_ content: UIView?) {
        guard (closingAccessories ? nil : accessories.content) !== content else { return }
        accessoriesTransition += 1
        let transition = accessoriesTransition
        let moving = window != nil && !CaperAccessibility.reduceMotion
        let attached = accessories.content === content
        closingAccessories = moving && content == nil
        if closingAccessories {
            // Clipped, so the folding rows sink into the box rather than over it.
            accessories.clipsToBounds = true
            DispatchQueue.main.asyncAfter(deadline: .now() + ComposerGlide.duration) { [weak self] in
                guard let self, transition == accessoriesTransition else { return }
                closingAccessories = false
                ComposerGlide.perform(in: self) { self.accessories.show(nil) }
                accessories.clipsToBounds = false
            }
            return
        }
        guard moving, !attached, let content else { accessories.show(content); return }
        accessories.clipsToBounds = true
        ComposerGlide.perform(in: self, {
            accessories.show(content)
            // Laid out at full size before the glide, so nothing in it grows out of a corner;
            // twice, as the staged files only know their rows once they have their width.
            UIView.performWithoutAnimation {
                for _ in 0..<2 { content.setNeedsLayout(); accessories.setNeedsLayout(); accessories.layoutIfNeeded() }
            }
            content.alpha = 0
        }, alongside: { content.alpha = 1 }, completion: { [weak self] in
            guard let self, transition == accessoriesTransition else { return }
            accessories.clipsToBounds = false
        })
    }
    /// Counts opens and closes, so a finished glide never undoes a newer one.
    private var accessoriesTransition = 0
    /// The rows are folding away; the content leaves when they have.
    private var closingAccessories = false

    /// Full-width voice bar replaces the composer pill in-place while active.
    func showVoice(button: UIView?, bar: UIView, recording: Bool) {
        microphone.show(button)
        if recording != showingRecording {
            showingRecording = recording
            recordingBar.show(recording ? bar : nil)
            field.isHidden = recording
            recordingBar.isHidden = !recording
            recordingBar.alpha = 1
            recordingBar.transform = .identity
        }
        updateTrailingSlot(animateSend: false)
    }

    /// The model's draft, written back only when it differs (a send clears it)
    /// and never while an input method is composing.
    func show(draft: String, conversation: String) {
        if conversation != self.conversation { self.conversation = conversation; typing.end() }
        guard textView.markedTextRange == nil, textView.text != draft else { return }
        typing.end()
        textView.hideEmojiName()
        highlighted = nil
        textView.text = draft
        dismissed = false
        refresh()
        render()
    }

    /// Puts text at the caret (an emoji, dictated words), as typing would.
    @discardableResult
    func insert(_ text: String, spaced: Bool = false) -> Bool {
        var insertion = text
        if spaced, let range = textView.selectedTextRange {
            let before = textView.text(in: textView.textRange(from: textView.beginningOfDocument, to: range.start) ?? range) ?? ""
            if let last = before.last, !last.isWhitespace { insertion = " " + insertion }
        }
        guard (textView.text + insertion).unicodeScalars.count <= 4000 else { return false }
        textView.insertText(insertion)
        return true
    }

    /// Typing that would break a Markdown pair (deleting one `*` of `**`, say)
    /// is repaired as SwiftUI's composer repairs it.
    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText replacement: String) -> Bool {
        guard !highlighting, textView.markedTextRange == nil,
              textView.undoManager?.isUndoing != true, textView.undoManager?.isRedoing != true else { return true }
        let proposed = (textView.text as NSString).replacingCharacters(in: range, with: replacement)
        let result = typing.repairEdit(textView.text, text: proposed,
                                       selection: NSRange(location: range.location + replacement.utf16.count, length: 0), replacing: range)
        guard result.text != proposed,
              let all = textView.textRange(from: textView.beginningOfDocument, to: textView.endOfDocument) else { return true }
        highlighting = true
        textView.replace(all, withText: result.text)
        textView.selectedRange = result.selection
        highlighting = false
        edited()
        return false
    }

    func textViewDidChange(_ textView: UITextView) {
        guard !highlighting else { return }
        self.textView.hideEmojiName()
        edited()
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
        guard !highlighting else { return }
        typing.observe(textView.text, selection: textView.selectedRange)
        dismissed = false
        render()
    }

    func textViewDidBeginEditing(_ textView: UITextView) { render() }
    func textViewDidEndEditing(_ textView: UITextView) {
        editingEnded = CACurrentMediaTime()
        // The system took the keyboard while the scene was away, or just as it
        // came back: focus returns with the scene, or now.
        if away { editingWhenAway = true }
        else if editingEnded < restoreUntil { DispatchQueue.main.async { [weak self] in self?.restoreKeyboard() } }
        // Swiped away with the timeline. A camera or picker the drawer opened
        // only covers it; the drawer comes back when that closes.
        // Leaving the foreground (a screenshot, too) only takes it away for now.
        if drawer != nil, !presenting, !away { drawer = nil; textView.inputView = nil; showAttachState(); drawerDidMove(nil) }
        typing.end()
        self.textView.hideEmojiName()
        suggestions.show(nil)
        formatBar.show(nil)
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { textView.hideEmojiName() }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

    /// The edit menu keeps the system's Cut, Copy and Paste first, then the
    /// formatting toolbar's styles, as in SwiftUI: Bold, Italic, Underline,
    /// Strikethrough, then Quote and Spoiler, with a style the selection
    /// already has turned on.
    func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard textView.isEditable else { return nil }
        return UIMenu(children: suggestedActions
            + MessageFormattingAction.editMenus(text: textView.text, selection: range) { [weak self] in self?.format($0) })
    }

    /// Turns `style` on or off for the selection through the shared toggle
    /// (Command-B, Command-I, Command-U, the edit menu).
    private func format(_ style: MessageStyle) {
        guard textView.isEditable, textView.markedTextRange == nil,
              let result = MessageFormatting.toggle(textView.text, selection: textView.selectedRange, style: style),
              result.text.unicodeScalars.count <= 4000, result.text != textView.text,
              let all = textView.textRange(from: textView.beginningOfDocument, to: textView.endOfDocument) else { return }
        highlighting = true
        textView.replace(all, withText: result.text)
        textView.selectedRange = result.selection
        highlighting = false
        edited()
    }

    /// After any change to the draft: size, report, re-render, re-suggest.
    private func edited() {
        highlighted = nil
        refresh()
        changed?(textView.text)
        dismissed = false
        render()
    }

    /// Keeps the caret off hidden delimiters, then draws the draft's
    /// formatting, mentions and links and updates the suggestions.
    private func render() {
        guard !highlighting else { return }
        var mentionSource: MentionSource?
        if textView.markedTextRange == nil {
            highlighting = true
            textView.selectedRange = MessageFormatting.normalizedSelection(textView.text, selection: textView.selectedRange)
            if let model {
                let source = model.composerMentions
                mentionSource = source
                let text: String = textView.text
                if highlighted.map({ $0.text == text && $0.source == source }) != true {
                    highlightDraft(textView.textStorage, source: source)
                    highlighted = (text, source)
                }
            }
            var attributes = textView.typingAttributes
            for key in [NSAttributedString.Key.composerDelimiter, .obliqueness, .backgroundColor, .draftLink, .kern] + composerFormattingAttributes {
                attributes.removeValue(forKey: key)
            }
            attributes[.font] = font
            attributes[.foregroundColor] = UIKitStyle.text
            if !(attributes as NSDictionary).isEqual(to: textView.typingAttributes) { textView.typingAttributes = attributes }
            highlighting = false
        }
        suggest(mentions: mentionSource)
        let selecting = textView.isFirstResponder && textView.isEditable && textView.markedTextRange == nil && textView.selectedRange.length > 0
        formatBar.show(selecting ? MessageFormatting.selectionStyles(textView.text, selection: textView.selectedRange) : nil)
    }
    private var mentions: MentionSource?

    /// Members can finish loading, or the conversation change, under the same
    /// draft: re-render its mentions and suggestions when the context moves.
    func refreshContext() {
        guard let model else { return }
        let next = model.composerMentions
        guard next != mentions else { return }
        mentions = next
        render()
    }

    /// The shared match for the caret: none while an input method composes,
    /// with a selection, or after Escape.
    func suggest(mentions: MentionSource? = nil) {
        guard !highlighting, let model, !dismissed, textView.isFirstResponder, textView.isEditable else { return suggestions.show(nil) }
        suggestions.show(NativePresentation.autocomplete(text: textView.text, selection: textView.selectedRange,
                                                         markedText: textView.markedTextRange != nil,
                                                         mentions: mentions ?? model.composerMentions))
    }

    /// Up and Down move the selected row; Return and Tab accept it; Escape closes.
    private func handle(_ key: String) {
        guard suggestions.match != nil, textView.markedTextRange == nil else { return }
        switch key {
        case UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow: suggestions.move(down: key == UIKeyCommand.inputDownArrow)
        case UIKeyCommand.inputEscape: dismissed = true; suggestions.show(nil)
        default: accept(suggestions.selected)
        }
    }

    /// One undoable replacement of the draft, with the caret after the
    /// inserted name or emoji.
    private func accept(_ index: Int) {
        guard textView.isEditable, let match = suggestions.match,
              let result = NativePresentation.inserting(choice: index, in: textView.text, match: match),
              let all = textView.textRange(from: textView.beginningOfDocument, to: textView.endOfDocument) else { return }
        highlighting = true
        textView.replace(all, withText: result.text)
        textView.selectedRange = result.selection
        highlighting = false
        textView.becomeFirstResponder()
        edited()
    }

    private var focusing: UUID?
    /// SwiftUI's ReplyComposerFocus: Reply asks for the keyboard; keep trying
    /// until the composer can take it (a closing sheet, a sliding pane), then
    /// consume the request. Call from an observed render.
    func claimFocus(_ chat: ChatModel, inThread: Bool) {
        guard let request = chat.composerFocusRequest(inThread: inThread), focusing != request else { return }
        focusing = request
        func attempt(_ left: Int) {
            guard chat.composerFocusRequest(inThread: inThread) == request else { focusing = nil; return }
            if window != nil, textView.isEditable, presentedByNothing, textView.becomeFirstResponder() {
                chat.consumeComposerFocus(request)
                focusing = nil
            } else if left > 0 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { attempt(left - 1) }
            } else { focusing = nil }
        }
        attempt(60)
    }

    /// Puts the caret back when something over the conversation closes. Only
    /// with a hardware keyboard: it never raises the software keyboard.
    /// GCKeyboard can stay connected while the software keyboard shows (a
    /// remembered keyboard, the simulator), so the last keyboard shown must
    /// also have been the hardware shortcut bar or nothing.
    func returnFocus() {
        guard GCKeyboard.coalesced != nil, !SoftwareKeyboard.lastShownWasFull, window != nil, !isHidden, textView.isEditable, presentedByNothing,
              !textView.isFirstResponder else { return }
        textView.becomeFirstResponder()
    }

    /// A hardware key no field took (after selecting message text) types here.
    func typeToCompose(_ text: String) -> Bool {
        guard window != nil, !isHidden, textView.isEditable, presentedByNothing, textView.becomeFirstResponder() else { return false }
        return insert(text)
    }

    /// The printable text of hardware presses without ⌘ or ⌃; nil for
    /// shortcuts, navigation and control keys.
    static func typed(_ presses: Set<UIPress>) -> String? {
        let keys = presses.compactMap(\.key)
        guard !keys.isEmpty, keys.allSatisfy({ $0.modifierFlags.intersection([.command, .control]).isEmpty }) else { return nil }
        let text = keys.map(\.characters).joined()
        guard !text.isEmpty, !text.hasPrefix("UIKeyInput"),
              text.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && !(0xF700...0xF8FF).contains($0.value) }) else { return nil }
        return text
    }

    /// No sheet covers the composer's screen.
    private var presentedByNothing: Bool {
        var responder: UIResponder? = self
        while let next = responder?.next {
            if let controller = next as? UIViewController { return controller.presentedViewController == nil || controller.presentedViewController?.isBeingDismissed == true }
            responder = next
        }
        return true
    }

    /// Puts the attach drawer where the keyboard is, at the keyboard's height,
    /// with the message box (and its staged files) still above it.
    func showDrawer(_ controller: UIViewController) {
        let bounds = window?.bounds ?? UIScreen.main.bounds
        controller.view.frame = CGRect(x: 0, y: 0, width: bounds.width, height: drawerHeight)
        // The drawer sizes itself (it grows when dragged up); only a plain view keeps a fixed height.
        if !(controller.view is UIInputView) { controller.view.autoresizingMask = [.flexibleWidth] }
        drawer = controller
        textView.inputView = controller.view
        if textView.isFirstResponder { textView.reloadInputViews() } else { textView.becomeFirstResponder() }
        showAttachState()
    }

    /// The keyboard's height, which the drawer rests at. Before any keyboard
    /// has shown, about a phone keyboard's height (≈38% of the screen).
    var drawerHeight: CGFloat {
        let bounds = window?.bounds ?? UIScreen.main.bounds
        return Self.keyboardHeight > 0 ? Self.keyboardHeight : min(380, max(300, (bounds.height * 0.38).rounded()))
    }

    /// A full-screen camera or preview the drawer opened took the field off
    /// screen, and it resigned; back on screen, the drawer comes back with it.
    override func didMoveToWindow() {
        super.didMoveToWindow()
        restoreDrawer()
    }

    /// The scene is out of the foreground: iOS 26's full-screen screenshot
    /// editor backgrounds the app, as Control Center and the app switcher
    /// deactivate it. Editing may end meanwhile; the keyboard, or the drawer,
    /// comes back with the scene, with the draft and its suggestions.
    private var away = false
    /// The field had focus when the scene left the foreground.
    private var editingWhenAway = false
    /// Until when, after the scene returns with the field focused, a lost
    /// keyboard counts as the system's and comes back. The screenshot editor
    /// takes keyboard focus from another process (`_UIRemoteKeyboards`), which
    /// can resign the field after the scene is active again, or leave the
    /// field focused with no keyboard at all.
    private var restoreUntil: CFTimeInterval = -.infinity
    /// When `restoreKeyboard` last focused the field, whose keyboard may not have shown yet.
    private var asked: CFTimeInterval = -.infinity
    /// When editing last ended, and when a screenshot found the field focused.
    /// The screenshot editor can take the keyboard before the scene reports
    /// leaving, so focus that ended just before still counts as editing.
    private var editingEnded: CFTimeInterval = -.infinity
    private var editingAtScreenshot: CFTimeInterval = -.infinity
    private var editingJustNow: Bool { textView.isFirstResponder || CACurrentMediaTime() - editingEnded < 1.5 }
    @objc private func screenshotTaken() {
        if window != nil, editingJustNow { editingAtScreenshot = CACurrentMediaTime() }
    }
    @objc private func sceneDeactivating(_ notification: Notification) {
        guard let scene = notification.object as? UIScene, scene === window?.windowScene, !away else { return }
        away = true
        editingWhenAway = editingJustNow || CACurrentMediaTime() - editingAtScreenshot < 3
        editingAtScreenshot = -.infinity
    }
    @objc private func sceneActivated(_ notification: Notification) {
        guard let scene = notification.object as? UIScene, scene === window?.windowScene else { return }
        away = false
        let editing = editingWhenAway; editingWhenAway = false
        if drawer != nil { restoreDrawer() }
        else if editing {
            SoftwareKeyboard.forget()
            restoreUntil = CACurrentMediaTime() + 2.5
            DispatchQueue.main.async { [weak self] in self?.restoreKeyboard() }
        }
    }
    /// Back from the screenshot editor, until `restoreUntil`: focus the field
    /// again, retrying while the window isn't ready for it. A field that kept
    /// focus with no keyboard on screen resigns and focuses again, since only
    /// a new focus asks the system for the keyboard back.
    private func restoreKeyboard() {
        let now = CACurrentMediaTime()
        guard !away, now < restoreUntil, window != nil, !isHidden, textView.isEditable, presentedByNothing, drawer == nil else { return }
        if textView.isFirstResponder {
            guard !SoftwareKeyboard.onScreen else { return }
            // The editor's keyboard may still be leaving, with ours about to come
            // back by itself: wait until the keyboard has stayed away a moment.
            let settled = max(SoftwareKeyboard.changed, asked) + 0.4
            guard now >= settled else {
                DispatchQueue.main.asyncAfter(deadline: .now() + (settled - now)) { [weak self] in self?.restoreKeyboard() }
                return
            }
            textView.resignFirstResponder()
        }
        if window?.isKeyWindow == false { window?.makeKey() }
        asked = now
        if !textView.becomeFirstResponder() || !SoftwareKeyboard.onScreen {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in self?.restoreKeyboard() }
        }
    }

    /// The field returns while the cover is still closing, so wait for its
    /// dismissal to finish before taking focus back.
    private func restoreDrawer(attempt: Int = 0) {
        guard window != nil, drawer != nil, !textView.isFirstResponder else { return }
        if let covering = presentedController {
            if let coordinator = covering.transitionCoordinator {
                coordinator.animate(alongsideTransition: nil) { [weak self] _ in DispatchQueue.main.async { self?.restoreDrawer() } }
            } else if attempt < 20 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in self?.restoreDrawer(attempt: attempt + 1) }
            }
            return
        }
        if !textView.becomeFirstResponder() {
            drawer = nil; textView.inputView = nil; showAttachState(); drawerDidMove(nil)
        }
    }

    /// Takes the drawer down: back to the keyboard, or away entirely.
    func hideDrawer(keyboard: Bool) {
        guard drawer != nil else { return }
        drawer = nil
        drawerDidMove(nil)
        if keyboard {
            textView.inputView = nil
            if textView.isFirstResponder { textView.reloadInputViews() } else { textView.becomeFirstResponder() }
        } else {
            // Resign first, so the drawer slides away rather than turning into the keyboard.
            textView.resignFirstResponder()
            textView.inputView = nil
        }
        showAttachState()
    }

    /// While the drawer is up, `+` becomes an ✕ that closes it.
    private func showAttachState() {
        let open = drawer != nil
        attach.setImage(UIKitStyle.icon(open ? "x" : "plus")?.resized(to: 18), for: .normal)
        attach.accessibilityLabel = open ? "Close attachments" : "Attach files"
        if open, keyboardCatcher.superview == nil, let host = textView.superview {
            host.addSubview(keyboardCatcher)
            NSLayoutConstraint.activate([
                keyboardCatcher.leadingAnchor.constraint(equalTo: textView.leadingAnchor), keyboardCatcher.trailingAnchor.constraint(equalTo: textView.trailingAnchor),
                keyboardCatcher.topAnchor.constraint(equalTo: textView.topAnchor), keyboardCatcher.bottomAnchor.constraint(equalTo: textView.bottomAnchor),
            ])
        } else if !open { keyboardCatcher.removeFromSuperview() }
    }

    /// A camera or picker the drawer opened is up or still closing; the field
    /// gets its drawer back when it does.
    private var presenting: Bool { presentedController != nil }

    /// Whatever the composer's screen presents: up, or still closing.
    private var presentedController: UIViewController? {
        var responder: UIResponder? = self
        while let next = responder?.next {
            if let controller = next as? UIViewController { return controller.presentedViewController }
            responder = next
        }
        return nil
    }

    @objc private func keyboardWillChange(_ notification: Notification) {
        // Just back from the screenshot editor, its keyboard leaving can leave none of ours.
        if CACurrentMediaTime() < restoreUntil { DispatchQueue.main.async { [weak self] in self?.restoreKeyboard() } }
        // The drawer takes the software keyboard's height; a hardware keyboard's bar is far shorter.
        guard drawer == nil, textView.isFirstResponder,
              let frame = notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect, frame.height > 200 else { return }
        Self.keyboardHeight = frame.height
    }

    private func submit() {
        // Committing marked text first keeps an IME's in-progress word in the message.
        if textView.markedTextRange != nil { textView.unmarkText() }
        submitted?()
    }

    private var lastLayoutWidth: CGFloat = 0
    private var heightDirty = true

    private func refresh() {
        heightDirty = false
        // As SwiftUI's composer: VoiceOver reads the draft as it will be sent.
        textView.accessibilityValue = textView.text
        placeholder.isHidden = !textView.text.isEmpty
        let lineHeight = font.lineHeight
        let fitting = textView.sizeThatFits(CGSize(width: textView.bounds.width > 0 ? textView.bounds.width : 240, height: .greatestFiniteMagnitude)).height
        // One line to six, then it scrolls.
        let maximum = 24 + lineHeight * 6
        let next = min(max(42, ceil(fitting)), maximum)
        textView.isScrollEnabled = fitting > maximum
        if height.constant != next { height.constant = next }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let b = field.bounds
        fieldSheen.frame = b
        fieldTopRim.frame = b
        fieldTopRimMask.frame = b
        fieldBottomShade.frame = b
        fieldBottomShadeMask.frame = b
        let inset = b.insetBy(dx: 1.5, dy: 1.5)
        if inset.width > 0, inset.height > 0 {
            let radius = min(CaperTheme.Radius.composer - 1.5, inset.width / 2, inset.height / 2)
            let path = UIBezierPath(roundedRect: inset, cornerRadius: radius).cgPath
            fieldTopRimMask.path = path
            fieldBottomShadeMask.path = path
        } else {
            fieldTopRimMask.path = nil
            fieldBottomShadeMask.path = nil
        }
        CATransaction.commit()
        // Measure the draft only when the composer's width changes or its
        // trailing slot / height was marked dirty.
        if bounds.width != lastLayoutWidth || heightDirty {
            lastLayoutWidth = bounds.width
            field.layoutIfNeeded()
            refresh()
        }
    }

    /// The lock hint draws above the microphone, outside this view's bounds.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        if let hit = super.hitTest(point, with: event) { return hit }
        let inMicrophone = convert(point, to: microphone)
        return microphone.hitTest(inMicrophone, with: event)
    }
}

/// The draft's text container, never shorter than the draft. With scrolling
/// off, UITextView makes its container track the box's height; a draft that
/// wraps onto a new line then lays out past the container's end before
/// `refresh` grows the box, and TextKit 1 keeps refilling the caret's layout
/// without end, freezing the app. The box sizes itself to the draft, so the
/// container keeps an unbounded height and only takes the view's width.
private final class ComposerTextContainer: NSTextContainer {
    override var heightTracksTextView: Bool {
        get { false }
        set {}
    }

    override var size: CGSize {
        get { super.size }
        set { super.size = CGSize(width: newValue.width, height: .greatestFiniteMagnitude) }
    }
}

/// A native accessory inside UIKit layout, sized to its content. Hidden and
/// zero-height when there is nothing to show.
final class HostedView: UIView {
    private var native: UIView?
    var content: UIView? { native }
    private var collapsed: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
        collapsed = heightAnchor.constraint(equalToConstant: 0)
        collapsed.isActive = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func show(_ view: UIView?) {
        guard native !== view else { return }
        native?.removeFromSuperview(); native = view
        collapsed.isActive = view == nil
        guard let view else { return }
        view.translatesAutoresizingMaskIntoConstraints = false; addSubview(view)
        NSLayoutConstraint.activate([
            view.leadingAnchor.constraint(equalTo: leadingAnchor), view.trailingAnchor.constraint(equalTo: trailingAnchor),
            view.topAnchor.constraint(equalTo: topAnchor), view.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

}

/// The composer's backdrop (web's `.chat-composer::before`, `ComposerBackdrop`).
/// The timeline runs on under the typing row and composer, and this covers its
/// end: solid conversation color from `ComposerBackdrop.fade` points below its
/// top edge (the composer's input midline) down, fading to clear over the band
/// above. No blur material: it tints the band lighter than the conversation.
/// Its owner sets its frame. The band passes touches through to the
/// messages under it; the solid part keeps them off rows hidden under the composer.
final class ComposerBackdropView: UIView {
    /// A band as tall as the fade, its colors at web's mask stops.
    private final class Band: UIView {
        override class var layerClass: AnyClass { CAGradientLayer.self }

        init(colors: [CGColor]) {
            super.init(frame: .zero)
            isUserInteractionEnabled = false
            let gradient = layer as! CAGradientLayer
            gradient.colors = colors
            gradient.locations = ComposerBackdrop.stops.map { NSNumber(value: Double($0.offset / ComposerBackdrop.fade)) }
        }
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    }

    /// The conversation color at web's mask stops. Switching themes rebuilds
    /// the window's views (`CaperTheme.themed`).
    private let tint = Band(colors: ComposerBackdrop.stops.map { UIKitStyle.conversation.withAlphaComponent($0.opacity).cgColor })
    private let solid = UIView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        solid.isUserInteractionEnabled = false
        solid.backgroundColor = UIKitStyle.conversation
        [tint, solid].forEach(addSubview)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func layoutSubviews() {
        super.layoutSubviews()
        let fade = min(ComposerBackdrop.fade, bounds.height)
        tint.frame = CGRect(x: 0, y: 0, width: bounds.width, height: fade)
        solid.frame = CGRect(x: 0, y: fade, width: bounds.width, height: bounds.height - fade)
    }

    /// Only the solid part takes touches.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        point.y >= ComposerBackdrop.fade && super.point(inside: point, with: event)
    }
}

/// While someone types, the typing row sits on solid conversation color that
/// eases in linearly over the `ComposerBackdrop.typingFade` points above it
/// (web's `.chat-typing::before`), so messages scrolled up under it pass
/// behind its label instead of through it. Its owner sets its frame: the
/// timeline's width, from that band above the row down to the composer's top,
/// behind the label. It fades in briefly as typing starts and goes at once
/// when it stops; Reduce Motion shows it in place. Touches pass through.
final class TypingBackdropView: UIView {
    private final class Band: UIView {
        override class var layerClass: AnyClass { CAGradientLayer.self }
    }

    /// Switching themes rebuilds the window's views (`CaperTheme.themed`).
    private let band = Band()
    private let solid = UIView()
    private var fade: UIViewPropertyAnimator?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        let gradient = band.layer as! CAGradientLayer
        gradient.colors = ComposerBackdrop.stops.map { UIKitStyle.conversation.withAlphaComponent($0.opacity).cgColor }
        gradient.locations = ComposerBackdrop.stops.map { NSNumber(value: Double($0.offset / ComposerBackdrop.fade)) }
        solid.backgroundColor = UIKitStyle.conversation
        [band, solid].forEach(addSubview)
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func layoutSubviews() {
        super.layoutSubviews()
        let fade = min(ComposerBackdrop.typingFade, bounds.height)
        band.frame = CGRect(x: 0, y: 0, width: bounds.width, height: fade)
        solid.frame = CGRect(x: 0, y: fade, width: bounds.width, height: bounds.height - fade)
    }

    func show(_ shows: Bool) {
        guard shows == isHidden else { return }
        fade?.stopAnimation(true)
        fade = nil
        isHidden = !shows
        alpha = 1
        guard shows, window != nil, !UIKitStyle.reduceMotion else { return }
        alpha = 0
        let animator = UIViewPropertyAnimator(duration: UIKitStyle.motionFast, timingParameters: UIKitStyle.easeOut)
        animator.addAnimations { [weak self] in self?.alpha = 1 }
        animator.addCompletion { [weak self] _ in self?.fade = nil }
        fade = animator
        animator.startAnimation()
    }
}

/// "Maya is typing…" above the composer, after three bouncing dots like web's
/// keyframes: up and back over the first 60% of a 1.2 s cycle, each dot 0.15 s
/// behind the last. Core Animation runs it off the main thread; Reduce Motion
/// keeps the dots still. Reserves its height when nobody is typing. One
/// typist's typing status puts their emoji (up to three) in place of the
/// dots, bouncing in turn the same way.
final class TypingIndicatorView: UIView {
    private let label = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    private let dots = (0..<3).map { _ in UIView() }
    private let dotRow = UIStackView()
    private let emojiRow = UIStackView()
    private var emojis: [String] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        clipsToBounds = true
        dots.forEach(dotRow.addArrangedSubview)
        dotRow.spacing = 3
        dotRow.alignment = .center
        for dot in dots {
            dot.backgroundColor = UIKitStyle.muted
            dot.layer.cornerRadius = 2
            dot.alpha = 0.45
            NSLayoutConstraint.activate([dot.widthAnchor.constraint(equalToConstant: 4), dot.heightAnchor.constraint(equalToConstant: 4)])
        }
        dotRow.isAccessibilityElement = false
        emojiRow.spacing = 2
        emojiRow.alignment = .center
        emojiRow.isAccessibilityElement = false
        emojiRow.isHidden = true
        label.lineBreakMode = .byTruncatingTail
        let row = UIStackView(arrangedSubviews: [dotRow, emojiRow, label])
        row.spacing = 7
        row.alignment = .center
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 16),
            row.leadingAnchor.constraint(equalTo: leadingAnchor),
            row.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            row.centerYAnchor.constraint(equalTo: topAnchor, constant: 8),
        ])
        accessibilityIdentifier = "typing-indicator"
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    var text: String { label.text ?? "" }

    /// `emojis`: a lone typist's typing status, shown in place of the dots.
    func show(_ text: String, emojis: [String] = []) {
        let shownEmojis = text.isEmpty ? [] : emojis
        if shownEmojis != self.emojis {
            stop()
            self.emojis = shownEmojis
            emojiRow.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for emoji in shownEmojis {
                let art = UIImageView(image: NativePresentation.emojiImage(emoji).map { UIImage(cgImage: $0) })
                art.contentMode = .scaleAspectFit
                NSLayoutConstraint.activate([art.widthAnchor.constraint(equalToConstant: 14), art.heightAnchor.constraint(equalToConstant: 14)])
                emojiRow.addArrangedSubview(art)
            }
            emojiRow.isHidden = shownEmojis.isEmpty
            dotRow.isHidden = !shownEmojis.isEmpty
            if !text.isEmpty, !isHidden { animate() }
        }
        guard text != label.text || isHidden != text.isEmpty else { return }
        let started = !text.isEmpty && text != label.text
        label.text = text
        isHidden = text.isEmpty
        isAccessibilityElement = !text.isEmpty
        accessibilityLabel = text
        // A polite announcement, like web's role="status": queued behind current
        // speech and never moving VoiceOver's focus. Keepalives don't repeat it.
        if started {
            UIAccessibility.post(notification: .announcement,
                                 argument: NSAttributedString(string: text, attributes: [.accessibilitySpeechQueueAnnouncement: true]))
        }
        text.isEmpty ? stop() : animate()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil, !isHidden { animate() }
    }

    private func animate() {
        let bouncing = emojis.isEmpty ? dots : emojiRow.arrangedSubviews
        guard !UIKitStyle.reduceMotion, bouncing.first?.layer.animation(forKey: "bounce") == nil else { return }
        let now = CACurrentMediaTime()
        for (index, dot) in bouncing.enumerated() {
            let lift = CAKeyframeAnimation(keyPath: "transform.translation.y")
            lift.values = [0, -3, 0, 0]
            let fade = CAKeyframeAnimation(keyPath: "opacity")
            fade.values = [0.45, 1, 0.45, 0.45]
            let group = CAAnimationGroup()
            for animation in [lift, fade] { animation.keyTimes = [0, 0.25, 0.5, 1] }
            group.animations = [lift, fade]
            group.duration = 1.2
            group.repeatCount = .infinity
            group.beginTime = now + Double(index) * 0.15
            group.fillMode = .backwards
            dot.layer.add(group, forKey: "bounce")
        }
    }

    private func stop() { (dots + emojiRow.arrangedSubviews).forEach { $0.layer.removeAnimation(forKey: "bounce") } }
}

/// Above the box while text is selected, as Android's and web's selection
/// toolbars: Bold, Italic, Underline, Strikethrough and Inline code, then
/// Quote, Code block and Spoiler after a gap. A style the selection already
/// has shows pressed. It rises in and leaves at once.
final class ComposerFormatBar: UIView {
    var format: ((MessageStyle) -> Void)?
    private let box = UIView()
    private var buttons: [(UIButton, MessageFormattingAction)] = []
    private var height: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        accessibilityIdentifier = "composer-formatting"
        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = UIKitStyle.surface
        box.layer.cornerRadius = CaperTheme.Radius.popover
        box.layer.cornerCurve = .continuous
        box.layer.borderWidth = 1
        box.layer.borderColor = UIKitStyle.border.cgColor
        box.clipsToBounds = true
        box.accessibilityLabel = "Message formatting"
        box.shouldGroupAccessibilityChildren = true
        // Eight buttons can outgrow a narrow phone: scroll rather than squeeze them.
        let scroll = UIScrollView()
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.showsHorizontalScrollIndicator = false
        let row = UIStackView()
        row.translatesAutoresizingMaskIntoConstraints = false
        for item in MessageFormattingAction.all {
            if item.style == .quote { // A gap before Quote, as Discord.
                let gap = UIView()
                gap.widthAnchor.constraint(equalToConstant: 12).isActive = true
                row.addArrangedSubview(gap)
            }
            let button = UIButton(type: .custom)
            button.setImage(item.image(size: 17), for: .normal)
            button.accessibilityLabel = item.title
            button.accessibilityIdentifier = "format-\(item.icon)"
            // Taps never take focus, so the keyboard and the selection stay.
            button.addAction(UIAction { [weak self] _ in self?.format?(item.style) }, for: .touchUpInside)
            button.widthAnchor.constraint(equalToConstant: 44).isActive = true
            row.addArrangedSubview(button)
            buttons.append((button, item))
        }
        addSubview(box)
        box.addSubview(scroll)
        scroll.addSubview(row)
        height = heightAnchor.constraint(equalToConstant: 0)
        let fit = box.widthAnchor.constraint(equalTo: row.widthAnchor)
        fit.priority = .defaultHigh
        NSLayoutConstraint.activate([
            height, fit,
            box.topAnchor.constraint(equalTo: topAnchor),
            box.leadingAnchor.constraint(equalTo: leadingAnchor),
            box.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            box.heightAnchor.constraint(equalToConstant: 44),
            scroll.topAnchor.constraint(equalTo: box.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: box.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            row.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            row.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            row.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            row.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
            row.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
        ])
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// The selection's styles while text is selected; nil hides the bar.
    func show(_ styles: MessageStyle?) {
        let shown = styles != nil
        if !shown && isHidden { return }
        for (button, item) in buttons {
            let pressed = styles?.contains(item.style) ?? false
            // As web and Android: muted, or pressed in the accent at 28%.
            button.tintColor = pressed ? UIKitStyle.text : UIKitStyle.muted
            button.backgroundColor = pressed ? UIKitStyle.terracotta.withAlphaComponent(0.28) : .clear
            button.accessibilityTraits = pressed ? [.button, .selected] : .button
        }
        guard shown == isHidden else { return }
        isHidden = !shown
        // A 4-point gap above the composer box.
        height.constant = shown ? 48 : 0
        box.layer.removeAllAnimations()
        box.alpha = 1; box.transform = .identity
        guard shown, !UIKitStyle.reduceMotion else { return }
        box.alpha = 0; box.transform = CGAffineTransform(translationX: 0, y: 4)
        let animator = UIViewPropertyAnimator(duration: UIKitStyle.motionFast, timingParameters: UIKitStyle.easeOut)
        animator.addAnimations { [box] in box.alpha = 1; box.transform = .identity }
        animator.startAnimation()
    }
}

/// The composer's suggestions, as SwiftUI's ComposerSuggestionsView draws
/// them: flat 44-point rows in a bordered surface, at most four tall before it
/// scrolls; mentions span the composer and emoji stay 260 points wide. The
/// selected row (for hardware keys) takes the terracotta tint.
final class ComposerSuggestionsList: UIView {
    private(set) var match: ComposerAutocompleteMatch?
    private(set) var selected = 0
    var accepted: ((Int) -> Void)?
    private let box = UIView()
    private let scroll = UIScrollView()
    private let rows = UIStackView()
    private var height: NSLayoutConstraint!
    private var boxHeight: NSLayoutConstraint!
    private var narrow: NSLayoutConstraint!

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        box.translatesAutoresizingMaskIntoConstraints = false
        box.backgroundColor = UIKitStyle.surface
        box.layer.cornerRadius = CaperTheme.Radius.popover
        box.layer.borderWidth = 1
        box.layer.borderColor = UIKitStyle.border.cgColor
        box.clipsToBounds = true
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.showsHorizontalScrollIndicator = false
        rows.axis = .vertical
        rows.translatesAutoresizingMaskIntoConstraints = false
        addSubview(box)
        box.addSubview(scroll)
        scroll.addSubview(rows)
        height = heightAnchor.constraint(equalToConstant: 0)
        boxHeight = box.heightAnchor.constraint(equalToConstant: 0)
        narrow = box.widthAnchor.constraint(equalToConstant: 260)
        let wide = box.trailingAnchor.constraint(equalTo: trailingAnchor)
        wide.priority = .defaultHigh
        NSLayoutConstraint.activate([
            height, boxHeight, wide,
            box.topAnchor.constraint(equalTo: topAnchor),
            box.leadingAnchor.constraint(equalTo: leadingAnchor),
            box.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            scroll.topAnchor.constraint(equalTo: box.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: box.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            rows.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            rows.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            rows.leadingAnchor.constraint(equalTo: scroll.frameLayoutGuide.leadingAnchor),
            rows.trailingAnchor.constraint(equalTo: scroll.frameLayoutGuide.trailingAnchor),
        ])
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// Rebuilds only when the match changes, which also resets the selection.
    func show(_ next: ComposerAutocompleteMatch?) {
        guard next != match else { return }
        match = next
        selected = 0
        rows.arrangedSubviews.forEach { $0.removeFromSuperview() }
        isHidden = next == nil
        guard let next else {
            height.constant = 0
            boxHeight.constant = 0
            return
        }
        switch next {
        case let .emoji(emoji):
            for (index, entry) in emoji.choices.enumerated() {
                rows.addArrangedSubview(SuggestionRow(emoji: entry) { [weak self] in self?.accepted?(index) })
            }
        case let .mention(mention):
            for (index, candidate) in mention.choices.enumerated() {
                rows.addArrangedSubview(SuggestionRow(candidate: candidate) { [weak self] in self?.accepted?(index) })
            }
        }
        narrow.isActive = !next.isMention
        accessibilityIdentifier = next.isMention ? "mention-suggestions" : "emoji-suggestions"
        let visible = min(CGFloat(next.count) * 44, 176)
        boxHeight.constant = visible
        // A 6-point gap above the composer box.
        height.constant = visible + 6
        scroll.contentOffset = .zero
        highlight()
    }

    func move(down: Bool) {
        guard let count = match?.count, count > 0 else { return }
        selected = (selected + (down ? 1 : count - 1)) % count
        highlight()
        if let row = rows.arrangedSubviews[safe: selected] {
            scroll.scrollRectToVisible(row.frame.insetBy(dx: 0, dy: -44), animated: false)
        }
    }

    private func highlight() {
        for (index, row) in rows.arrangedSubviews.enumerated() {
            row.backgroundColor = index == selected ? UIKitStyle.terracotta.withAlphaComponent(0.32) : .clear
        }
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? { indices.contains(index) ? self[index] : nil }
}

/// One suggestion: a person's avatar over their display name and muted
/// `@username`, a special's `@` mark over its description, or an emoji's
/// artwork beside its `:shortcode:`. One VoiceOver button per row.
private final class SuggestionRow: UIControl {
    private let action: () -> Void

    convenience init(candidate: MentionCandidate, action: @escaping () -> Void) {
        let member = candidate.kind == .member
        let leading: UIView
        if member {
            let avatar = AvatarView(side: 28)
            avatar.show(name: candidate.displayName, avatarID: candidate.avatarId, picture: candidate.picture)
            leading = avatar
        } else {
            let mark = UIImageView(image: UIImage(systemName: "at", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)))
            mark.tintColor = UIKitStyle.muted
            mark.contentMode = .center
            leading = mark
        }
        let title = UIKitStyle.label(member ? candidate.displayName : "@\(candidate.username)", size: 13, weight: .medium)
        let detail = UIKitStyle.label(member ? "@\(candidate.username)" : candidate.displayName, size: 11, color: UIKitStyle.muted)
        let lines = UIStackView(arrangedSubviews: [title, detail])
        lines.axis = .vertical
        lines.spacing = 1
        self.init(leading: leading, side: 28, trailing: lines, action: action)
        accessibilityLabel = candidate.accessibilityLabel
        accessibilityIdentifier = "mention-suggestion-\(candidate.username.lowercased())"
    }

    convenience init(emoji entry: EmojiCatalogEntry, action: @escaping () -> Void) {
        let art = UIImageView()
        art.contentMode = .scaleAspectFit
        if let image = NativePresentation.emojiImage(for: entry) { art.image = UIImage(cgImage: image) }
        let name = UIKitStyle.label(":\(entry.name.replacingOccurrences(of: " ", with: "_")):", size: 13, weight: .medium)
        self.init(leading: art, side: 24, trailing: name, action: action)
        accessibilityLabel = "\(entry.name), emoji"
        accessibilityIdentifier = "emoji-suggestion-\(entry.id)"
    }

    private init(leading: UIView, side: CGFloat, trailing: UIView, action: @escaping () -> Void) {
        self.action = action
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let row = UIStackView(arrangedSubviews: [leading, trailing])
        row.spacing = side == 28 ? 10 : 12
        row.alignment = .center
        row.isUserInteractionEnabled = false
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 44),
            leading.widthAnchor.constraint(equalToConstant: side),
            leading.heightAnchor.constraint(equalToConstant: side),
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            row.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -10),
            row.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        isAccessibilityElement = true
        accessibilityTraits = .button
        addAction(UIAction { [weak self] _ in self?.action() }, for: .touchUpInside)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var isHighlighted: Bool {
        didSet { alpha = isHighlighted ? 0.7 : 1 }
    }

    override func accessibilityActivate() -> Bool {
        action()
        return true
    }
}

/// Whether the last keyboard on screen was a full software keyboard, rather
/// than the hardware keyboard's shortcut bar (about 55 pt) or nothing. Before
/// any keyboard shows, it counts as no software keyboard.
@MainActor enum SoftwareKeyboard {
    private(set) static var lastShownWasFull = false
    /// Whether any keyboard (another process's too, such as the screenshot
    /// editor's) last ended on screen, and when that last changed.
    private(set) static var onScreen = false
    private(set) static var changed: CFTimeInterval = -.infinity
    static let observer: NSObjectProtocol = NotificationCenter.default.addObserver(
        forName: UIResponder.keyboardWillChangeFrameNotification, object: nil, queue: .main
    ) { notification in
        guard let end = (notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue else { return }
        let object = notification.object as? UIScreen
        MainActor.assumeIsolated {
            // Frames are in the screen's coordinates; a hidden keyboard ends off it.
            guard let screen = object?.bounds ?? UIApplication.shared.connectedScenes.lazy
                .compactMap({ ($0 as? UIWindowScene)?.screen.bounds }).first else { return }
            let shown = end.intersection(screen).height
            if shown > 0 { lastShownWasFull = shown > 100 }
            if (shown > 0) != onScreen { onScreen = shown > 0; changed = CACurrentMediaTime() }
        }
    }
    /// Back in the foreground: while Caper was away, the screenshot editor
    /// could take the keyboard without any notification, so it counts as gone
    /// until a frame shows it again.
    static func forget() { onScreen = false; changed = CACurrentMediaTime() }
}
