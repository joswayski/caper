import Foundation
import Observation
import QuartzCore

@MainActor @Observable final class NativeAudioTest {
    let voice: VoiceClient
    #if os(macOS)
    let microphone = MacMicrophoneTest()
    #else
    let microphone = IOSMicrophoneTest()
    #endif
    let speaker = SpeakerTest()
    private var starting: Task<Void, Never>?
    private(set) var preparing = false
    private var phase: VoiceClient.Phase
    var routeError: String?
    /// Which version is selected for unified waveform preview & playback.
    var playbackEnhanced = false
    let recordedPreview = CaperRuntime.isAudioPreview("audio-recorded")

    init(voice: VoiceClient) {
        self.voice = voice
        phase = voice.phase
    }

    var canRecord: Bool {
        !recordedPreview && !preparing && (microphone.recording || [.idle, .failed, .connected].contains(voice.phase))
    }

    static func formatClock(_ seconds: Double) -> String {
        let whole = max(0, Int(seconds.rounded()))
        return String(format: "%d:%02d", whole / 60, whole % 60)
    }

    var activeWaveform: [UInt8] {
        let waves = playbackEnhanced ? microphone.enhancedWaveform : microphone.naturalWaveform
        if !waves.isEmpty { return waves }
        if recordedPreview {
            return (0..<64).map { idx in
                let t = Double(idx) / 63.0
                let v = 0.25 + 0.55 * abs(sin(t * .pi * 3.2 + (playbackEnhanced ? 0.8 : 0.0)))
                return UInt8(min(255, max(12, Int(v * 220))))
            }
        }
        return []
    }

    func sync() {
        if phase != voice.phase {
            phase = voice.phase
            if phase != .idle && phase != .failed { microphone.close() }
        }
        if let playing = microphone.playing, playing != playbackEnhanced {
            playbackEnhanced = playing
        }
        speaker.setGain(voice.outputGain)
    }

    func record() {
        guard canRecord else { return }
        if microphone.recording { microphone.stopRecording(); return }
        preparing = true
        starting = Task { [weak self, microphone, voice] in
            await microphone.start(voice: voice)
            guard !Task.isCancelled else { microphone.close(); return }
            self?.preparing = false
            self?.starting = nil
        }
    }

    func togglePlay() {
        guard !recordedPreview, microphone.hasRecording, !microphone.recording else { return }
        if microphone.playing != nil {
            microphone.stopPlayback()
        } else {
            microphone.play(enhanced: playbackEnhanced, from: 0)
        }
    }

    func selectPlaybackMode(enhanced: Bool) {
        playbackEnhanced = enhanced
        guard !recordedPreview, microphone.hasRecording, !microphone.recording else { return }
        if microphone.playing != nil {
            let progress = microphone.playbackProgress
            microphone.play(enhanced: enhanced, from: progress >= 0.98 ? 0 : progress)
        }
    }

    func seek(to fraction: Double) {
        guard !recordedPreview, microphone.hasRecording, !microphone.recording else { return }
        let clamped = min(0.99, max(0.0, fraction))
        microphone.play(enhanced: playbackEnhanced, from: clamped)
    }

    func close() {
        starting?.cancel()
        starting = nil
        preparing = false
        microphone.close()
        speaker.stop()
    }

    #if os(macOS)
    func select(_ id: String, input: Bool) {
        if input {
            if !microphone.recording && !preparing { microphone.stopPlayback() }
            routeError = voice.selectInput(id) ? nil : "Could not switch microphone. The previous route is still selected."
        } else {
            speaker.stop()
            routeError = voice.selectOutput(id) ? nil : "Could not switch output. The previous route is still selected."
        }
    }
    #endif
}

#if os(macOS)
import AppKit

/// Unified Multi-strata waveform canvas shared by live recording and
/// Natural/Enhanced scrubbable playback.
@MainActor final class AppKitAudioStudioWave: NSView {
    private var meter = VoiceStrataMeter(theme: .prismatic)
    private var lastSampleAt = Date()
    private var wasRecording = false
    var recording = false
    var waveform: [UInt8] = []
    var progress: Double = 0
    var canSeek = false
    var onSeek: ((Double) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.borderWidth = 1
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 56).isActive = true
        setAccessibilityElement(true)
        setAccessibilityRole(.levelIndicator)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func tick(recording: Bool, rawLevel: Float, waveform: [UInt8], progress: Double, canSeek: Bool) {
        if recording && !wasRecording {
            meter.reset(theme: .prismatic)
        }
        let cursorChanged = (self.canSeek != canSeek) || (self.recording != recording)
        wasRecording = recording
        self.recording = recording
        self.waveform = waveform
        self.progress = progress
        self.canSeek = canSeek
        if recording {
            meter.sample(VoiceWaveform.level(rms: rawLevel))
            lastSampleAt = Date()
        }
        if cursorChanged {
            window?.invalidateCursorRects(for: self)
        }
        layer?.backgroundColor = AppKitKit.composer.cgColor
        layer?.borderColor = AppKitKit.border.cgColor
        setAccessibilityLabel(recording ? "Received microphone level" : canSeek ? "Recorded audio waveform" : "Microphone level inactive")
        needsDisplay = true
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        if canSeek && !recording {
            addCursorRect(bounds, cursor: .pointingHand)
        }
    }

    private func seekFraction(for event: NSEvent) -> Double {
        let pt = convert(event.locationInWindow, from: nil)
        let inset = bounds.insetBy(dx: 8, dy: 4)
        let width = max(1, inset.width)
        return max(0, min(0.99, Double((pt.x - inset.minX) / width)))
    }

    override func mouseDown(with event: NSEvent) {
        guard canSeek, !recording, bounds.width > 1 else { super.mouseDown(with: event); return }
        onSeek?(seekFraction(for: event))
    }

    override func mouseDragged(with event: NSEvent) {
        guard canSeek, !recording, bounds.width > 1 else { super.mouseDragged(with: event); return }
        onSeek?(seekFraction(for: event))
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard let cg = NSGraphicsContext.current?.cgContext else { return }
        let inset = bounds.insetBy(dx: 8, dy: 4)
        if recording {
            let scroll = CaperAccessibility.reduceMotion ? 0 : VoiceWaveform.scrollFraction(sinceLastBar: Date().timeIntervalSince(lastSampleAt))
            let phase = CaperAccessibility.reduceMotion ? 0 : Date().timeIntervalSinceReferenceDate * 2.4
            meter.draw(in: cg, rect: inset, scrollFraction: scroll, phaseShift: phase)
        } else if !waveform.isEmpty {
            VoiceStrataMeter.drawPreviewWave(in: cg, rect: inset, waveform: waveform, progress: progress)
        } else {
            cg.saveGState()
            cg.setStrokeColor(AppKitKit.border.cgColor)
            cg.setLineWidth(1.5)
            cg.setLineCap(.round)
            cg.move(to: CGPoint(x: inset.minX, y: inset.midY))
            cg.addLine(to: CGPoint(x: inset.maxX, y: inset.midY))
            cg.strokePath()
            cg.restoreGState()
        }
    }
}

/// Reusable unified Voice & audio panel embedded inside Settings → Voice & audio
/// and hosted by the standalone Audio test dialog when opened from a call.
@MainActor final class AppKitAudioStudioView: NSView, NSPopoverDelegate {
    let state: NativeAudioTest
    private let debugEnabled: Bool
    private let observation = AppKitObservation()
    private lazy var input = AppKitKitButton("") { [weak self] in self?.choose(input: true) }
    private lazy var output = AppKitKitButton("") { [weak self] in self?.choose(input: false) }
    private lazy var refreshBtn = AppKitKitButton("Refresh devices", icon: "arrow.clockwise") { [weak self] in
        guard let self else { return }
        Task { [state = self.state] in await state.voice.refreshAudioDevices() }
    }
    private let inputGain = AppKitCaperSlider(value: 100, minValue: 0, maxValue: 200, defaultValue: 100)
    private let outputGain = AppKitCaperSlider(value: 100, minValue: 0, maxValue: 200, defaultValue: 100)
    private let strength = AppKitCaperSlider(value: 25, minValue: 0, maxValue: 100, defaultValue: 25)
    private let inputLabel = AppKitKit.label("", size: 12)
    private let outputLabel = AppKitKit.label("", size: 12)
    private let strengthLabel = AppKitKit.label("", size: 12)
    private let status = AppKitKit.label("", size: 12, color: AppKitKit.error)
    private let elapsed = AppKitKit.label("", size: 12, color: AppKitKit.muted)
    private var record: AppKitKitButton!
    private var speaker: AppKitKitButton!
    private var playToggle: AppKitKitButton!
    private var naturalMode: AppKitKitButton!
    private var enhancedMode: AppKitKitButton!
    private let playbackRow = NSStackView()
    private let waveView = AppKitAudioStudioWave()
    private let diagnostics = AppKitKit.label("", size: 11)
    private var showDiagnostics = false
    private var timer: Timer?
    private var picker: NSPopover?

    var hasOpenPopover: Bool { picker?.isShown == true }

    init(voice: VoiceClient, debugEnabled: Bool) {
        state = NativeAudioTest(voice: voice)
        self.debugEnabled = debugEnabled
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        input.setAccessibilityIdentifier("audio-input-device")
        output.setAccessibilityIdentifier("audio-output-device")
        inputGain.setAccessibilityLabel("Input volume")
        inputGain.setAccessibilityIdentifier("settings-input-volume")
        inputGain.onChange = { [weak self] next in
            self?.state.voice.setInputGain(Int(next.rounded()))
        }
        outputGain.setAccessibilityLabel("Output volume")
        outputGain.setAccessibilityIdentifier("settings-output-volume")
        outputGain.onChange = { [weak self] next in
            self?.state.voice.setOutputGain(Int(next.rounded()))
        }
        strength.setAccessibilityLabel("Voice processing")
        strength.onChange = { [weak self] next in
            self?.state.voice.setVoiceProcessingStrength(Int(next.rounded()))
        }

        speaker = AppKitKitButton("Test speakers") { [state] in state.speaker.toggle(voice: voice) }
        speaker.setAccessibilityIdentifier("speaker-test")
        record = AppKitKitButton("Test microphone", kind: .primary) { [state] in state.record() }
        record.setAccessibilityIdentifier("local-mic-test")

        playToggle = AppKitKitButton("Play", icon: "play.fill") { [state] in state.togglePlay() }
        playToggle.setAccessibilityIdentifier("mic-playback-toggle")
        naturalMode = AppKitKitButton("Natural") { [state] in state.selectPlaybackMode(enhanced: false) }
        naturalMode.setAccessibilityLabel("Play natural")
        enhancedMode = AppKitKitButton("Enhanced") { [state] in state.selectPlaybackMode(enhanced: true) }
        enhancedMode.setAccessibilityLabel("Play enhanced")

        playbackRow.orientation = .horizontal
        playbackRow.spacing = 8
        playbackRow.alignment = .centerY
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for v in [playToggle!, spacer, naturalMode!, enhancedMode!] { playbackRow.addArrangedSubview(v) }
        playbackRow.setAccessibilityElement(true)
        playbackRow.setAccessibilityRole(.group)
        playbackRow.setAccessibilityLabel("Recorded samples")

        waveView.onSeek = { [state] fraction in state.seek(to: fraction) }

        let mic = AppKitSettingsDialog.group([input, inputLabel, inputGain], label: "Microphone", spacing: 10)
        let out = AppKitSettingsDialog.group([output, outputLabel, outputGain, speaker], label: "Speaker", spacing: 10)
        let columns = NSStackView(views: [mic, out])
        columns.orientation = .horizontal
        columns.alignment = .top
        columns.spacing = 16
        columns.distribution = .fillEqually

        let headerRow = NSStackView(views: [AppKitSettingsDialog.heading("Test your microphone"), NSView(), elapsed])
        headerRow.orientation = .horizontal
        headerRow.alignment = .centerY

        let fixture = AppKitSettingsDialog.note("TEST FIXTURE — completed local recording layout only; no microphone or playback.")
        fixture.isHidden = !state.recordedPreview

        var rows: [NSView] = [
            columns,
            refreshBtn,
            AppKitKit.divider(),
            headerRow,
            AppKitSettingsDialog.note("Record a short clip to compare natural and enhanced audio on the same waveform."),
            strengthLabel,
            strength,
            waveView,
            record,
            playbackRow,
            fixture,
            status,
        ]
        if debugEnabled {
            diagnostics.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
            diagnostics.isSelectable = true
            let diagToggle = AppKitKitButton("Audio diagnostics") { [weak self] in
                self?.showDiagnostics.toggle()
                self?.render()
            }
            let copyDiag = AppKitKitButton("Copy diagnostics", icon: "doc.on.doc") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(NativeAudioReport.processing(voice), forType: .string)
            }
            let diagRow = NSStackView(views: [diagToggle, copyDiag])
            diagRow.orientation = .horizontal
            diagRow.spacing = 8
            rows += [AppKitKit.divider(), diagRow, diagnostics]
        }

        let stack = AppKitKit.stack(rows, spacing: 12)
        for v in stack.arrangedSubviews where !(v is NSButton) {
            AppKitKit.fillWidth(v, of: stack)
        }
        AppKitKit.fillWidth(playbackRow, of: stack)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate(); state.close() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        timer?.invalidate()
        timer = nil
        if window != nil {
            observation.start(reading: { [weak self] in self?.render() }, apply: { _ in })
            Task { [state] in await state.voice.refreshAudioDevices() }
            syncTimer()
        } else {
            stop()
        }
    }

    func stop() {
        observation.stop()
        timer?.invalidate()
        timer = nil
        state.close()
        picker?.close()
        picker = nil
    }

    private func syncTimer() {
        let needed = window != nil && (state.microphone.recording || state.microphone.playing != nil || showDiagnostics)
        if needed {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.tick() }
                }
            }
        } else {
            timer?.invalidate()
            timer = nil
        }
    }

    private func render() {
        state.sync()
        let voice = state.voice
        let mic = state.microphone
        for (button, isInput, label) in [(input, true, "Microphone"), (output, false, "Speaker")] {
            let id = voice.chosenDeviceRow(input: isInput)
            let row = voice.deviceRows(input: isInput).first { $0.id == id }
            button.title = row.map { $0.isDefault ? "\($0.name) · Default" : $0.name } ?? "Device unavailable"
            button.setAccessibilityLabel(label)
            button.setAccessibilityValue(button.title)
            button.setAccessibilityHelp("Opens device choices")
        }
        input.isEnabled = !mic.recording && !state.preparing
        output.isEnabled = !mic.recording && !state.preparing
        refreshBtn.isEnabled = !mic.recording && !state.preparing
        inputGain.value = Double(voice.inputGain)
        outputGain.value = Double(voice.outputGain)
        strength.value = Double(voice.voiceProcessingStrength)
        inputLabel.stringValue = "Microphone volume · \(voice.inputGain)%"
        outputLabel.stringValue = "Speaker volume · \(voice.outputGain)%"
        strengthLabel.stringValue = "Voice enhancement · \(voice.voiceProcessingStrength)%"
        strength.isEnabled = !mic.recording
        speaker.title = state.speaker.playing ? "Stop speaker test" : "Test speakers"
        speaker.setAccessibilityValue(state.speaker.playing ? "Playing" : "")
        record.title = mic.recording ? "Stop recording" : state.preparing ? "Preparing…" : mic.hasRecording ? "Record again" : "Test microphone"
        record.isEnabled = state.canRecord

        let hasClip = mic.hasRecording || state.recordedPreview
        playbackRow.isHidden = !hasClip || mic.recording
        playToggle.isEnabled = !state.recordedPreview
        playToggle.title = mic.playing != nil ? "Stop" : "Play"
        playToggle.setAccessibilityLabel(mic.playing != nil ? "Stop playback" : "Play")
        naturalMode.isEnabled = !state.recordedPreview
        enhancedMode.isEnabled = !state.recordedPreview
        naturalMode.showsSelection = !state.playbackEnhanced
        enhancedMode.showsSelection = state.playbackEnhanced

        status.stringValue = [
            state.routeError,
            mic.error,
            state.speaker.error,
            mic.silent ? "No audio detected. Check your microphone and try again." : nil,
        ].compactMap { $0 }.joined(separator: "\n")
        status.isHidden = status.stringValue.isEmpty
        diagnostics.isHidden = !showDiagnostics
        syncTimer()
        tick()
    }

    private func tick() {
        let mic = state.microphone
        if let started = mic.startedAt {
            elapsed.stringValue = String(format: "Recording… %.1fs", min(30, Date().timeIntervalSince(started)))
        } else if mic.hasRecording && mic.duration > 0 {
            let total = NativeAudioTest.formatClock(mic.duration)
            if mic.playing != nil {
                let current = NativeAudioTest.formatClock(mic.playbackProgress * mic.duration)
                elapsed.stringValue = "\(current) / \(total)"
            } else {
                elapsed.stringValue = total
            }
        } else {
            elapsed.stringValue = ""
        }
        elapsed.isHidden = elapsed.stringValue.isEmpty
        waveView.tick(
            recording: mic.recording,
            rawLevel: mic.level,
            waveform: state.activeWaveform,
            progress: mic.playbackProgress,
            canSeek: !state.recordedPreview && mic.hasRecording
        )
        if showDiagnostics {
            diagnostics.stringValue = "Local diagnostics only. Nothing is uploaded.\n\(state.voice.noiseSuppressionStatus)\n\(NativeAudioReport.processing(state.voice))"
        }
    }

    private func choose(input: Bool) {
        guard picker == nil else { return }
        let rows = state.voice.deviceRows(input: input)
        let selection = state.voice.chosenDeviceRow(input: input)
        let popover = NSPopover()
        picker = popover
        popover.behavior = .transient
        popover.delegate = self
        let controller = NSViewController()
        let body = AppKitKit.stack([], spacing: 4)
        let close = AppKitKitButton("Close device picker") { [weak popover] in popover?.performClose(nil) }
        close.keyEquivalent = "\u{1b}"
        body.addArrangedSubview(close)
        for row in rows {
            let id = row.id
            let name = row.isDefault ? "\(row.name) · Default" : row.name
            let button = AppKitKitButton(name) { [weak self, weak popover] in
                self?.state.select(id, input: input)
                popover?.performClose(nil)
            }
            button.minimumHeight = 44
            button.alignment = .left
            button.setAccessibilityValue(id == selection ? "Selected" : "Not selected")
            body.addArrangedSubview(button)
            AppKitKit.fillWidth(button, of: body)
        }
        controller.view = appKitKitScroll(body, insets: NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16))
        popover.contentViewController = controller
        popover.contentSize = NSSize(width: 320, height: min(380, 32 + 48 * CGFloat(rows.count + 1)))
        let anchor = input ? self.input : output
        popover.show(relativeTo: anchor.bounds, of: anchor, preferredEdge: .maxY)
        controller.view.window?.makeFirstResponder(close)
    }

    func popoverDidClose(_ notification: Notification) { picker = nil }
}

@MainActor final class AppKitAudioTest: AppKitSettingsDialog {
    private let studio: AppKitAudioStudioView
    override var dismissDisabled: Bool { studio.hasOpenPopover }

    init(voice: VoiceClient, debugEnabled: Bool, close: @escaping () -> Void) {
        studio = AppKitAudioStudioView(voice: voice, debugEnabled: debugEnabled)
        super.init(
            title: "Voice & audio",
            detail: "Only you can hear audio tests.",
            closeLabel: "Close audio settings",
            identifier: "audio-preferences-sheet",
            close: close
        )
        header.close.setAccessibilityIdentifier("close-audio-preferences")
        subviews.compactMap { $0 as? NSScrollView }.first?.setAccessibilityIdentifier("audio-preferences-controls")
        setRows([studio])
        preferHeight(650)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { studio.stop() }
}
#elseif os(iOS)
import UIKit
import MediaPlayer

/// Unified Multi-strata waveform view for iOS live recording and scrubbable playback.
@MainActor final class UIKitAudioStudioWave: UIView {
    private var meter = VoiceStrataMeter(theme: .prismatic)
    private var lastSampleAt = Date()
    private var wasRecording = false
    var recording = false
    var waveform: [UInt8] = []
    var progress: Double = 0
    var canSeek = false
    var onSeek: ((Double) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        layer.cornerRadius = CaperTheme.Radius.control
        layer.borderWidth = 1
        isAccessibilityElement = true
        heightAnchor.constraint(equalToConstant: 56).isActive = true
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(handleTap(_:))))
        addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:))))
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func seekFraction(at x: CGFloat) -> Double {
        let inset = bounds.insetBy(dx: 8, dy: 4)
        let width = max(1, inset.width)
        return max(0, min(0.99, Double((x - inset.minX) / width)))
    }

    @objc private func handleTap(_ tap: UITapGestureRecognizer) {
        guard canSeek, !recording, bounds.width > 1 else { return }
        onSeek?(seekFraction(at: tap.location(in: self).x))
    }

    @objc private func handlePan(_ pan: UIPanGestureRecognizer) {
        guard canSeek, !recording, bounds.width > 1 else { return }
        if pan.state == .began || pan.state == .changed || pan.state == .ended {
            onSeek?(seekFraction(at: pan.location(in: self).x))
        }
    }

    func tick(recording: Bool, rawLevel: Float, waveform: [UInt8], progress: Double, canSeek: Bool) {
        if recording && !wasRecording {
            meter.reset(theme: .prismatic)
        }
        wasRecording = recording
        self.recording = recording
        self.waveform = waveform
        self.progress = progress
        self.canSeek = canSeek
        if recording {
            meter.sample(VoiceWaveform.level(rms: rawLevel))
            lastSampleAt = Date()
        }
        backgroundColor = UIColor(CaperTheme.composer)
        layer.borderColor = UIColor(CaperTheme.border).cgColor
        accessibilityLabel = recording ? "Received microphone level" : canSeek ? "Recorded audio waveform" : "Microphone level inactive"
        setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let inset = bounds.insetBy(dx: 8, dy: 4)
        if recording {
            let scroll = CaperAccessibility.reduceMotion ? 0 : VoiceWaveform.scrollFraction(sinceLastBar: Date().timeIntervalSince(lastSampleAt))
            let phase = CaperAccessibility.reduceMotion ? 0 : Date().timeIntervalSinceReferenceDate * 2.4
            meter.draw(in: cg, rect: inset, scrollFraction: scroll, phaseShift: phase)
        } else if !waveform.isEmpty {
            VoiceStrataMeter.drawPreviewWave(in: cg, rect: inset, waveform: waveform, progress: progress)
        } else {
            cg.saveGState()
            cg.setStrokeColor(UIColor(CaperTheme.border).cgColor)
            cg.setLineWidth(1.5)
            cg.setLineCap(.round)
            cg.move(to: CGPoint(x: inset.minX, y: inset.midY))
            cg.addLine(to: CGPoint(x: inset.maxX, y: inset.midY))
            cg.strokePath()
            cg.restoreGState()
        }
    }
}

@MainActor final class UIKitAudioTest: UIKitMessageDialog {
    private let state: NativeAudioTest
    private let debugEnabled: Bool
    private let inputGain = UISlider(), outputGain = UISlider(), strength = UISlider()
    private let inputLabel = UIKitMessageDialog.label(""), outputLabel = UIKitMessageDialog.label(""), strengthLabel = UIKitMessageDialog.label("")
    private let inputRoute = UIKitMessageDialog.label(""), outputRoute = UIKitMessageDialog.label("")
    private let status = UIKitMessageDialog.label("", error: true), elapsed = UIKitMessageDialog.label(""), diagnostics = UIKitMessageDialog.label("")
    private let waveView = UIKitAudioStudioWave()
    private let playbackRow = UIStackView()
    private var record: UIButton!, speaker: UIButton!, playToggle: UIButton!
    private let modeControl = UISegmentedControl(items: ["Natural", "Enhanced"])
    private var timer: Timer?
    private var showDiagnostics = false

    init(voice: VoiceClient, debugEnabled: Bool, close: @escaping () -> Void) {
        state = NativeAudioTest(voice: voice)
        self.debugEnabled = debugEnabled
        super.init(title: "Voice & audio", closeLabel: "Close audio settings", close: close)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate(); state.close() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.accessibilityIdentifier = "audio-preferences-sheet"
        body.superview?.accessibilityIdentifier = "audio-preferences-controls"
        for (slider, label, tag) in [(inputGain, "Input volume", 0), (outputGain, "Output volume", 1), (strength, "Voice processing", 2)] {
            slider.minimumValue = 0
            slider.maximumValue = tag == 2 ? 100 : 200
            slider.tag = tag
            slider.tintColor = UIColor(CaperTheme.terracottaBright)
            slider.accessibilityLabel = label
            slider.addTarget(self, action: #selector(gainChanged(_:)), for: .valueChanged)
            slider.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        }
        let route = MPVolumeView()
        route.showsVolumeSlider = false
        route.tintColor = UIColor(CaperTheme.text)
        route.accessibilityLabel = "Choose system audio route"
        route.accessibilityIdentifier = "system-audio-route-picker"
        route.widthAnchor.constraint(equalToConstant: 44).isActive = true
        route.heightAnchor.constraint(equalToConstant: 44).isActive = true
        let output = UIStackView(arrangedSubviews: [outputRoute, route])
        output.spacing = 8

        record = Self.button("Test microphone", primary: true) { [state] in state.record() }
        record.accessibilityIdentifier = "local-mic-test"
        speaker = Self.button("Test speakers") { [state] in state.speaker.toggle(voice: state.voice) }
        speaker.accessibilityIdentifier = "speaker-test"
        playToggle = Self.button("Play", icon: "play.fill") { [state] in state.togglePlay() }
        playToggle.accessibilityIdentifier = "mic-playback-toggle"

        modeControl.selectedSegmentIndex = 0
        modeControl.addTarget(self, action: #selector(modeChanged(_:)), for: .valueChanged)
        playbackRow.axis = .horizontal
        playbackRow.spacing = 10
        playbackRow.alignment = .center
        playbackRow.addArrangedSubview(playToggle)
        playbackRow.addArrangedSubview(modeControl)
        playbackRow.accessibilityLabel = "Recorded samples"

        waveView.onSeek = { [state] fraction in state.seek(to: fraction) }

        let fixture = Self.label("TEST FIXTURE — completed local recording layout only; no microphone or playback.")
        fixture.isHidden = !state.recordedPreview

        let micHeader = UIStackView(arrangedSubviews: [Self.label("Test your microphone", size: 14, bold: true), UIView(), elapsed])
        micHeader.axis = .horizontal
        micHeader.alignment = .center
        micHeader.spacing = 8

        [
            Self.label("Only you can hear audio tests."),
            inputRoute,
            Self.label("Microphone follows the system audio route."),
            inputLabel, inputGain,
            output, outputLabel, outputGain, speaker!,
            micHeader,
            Self.label("Record a short clip to compare natural and enhanced audio on the same waveform."),
            strengthLabel, strength,
            waveView,
            record!,
            playbackRow,
            fixture,
            status,
        ].forEach(body.addArrangedSubview)

        if debugEnabled {
            body.addArrangedSubview(Self.button("Audio diagnostics") { [weak self] in self?.showDiagnostics.toggle(); self?.render() })
            body.addArrangedSubview(diagnostics)
            body.addArrangedSubview(Self.button("Copy diagnostics", icon: "doc.on.doc") { [state] in
                UIPasteboard.general.string = NativeAudioReport.processing(state.voice)
            })
        }
        observe()
        Task { [state] in await state.voice.refreshAudioDevices() }
    }

    private var visible = false
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        visible = true
        syncTimer()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        visible = false
        timer?.invalidate()
        timer = nil
    }

    private func syncTimer() {
        let needed = visible && (state.microphone.recording || state.microphone.playing != nil || showDiagnostics)
        if needed {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.tick() }
                }
            }
        } else {
            timer?.invalidate()
            timer = nil
        }
    }

    override func stop() {
        super.stop()
        visible = false
        timer?.invalidate()
        timer = nil
        state.close()
    }

    override func render() {
        state.sync()
        let voice = state.voice
        let mic = state.microphone
        inputRoute.text = voice.availableInputs.first { $0.id == voice.selectedInputID }?.name ?? "System default"
        outputRoute.text = voice.availableOutputs.first { $0.id == voice.selectedOutputID }?.name ?? "System default"
        inputGain.value = Float(voice.inputGain)
        outputGain.value = Float(voice.outputGain)
        strength.value = Float(voice.voiceProcessingStrength)
        for slider in [inputGain, outputGain, strength] { slider.accessibilityValue = "\(Int(slider.value))%" }
        inputLabel.text = "Microphone volume · \(voice.inputGain)%"
        outputLabel.text = "Speaker volume · \(voice.outputGain)%"
        strengthLabel.text = "Voice enhancement · \(voice.voiceProcessingStrength)%"
        strength.isEnabled = !mic.recording
        speaker.configuration?.title = state.speaker.playing ? "Stop speaker test" : "Test speakers"
        speaker.accessibilityValue = state.speaker.playing ? "Playing" : ""
        record.configuration?.title = mic.recording ? "Stop recording" : state.preparing ? "Preparing…" : mic.hasRecording ? "Record again" : "Test microphone"
        record.isEnabled = state.canRecord

        let hasClip = mic.hasRecording || state.recordedPreview
        playbackRow.isHidden = !hasClip || mic.recording
        playToggle.isEnabled = !state.recordedPreview
        playToggle.configuration?.title = mic.playing != nil ? "Stop" : "Play"
        playToggle.accessibilityLabel = mic.playing != nil ? "Stop playback" : "Play"
        modeControl.isEnabled = !state.recordedPreview
        modeControl.selectedSegmentIndex = state.playbackEnhanced ? 1 : 0

        status.text = [
            state.routeError,
            mic.error,
            state.speaker.error,
            mic.silent ? "No audio detected. Check your microphone and try again." : nil,
        ].compactMap { $0 }.joined(separator: "\n")
        status.isHidden = status.text?.isEmpty != false
        diagnostics.isHidden = !showDiagnostics
        syncTimer()
        tick()
        parent?.view.setNeedsLayout()
    }

    private func tick() {
        let mic = state.microphone
        if let started = mic.startedAt {
            elapsed.text = String(format: "Recording… %.1fs", min(30, Date().timeIntervalSince(started)))
        } else if mic.hasRecording && mic.duration > 0 {
            let total = NativeAudioTest.formatClock(mic.duration)
            if mic.playing != nil {
                let current = NativeAudioTest.formatClock(mic.playbackProgress * mic.duration)
                elapsed.text = "\(current) / \(total)"
            } else {
                elapsed.text = total
            }
        } else {
            elapsed.text = nil
        }
        elapsed.isHidden = elapsed.text == nil
        waveView.tick(
            recording: mic.recording,
            rawLevel: mic.level,
            waveform: state.activeWaveform,
            progress: mic.playbackProgress,
            canSeek: !state.recordedPreview && mic.hasRecording
        )
        if showDiagnostics {
            diagnostics.text = "Local diagnostics only. Nothing is uploaded.\n\(state.voice.noiseSuppressionStatus)\n\(NativeAudioReport.processing(state.voice))"
        }
    }

    @objc private func gainChanged(_ slider: UISlider) {
        let value = Int(slider.value.rounded())
        if slider.tag == 0 { state.voice.setInputGain(value) }
        else if slider.tag == 1 { state.voice.setOutputGain(value) }
        else { state.voice.setVoiceProcessingStrength(value) }
    }

    @objc private func modeChanged(_ control: UISegmentedControl) {
        state.selectPlaybackMode(enhanced: control.selectedSegmentIndex == 1)
    }
}
#endif
