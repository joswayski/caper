#if os(iOS)
import UIKit
import Observation

/// The root's native release-notes and speaking-ring lifetime. Sampling is
/// independent of the foreground timer.
@MainActor final class UIKitReleaseNotesPresenter: UIViewController {
    private let model: AppModel
    private var generation = 0
    private var timer: Timer?
    private var refresh: Task<Void, Never>?
    private var refreshGeneration = 0
    private lazy var speaking = NativeVoiceSpeaking(voice: model.voice)
    private var wasReady = false
    private var wasActive = false
    private var lastRefresh: Date?
    private var frame: UIKitWorkspaceFrame?
    private var presented: UIKitReleaseNotes?
    private var closing = false
    init(model: AppModel) { self.model = model; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func loadView() { view = UIView(); view.isUserInteractionEnabled = false; view.accessibilityElementsHidden = true }
    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent); generation += 1
        let center = NotificationCenter.default
        if parent != nil {
            observe(generation)
            // tick() does nothing unless Caper is active, so neither does the timer.
            center.addObserver(self, selector: #selector(becameActive), name: UIApplication.didBecomeActiveNotification, object: nil)
            center.addObserver(self, selector: #selector(resigningActive), name: UIApplication.willResignActiveNotification, object: nil)
            if UIApplication.shared.applicationState == .active { becameActive() }
        } else {
            center.removeObserver(self, name: UIApplication.didBecomeActiveNotification, object: nil)
            center.removeObserver(self, name: UIApplication.willResignActiveNotification, object: nil)
            refreshGeneration += 1
            timer?.invalidate(); timer = nil; refresh?.cancel(); refresh = nil
            // Taken away with the root, not read: it opens again next time.
            speaking.stop(); let shown = frame; frame = nil; presented = nil; shown?.close()
        }
    }
    isolated deinit {
        timer?.invalidate()
        refresh?.cancel()
        NotificationCenter.default.removeObserver(self)
    }
    @objc private func becameActive() {
        speaking.sampling = true
        tick()
    }
    /// What an inactive tick() did: stop a refresh, and start afresh next time.
    @objc private func resigningActive() {
        speaking.sampling = false
        timer?.invalidate(); timer = nil
        refreshGeneration += 1; refresh?.cancel(); refresh = nil; wasActive = false
    }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); tick(); sync() }
    private func observe(_ token: Int) {
        guard token == generation, parent != nil else { return }
        withObservationTracking {
            let ready = model.phase == .ready
            if ready && !wasReady { CaperRuntime.showWhatsNewPreview(model) }
            wasReady = ready
            let notes = model.whatsNew
            _ = (model.account?.id, model.spacesLoaded, model.restoringWorkspace,
                 notes.settled, notes.hasSnapshot, notes.workspaceModalOpen, notes.settingsOpen, model.voice.phase)
            speaking.sync(); tick(); sync()
        } onChange: { [weak self] in Task { @MainActor in self?.observe(token) } }
    }
    private func scheduleRetry(after interval: TimeInterval) {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: interval, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.timer = nil
                self?.tick()
            }
        }
    }
    private func tick() {
        let active = view.window?.windowScene?.activationState == .foregroundActive && model.phase == .ready
            && model.account != nil && model.spacesLoaded && !model.restoringWorkspace
        defer { wasActive = active }
        guard active else {
            timer?.invalidate(); timer = nil
            refreshGeneration += 1; refresh?.cancel(); refresh = nil
            return
        }
        if !wasActive { lastRefresh = nil }
        let notes = model.whatsNew
        if notes.settled {
            timer?.invalidate(); timer = nil
            sync()
            return
        }
        if !notes.hasSnapshot {
            guard refresh == nil else { return }
            if let lastRefresh {
                let remaining = 60 - Date().timeIntervalSince(lastRefresh)
                if remaining > 0 { scheduleRetry(after: remaining); return }
            }
            lastRefresh = Date()
            refreshGeneration += 1; let token = refreshGeneration
            refresh = Task { [weak self] in
                await notes.refresh()
                guard let self, self.refreshGeneration == token else { return }
                self.refresh = nil
                self.tick()
            }
            return
        }
        guard (model.voice.phase == .idle || model.voice.phase == .failed),
              !notes.workspaceModalOpen, !notes.settingsOpen else {
            timer?.invalidate(); timer = nil
            return
        }
        if WhatsNewModel.nativeModalOpen {
            if timer == nil { scheduleRetry(after: 2) }
            return
        }
        timer?.invalidate(); timer = nil
        notes.presentAutomatically()
        sync()
    }
    private func sync() {
        let display = model.whatsNew.presentation
        guard !closing else { return }
        if display == nil { if frame != nil { close() }; return }
        // While Settings is open, What's new opens over it (from its About section).
        // Otherwise present from the real full-screen parent controller, never from this zero-framed helper.
        let settings = model.whatsNew.settingsOpen ? parent?.presentedViewController : nil
        let host: UIViewController = settings ?? parent ?? self
        guard frame == nil, host.view.window != nil, host.presentedViewController == nil,
              settings != nil || parent?.presentedViewController == nil, let display else { return }
        let notesView = UIKitReleaseNotes(notes: model.whatsNew, display: display) { [weak self] in self?.close() }
        let modal = UIKitWorkspaceFrame(content: notesView, width: 520) { [weak self] in self?.finishDismiss() }
        frame = modal
        presented = notesView
        host.present(modal, animated: false)
    }
    private func close() {
        guard !closing, let modal = frame else { return }
        closing = true
        modal.close()
    }
    private func finishDismiss() {
        let shown = presented
        frame = nil
        presented = nil
        closing = false
        if let shown { model.whatsNew.dismiss(shown.display) }
        sync()
    }
}

@MainActor private final class UIKitReleaseNotes: UIViewController, UIKitFittedContent {
    private let notes: WhatsNewModel
    private(set) var display: WhatsNewDisplay
    private let close: () -> Void
    private var active = true
    /// Kept across renders so its "Copied" feedback and focus survive.
    private let version = UIKitVersionControl()
    private let headerView = UIView()
    private let scroll = UIScrollView()
    private let body = UIStackView()
    private let footerView = UIView()
    /// Pinned under the notes, so a long list never hides it.
    private var done: UIButton!
    private struct RenderSignature: Equatable {
        let sequences: [Int64]?
        let loading: Bool
        let error: String?
        let automatic: Bool
    }
    private var lastSignature: RenderSignature?

    init(notes: WhatsNewModel, display: WhatsNewDisplay, close: @escaping () -> Void) {
        self.notes = notes; self.display = display; self.close = close
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(CaperTheme.surface)
        overrideUserInterfaceStyle = CaperTheme.interfaceStyle
        view.accessibilityIdentifier = "whats-new"

        // Fixed header (matching web, Android, macOS, and Linux):
        // face, "What's new" heading, and installed version stay anchored above the scroll area.
        let face = UIImageView(image: UIImage(named: "caper-face", in: caperResourceBundle, compatibleWith: nil))
        face.contentMode = .scaleAspectFit; face.isAccessibilityElement = false
        face.translatesAutoresizingMaskIntoConstraints = false
        let faceRow = UIView(); faceRow.addSubview(face)
        NSLayoutConstraint.activate([
            face.widthAnchor.constraint(equalToConstant: 36), face.heightAnchor.constraint(equalToConstant: 36),
            face.leadingAnchor.constraint(equalTo: faceRow.leadingAnchor), face.topAnchor.constraint(equalTo: faceRow.topAnchor),
            face.bottomAnchor.constraint(equalTo: faceRow.bottomAnchor),
        ])
        let titleLabel = UIKitMessageDialog.label("What’s new", size: 20, bold: true)
        titleLabel.accessibilityTraits.insert(.header)
        let headerStack = UIStackView(arrangedSubviews: [faceRow, titleLabel, version])
        headerStack.axis = .vertical; headerStack.alignment = .fill; headerStack.spacing = 2
        headerStack.setCustomSpacing(10, after: faceRow)
        headerStack.translatesAutoresizingMaskIntoConstraints = false
        headerView.backgroundColor = UIColor(CaperTheme.surface)
        headerView.addSubview(headerStack)

        let headerRule = UIView()
        headerRule.backgroundColor = UIColor(CaperTheme.border)

        scroll.alwaysBounceVertical = false
        scroll.showsHorizontalScrollIndicator = false
        scroll.keyboardDismissMode = .interactive
        body.axis = .vertical; body.alignment = .fill; body.spacing = 14
        body.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(body)

        let footerRule = UIView()
        footerRule.backgroundColor = UIColor(CaperTheme.border)

        // A normal-width primary button on the trailing edge, as on web, Android, and macOS.
        done = UIKitMessageDialog.button(display.automatic ? "Got it" : "Done", primary: true, action: close)
        done.configuration?.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 20, bottom: 8, trailing: 20)
        done.accessibilityIdentifier = "whats-new-done"
        done.translatesAutoresizingMaskIntoConstraints = false
        footerView.backgroundColor = UIColor(CaperTheme.surface)
        footerView.addSubview(done)

        for child in [headerView, headerRule, scroll, footerRule, footerView] {
            child.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(child)
        }
        NSLayoutConstraint.activate([
            headerView.topAnchor.constraint(equalTo: view.topAnchor),
            headerView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            headerView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            headerStack.topAnchor.constraint(equalTo: headerView.topAnchor, constant: 20),
            headerStack.leadingAnchor.constraint(equalTo: headerView.leadingAnchor, constant: 20),
            headerStack.trailingAnchor.constraint(equalTo: headerView.trailingAnchor, constant: -20),
            headerStack.bottomAnchor.constraint(equalTo: headerView.bottomAnchor, constant: -16),

            headerRule.topAnchor.constraint(equalTo: headerView.bottomAnchor),
            headerRule.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            headerRule.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            headerRule.heightAnchor.constraint(equalToConstant: 1),

            scroll.topAnchor.constraint(equalTo: headerRule.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: footerRule.topAnchor),

            body.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor, constant: 20),
            body.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor, constant: -20),
            body.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor, constant: 20),
            body.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor, constant: -20),
            body.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor, constant: -40),

            footerRule.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            footerRule.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            footerRule.heightAnchor.constraint(equalToConstant: 1),
            footerRule.bottomAnchor.constraint(equalTo: footerView.topAnchor),

            footerView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            footerView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            footerView.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            done.topAnchor.constraint(equalTo: footerView.topAnchor, constant: 14),
            done.bottomAnchor.constraint(equalTo: footerView.bottomAnchor, constant: -14),
            done.trailingAnchor.constraint(equalTo: footerView.trailingAnchor, constant: -20),
        ])
        observe()
    }

    func stop() { active = false }

    func fittingHeight(width: CGFloat) -> CGFloat {
        loadViewIfNeeded()
        let cardWidth = max(1, width)
        let innerWidth = max(1, cardWidth - 40)
        func fit(_ target: UIView, width: CGFloat) -> CGFloat {
            target.systemLayoutSizeFitting(
                CGSize(width: width, height: UIView.layoutFittingCompressedSize.height),
                withHorizontalFittingPriority: .required,
                verticalFittingPriority: .fittingSizeLevel
            ).height
        }
        return ceil(fit(headerView, width: cardWidth) + 1 + 20 + fit(body, width: innerWidth) + 20 + 1 + fit(footerView, width: cardWidth))
    }

    private func observe() {
        guard active else { return }
        withObservationTracking {
            render()
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in self?.observe() }
        }
    }

    private func render() {
        if display.releases == nil, let next = notes.presentation, next.id == display.id { display = next }
        let signature = RenderSignature(
            sequences: display.releases?.map(\.sequence),
            loading: notes.loading,
            error: notes.error,
            automatic: display.automatic
        )
        if lastSignature == signature { return }
        lastSignature = signature

        body.arrangedSubviews.forEach { body.removeArrangedSubview($0); $0.removeFromSuperview() }
        if let releases = display.releases {
            if releases.isEmpty {
                let empty = UIKitMessageDialog.label("No release highlights for this version yet.", size: 14)
                empty.textColor = UIColor(CaperTheme.muted)
                body.addArrangedSubview(empty)
                if let url = ReleaseChanges.url(from: nil, to: InstalledVersion.current.revision) {
                    body.setCustomSpacing(8, after: empty)
                    body.addArrangedSubview(link(ReleaseChanges.label, url: url, hint: "Open this version’s changes on GitHub"))
                }
            }
            // Like captures: one list under the installed version; only older releases name theirs.
            for (index, release) in releases.enumerated() {
                // Web's spacing: the link 6 above its highlights, each title
                // 4 above its text, 12 between highlights, 20 around the rule
                // between releases (the footer's rule follows the last).
                if index > 0 {
                    if let last = body.arrangedSubviews.last { body.setCustomSpacing(20, after: last) }
                    let rule = UIView(); rule.backgroundColor = UIColor(CaperTheme.border); rule.heightAnchor.constraint(equalToConstant: 1).isActive = true
                    body.addArrangedSubview(rule); body.setCustomSpacing(20, after: rule)
                }
                if release.revision != notes.revision {
                    let source = link(release.version.map { "Version \($0)" } ?? String(release.revision.prefix(7)),
                                      url: URL(string: "https://github.com/joswayski/caper/commit/\(release.revision)"))
                    body.addArrangedSubview(source); body.setCustomSpacing(6, after: source)
                }
                if !release.highlights.isEmpty { body.addArrangedSubview(Self.selectable(release.highlights)) }
            }
        } else if notes.loading {
            let loading = UIKitMessageDialog.label("Loading release highlights…", size: 14)
            loading.textColor = UIColor(CaperTheme.muted)
            body.addArrangedSubview(loading)
        } else if let error = notes.error {
            body.addArrangedSubview(UIKitMessageDialog.label(error, size: 14, error: true))
            body.addArrangedSubview(UIKitMessageDialog.button("Retry") { [notes] in Task { await notes.refresh() } })
        }
        done.configuration?.title = display.automatic ? "Got it" : "Done"
        (parent as? UIKitWorkspaceFrame)?.view.setNeedsLayout()
    }
    /// A release's notes can be selected and copied, like text on web: one
    /// text view, so a selection runs from one highlight into the next.
    private static func selectable(_ highlights: [ReleaseHighlight]) -> UITextView {
        func font(_ size: CGFloat, bold: Bool) -> UIFont {
            UIFontMetrics(forTextStyle: .body).scaledFont(for:
                UIFont(name: bold ? "Figtree-Bold" : "Figtree-Regular", size: size) ?? .systemFont(ofSize: size))
        }
        // Web's spacing: each title 4 above its text, 12 between highlights.
        func paragraph(before: CGFloat, after: CGFloat) -> NSParagraphStyle {
            let style = NSMutableParagraphStyle(); style.paragraphSpacingBefore = before; style.paragraphSpacing = after
            return style
        }
        let text = NSMutableAttributedString()
        for (k, highlight) in highlights.enumerated() {
            text.append(NSAttributedString(string: highlight.title + "\n", attributes: [
                .font: font(16, bold: true), .foregroundColor: UIColor(CaperTheme.text), .accessibilityTextHeadingLevel: 3,
                .paragraphStyle: paragraph(before: k == 0 ? 0 : 12, after: 4)]))
            text.append(NSAttributedString(string: highlight.body + (k == highlights.count - 1 ? "" : "\n"), attributes: [
                .font: font(14, bold: false), .foregroundColor: UIColor(CaperTheme.muted), .paragraphStyle: paragraph(before: 0, after: 0)]))
        }
        let view = UITextView()
        view.attributedText = text; view.isEditable = false; view.isSelectable = true; view.isScrollEnabled = false
        view.backgroundColor = .clear; view.textContainerInset = .zero; view.textContainer.lineFragmentPadding = 0
        view.adjustsFontForContentSizeCategory = true
        return view
    }
    /// A quiet commit link like every other client's: flush with the text,
    /// muted at rest with an external-link icon, brightening while pressed.
    private func link(_ title: String, url: URL?, hint: String = "View this version on GitHub") -> UIButton {
        var config = UIButton.Configuration.plain()
        config.title = title
        config.contentInsets = NSDirectionalEdgeInsets(top: 2, leading: 0, bottom: 2, trailing: 0)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var attributes = incoming
            attributes.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 12) ?? .systemFont(ofSize: 12))
            return attributes
        }
        if let icon = UIImage(named: "caper-external-link") {
            config.image = UIGraphicsImageRenderer(size: CGSize(width: 12, height: 12)).image { _ in
                icon.draw(in: CGRect(x: 0, y: 0, width: 12, height: 12))
            }.withRenderingMode(.alwaysTemplate)
            config.imagePlacement = .trailing; config.imagePadding = 4
        }
        let button = UIKitTallTapButton(configuration: config, primaryAction: UIAction { _ in
            if let url { UIApplication.shared.open(url) }
        })
        button.configurationUpdateHandler = { button in
            button.configuration?.baseForegroundColor = button.isHighlighted ? UIColor(CaperTheme.text) : UIColor(CaperTheme.muted).withAlphaComponent(0.72)
        }
        button.accessibilityHint = hint
        button.contentHorizontalAlignment = .leading
        return button
    }
}

/// "Version 2026.11.19.3", as on every client: a tap (or Return or Space with a
/// keyboard) copies "Caper 2026.11.19.3 for iOS (5c00469)" and the label reads
/// "Copied" for two seconds, announced to VoiceOver. Development builds show
/// "Development build" and can't be pressed.
@MainActor final class UIKitVersionControl: UIButton {
    private let installed: InstalledVersion
    private var generation = 0

    init(_ installed: InstalledVersion = .current) {
        self.installed = installed
        super.init(frame: .zero)
        var config = UIButton.Configuration.plain()
        config.contentInsets = NSDirectionalEdgeInsets(top: 2, leading: 0, bottom: 2, trailing: 0)
        config.baseForegroundColor = UIColor(CaperTheme.text)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var attributes = incoming
            attributes.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: UIFont(name: "Figtree-Regular", size: 13) ?? .systemFont(ofSize: 13))
            return attributes
        }
        config.title = installed.label
        configuration = config
        contentHorizontalAlignment = .leading
        accessibilityIdentifier = "copy-version"
        accessibilityLabel = installed.accessibilityLabel
        if installed.copyText == nil {
            isUserInteractionEnabled = false; accessibilityTraits = .staticText
        } else {
            accessibilityHint = InstalledVersion.hint
            addAction(UIAction { [weak self] _ in self?.copyVersion() }, for: .primaryActionTriggered)
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    /// Drawn as tall as its text, tapped like a 44 pt control.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: 0, dy: min(0, (bounds.height - 44) / 2)).contains(point)
    }

    private func copyVersion() {
        guard let copy = installed.copyText else { return }
        UIPasteboard.general.string = copy
        generation += 1
        let current = generation
        configuration?.title = InstalledVersion.copied
        UIAccessibility.post(notification: .announcement, argument: "Copied \(copy)")
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(InstalledVersion.feedbackSeconds))
            guard let self, self.generation == current else { return }
            self.configuration?.title = self.installed.label
        }
    }
}
/// A link drawn as tall as its text that still takes taps across 44 pt, so
/// stacked links keep their text's spacing without shrinking the target.
@MainActor final class UIKitTallTapButton: UIButton {
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: 0, dy: min(0, (bounds.height - 44) / 2)).contains(point)
    }
}
#endif
