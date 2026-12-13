import Foundation
import Observation
import QuartzCore

/// The microphone and its bar share the target captured before permission or
/// transcription suspends. Navigation must never retarget a finished recording.
@MainActor final class NativeVoiceSession {
    let target: () -> VoiceTarget
    private var captured: VoiceTarget?
    private var owner: VoiceComposerID?
    private var startTask: Task<Void, Never>?
    private var startID: UUID?
    init(target: @escaping () -> VoiceTarget) { self.target = target }
    var current: VoiceTarget { captured ?? target() }
    var enabled: Bool { target().enabled && VoiceMessageRecorder.shared.dictation?.target.owner != target().owner }
    func synchronize() {
        let next = target().owner
        if let owner, next != owner { stop() }
        owner = next
        if let captured, captured.isCurrent?() == false { stop() }
        if let captured, startTask == nil,
           !VoiceMessageRecorder.shared.isActive(captured.owner),
           !VoiceMessageRecorder.shared.isPreviewing(captured.owner) {
            self.captured = nil
        }
    }
    func begin(handsFree: Bool = true, asVoiceNote: Bool = false, resumingFrom prior: VoiceRecording? = nil) {
        let canStart = prior != nil ? target().enabled : enabled
        guard canStart else { return }
        let target = target(); captured = target; owner = target.owner
        startTask?.cancel()
        let attempt = UUID(); startID = attempt
        let dictate = !asVoiceNote && prior == nil && target.dictates
        startTask = Task { [weak self] in
            guard !Task.isCancelled, self?.startID == attempt, target.isCurrent?() != false else { return }
            let started = await VoiceMessageRecorder.shared.start(for: target.owner,
                handsFree: handsFree, dictating: dictate, resumingFrom: prior,
                liveDictation: dictate ? target.liveDictation : nil) {
                Task { @MainActor in await VoiceTarget.finish(target, asVoice: !dictate) }
            }
            guard !Task.isCancelled, let self, self.startID == attempt else { return }
            self.startTask = nil
            guard target.isCurrent?() != false else { self.stop(); return }
            if started {
                VoiceMessageRecorder.shared.handsFree = true
                VoiceMessageRecorder.shared.holding = false
                VoiceMessageRecorder.shared.lift = 0
            }
        }
    }
    func finish(asVoice: Bool = false, sendAfter: Bool = false) {
        let target = current
        Task { await VoiceTarget.finish(target, asVoice: asVoice, sendAfter: sendAfter) }
    }
    func resumePreview() {
        let recorder = VoiceMessageRecorder.shared
        guard let preview = recorder.preview, preview.owner == current.owner else { return }
        begin(handsFree: true, asVoiceNote: true, resumingFrom: preview.recording)
    }
    func discardPreview() {
        VoiceMessageRecorder.shared.discardPreview(for: current.owner)
    }
    func sendPreview() {
        VoiceMessageRecorder.shared.sendPreview(for: current.owner)
    }
    func stop() {
        startTask?.cancel(); startTask = nil; startID = nil
        if let owner {
            if VoiceMessageRecorder.shared.isActive(owner) { VoiceMessageRecorder.shared.cancel() }
            if VoiceMessageRecorder.shared.isPreviewing(owner) { VoiceMessageRecorder.shared.discardPreview(for: owner) }
        }
        captured = nil
    }
}

#if os(macOS)
import AppKit

@MainActor final class AppKitVoiceControls: NSStackView {
    enum Kind { case microphone, bar, notice }
    private let session: NativeVoiceSession
    private let kind: Kind
    private let observation = AppKitObservation()
    private var noticeKey: String?
    /// The microphone shook for this many nudges already.
    private var shook: Int?
    private let timer = AppKitKit.label("", size: 12)
    private let waveform = AppKitVoiceMeter()
    private var record: AppKitKitButton!
    private var playButton: AppKitKitButton!
    private var resumeButton: AppKitKitButton!
    private var discard: AppKitKitButton!
    private var stopButton: AppKitKitButton!
    private var sendButton: AppKitKitButton!
    /// In the microphone's place while a dictation's words come back (> 250ms).
    private let spinner = NSProgressIndicator()
    /// Kept for layout hosts; always 0 (no live-words layout shift).
    var heightChanged: (() -> Void)?
    init(session: NativeVoiceSession, kind: Kind) {
        self.session = session; self.kind = kind; super.init(frame: .zero)
        orientation = kind == .notice ? .vertical : .horizontal; alignment = kind == .notice ? .leading : .centerY; spacing = 8
        wantsLayer = true
        spinner.style = .spinning; spinner.controlSize = .small; spinner.isDisplayedWhenStopped = false
        spinner.setAccessibilityLabel(VoiceMessage.transcribing)
        spinner.widthAnchor.constraint(equalToConstant: 32).isActive = true
        spinner.heightAnchor.constraint(equalToConstant: 32).isActive = true
        record = AppKitKitButton("", kind: .plain) { [session] in
            if VoiceMessageRecorder.shared.isActive(session.current.owner) { session.finish() } else { session.begin(handsFree: true) }
        }
        record.image = NSImage(systemSymbolName: "mic", accessibilityDescription: VoiceMessage.dictateLabel)
        record.imagePosition = .imageOnly; record.minimumHeight = 32
        record.widthAnchor.constraint(equalToConstant: 32).isActive = true
        record.heightAnchor.constraint(equalToConstant: 32).isActive = true

        playButton = AppKitKitButton("", kind: .plain) { [session] in
            if let preview = VoiceMessageRecorder.shared.preview, preview.owner == session.current.owner {
                VoiceMessagePlayer.shared.toggleLocal(preview.recording)
            }
        }
        playButton.imagePosition = .imageOnly; playButton.minimumHeight = 28
        playButton.widthAnchor.constraint(equalToConstant: 28).isActive = true
        playButton.heightAnchor.constraint(equalToConstant: 28).isActive = true

        resumeButton = AppKitKitButton("", kind: .plain) { [session] in session.resumePreview() }
        resumeButton.image = NSImage(systemSymbolName: "plus", accessibilityDescription: "Resume recording")
        resumeButton.imagePosition = .imageOnly; resumeButton.minimumHeight = 28
        resumeButton.toolTip = "Resume recording"
        resumeButton.widthAnchor.constraint(equalToConstant: 28).isActive = true
        resumeButton.heightAnchor.constraint(equalToConstant: 28).isActive = true

        discard = AppKitKitButton("", kind: .plain) { VoiceTarget.discardBar() }
        discard.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: VoiceMessage.discardLabel)
        discard.imagePosition = .imageOnly; discard.minimumHeight = 28
        discard.toolTip = VoiceMessage.discardLabel
        discard.keyEquivalent = "\u{1b}"
        discard.widthAnchor.constraint(equalToConstant: 28).isActive = true
        discard.heightAnchor.constraint(equalToConstant: 28).isActive = true

        stopButton = AppKitKitButton("", kind: .plain) { [session] in
            let dictating = VoiceMessageRecorder.shared.dictating
            session.finish(asVoice: !dictating, sendAfter: false)
        }
        stopButton.image = NSImage(systemSymbolName: "stop.fill", accessibilityDescription: "Stop")
        stopButton.imagePosition = .imageOnly; stopButton.minimumHeight = 28
        stopButton.keyEquivalent = "\r"
        stopButton.widthAnchor.constraint(equalToConstant: 30).isActive = true
        stopButton.heightAnchor.constraint(equalToConstant: 30).isActive = true

        sendButton = AppKitKitButton("", kind: .primary) { [session] in
            let recorder = VoiceMessageRecorder.shared
            if recorder.isPreviewing(session.current.owner) {
                session.sendPreview()
            } else {
                session.finish(asVoice: false, sendAfter: true)
            }
        }
        sendButton.image = NSImage(systemSymbolName: "arrow.up", accessibilityDescription: "Send")
        sendButton.imagePosition = .imageOnly; sendButton.minimumHeight = 28
        sendButton.widthAnchor.constraint(equalToConstant: 30).isActive = true
        sendButton.heightAnchor.constraint(equalToConstant: 30).isActive = true

        if kind == .microphone { addArrangedSubview(record); addArrangedSubview(spinner) }
        if kind == .bar {
            edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 6)
            timer.font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .semibold)
            [playButton!, timer, waveform, resumeButton!, discard!, stopButton!, sendButton!].forEach(addArrangedSubview)
            waveform.widthAnchor.constraint(greaterThanOrEqualToConstant: 36).isActive = true
            waveform.heightAnchor.constraint(equalToConstant: 28).isActive = true
            waveform.onSeek = { [session] fraction in
                if let preview = VoiceMessageRecorder.shared.preview, preview.owner == session.current.owner {
                    VoiceMessagePlayer.shared.seekLocal(preview.recording, fraction: fraction)
                }
            }
        }
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { observation.start(reading: { [weak self] in self?.render() }, apply: { _ in }) }
        else { observation.stop(); if kind == .microphone { session.stop() } }
    }
    /// Always 0: inline dictation never adds height above the composer bar.
    func wordsHeight(for width: CGFloat) -> CGFloat { 0 }
    override var acceptsFirstResponder: Bool { kind == .bar }
    override func keyDown(with event: NSEvent) {
        if kind == .bar, event.modifierFlags.intersection([.command, .control, .option, .shift]).isEmpty {
            if event.keyCode == 53 { VoiceTarget.discardBar(); return }
            if event.keyCode == 36 || event.keyCode == 76 {
                let recorder = VoiceMessageRecorder.shared
                if recorder.isPreviewing(session.current.owner) { session.sendPreview() }
                else { session.finish(asVoice: !recorder.dictating, sendAfter: false) }
                return
            }
        }
        super.keyDown(with: event)
    }
    func render() {
        session.synchronize()
        let target = session.current, recorder = VoiceMessageRecorder.shared
        if kind == .notice {
            let key = "\(target.owner)|\(recorder.notice(for: target.owner) ?? "")|\(recorder.dictation?.recording.fileURL.absoluteString ?? "")|\(recorder.dictation?.error ?? "")"
            guard key != noticeKey else { return }; noticeKey = key
            arrangedSubviews.forEach { $0.removeFromSuperview() }
            if let text = recorder.notice(for: target.owner) {
                let label = AppKitKit.label(text, size: 11, color: AppKitKit.error); label.setAccessibilityIdentifier("\(target.identifier)-notice"); addArrangedSubview(label)
            }
            if let dictation = recorder.dictation, dictation.target.owner == target.owner, let error = dictation.error {
                let label = AppKitKit.label(VoiceMessage.dictationFailed(error), size: 11, color: AppKitKit.error)
                label.setAccessibilityIdentifier("\(target.identifier)-dictation-failed")
                addArrangedSubview(label)
                let actions = NSStackView(); actions.spacing = 8
                do {
                    let retry = AppKitKitButton("Retry") { VoiceTarget.transcribe(dictation.recording, for: dictation.target) }
                    retry.setAccessibilityIdentifier("\(target.identifier)-retry"); actions.addArrangedSubview(retry)
                    if dictation.target.enabled {
                        let keep = AppKitKitButton(VoiceMessageSettings.shared.sendOnStop ? "Send as voice note" : "Keep as voice note") {
                            recorder.dictation = nil; Task { await VoiceTarget.keep(dictation.recording, for: dictation.target) }
                        }
                        keep.setAccessibilityIdentifier("\(target.identifier)-keep"); actions.addArrangedSubview(keep)
                    }
                }
                let cancel = AppKitKitButton("Discard") { VoiceTarget.dropDictation() }
                cancel.setAccessibilityIdentifier("\(target.identifier)-discard-dictation")
                actions.addArrangedSubview(cancel); addArrangedSubview(actions)
            }
            isHidden = arrangedSubviews.isEmpty
            return
        }
        let label = target.dictates ? VoiceMessage.dictateLabel : VoiceMessage.recordLabel
        record.isEnabled = session.enabled; record.setAccessibilityLabel(label); record.toolTip = target.enabled ? label : target.unavailableReason
        record.setAccessibilityIdentifier("\(target.identifier)-record")
        let transcribing = recorder.dictation.map { $0.target.owner == target.owner && $0.error == nil } ?? false
        let showSpinner = transcribing && (recorder.dictationStartedAt.map { Date().timeIntervalSince($0) >= 0.25 } ?? false)
        record.isHidden = showSpinner; spinner.isHidden = !showSpinner
        let nudges = recorder.nudges[target.owner] ?? 0
        if kind == .microphone, nudges != shook {
            if shook != nil { wantsLayer = true; CaperMotion.shake(layer) }
            shook = nudges
        }
        if showSpinner { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }

        if kind == .bar {
            let preview = recorder.preview?.owner == target.owner ? recorder.preview?.recording : nil
            let isVoiceNote = preview != nil || !recorder.dictating
            let isPreview = preview != nil

            playButton.isHidden = !isPreview
            timer.isHidden = !isVoiceNote
            resumeButton.isHidden = !isPreview
            discard.isHidden = !isVoiceNote
            stopButton.isHidden = isPreview
            sendButton.isHidden = isVoiceNote && !isPreview

            if let preview {
                let playing = VoiceMessagePlayer.shared.isPlayingLocal(preview.fileURL)
                playButton.image = NSImage(systemSymbolName: playing ? "pause.fill" : "play.fill", accessibilityDescription: playing ? "Pause" : "Play")
                timer.stringValue = VoiceDuration.format(ms: preview.durationMs)
                timer.textColor = AppKitKit.muted
                waveform.previewRecording = preview
            } else {
                timer.stringValue = VoiceDuration.format(ms: recorder.elapsedMs)
                timer.textColor = NSColor(srgbRed: 0.467, green: 0.651, blue: 0.349, alpha: 1)
                waveform.previewRecording = nil
            }
            waveform.update()

            // Botanical pill styling for voice note recording/preview; transparent inline shell for dictation.
            layer?.cornerRadius = isVoiceNote ? 18 : 0
            layer?.backgroundColor = isVoiceNote
                ? NSColor(srgbRed: 0.388, green: 0.557, blue: 0.275, alpha: 0.14).cgColor
                : NSColor.clear.cgColor
            layer?.borderWidth = isVoiceNote ? 1 : 0
            layer?.borderColor = isVoiceNote
                ? NSColor(srgbRed: 0.467, green: 0.651, blue: 0.349, alpha: 0.38).cgColor
                : NSColor.clear.cgColor

            stopButton.toolTip = isVoiceNote ? "Stop and preview voice note" : "Stop and insert into draft"
            stopButton.setAccessibilityLabel(stopButton.toolTip ?? "Stop")
            stopButton.setAccessibilityIdentifier("\(target.identifier)-stop")
            sendButton.toolTip = isPreview ? "Send voice note" : "Finish and send"
            sendButton.setAccessibilityLabel(sendButton.toolTip ?? "Send")
            sendButton.setAccessibilityIdentifier("\(target.identifier)-send")
            discard.setAccessibilityIdentifier("\(target.identifier)-discard")
            setAccessibilityIdentifier("\(target.identifier)-recording")
            setAccessibilityLabel(isPreview ? "Voice note preview" : isVoiceNote ? "Recording voice note" : "Dictating")
        }
    }
}

@MainActor private final class AppKitVoiceMeter: NSView {
    private var timer: Timer?
    var previewRecording: VoiceRecording?
    var onSeek: ((Double) -> Void)?
    isolated deinit { timer?.invalidate() }
    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); update() }
    func update() {
        let playing = previewRecording.map { VoiceMessagePlayer.shared.isPlayingLocal($0.fileURL) } ?? false
        let animating = window != nil && !CaperAccessibility.reduceMotion && (VoiceMessageRecorder.shared.phase == .recording || playing)
        if animating, timer == nil {
            timer = Timer.scheduledTimer(withTimeInterval: 1 / 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.needsDisplay = true }
            }
        } else if !animating { timer?.invalidate(); timer = nil }
        needsDisplay = true
    }
    override func mouseDown(with event: NSEvent) {
        guard previewRecording != nil, bounds.width > 1 else { super.mouseDown(with: event); return }
        let pt = convert(event.locationInWindow, from: nil)
        onSeek?(max(0, min(1, Double(pt.x / bounds.width))))
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        guard let cg = NSGraphicsContext.current?.cgContext else { return }
        if let preview = previewRecording {
            let progress = VoiceMessagePlayer.shared.localProgress(for: preview)
            VoiceStrataMeter.drawPreviewWave(
                in: cg,
                rect: bounds,
                waveform: preview.waveform,
                progress: progress,
                seed: VoiceMessageRecorder.shared.strataMeter.seed
            )
            return
        }
        let recorder = VoiceMessageRecorder.shared
        let scroll = CaperAccessibility.reduceMotion ? 0 : VoiceWaveform.scrollFraction(sinceLastBar: Date().timeIntervalSince(recorder.lastBarAt))
        let phase = CaperAccessibility.reduceMotion ? 0 : Date().timeIntervalSinceReferenceDate * 2.4
        recorder.strataMeter.draw(in: cg, rect: bounds, scrollFraction: scroll, phaseShift: phase)
    }
}
#elseif os(iOS)
import CoreText
import UIKit

/// The phone recorder:
/// - Dictation: `[Prismatic Multi-strata waveform] [■ Stop] [↑ Send]` inline with zero layout shift
/// - Voice note recording (`+ → Voice note`): botanical pill `[0:14] [Botanical Multi-strata waveform] [×] [■ Stop]`
/// - Voice note preview: botanical pill `[▶/❚❚] [Scrubbable bars] [0:14] [+ Resume] [×] [↑ Send]`
@MainActor final class UIKitVoiceControls: UIStackView {
    enum Kind { case microphone, bar, notice }
    private let session: NativeVoiceSession
    private let kind: Kind
    private let timer = UILabel()
    private let waveform = UIKitVoiceMeter()
    private var record: UIKitVoiceButton!
    private var playButton: UIButton!
    private var resumeButton: UIButton!
    private var discard: UIButton!
    private var stopButton: UIButton!
    private var sendButton: UIButton!
    private var active = false, generation = 0
    private var noticeKey: String?
    /// The microphone shook for this many nudges already.
    private var shook: Int?
    /// Kept for hosts; bar height stays fixed at 42pt (zero layout shift).
    var heightChanged: (() -> Void)?
    init(session: NativeVoiceSession, kind: Kind) {
        self.session = session; self.kind = kind; super.init(frame: .zero)
        axis = kind == .notice ? .vertical : .horizontal; alignment = kind == .notice ? .fill : .center
        spacing = kind == .notice ? 8 : 8
        record = UIKitVoiceButton(session: session)
        record.widthAnchor.constraint(equalToConstant: 36).isActive = true; record.heightAnchor.constraint(equalToConstant: 42).isActive = true

        playButton = Self.circleButton(symbol: "play.fill", size: 12,
                                       fg: UIColor(red: 0.035, green: 0.039, blue: 0.047, alpha: 1),
                                       bg: UIColor(red: 0.467, green: 0.651, blue: 0.349, alpha: 1), side: 28) { [session] in
            if let preview = VoiceMessageRecorder.shared.preview, preview.owner == session.current.owner {
                VoiceMessagePlayer.shared.toggleLocal(preview.recording)
            }
        }
        resumeButton = Self.circleButton(symbol: "plus", size: 13,
                                         fg: UIColor(red: 0.467, green: 0.651, blue: 0.349, alpha: 1),
                                         bg: UIColor(red: 0.388, green: 0.557, blue: 0.275, alpha: 0.18), side: 28) { [session] in
            session.resumePreview()
        }
        resumeButton.accessibilityLabel = "Resume recording"
        discard = Self.iconButton("x", size: 16, tint: UIColor(CaperTheme.muted), side: 28) { VoiceTarget.discardBar() }
        stopButton = Self.circleButton(symbol: "stop.fill", size: 11,
                                       fg: UIColor(CaperTheme.text),
                                       bg: UIColor(CaperTheme.raised), side: 30, bordered: true) { [session] in
            let dictating = VoiceMessageRecorder.shared.dictating
            session.finish(asVoice: !dictating, sendAfter: false)
        }
        sendButton = Self.circleButton(symbol: "arrow.up", size: 13,
                                       fg: UIColor(CaperTheme.onAction),
                                       bg: UIColor(CaperTheme.action), side: 30) { [session] in
            if VoiceMessageRecorder.shared.isPreviewing(session.current.owner) {
                session.sendPreview()
            } else {
                session.finish(asVoice: false, sendAfter: true)
            }
        }

        if kind == .microphone { addArrangedSubview(record) }
        if kind == .bar {
            let base = UIFont(name: "Figtree-SemiBold", size: 13) ?? .systemFont(ofSize: 13, weight: .semibold)
            timer.font = UIFont(descriptor: base.fontDescriptor.addingAttributes([.featureSettings: [[
                UIFontDescriptor.FeatureKey.type: kNumberSpacingType, UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
            ]]]), size: 13)
            timer.setContentHuggingPriority(.required, for: .horizontal)
            timer.setContentCompressionResistancePriority(.required, for: .horizontal)
            [playButton!, timer, waveform, resumeButton!, discard!, stopButton!, sendButton!].forEach(addArrangedSubview)
            isLayoutMarginsRelativeArrangement = true
            directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 6)
            waveform.heightAnchor.constraint(equalToConstant: 28).isActive = true
            waveform.widthAnchor.constraint(greaterThanOrEqualToConstant: 28).isActive = true
            waveform.onSeek = { [session] fraction in
                if let preview = VoiceMessageRecorder.shared.preview, preview.owner == session.current.owner {
                    VoiceMessagePlayer.shared.seekLocal(preview.recording, fraction: fraction)
                }
            }
        }
        render()
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func didMoveToWindow() {
        super.didMoveToWindow(); active = window != nil; generation += 1
        if active { observe(generation) } else if kind == .microphone { session.stop() }
    }
    private func observe(_ token: Int) {
        guard active, token == generation else { return }
        withObservationTracking { render() } onChange: { [weak self] in Task { @MainActor [weak self] in self?.observe(token) } }
    }
    func render() {
        session.synchronize()
        let target = session.current, recorder = VoiceMessageRecorder.shared
        if kind == .notice { renderNotice(target: target, recorder: recorder); return }
        record.render()
        let nudges = recorder.nudges[target.owner] ?? 0
        if kind == .microphone, nudges != shook {
            if shook != nil { CaperMotion.shake(layer) }
            shook = nudges
        }
        if kind == .bar {
            let preview = recorder.preview?.owner == target.owner ? recorder.preview?.recording : nil
            let isVoiceNote = preview != nil || !recorder.dictating
            let isPreview = preview != nil

            playButton.isHidden = !isPreview
            timer.isHidden = !isVoiceNote
            resumeButton.isHidden = !isPreview
            discard.isHidden = !isVoiceNote
            stopButton.isHidden = isPreview
            sendButton.isHidden = isVoiceNote && !isPreview

            if let preview {
                let playing = VoiceMessagePlayer.shared.isPlayingLocal(preview.fileURL)
                let sym = UIImage(systemName: playing ? "pause.fill" : "play.fill", withConfiguration: UIImage.SymbolConfiguration(pointSize: 12, weight: .bold))
                var cfg = playButton.configuration; cfg?.image = sym; playButton.configuration = cfg
                playButton.accessibilityLabel = playing ? "Pause preview" : "Play preview"
                timer.text = VoiceDuration.format(ms: preview.durationMs)
                timer.textColor = UIColor(CaperTheme.muted)
                waveform.previewRecording = preview
            } else {
                timer.text = VoiceDuration.format(ms: recorder.elapsedMs)
                timer.textColor = UIColor(red: 0.467, green: 0.651, blue: 0.349, alpha: 1)
                waveform.previewRecording = nil
            }
            waveform.update()

            if isVoiceNote && !isPreview {
                var cfg = stopButton.configuration
                cfg?.baseBackgroundColor = UIColor(red: 0.467, green: 0.651, blue: 0.349, alpha: 1)
                cfg?.baseForegroundColor = UIColor(red: 0.035, green: 0.039, blue: 0.047, alpha: 1)
                cfg?.background.strokeWidth = 0
                stopButton.configuration = cfg
            } else {
                var cfg = stopButton.configuration
                cfg?.baseBackgroundColor = UIColor(CaperTheme.raised)
                cfg?.baseForegroundColor = UIColor(CaperTheme.text)
                cfg?.background.strokeColor = UIColor(CaperTheme.border)
                cfg?.background.strokeWidth = 1
                stopButton.configuration = cfg
            }

            layer.cornerRadius = isVoiceNote ? 18 : 0
            backgroundColor = isVoiceNote ? UIColor(red: 0.388, green: 0.557, blue: 0.275, alpha: 0.14) : .clear
            layer.borderWidth = isVoiceNote ? 1 : 0
            layer.borderColor = isVoiceNote ? UIColor(red: 0.467, green: 0.651, blue: 0.349, alpha: 0.38).cgColor : UIColor.clear.cgColor

            discard.accessibilityIdentifier = "\(target.identifier)-discard"
            discard.accessibilityLabel = VoiceMessage.discardLabel
            stopButton.accessibilityIdentifier = "\(target.identifier)-stop"
            stopButton.accessibilityLabel = isVoiceNote ? "Stop and preview voice note" : "Stop and insert into draft"
            sendButton.accessibilityIdentifier = "\(target.identifier)-send"
            sendButton.accessibilityLabel = isPreview ? "Send voice note" : "Finish and send"
            accessibilityIdentifier = "\(target.identifier)-recording"
            accessibilityLabel = isPreview ? "Voice note preview" : isVoiceNote ? "Recording voice note" : "Dictating"
        }
    }

    private static func circleButton(symbol: String, size: CGFloat, fg: UIColor, bg: UIColor, side: CGFloat, bordered: Bool = false, action: @escaping () -> Void) -> UIButton {
        var config = UIButton.Configuration.filled()
        config.image = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: size, weight: .bold))
        config.baseBackgroundColor = bg
        config.baseForegroundColor = fg
        config.cornerStyle = .capsule
        config.contentInsets = .zero
        if bordered { config.background.strokeColor = UIColor(CaperTheme.border); config.background.strokeWidth = 1 }
        let button = UIButton(configuration: config, primaryAction: UIAction { _ in action() })
        button.widthAnchor.constraint(equalToConstant: side).isActive = true
        button.heightAnchor.constraint(equalToConstant: side).isActive = true
        return button
    }

    private func renderNotice(target: VoiceTarget, recorder: VoiceMessageRecorder) {
        let holding = recorder.isRecording(target.owner) && recorder.holding
        let key = "\(target.owner)|\(holding)|\(recorder.notice(for: target.owner) ?? "")|\(recorder.dictation?.recording.fileURL.absoluteString ?? "")|\(recorder.dictation?.error ?? "")"
        guard key != noticeKey else { return }; noticeKey = key
        arrangedSubviews.forEach { removeArrangedSubview($0); $0.removeFromSuperview() }
        if holding {
            let hint = Self.text(VoiceMessage.releaseHint(sendsOnStop: VoiceMessageSettings.shared.sendOnStop), size: 12, weight: "Figtree-Bold", color: UIColor(CaperTheme.muted))
            hint.textAlignment = .center; hint.isAccessibilityElement = false
            addArrangedSubview(hint)
        }
        if let text = recorder.notice(for: target.owner) {
            let label = Self.text(text, size: 12, color: UIColor(CaperTheme.error)); label.accessibilityIdentifier = "\(target.identifier)-notice"; addArrangedSubview(label)
        }
        // While transcribing the microphone spins instead: the audio is already sent.
        if let dictation = recorder.dictation, dictation.target.owner == target.owner, dictation.error != nil {
            addArrangedSubview(failedCard(dictation, identifier: target.identifier, recorder: recorder))
        }
        isHidden = arrangedSubviews.isEmpty
    }

    /// `(!) Couldn’t insert your words / <reason>` over
    /// `[≋ Keep as voice note] [↻ Retry]  [trash]`. Keeping the recording is
    /// the chalk primary; Retry and Discard stay neutral.
    private func failedCard(_ dictation: VoiceDictation, identifier: String, recorder: VoiceMessageRecorder) -> UIView {
        let badge = UIView(); badge.backgroundColor = UIColor(CaperTheme.error).withAlphaComponent(0.14); badge.layer.cornerRadius = 15
        let mark = UIImageView(image: UIImage(systemName: "exclamationmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .bold)))
        mark.tintColor = UIColor(CaperTheme.error); mark.translatesAutoresizingMaskIntoConstraints = false
        badge.addSubview(mark); badge.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            badge.widthAnchor.constraint(equalToConstant: 30), badge.heightAnchor.constraint(equalToConstant: 30),
            mark.centerXAnchor.constraint(equalTo: badge.centerXAnchor), mark.centerYAnchor.constraint(equalTo: badge.centerYAnchor),
        ])
        let title = Self.text("Couldn’t insert your words", size: 13, weight: "Figtree-Bold", color: UIColor(CaperTheme.text))
        let reason = Self.text(dictation.error ?? "", size: 12, color: UIColor(CaperTheme.muted))
        let words = UIStackView(arrangedSubviews: [title, reason]); words.axis = .vertical; words.spacing = 2
        words.isAccessibilityElement = true; words.accessibilityLabel = VoiceMessage.dictationFailed(dictation.error ?? "")
        words.accessibilityIdentifier = "\(identifier)-dictation-failed"
        let header = UIStackView(arrangedSubviews: [badge, words]); header.spacing = 10; header.alignment = .center

        var buttons: [UIView] = []
        if dictation.target.enabled {
            let keep = Self.pill(VoiceMessageSettings.shared.sendOnStop ? "Send as voice note" : "Keep as voice note", icon: "audio-lines", primary: true) {
                recorder.dictation = nil; Task { await VoiceTarget.keep(dictation.recording, for: dictation.target) }
            }
            keep.accessibilityIdentifier = "\(identifier)-keep"; buttons.append(keep)
        }
        let retry = Self.pill("Retry", icon: "rotate-ccw") { VoiceTarget.transcribe(dictation.recording, for: dictation.target) }
        retry.accessibilityIdentifier = "\(identifier)-retry"; buttons.append(retry)
        let discard = Self.iconButton("trash-2", size: 16, tint: UIColor(CaperTheme.muted), side: 36, bordered: true) { VoiceTarget.dropDictation() }
        discard.accessibilityLabel = "Discard"; discard.accessibilityIdentifier = "\(identifier)-discard-dictation"
        let spacer = UIView(); spacer.setContentHuggingPriority(.fittingSizeLevel, for: .horizontal)
        let actions = UIStackView(arrangedSubviews: buttons + [spacer, discard]); actions.spacing = 8; actions.alignment = .center
        // At accessibility text sizes the actions stack instead of clipping.
        if traitCollection.preferredContentSizeCategory.isAccessibilityCategory { actions.axis = .vertical; actions.alignment = .leading; spacer.isHidden = true }

        let body = UIStackView(arrangedSubviews: [header, actions]); body.axis = .vertical; body.spacing = 12
        return Self.card(body)
    }

    /// Raised, 16pt concentric corners and a hairline, as the composer's other cards.
    private static func card(_ content: UIView) -> UIView {
        let card = UIView()
        card.backgroundColor = UIColor(CaperTheme.raised); card.layer.cornerRadius = CaperTheme.Radius.card
        card.layer.borderWidth = 1; card.layer.borderColor = UIColor(CaperTheme.borderSubtle).cgColor
        content.translatesAutoresizingMaskIntoConstraints = false; card.addSubview(content)
        NSLayoutConstraint.activate([
            content.topAnchor.constraint(equalTo: card.topAnchor, constant: 12),
            content.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -12),
            content.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 12),
            content.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -12),
        ])
        return card
    }

    /// A Lucide icon from CaperIcons.xcassets, which the Xcode app ships in its
    /// main bundle (SwiftPM builds keep it in the package bundle).
    nonisolated static func icon(_ name: String, size: CGFloat) -> UIImage? {
        guard let image = UIImage(named: "caper-\(name)") ?? UIImage(named: "caper-\(name)", in: caperResourceBundle, compatibleWith: nil) else { return nil }
        return UIGraphicsImageRenderer(size: CGSize(width: size, height: size)).image { _ in
            image.draw(in: CGRect(x: 0, y: 0, width: size, height: size))
        }.withRenderingMode(.alwaysTemplate)
    }

    private static func text(_ text: String, size: CGFloat, weight: String = "Figtree-Regular", color: UIColor) -> UILabel {
        let label = UILabel(); label.text = text; label.numberOfLines = 0
        label.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: weight, size: size) ?? .systemFont(ofSize: size))
        label.adjustsFontForContentSizeCategory = true
        label.textColor = color
        return label
    }

    /// A capsule: chalk with obsidian ink when primary, otherwise a hairline
    /// over the raised surface. The recording bar's own pill keeps a fixed
    /// size so the 42pt bar never grows.
    private static func pill(_ title: String, icon: String? = nil, primary: Bool = false, height: CGFloat = 36, scaled: Bool = true,
                             action: @escaping () -> Void) -> UIButton {
        var config = UIButton.Configuration.plain()
        config.title = title; config.cornerStyle = .capsule
        if let icon { config.image = Self.icon(icon, size: 14); config.imagePadding = 6 }
        config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: icon == nil ? 14 : 12, bottom: 0, trailing: 14)
        config.titleLineBreakMode = .byTruncatingTail
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var attributes = incoming
            let font = UIFont(name: "Figtree-Bold", size: 13) ?? .systemFont(ofSize: 13, weight: .bold)
            attributes.font = scaled ? UIFontMetrics(forTextStyle: .body).scaledFont(for: font) : font
            return attributes
        }
        let button = UIButton(configuration: config, primaryAction: UIAction { _ in action() })
        button.configurationUpdateHandler = { button in
            guard var config = button.configuration else { return }
            let pressed = button.isHighlighted
            if primary {
                config.background.backgroundColor = UIColor(pressed ? CaperTheme.actionPress : CaperTheme.action)
                config.baseForegroundColor = UIColor(CaperTheme.onAction)
                config.background.strokeWidth = 0
            } else {
                config.background.backgroundColor = pressed ? CaperTheme.hoverWash : UIColor(CaperTheme.raised)
                config.baseForegroundColor = UIColor(button.isEnabled ? CaperTheme.text : CaperTheme.muted)
                config.background.strokeColor = UIColor(CaperTheme.border); config.background.strokeWidth = 1
            }
            button.configuration = config
        }
        button.heightAnchor.constraint(greaterThanOrEqualToConstant: height).isActive = true
        if !scaled { button.heightAnchor.constraint(equalToConstant: height).isActive = true }
        return button
    }

    private static func iconButton(_ icon: String, size: CGFloat, tint: UIColor, side: CGFloat = 36, bordered: Bool = false,
                                   action: @escaping () -> Void) -> UIButton {
        var config = UIButton.Configuration.plain()
        config.image = Self.icon(icon, size: size); config.cornerStyle = .capsule
        config.contentInsets = .zero
        let button = UIButton(configuration: config, primaryAction: UIAction { _ in action() })
        button.configurationUpdateHandler = { button in
            guard var config = button.configuration else { return }
            config.baseForegroundColor = button.isHighlighted ? UIColor(CaperTheme.text) : tint
            config.background.backgroundColor = button.isHighlighted ? CaperTheme.hoverWash : bordered ? UIColor(CaperTheme.raised) : .clear
            config.background.strokeColor = bordered ? UIColor(CaperTheme.border) : .clear; config.background.strokeWidth = bordered ? 1 : 0
            button.configuration = config
        }
        button.widthAnchor.constraint(equalToConstant: side).isActive = true; button.heightAnchor.constraint(equalToConstant: side).isActive = true
        return button
    }
}

/// The composer's microphone: tap to dictate, hold for a voice message,
/// slide up to lock. Held, it is a live green circle under the finger with
/// Plain microphone tap button for inline dictation (no hold-to-record, no pulsing ring).
@MainActor private final class UIKitVoiceButton: UIButton {
    private let session: NativeVoiceSession
    private let glyph = UIImageView()
    private let spinner = UIActivityIndicatorView(style: .medium)
    private static let microphone = UIKitVoiceControls.icon("mic", size: 18)

    init(session: NativeVoiceSession) {
        self.session = session; super.init(frame: .zero)
        glyph.contentMode = .center; glyph.isUserInteractionEnabled = false
        glyph.translatesAutoresizingMaskIntoConstraints = false; addSubview(glyph)
        spinner.hidesWhenStopped = true; spinner.isUserInteractionEnabled = false
        spinner.translatesAutoresizingMaskIntoConstraints = false; addSubview(spinner)
        NSLayoutConstraint.activate([
            glyph.centerXAnchor.constraint(equalTo: centerXAnchor), glyph.centerYAnchor.constraint(equalTo: centerYAnchor),
            spinner.centerXAnchor.constraint(equalTo: centerXAnchor), spinner.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        addAction(UIAction { [weak self] _ in
            guard let self else { return }
            if VoiceMessageRecorder.shared.isActive(self.session.current.owner) {
                self.session.finish(sendAfter: false)
            } else {
                self.session.begin(handsFree: true)
            }
        }, for: .touchUpInside)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func didMoveToWindow() { super.didMoveToWindow(); if window == nil { session.stop() } }
    func render() {
        let recorder = VoiceMessageRecorder.shared, target = session.current
        let recording = recorder.isActive(target.owner)
        let transcribing = recorder.dictation.map { $0.target.owner == target.owner && $0.error == nil } ?? false
        let showSpinner = transcribing && (recorder.dictationStartedAt.map { Date().timeIntervalSince($0) >= 0.25 } ?? false)
        isEnabled = recording || session.enabled
        alpha = isEnabled || showSpinner ? 1 : 0.45
        glyph.image = showSpinner ? nil : Self.microphone?.withTintColor(UIColor(CaperTheme.muted), renderingMode: .alwaysOriginal)
        spinner.color = UIColor(CaperTheme.muted)
        if showSpinner { spinner.startAnimating() } else { spinner.stopAnimating() }
        accessibilityLabel = showSpinner ? VoiceMessage.transcribing : target.dictates ? VoiceMessage.dictateLabel : VoiceMessage.recordLabel
        accessibilityIdentifier = "\(target.identifier)-record"
        accessibilityHint = target.enabled ? "" : target.unavailableReason
    }
}

@MainActor private final class UIKitVoiceMeter: UIView {
    private var timer: Timer?
    var previewRecording: VoiceRecording?
    var onSeek: ((Double) -> Void)?
    override init(frame: CGRect) {
        super.init(frame: frame); isOpaque = false; isAccessibilityElement = false
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(handleTap(_:))))
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate() }
    override func didMoveToWindow() { super.didMoveToWindow(); update() }
    @objc private func handleTap(_ tap: UITapGestureRecognizer) {
        guard previewRecording != nil, bounds.width > 1 else { return }
        let x = tap.location(in: self).x
        onSeek?(max(0, min(1, Double(x / bounds.width))))
        setNeedsDisplay()
    }
    func update() {
        let playing = previewRecording.map { VoiceMessagePlayer.shared.isPlayingLocal($0.fileURL) } ?? false
        let animating = window != nil && !CaperAccessibility.reduceMotion && (VoiceMessageRecorder.shared.phase == .recording || playing)
        if animating, timer == nil {
            timer = Timer.scheduledTimer(withTimeInterval: 1 / 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.setNeedsDisplay() }
            }
        } else if !animating { timer?.invalidate(); timer = nil }
        setNeedsDisplay()
    }
    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        if let preview = previewRecording {
            let progress = VoiceMessagePlayer.shared.localProgress(for: preview)
            VoiceStrataMeter.drawPreviewWave(
                in: cg,
                rect: bounds,
                waveform: preview.waveform,
                progress: progress,
                seed: VoiceMessageRecorder.shared.strataMeter.seed
            )
            return
        }
        let recorder = VoiceMessageRecorder.shared
        let scroll = CaperAccessibility.reduceMotion ? 0 : VoiceWaveform.scrollFraction(sinceLastBar: Date().timeIntervalSince(recorder.lastBarAt))
        let phase = CaperAccessibility.reduceMotion ? 0 : Date().timeIntervalSinceReferenceDate * 2.4
        recorder.strataMeter.draw(in: cg, rect: bounds, scrollFraction: scroll, phaseShift: phase)
    }
}
#endif
