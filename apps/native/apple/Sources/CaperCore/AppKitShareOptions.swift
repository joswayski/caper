#if os(macOS)
import AppKit

/// What Share your screen opens on the Mac before the system picker: the Share
/// sound switch the Windows and Linux pickers have in their footer. The
/// system's ScreenCaptureKit picker takes no controls of its own.
@MainActor public final class AppKitShareOptions: NSView {
    private let voice: VoiceClient
    private let close: () -> Void
    private let share: () -> Void
    private lazy var sound = AppKitKitSwitchRow(title: "Share sound", detail: nil, identifier: "share-sound") { [weak self] on in
        self?.voice.shareSound = on
    }

    /// `share` opens the system picker; the popover closes first.
    public init(voice: VoiceClient, close: @escaping () -> Void, share: @escaping () -> Void) {
        self.voice = voice; self.close = close; self.share = share
        super.init(frame: NSRect(x: 0, y: 0, width: 272, height: 140))
        wantsLayer = true
        layer?.backgroundColor = AppKitKit.surface.cgColor
        let title = AppKitKit.label("Share your screen", size: 14, weight: .bold, wraps: false)
        title.translatesAutoresizingMaskIntoConstraints = false
        sound.isOn = voice.shareSound
        let cancel = AppKitKitButton("Cancel") { [weak self] in self?.close() }
        let start = AppKitKitButton("Share", kind: .primary) { [weak self] in
            guard let self else { return }
            self.close(); self.share()
        }
        start.setAccessibilityIdentifier("share-start")
        start.keyEquivalent = "\r"
        let buttons = NSStackView(views: [cancel, start])
        buttons.orientation = .horizontal; buttons.spacing = 8
        buttons.translatesAutoresizingMaskIntoConstraints = false
        [title, sound, buttons].forEach { addSubview($0) }
        NSLayoutConstraint.activate([
            title.topAnchor.constraint(equalTo: topAnchor, constant: 16),
            title.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 16),
            title.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -16),
            sound.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 16),
            sound.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 16),
            sound.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
            buttons.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
            buttons.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -16),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}
#endif
