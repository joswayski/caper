import SwiftUI

// Voice message UI (the shared voice-message contract): the composer's microphone,
// recording bar and staged voice chip, and the inline player with its transcript.

// MARK: Message

/// A `voice: true` attachment: an eggshell play button, the note's waveform
/// (played bars in the text colour, tap or drag to seek) and its time, with
/// the transcript beneath. Regular audio files keep `AttachmentAudioView`.
struct VoiceMessageView: View {
    let attachment: ChatAttachment
    let chat: ChatModel?
    @State private var waveformWidth: CGFloat = 0
    private var player: VoiceMessagePlayer { .shared }
    private static let width: CGFloat = 320

    var body: some View {
        let playing = player.isPlaying(attachment)
        let elapsed = player.elapsed(for: attachment)
        let label = VoiceDuration.playerLabel(durationMs: attachment.durationMs, elapsedMs: elapsed)
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                VoicePlayButton(playing: playing, size: 32) { player.toggle(attachment, chat: chat) }
                VoiceProgressWaveform(attachment: attachment, height: 28)
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { waveformWidth = $0 }
                    #if os(iOS)
                    // Tap to seek; horizontal drags scrub while vertical ones keep scrolling the timeline.
                    .onTapGesture(coordinateSpace: .local) { location in seek(to: location.x) }
                    .simultaneousGesture(DragGesture(minimumDistance: 8).onChanged { value in
                        guard abs(value.translation.width) > abs(value.translation.height) else { return }
                        seek(to: value.location.x)
                    })
                    #else
                    .gesture(DragGesture(minimumDistance: 0).onChanged { value in seek(to: value.location.x) })
                    #endif
                    .accessibilityElement()
                    .accessibilityLabel("Voice message position")
                    .accessibilityValue("\(VoiceDuration.format(ms: elapsed ?? 0)) of \(VoiceDuration.format(ms: attachment.durationMs ?? 0))")
                    .accessibilityAdjustableAction { direction in
                        let progress = VoicePlaybackPosition.progress(elapsedMs: elapsed ?? 0, durationMs: attachment.durationMs)
                        player.seek(attachment, chat: chat, fraction: progress + (direction == .increment ? 0.1 : -0.1))
                    }
                Text(label).font(CaperTheme.font(12)).monospacedDigit().foregroundStyle(CaperTheme.muted)
                    .fixedSize()
                    .accessibilityLabel(elapsed == nil ? "Duration \(label)" : "\(label) remaining")
                Menu {
                    ForEach(VoiceMessagePlayer.playbackSpeeds, id: \.self) { rate in
                        Button {
                            player.setPlaybackSpeed(rate)
                        } label: {
                            if abs(player.playbackSpeed - rate) < 0.01 {
                                Label(VoiceMessagePlayer.speedLabel(for: rate), systemImage: "checkmark")
                            } else {
                                Text(VoiceMessagePlayer.speedLabel(for: rate))
                            }
                        }
                    }
                } label: {
                    Text(player.playbackSpeedLabel)
                        .font(CaperTheme.font(11, weight: .semibold)).monospacedDigit()
                        .foregroundStyle(CaperTheme.muted)
                        .frame(width: 44, height: 22)
                        .overlay(Capsule().stroke(CaperTheme.border))
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .fixedSize()
                .modifier(ControlPointer())
                .help("Playback speed")
                .accessibilityLabel("Playback speed \(player.playbackSpeedLabel)")
            }
            .padding(.leading, 8).padding(.trailing, 12).padding(.vertical, 6)
            .frame(maxWidth: Self.width, alignment: .leading)
            .background(CaperTheme.surface)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border))
            VoiceTranscriptView(transcript: attachment.transcript)
                .frame(maxWidth: Self.width, alignment: .leading)
        }
        .frame(maxWidth: Self.width, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("voice-message-\(attachment.id)")
    }

    /// Tap or drag across the waveform to move the playhead.
    private func seek(to x: CGFloat) {
        let fraction = VoicePlaybackPosition.fraction(x: Double(x), width: Double(waveformWidth))
        player.seek(attachment, chat: chat, fraction: fraction)
    }
}

/// The eggshell circular play/pause button of the player and the staged chip.
struct VoicePlayButton: View {
    let playing: Bool
    var size: CGFloat = 32
    let action: () -> Void

    var body: some View {
        Button(action: SwipeTapGuard.unlessSwiping(action)) {
            Image(systemName: playing ? "pause.fill" : "play.fill")
                .font(.system(size: size * 0.4, weight: .bold)).foregroundStyle(CaperTheme.onAction)
                .frame(width: size, height: size).background(Circle().fill(CaperTheme.action))
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                #endif
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(ControlPointer())
        .accessibilityLabel(playing ? "Pause voice message" : "Play voice message")
    }
}

/// The note's waveform with its played portion, redrawn every display frame
/// while it plays so the playhead moves smoothly (the boundary bar fills
/// partly); otherwise drawn once.
struct VoiceProgressWaveform: View {
    let attachment: ChatAttachment
    var height: CGFloat = 28
    private var player: VoiceMessagePlayer { .shared }

    var body: some View {
        let playing = player.isPlaying(attachment)
        let elapsed = player.elapsed(for: attachment)
        TimelineView(.animation(paused: !playing)) { _ in
            let now = playing ? player.preciseElapsedMs(for: attachment) ?? elapsed : elapsed
            VoiceWaveformBars(source: .waveform(attachment.waveformBytes),
                              playedFraction: VoicePlaybackPosition.progress(elapsedMs: now ?? 0, durationMs: attachment.durationMs))
        }
        .frame(height: height)
    }
}

/// Multi-strata prismatic waveform for sent voice messages and inline voice-note previews.
struct VoiceWaveformBars: View {
    enum Source: Equatable {
        /// A sent note's waveform bytes (nil: flat line), linearly resampled to fit.
        case waveform([UInt8]?)
    }
    let source: Source
    var playedFraction: Double = 0
    var seed: VoiceStrataSeed? = nil
    var barWidth: CGFloat = 3
    var gap: CGFloat = 2
    var minimumHeight: CGFloat = 3
    var played = CaperTheme.text
    var unplayed = CaperTheme.muted.opacity(0.45)

    var body: some View {
        Canvas { context, size in
            switch source {
            case .waveform(let bytes):
                context.withCGContext { cg in
                    VoiceStrataMeter.drawPreviewWave(
                        in: cg,
                        rect: CGRect(origin: .zero, size: size),
                        waveform: bytes,
                        progress: playedFraction,
                        seed: seed
                    )
                }
            }
        }
        .clipped()
        .accessibilityHidden(true)
    }
}

/// Slack-style transcript under the player: three lines then "View
/// transcript"; "Transcribing…" (breathing) while pending; nothing when
/// failed, absent, unknown or empty. The text is selectable.
struct VoiceTranscriptView: View {
    let transcript: VoiceTranscript?
    @State private var expanded = false
    @State private var fullHeight: CGFloat = 0
    @State private var collapsedHeight: CGFloat = 0

    var body: some View {
        switch transcript?.display ?? .hidden {
        case .hidden:
            EmptyView()
        case .pending:
            VoiceTranscriptPending()
        case .text(let text):
            VStack(alignment: .leading, spacing: 4) {
                Text(text)
                    .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                    .lineLimit(expanded ? nil : VoiceTranscript.clampedLines)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: {
                        if !expanded { collapsedHeight = $0 }
                    }
                    .background {
                        // The unclamped height, to know whether three lines hide anything.
                        Text(text).font(CaperTheme.font(13)).lineLimit(nil)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .hidden().accessibilityHidden(true)
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fullHeight = $0 }
                    }
                    // Rebuild the selectable text when its line limit changes, so
                    // its drawing and the stack's measured height change together.
                    .id(expanded)
                    .transition(.identity)
                    .accessibilityIdentifier("voice-transcript-text")
                if expanded || fullHeight > collapsedHeight + 1 {
                    Button(expanded ? VoiceTranscript.collapseLabel : VoiceTranscript.expandLabel) {
                        // Text, toggle and timeline must relayout in one step,
                        // without crossfading the old and new text layouts.
                        var transaction = Transaction(animation: nil)
                        transaction.disablesAnimations = true
                        withTransaction(transaction) { expanded.toggle() }
                    }
                        .buttonStyle(.plain)
                        .font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text)
                        .modifier(ControlPointer())
                        #if os(iOS)
                        .frame(minHeight: 32, alignment: .leading)
                        #endif
                        .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                }
            }
            .modifier(VoiceTranscriptRule())
            // Keep the parent's identifier on the group, rather than replacing
            // the selectable text and toggle's identifiers on macOS 15.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("voice-transcript")
        }
    }
}

/// "Transcribing…" breathes until the transcript replaces it: its opacity
/// eases in and out between 1 and 0.4, one cycle every 2 seconds. Reduce
/// Motion keeps it still. Only the label fades, not the rule beside it.
private struct VoiceTranscriptPending: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dimmed = false

    var body: some View {
        Text(VoiceTranscript.pendingLabel)
            .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            .opacity(dimmed && !reduceMotion ? VoiceTranscript.pendingBreathOpacity : 1)
            .modifier(VoiceTranscriptRule())
            .onAppear(perform: breathe)
            // A lazy timeline row that scrolls away drops its animation; start over when it returns.
            .onDisappear(perform: rest)
            .onChange(of: reduceMotion) { reduceMotion ? rest() : breathe() }
            .accessibilityIdentifier("voice-transcript-pending")
    }

    private func breathe() {
        guard !reduceMotion, !dimmed else { return }
        withAnimation(.easeInOut(duration: VoiceTranscript.pendingBreathSeconds / 2).repeatForever(autoreverses: true)) {
            dimmed = true
        }
    }

    private func rest() {
        var still = Transaction(animation: nil)
        still.disablesAnimations = true
        withTransaction(still) { dimmed = false }
    }
}

private struct VoiceTranscriptRule: ViewModifier {
    func body(content: Content) -> some View {
        content.padding(.leading, 10).padding(.vertical, 2)
            .overlay(alignment: .leading) { Rectangle().fill(CaperTheme.border).frame(width: 2) }
            .padding(.leading, 4)
    }
}

// MARK: Composer

/// Where a composer's voice message goes: the open conversation's channel or
/// thread composer, or a profile card's DM. A stopped recording is staged
/// in that composer by default (`stage`), or sent on its own with the
/// "Send voice messages as soon as I stop recording" setting (`send`).
/// Every microphone, bar and notice is built from one of these.
struct VoiceTarget {
    let owner: VoiceComposerID
    /// The microphone can start a recording now.
    let enabled: Bool
    /// Why it can't (the Mac's tooltip; VoiceOver's hint).
    let unavailableReason: String
    /// Prefix for the accessibility identifiers ("composer-voice-record", …).
    let identifier: String
    let send: @MainActor (VoiceRecording) async -> Void
    let stage: @MainActor (VoiceRecording) -> Void
    /// Dictation: the recording's words (`POST /api/dictation`), and putting
    /// them in the draft at its caret (false when the draft would be too long).
    /// Without both, a tap or click records a voice message.
    var transcribe: (@MainActor (VoiceRecording) async throws -> String)? = nil
    var insert: (@MainActor (String) -> Bool)? = nil
    /// Sends the composer's draft immediately after dictation inserts words (`↑`).
    var sendDraft: (@MainActor () -> Void)? = nil
    /// Live dictation's socket (`/api/dictation/live`): streamed silently while dictating.
    var liveDictation: (@Sendable () async -> (any GatewaySocket)?)? = nil
    /// Embedded native composers can disappear before the start task runs.
    var isCurrent: (@MainActor () -> Bool)? = nil

    var dictates: Bool { transcribe != nil && insert != nil }

    @MainActor static func chat(_ chat: ChatModel, inThread: Bool, controller: ComposerAutocompleteController? = nil) -> VoiceTarget {
        let sendsOnStop = VoiceMessageSettings.shared.sendOnStop
        let reason: String
        if !chat.canAttach { reason = chat.attachUnavailableReason }
        else if chat.attachmentFiles(inThread: inThread).contains(where: \.isVoice) { reason = VoiceMessage.oneVoicePerMessage }
        else if sendsOnStop { reason = "Send or dismiss the pending message first." }
        else { reason = "You can attach up to \(AttachmentPolicy.maxAttachments) files." }
        var transcribe: (@MainActor (VoiceRecording) async throws -> String)?
        var insert: (@MainActor (String) -> Bool)?
        var liveDictation: (@Sendable () async -> (any GatewaySocket)?)?
        if let controller {
            transcribe = { recording in try await chat.dictate(recording) }
            insert = { words in controller.dictateAction?(words) ?? false }
            liveDictation = chat.liveDictation
        }
        return VoiceTarget(owner: VoiceComposerID(chat: chat, inThread: inThread),
                           enabled: sendsOnStop ? chat.canRecordVoice(inThread: inThread) : chat.canStageVoice(inThread: inThread),
                           unavailableReason: reason,
                           identifier: inThread ? "thread-voice" : "composer-voice",
                           send: { await chat.sendVoice($0, inThread: inThread) },
                           stage: { chat.stageVoice($0, inThread: inThread) },
                           transcribe: transcribe, insert: insert,
                           sendDraft: { Task { await chat.send(inThread: inThread) } },
                           liveDictation: liveDictation)
    }

    /// Stops recording: dictation transcribes into the draft (and sends when `sendAfter`
    /// is true); a voice note either sends right away (`sendAfter`) or moves into preview.
    @MainActor static func finish(_ target: VoiceTarget, asVoice: Bool = false, sendAfter: Bool = false) async {
        let recorder = VoiceMessageRecorder.shared
        let dictating = recorder.dictating && !asVoice && target.dictates
        guard recorder.isRecording(target.owner), let finished = await recorder.finish(keepingLive: dictating) else { return }
        if dictating {
            transcribe(finished.recording, for: target, live: finished.live, sendAfter: sendAfter)
        } else if sendAfter {
            await target.send(finished.recording)
        } else {
            recorder.preview = (target.owner, target, finished.recording)
        }
    }

    @MainActor static func keep(_ recording: VoiceRecording, for target: VoiceTarget) async {
        switch VoiceMessage.finish(sendsOnStop: VoiceMessageSettings.shared.sendOnStop) {
        case .send: await target.send(recording)
        case .stage: target.stage(recording)
        }
    }

    /// Inserts the live words (`live`, when they come back) or else the
    /// recording's (`POST /api/dictation`, as Retry always does); a failure
    /// keeps the audio for Retry or "Keep as voice note". No words heard
    /// just shakes the microphone.
    @MainActor static func transcribe(_ recording: VoiceRecording, for target: VoiceTarget, live: LiveDictation? = nil, sendAfter: Bool = false) {
        guard let transcribe = target.transcribe, let insert = target.insert else {
            live?.close(); VoiceMessageRecorder.shared.finishing = nil; return
        }
        let recorder = VoiceMessageRecorder.shared
        recorder.dictation?.task?.cancel()
        recorder.dictationStartedAt = Date()
        let fail = { (reason: String) in
            guard recorder.dictation?.recording == recording else { return }
            recorder.dictationStartedAt = nil
            recorder.dictation = VoiceDictation(target: target, recording: recording, error: reason)
        }
        var dictation = VoiceDictation(target: target, recording: recording)
        dictation.task = Task { @MainActor in
            do {
                // Cancelling (Discard) closes the socket and ends the wait.
                let spoken = await live?.result()
                guard !Task.isCancelled, recorder.dictation?.recording == recording else { return }
                let words: String
                if let spoken {
                    // Nothing was uploaded: a composer that has moved on drops them, as its transcribe would.
                    guard target.isCurrent?() != false else { VoiceTarget.dropDictation(); return }
                    words = spoken
                } else {
                    words = try await transcribe(recording)
                }
                guard !Task.isCancelled, recorder.dictation?.recording == recording else { return }
                if words.isEmpty {
                    recorder.dictation = nil
                    recorder.dictationStartedAt = nil
                    AttachmentStaging.remove(recording.fileURL)
                    recorder.nudge(target.owner)
                } else if insert(words) {
                    recorder.dictation = nil
                    recorder.dictationStartedAt = nil
                    AttachmentStaging.remove(recording.fileURL)
                    if sendAfter { target.sendDraft?() }
                } else { fail("Messages must be 4,000 characters or fewer.") }
            } catch {
                guard !Task.isCancelled else { return }
                fail((error as? APIError)?.message ?? VoiceMessage.dictationError(status: nil))
            }
        }
        recorder.dictation = dictation
    }

    /// The recording bar's Discard (or Escape): cancels recording, preview, or finishing dictation.
    @MainActor static func discardBar() {
        let recorder = VoiceMessageRecorder.shared
        if let preview = recorder.preview {
            recorder.discardPreview(for: preview.owner)
        }
        if recorder.finishing != nil { dropDictation(); recorder.finishing = nil } else { recorder.cancel() }
    }

    /// Cancel (while transcribing) or Discard (after a failure): the audio goes.
    @MainActor static func dropDictation() {
        let recorder = VoiceMessageRecorder.shared
        guard let dictation = recorder.dictation else { return }
        dictation.task?.cancel()
        recorder.dictation = nil
        recorder.dictationStartedAt = nil
        AttachmentStaging.remove(dictation.recording.fileURL)
    }
}

/// The composer's microphone ("Dictate"), a tool button beside Emoji. A
/// click or tap dictates hands-free until Done: on the Mac the row becomes the
/// recording bar with Discard, "Voice note" and Done; on iPhone and iPad the
/// microphone itself becomes a pulsing terracotta Done and the keyboard
/// The composer's microphone ("Dictate"), a tool button beside Emoji.
/// A click or tap starts inline Multi-strata dictation; voice notes live in `+ → Voice note`.
struct VoiceRecordButton: View {
    let target: VoiceTarget
    var height: CGFloat = 42
    private var recorder: VoiceMessageRecorder { .shared }
    private var owner: VoiceComposerID { target.owner }

    init(target: VoiceTarget, height: CGFloat = 42) {
        self.target = target
        self.height = height
    }

    init(chat: ChatModel, inThread: Bool, height: CGFloat = 42, controller: ComposerAutocompleteController? = nil) {
        self.init(target: .chat(chat, inThread: inThread, controller: controller), height: height)
    }

    private var label: String { target.dictates ? VoiceMessage.dictateLabel : VoiceMessage.recordLabel }
    /// No new recording while this composer's last dictation is still transcribing or failed.
    private var enabled: Bool { target.enabled && recorder.dictation?.target.owner != owner }

    var body: some View {
        Button {
            if recorder.isActive(owner) { stop() } else { begin() }
        } label: {
            microphone
        }
        .buttonStyle(.plain)
        .disabled(!enabled && !recorder.isActive(owner))
        .opacity(enabled || recorder.isActive(owner) ? 1 : 0.45)
        .help(target.enabled ? label : target.unavailableReason)
        .accessibilityLabel(label)
        .accessibilityHint(target.enabled ? "" : target.unavailableReason)
        .accessibilityIdentifier("\(target.identifier)-record")
        .modifier(ControlPointer())
        .modifier(LimitNudge(nudges: CaperAccessibility.reduceMotion ? 0 : CGFloat(recorder.nudges[owner] ?? 0)))
        .animation(CaperAccessibility.reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.slow), value: recorder.nudges[owner] ?? 0)
        .modifier(VoiceRecordingLifetime(owner: owner))
    }

    /// The same plain tool-button treatment as Attach and Emoji.
    private var microphone: some View {
        CaperIcon(name: "mic", size: 18)
            .foregroundStyle(CaperTheme.muted)
            .frame(width: 36, height: height)
            .contentShape(Rectangle())
    }

    private func begin() {
        guard enabled else { return }
        let target = target
        Task {
            guard target.isCurrent?() != false else { return }
            await VoiceMessageRecorder.shared.start(for: target.owner, handsFree: true, dictating: target.dictates,
                                                    liveDictation: target.dictates ? target.liveDictation : nil) {
                Task { @MainActor in await VoiceTarget.finish(target) }
            }
        }
    }

    private func stop() {
        let target = target
        Task { await VoiceTarget.finish(target) }
    }
}

/// The Stop of a hands-free recording ("Stop recording"): a terracotta
/// square that pulses once a second while the microphone is live (still
/// under Reduce Motion).
struct VoiceStopButton: View {
    var height: CGFloat = 42
    var width: CGFloat = 36
    var square: CGFloat = 30
    /// Dictating: a check ("Done, insert text") instead of the square.
    var done = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: done ? "checkmark" : "stop.fill").font(.system(size: done ? 14 : 12, weight: .bold))
                .frame(width: square, height: square)
                .frame(width: width, height: height)
                .contentShape(Rectangle())
        }
        .buttonStyle(VoiceStopStyle(square: square))
        .help(done ? VoiceMessage.doneLabel : VoiceMessage.stopLabel)
        .accessibilityLabel(done ? VoiceMessage.doneLabel : VoiceMessage.stopLabel)
    }
}

/// Terracotta fill with a text-coloured glyph on the glyph's square only,
/// and a ring that grows and fades from it every second.
private struct VoiceStopStyle: ButtonStyle {
    let square: CGFloat
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(CaperTheme.text)
            .background {
                ZStack {
                    TimelineView(.animation(paused: reduceMotion)) { context in
                        let phase = reduceMotion ? 1 : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1)
                        let grow = 1 - pow(1 - phase, 3)
                        RoundedRectangle(cornerRadius: CaperTheme.Radius.control + 7 * grow)
                            .stroke(CaperTheme.terracottaBright.opacity(0.55 * (1 - grow)), lineWidth: 2)
                            .frame(width: square + 14 * grow, height: square + 14 * grow)
                    }
                    RoundedRectangle(cornerRadius: CaperTheme.Radius.control)
                        .fill(configuration.isPressed ? CaperTheme.terracotta : CaperTheme.terracottaBright)
                        .frame(width: square, height: square)
                }
            }
            .modifier(ControlPointer())
    }
}

/// Where a held microphone is, for `VoiceLockLayer`.
struct VoiceLockAnchorKey: PreferenceKey {
    static let defaultValue: Anchor<CGRect>? = nil
    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) { value = value ?? nextValue() }
}

/// Draws `VoiceLockHint` above a held microphone inside this view. Applied
/// outside the composer box, whose rounded clip would cut it off.
struct VoiceLockLayer: ViewModifier {
    private var recorder: VoiceMessageRecorder { .shared }

    func body(content: Content) -> some View {
        content.overlayPreferenceValue(VoiceLockAnchorKey.self) { anchor in
            GeometryReader { proxy in
                if let anchor {
                    let mic = proxy[anchor]
                    VoiceLockHint(progress: VoiceMessage.lockProgress(translation: recorder.lift))
                        .position(x: mic.midX, y: mic.minY - 8 - VoiceLockHint.height / 2)
                        .modifier(Entrance.anchored)
                }
            }
        }
    }
}

/// Above a held microphone: a lock with an arrow under it. Sliding up lifts
/// the lock toward the top and fades the arrow; reaching it locks the
/// recording hands-free.
struct VoiceLockHint: View {
    let progress: Double
    /// Two 14-point icons 8 apart with 10 points above and below.
    static let height: CGFloat = 56

    var body: some View {
        VStack(spacing: 8) {
            CaperIcon(name: "lock", size: 14).foregroundStyle(CaperTheme.text)
                .offset(y: -6 * progress)
            CaperIcon(name: "chevron-up", size: 14).foregroundStyle(CaperTheme.muted)
                .opacity(1 - progress)
        }
        .padding(.vertical, 10)
        .frame(width: 32, height: Self.height)
        .background(Capsule().fill(CaperTheme.raised))
        .overlay(Capsule().stroke(CaperTheme.border))
        .fixedSize()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// A recording ends with its composer: closing it, or opening another
/// conversation or thread in it, discards the recording.
private struct VoiceRecordingLifetime: ViewModifier {
    let owner: VoiceComposerID
    func body(content: Content) -> some View {
        content
            .onChange(of: owner) { old, _ in
                if VoiceMessageRecorder.shared.isActive(old) { VoiceMessageRecorder.shared.cancel() }
            }
            .onDisappear {
                if VoiceMessageRecorder.shared.isActive(owner) { VoiceMessageRecorder.shared.cancel() }
            }
    }
}

/// While this composer records, its row (on the Mac the whole row with
/// Send; on iPhone and iPad the field beside the microphone) is covered by
/// the recording bar. On the Mac it is also disabled, so typing and Return
/// can't reach the message field.
#if os(iOS)
struct VoiceComposerCover: ViewModifier {
    let target: VoiceTarget
    var height: CGFloat = 42
    /// Returns the keyboard to the message field once the bar closes (macOS).
    var restoreFocus: (() -> Void)? = nil
    private var recorder: VoiceMessageRecorder { .shared }

    init(target: VoiceTarget, height: CGFloat = 42, restoreFocus: (() -> Void)? = nil) {
        self.target = target; self.height = height; self.restoreFocus = restoreFocus
    }

    init(chat: ChatModel, inThread: Bool, height: CGFloat = 42, controller: ComposerAutocompleteController? = nil,
         restoreFocus: (() -> Void)? = nil) {
        self.init(target: .chat(chat, inThread: inThread, controller: controller), height: height, restoreFocus: restoreFocus)
    }

    func body(content: Content) -> some View {
        let shown = recorder.showsBar(target.owner)
        content
            .opacity(shown ? 0 : 1)
            .allowsHitTesting(!shown)
            .accessibilityHidden(shown)
            .overlay(alignment: .bottom) {
                if shown {
                    VoiceRecordingBar(target: target, height: height)
                }
            }
            .onChange(of: shown) { _, now in
                if !now { restoreFocus?() }
            }
    }
}
#endif

/// Full-width composer voice bar (replaces the composer pill in-place):
/// - Dictation: `[×] [Prismatic Multi-strata waveform] [■ Stop] [↑ Send]`
/// - Voice note recording: botanical pill `[×] [Live Multi-strata waveform] [■ Stop] [↑ Send]`
/// - Voice note preview: botanical pill `[×] [▶/❚❚] [Scrubbable waveform] [↑ Send]`
#if os(iOS)
struct VoiceRecordingBar: View {
    let target: VoiceTarget
    var height: CGFloat = 44
    var compact = false
    private var recorder: VoiceMessageRecorder { .shared }
    private var player: VoiceMessagePlayer { .shared }

    var body: some View {
        Group {
            if let preview = recorder.preview, preview.owner == target.owner {
                previewPill(preview.recording)
            } else if recorder.dictating {
                dictationBar
            } else {
                voiceNoteRecordingPill
            }
        }
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(recorder.isPreviewing(target.owner) ? "Voice note preview" : recorder.dictating ? "Dictating" : "Recording voice note")
        .accessibilityIdentifier("\(target.identifier)-recording")
    }

    private var dictationBar: some View {
        HStack(spacing: 8) {
            Button { recorder.cancel() } label: {
                CaperIcon(name: "x", size: 16).foregroundStyle(CaperTheme.muted)
                    .frame(width: 30, height: 30).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Cancel dictation")
            .accessibilityIdentifier("\(target.identifier)-discard")
            VoiceLiveBars()
            Button {
                let target = target
                Task { await VoiceTarget.finish(target, sendAfter: false) }
            } label: {
                Image(systemName: "stop.fill")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(CaperTheme.text)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(CaperTheme.raised))
                    .overlay(Circle().stroke(CaperTheme.border))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Stop and insert into draft")
            .accessibilityIdentifier("\(target.identifier)-stop")
            Button {
                let target = target
                Task { await VoiceTarget.finish(target, sendAfter: true) }
            } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(CaperTheme.onAction)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(CaperTheme.action))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Finish and send")
            .accessibilityIdentifier("\(target.identifier)-send")
        }
        .padding(.horizontal, 6)
        .background(CaperTheme.composer)
        .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer).stroke(CaperTheme.border))
    }

    private var voiceNoteRecordingPill: some View {
        HStack(spacing: 8) {
            Button { recorder.cancel() } label: {
                CaperIcon(name: "x", size: 16).foregroundStyle(CaperTheme.muted)
                    .frame(width: 30, height: 30).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(VoiceMessage.discardLabel)
            .accessibilityIdentifier("\(target.identifier)-discard")
            VoiceLiveBars()
            Button {
                let target = target
                Task { await VoiceTarget.finish(target, asVoice: true, sendAfter: false) }
            } label: {
                Image(systemName: "stop.fill")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(CaperTheme.text)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(CaperTheme.raised))
                    .overlay(Circle().stroke(CaperTheme.border))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Stop and preview voice note")
            .accessibilityIdentifier("\(target.identifier)-stop")
            Button {
                let target = target
                Task { await VoiceTarget.finish(target, asVoice: true, sendAfter: true) }
            } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(CaperTheme.onAction)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(CaperTheme.action))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Send voice note")
            .accessibilityIdentifier("\(target.identifier)-send")
        }
        .padding(.horizontal, 6)
        .background(Color(red: 0.388, green: 0.557, blue: 0.275).opacity(0.14))
        .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer).stroke(Color(red: 0.467, green: 0.651, blue: 0.349).opacity(0.38)))
    }

    private func previewPill(_ recording: VoiceRecording) -> some View {
        let playing = player.isPlayingLocal(recording.fileURL)
        return HStack(spacing: 8) {
            Button { recorder.discardPreview(for: target.owner) } label: {
                CaperIcon(name: "x", size: 16).foregroundStyle(CaperTheme.muted)
                    .frame(width: 30, height: 30).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(VoiceMessage.discardLabel)
            .accessibilityIdentifier("\(target.identifier)-discard")
            Button { player.toggleLocal(recording) } label: {
                Image(systemName: playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(Color(red: 0.035, green: 0.039, blue: 0.047))
                    .frame(width: 30, height: 30)
                    .background(Circle().fill(Color(red: 0.467, green: 0.651, blue: 0.349)))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(playing ? "Pause preview" : "Play preview")
            GeometryReader { geo in
                TimelineView(.animation(paused: !playing)) { _ in
                    let progress = player.localProgress(for: recording)
                    VoiceWaveformBars(source: .waveform(recording.waveform), playedFraction: progress,
                                      seed: recorder.strataMeter.seed)
                }
                .contentShape(Rectangle())
                .onTapGesture(coordinateSpace: .local) { location in
                    let fraction = max(0, min(1, Double(location.x) / max(1, Double(geo.size.width))))
                    player.seekLocal(recording, fraction: fraction)
                }
            }
            .frame(height: 26)
            Button { recorder.sendPreview(for: target.owner) } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(CaperTheme.onAction)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(CaperTheme.action))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Send voice note")
            .accessibilityIdentifier("\(target.identifier)-send")
        }
        .padding(.horizontal, 6)
        .background(Color(red: 0.388, green: 0.557, blue: 0.275).opacity(0.14))
        .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer).stroke(Color(red: 0.467, green: 0.651, blue: 0.349).opacity(0.38)))
    }
}
#endif

/// The words so far while dictating (`LiveDictationWords`): bottom-aligned
/// in at most three lines, so older lines leave through the faded top.
#if os(iOS)
struct VoiceLiveWords: View {
    let text: String
    let identifier: String
    private static let limit = ceil((UIFont(name: "Figtree-Regular", size: LiveDictationWords.size)
        ?? .systemFont(ofSize: LiveDictationWords.size)).lineHeight * CGFloat(LiveDictationWords.lines))

    var body: some View {
        Text(text)
            .font(CaperTheme.font(LiveDictationWords.size)).italic().foregroundStyle(CaperTheme.muted)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, maxHeight: Self.limit, alignment: .bottomLeading)
            .clipped()
            .padding(.horizontal, LiveDictationWords.inset).padding(.top, LiveDictationWords.top)
            .mask {
                VStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                        .frame(height: LiveDictationWords.fade)
                    Color.black
                }
            }
            .modifier(Entrance(animation: CaperMotion.easeOut(CaperMotion.fast)))
            .accessibilityLabel(text)
            .accessibilityAddTraits(.updatesFrequently)
            .accessibilityIdentifier(identifier)
    }
}
#endif

/// The recording dot (steady: Stop carries the pulse) and m:ss.
struct VoiceRecordingTimer: View {
    let elapsedMs: Int

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(CaperTheme.terracottaBright).frame(width: 8, height: 8)
            Text(VoiceDuration.format(ms: elapsedMs))
                .font(CaperTheme.font(13, weight: .medium)).monospacedDigit().foregroundStyle(CaperTheme.text)
        }
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Recording, \(VoiceDuration.format(ms: elapsedMs))")
    }
}

extension VoiceLiveMeter {
    /// The active theme's muted text (quiet bars) and text (loud ones).
    static var themeInks: (quiet: Ink, loud: Ink) {
        #if os(iOS)
        func ink(_ color: UIColor) -> Ink {
            var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
            color.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
            return (Double(red), Double(green), Double(blue))
        }
        return (ink(CaperTheme.UI.muted), ink(CaperTheme.UI.text))
        #else
        func ink(_ color: NSColor) -> Ink {
            let color = color.usingColorSpace(.sRGB) ?? color
            return (Double(color.redComponent), Double(color.greenComponent), Double(color.blueComponent))
        }
        return (ink(CaperThemeStore.mutedColor), ink(CaperThemeStore.textColor))
        #endif
    }
}

/// Multi-strata Signal Drift waveform rendered at display refresh rate via CoreGraphics.
struct VoiceLiveBars: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var recorder: VoiceMessageRecorder { .shared }

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { context in
            let scroll = reduceMotion ? 0 : VoiceWaveform.scrollFraction(sinceLastBar: context.date.timeIntervalSince(recorder.lastBarAt))
            let phase = reduceMotion ? 0 : context.date.timeIntervalSinceReferenceDate * 2.4
            Canvas { graphics, size in
                graphics.withCGContext { cg in
                    recorder.strataMeter.draw(in: cg, rect: CGRect(origin: .zero, size: size), scrollFraction: scroll, phaseShift: phase)
                }
            }
        }
        .frame(height: 28)
        .frame(maxWidth: .infinity)
        .clipped()
        .accessibilityHidden(true)
    }
}

/// Shown from Send until the composer's staged files have uploaded and the message goes.
struct UploadWaitNotice: View {
    let chat: ChatModel
    let inThread: Bool

    var body: some View {
        if chat.uploadWaiting(inThread: inThread) {
            Text("Uploading… Your message sends when every file is ready.")
                .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(inThread ? "thread-upload-wait" : "composer-upload-wait")
        }
    }
}

/// The microphone's inline message for one composer (denied permission, a
/// failed recording), and on touch devices the release hint above a held
/// recording.
struct VoiceComposerNotice: View {
    let owner: VoiceComposerID
    let identifier: String
    private var recorder: VoiceMessageRecorder { .shared }

    init(owner: VoiceComposerID, identifier: String) {
        self.owner = owner; self.identifier = identifier
    }

    init(chat: ChatModel, inThread: Bool) {
        self.init(owner: VoiceComposerID(chat: chat, inThread: inThread), identifier: inThread ? "thread-voice" : "composer-voice")
    }

    var body: some View {
        #if os(iOS)
        if recorder.isRecording(owner) && recorder.holding {
            Text(VoiceMessage.releaseHint(sendsOnStop: VoiceMessageSettings.shared.sendOnStop))
                .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.text)
                .frame(maxWidth: .infinity)
                .accessibilityHidden(true)
        }
        #endif
        if let text = recorder.notice(for: owner) {
            Text(text)
                .font(CaperTheme.font(11))
                .foregroundStyle(CaperTheme.error)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("\(identifier)-notice")
        }
        if let dictation = recorder.dictation, dictation.target.owner == owner {
            if let error = dictation.error {
                VStack(alignment: .leading, spacing: 6) {
                    Text(VoiceMessage.dictationFailed(error))
                        .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 8) {
                        action("Retry", id: "retry") { VoiceTarget.transcribe(dictation.recording, for: dictation.target) }
                        if dictation.target.enabled {
                            action(VoiceMessageSettings.shared.sendOnStop ? "Send as voice note" : "Keep as voice note", id: "keep") {
                                recorder.dictation = nil
                                Task { await VoiceTarget.keep(dictation.recording, for: dictation.target) }
                            }
                        }
                        action("Discard", id: "discard-dictation") { VoiceTarget.dropDictation() }
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("\(identifier)-dictation-failed")
            } else {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(VoiceMessage.transcribing).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                    action("Cancel", id: "cancel-dictation") { VoiceTarget.dropDictation() }
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("\(identifier)-transcribing")
            }
        }
    }

    private func action(_ title: String, id: String, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            Text(title).font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.text)
                .padding(.horizontal, 8).frame(height: 26)
                .background(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).fill(CaperTheme.raised))
                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("\(identifier)-\(id)")
        .modifier(ControlPointer())
    }
}

/// A staged voice note among the composer's files: play/pause, a small
/// waveform, its duration (or upload state) and Remove. Sent with the
/// message's text and files on Send.
struct VoiceDraftChip: View {
    let id: String
    let url: URL
    let durationMs: Int
    let waveform: [UInt8]?
    /// Upload state or error; nil once uploaded.
    var status: String?
    var failed = false
    var retry: (() -> Void)?
    var removable = true
    let remove: () -> Void
    private var player: VoiceMessagePlayer { .shared }

    /// What the shared player plays: the local recording.
    private var attachment: ChatAttachment {
        ChatAttachment(id: "draft-\(id)", kind: .audio, contentType: VoiceMessage.uploadContentType, name: VoiceMessage.label, size: 0,
                       durationMs: durationMs, url: url.absoluteString, voice: true, waveform: waveform.map(VoiceWaveform.encode))
    }

    var body: some View {
        let note = attachment
        let playing = player.isPlaying(note)
        // One capsule: play, waveform and length, with Retry and a quiet round Remove inside it.
        HStack(spacing: 10) {
            VoicePlayButton(playing: playing, size: 30) { player.toggle(note, chat: nil) }
                .frame(width: 30, height: 30)
            VoiceProgressWaveform(attachment: note, height: 22)
                .frame(maxWidth: .infinity)
            Text(status ?? VoiceDuration.playerLabel(durationMs: durationMs, elapsedMs: player.elapsed(for: note)))
                .font(CaperTheme.font(12, weight: .medium)).monospacedDigit()
                .foregroundStyle(failed ? CaperTheme.terracottaBright : CaperTheme.muted)
                .lineLimit(1).fixedSize()
            if let retry {
                Button(action: retry) {
                    CaperIcon(name: "rotate-ccw", size: 14).frame(width: 32, height: 32).contentShape(Circle())
                }
                .buttonStyle(.plain).foregroundStyle(CaperTheme.text)
                .help("Retry upload").accessibilityLabel("Retry voice message upload")
            }
            if removable {
                Button(action: remove) {
                    CaperIcon(name: "x", size: 14).frame(width: 32, height: 32).contentShape(Circle())
                        #if os(iOS)
                        .frame(minWidth: 40, minHeight: 40)
                        #endif
                }
                .buttonStyle(.plain).foregroundStyle(CaperTheme.muted)
                .help("Remove voice message").accessibilityLabel("Remove voice message")
                .accessibilityIdentifier("voice-draft-remove")
            }
        }
        .padding(.leading, 6).padding(.trailing, removable || retry != nil ? 2 : 14).padding(.vertical, 5)
        .frame(maxWidth: 320, minHeight: 48)
        .background(Capsule().fill(CaperTheme.surface))
        .overlay(Capsule().stroke(failed ? CaperTheme.terracotta : CaperTheme.border))
        .frame(maxWidth: .infinity, alignment: .leading)
        .onDisappear { if player.isCurrent(note) { player.stop() } }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Voice message, \(VoiceDuration.format(ms: durationMs))\(status.map { ", \($0)" } ?? "")")
        .accessibilityIdentifier("voice-draft")
    }
}
