import CaperCore
import UIKit

/// "Update available" above the account bar, as on desktop: shown when
/// TestFlight has a newer build than this one, and opening it there. The app
/// checks when it opens and each time it returns to the foreground.
@MainActor final class UpdateAvailableButton: UIView {
    private let api: APIClient
    private let shine = UIKitUpdateShine()
    private static let cooldown: TimeInterval = 15 * 60
    private var checking = false
    private var lastCheckedAt: Date?
    private var observers: [NSObjectProtocol] = []
    private lazy var button = CaperButton("Update available", kind: .secondary, size: 13) {
        UIApplication.shared.open(PhoneUpdate.testFlight)
    }

    init(api: APIClient) {
        self.api = api
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isHidden = true
        button.accessibilityIdentifier = "phone-update-action"
        button.accessibilityHint = "Opens TestFlight to install the newer build"
        shine.translatesAutoresizingMaskIntoConstraints = false
        addSubview(button)
        // Over the label, so the glint crosses its letters; it takes no touches.
        addSubview(shine)
        NSLayoutConstraint.activate([
            button.leadingAnchor.constraint(equalTo: leadingAnchor),
            button.trailingAnchor.constraint(equalTo: trailingAnchor),
            button.topAnchor.constraint(equalTo: topAnchor),
            button.bottomAnchor.constraint(equalTo: bottomAnchor),
            button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
            shine.leadingAnchor.constraint(equalTo: button.leadingAnchor),
            shine.trailingAnchor.constraint(equalTo: button.trailingAnchor),
            shine.topAnchor.constraint(equalTo: button.topAnchor),
            shine.bottomAnchor.constraint(equalTo: button.bottomAnchor),
        ])
        observers.append(NotificationCenter.default.addObserver(
            forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.check() }
        })
        check()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { observers.forEach { NotificationCenter.default.removeObserver($0) } }

    override var isHidden: Bool { didSet { shine.refresh() } }

    private func check() {
        // The parity fixture's "update" shows it against the loopback fixture, as AppUpdater's does on Mac.
        let environment = ProcessInfo.processInfo.environment
        if environment["CAPER_TEST_MODE"] == "parity", environment["CAPER_UI_FIXTURE"] == "update",
           let base = environment["CAPER_API_BASE_URL"].flatMap(URL.init(string:)),
           ["localhost", "127.0.0.1", "::1"].contains(base.host?.lowercased() ?? "") {
            isHidden = false
            return
        }
        guard let installed = PhoneUpdate.installed, !checking else { return }
        if let lastCheckedAt, Date().timeIntervalSince(lastCheckedAt) < Self.cooldown { return }
        checking = true
        Task { [weak self, api] in
            let newest = try? await api.newestPhoneBuild(platform: "ios")
            guard let self else { return }
            self.checking = false
            // Keep what is shown when the check fails (offline, API restart).
            guard let newest else { return }
            self.lastCheckedAt = Date()
            let available = PhoneUpdate.available(installed: installed, newest: newest.build, internalBuild: newest.internalBuild)
            if self.isHidden == available { self.isHidden = !available }
        }
    }
}

/// The "Update available" decoration, as AppKitUpdateShine draws it: a still
/// prismatic edge in five colours and a quick light glint across the button
/// and its label every six seconds. Only sublayers move; the label, frame and
/// hit target never animate. Reduce Motion, a background app or a hidden
/// button keeps the edge still.
@MainActor final class UIKitUpdateShine: UIView {
    private let glow = CAGradientLayer()
    private let edge = CAGradientLayer()
    private let glowMask = CAShapeLayer()
    private let edgeMask = CAShapeLayer()
    private let sweep = CAGradientLayer()
    private var timer: Timer?
    private var observers: [NSObjectProtocol] = []
    /// CaperMotion.slow (0.26 s, --motion-slow) × 3, every six seconds, as on desktop.
    private static let duration = 0.26 * 3
    private static let period: TimeInterval = 6
    private static let colors: [UIColor] = [
        UIColor(red: 167/255, green: 128/255, blue: 242/255, alpha: 1),
        UIColor(red: 104/255, green: 175/255, blue: 236/255, alpha: 1),
        UIColor(red: 99/255, green: 210/255, blue: 193/255, alpha: 1),
        UIColor(red: 215/255, green: 205/255, blue: 130/255, alpha: 1),
        UIColor(red: 229/255, green: 139/255, blue: 183/255, alpha: 1),
    ]

    init() {
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        clipsToBounds = true
        layer.cornerRadius = CaperTheme.Radius.control
        for (gradient, mask, opacity, width) in [(glow, glowMask, Float(0.12), CGFloat(4)), (edge, edgeMask, Float(0.75), CGFloat(1))] {
            gradient.colors = Self.colors.map(\.cgColor)
            gradient.startPoint = CGPoint(x: 0, y: 0.5); gradient.endPoint = CGPoint(x: 1, y: 0.5)
            gradient.opacity = opacity
            mask.fillColor = nil; mask.strokeColor = UIColor.black.cgColor; mask.lineWidth = width
            gradient.mask = mask
            layer.addSublayer(gradient)
        }
        sweep.colors = [UIColor.clear.cgColor, UIColor.white.withAlphaComponent(0.45).cgColor, UIColor.clear.cgColor]
        sweep.startPoint = CGPoint(x: 0, y: 0.5); sweep.endPoint = CGPoint(x: 1, y: 0.5)
        sweep.anchorPoint = .zero
        sweep.setAffineTransform(CGAffineTransform(rotationAngle: 18 * .pi / 180))
        sweep.isHidden = true
        layer.addSublayer(sweep)
        for name in [UIApplication.didBecomeActiveNotification, UIApplication.willResignActiveNotification,
                     UIAccessibility.reduceMotionStatusDidChangeNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.refresh() }
            })
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    deinit {
        timer?.invalidate()
        observers.forEach { NotificationCenter.default.removeObserver($0) }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for (gradient, mask, inset) in [(glow, glowMask, CGFloat(2)), (edge, edgeMask, CGFloat(0.5))] {
            gradient.frame = bounds
            mask.frame = bounds
            mask.path = UIBezierPath(roundedRect: bounds.insetBy(dx: inset, dy: inset), cornerRadius: CaperTheme.Radius.control - inset).cgPath
        }
        sweep.bounds = CGRect(x: 0, y: 0, width: 56, height: bounds.height * 3)
        sweep.position = CGPoint(x: -80, y: -bounds.height)
        CATransaction.commit()
        refresh()
    }

    override func didMoveToWindow() { super.didMoveToWindow(); refresh() }

    private var running: Bool {
        guard window != nil, bounds.width > 0, !UIKitStyle.reduceMotion,
              UIApplication.shared.applicationState == .active else { return false }
        return !sequence(first: self as UIView, next: \.superview).contains(where: \.isHidden)
    }

    func refresh() {
        if running {
            guard timer == nil else { return }
            shine()
            timer = Timer.scheduledTimer(withTimeInterval: Self.period, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.shine() }
            }
        } else {
            timer?.invalidate(); timer = nil
            sweep.removeAllAnimations(); sweep.isHidden = true
        }
    }

    private func shine() {
        guard running else { return }
        let move = CABasicAnimation(keyPath: "position.x")
        move.fromValue = -80; move.toValue = bounds.width + 80
        move.duration = Self.duration
        // Constant speed: an ease-out spends most of the sweep past the right edge.
        move.timingFunction = CAMediaTimingFunction(name: .linear)
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in self?.sweep.isHidden = true }
        sweep.isHidden = false
        sweep.add(move, forKey: "sweep")
        CATransaction.commit()
    }
}
