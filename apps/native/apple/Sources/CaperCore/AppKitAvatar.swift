#if os(macOS)
import AppKit

/// Only realized rows retain decoded frames. Core Animation plays GIFs without
/// a per-frame main-thread timer; Reduce Motion, a minimized or covered
/// window, and a hidden view or ancestor keep their first frame.
@MainActor public final class AppKitAvatar: NSView {
    private let saved = NSImageView()
    private let initial = AppKitKit.label("", size: 11, weight: .bold, wraps: false)
    private let pictureLayer = CALayer()
    private var picture: CaperPicture?
    private var avatarID: Int?
    private var avatarSide: CGFloat = 0
    private var requestID: String?
    private var frames: ProfilePictureFrames?
    private var loading: Task<Void, Never>?
    private let corner: CGFloat?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.showPicture() }

    public override var isFlipped: Bool { true }

    public init(corner: CGFloat? = nil) {
        self.corner = corner
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = AppKitKit.raised.cgColor
        layer?.masksToBounds = true
        saved.imageScaling = .scaleProportionallyUpOrDown
        initial.alignment = .center
        addSubview(saved); addSubview(initial)
        pictureLayer.contentsGravity = .resizeAspectFill
        layer?.addSublayer(pictureLayer)
        setAccessibilityElement(false)
        saved.setAccessibilityElement(false); initial.setAccessibilityElement(false)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(motionChanged),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged),
            name: CaperThemeStore.didChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit {
        loading?.cancel()
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        NotificationCenter.default.removeObserver(self)
    }

    public func update(_ member: Member) {
        update(name: member.displayName, avatarId: member.avatarId, picture: member.avatarPicture)
    }

    public func update(_ candidate: MentionCandidate) {
        update(name: candidate.displayName, avatarId: candidate.avatarId, picture: candidate.picture)
    }

    public func update(_ account: Account) {
        update(name: account.displayName ?? account.username ?? "You", avatarId: account.avatarId, picture: account.avatarPicture)
    }

    public func update(name: String, avatarId: Int?, picture: CaperPicture?) {
        self.picture = picture
        self.avatarID = avatarId
        if bounds.width > 0 {
            self.avatarSide = bounds.width
            saved.image = CaperAvatar.image(for: avatarId, side: bounds.width)
        } else {
            self.avatarSide = 0
            saved.image = nil
        }
        initial.stringValue = String(name.prefix(1)).uppercased()
        initial.isHidden = frames?.images.first != nil || saved.image != nil || CaperAvatar.index(for: avatarId) != nil
        refreshPicture()
    }

    public override func layout() {
        super.layout()
        saved.frame = bounds
        initial.frame = NSRect(x: 0, y: (bounds.height - 17) / 2, width: bounds.width, height: 17)
        if avatarID != nil, bounds.width > 0, (bounds.width != avatarSide || saved.image == nil) {
            avatarSide = bounds.width
            saved.image = CaperAvatar.image(for: avatarID, side: bounds.width)
            initial.isHidden = frames?.images.first != nil || saved.image != nil
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        pictureLayer.frame = bounds
        layer?.cornerRadius = corner ?? (frames == nil ? bounds.width / 2 : ProfilePicturePolicy.cornerRadius(side: bounds.width))
        CATransaction.commit()
        refreshPicture()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        if window == nil {
            loading?.cancel(); loading = nil; requestID = nil; frames = nil
            saved.image = nil; avatarSide = 0
            showPicture()
        } else {
            if avatarID != nil, bounds.width > 0, saved.image == nil {
                avatarSide = bounds.width
                saved.image = CaperAvatar.image(for: avatarID, side: bounds.width)
            }
            refreshPicture()
        }
    }
    public override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        refreshPicture()
    }
    // A hidden view or ancestor (such as the conversation while browsing)
    // keeps the first frame, like a covered window.
    public override func viewDidHide() { super.viewDidHide(); pictureLayer.removeAnimation(forKey: "frames") }
    public override func viewDidUnhide() { super.viewDidUnhide(); animateFrames() }

    private func refreshPicture() {
        guard let picture, let window, bounds.width > 0 else {
            let hadState = loading != nil || requestID != nil || frames != nil
            loading?.cancel(); loading = nil; requestID = nil; frames = nil
            if hadState { showPicture() }
            return
        }
        let pixels = ProfilePicturePolicy.displayPixelSize(points: bounds.width, scale: window.backingScaleFactor)
        let key = ProfilePictureLoader.key(asset: picture.asset, pixelSize: pixels)
        let request = "\(key):\(picture.url.absoluteString)"
        guard requestID != request else { return }
        loading?.cancel(); requestID = request
        frames = ProfilePictureLoader.shared.cached(key)
        showPicture()
        guard frames == nil else { return }
        loading = Task { [weak self] in
            let frames = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: pixels)
            guard !Task.isCancelled, let self, self.requestID == request else { return }
            self.frames = frames
            self.showPicture()
        }
    }

    @objc private func motionChanged() { showPicture() }
    @objc private func themeChanged() { showPicture() }
    private func showPicture() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        pictureLayer.removeAnimation(forKey: "frames")
        pictureLayer.contents = frames?.images.first
        pictureLayer.isHidden = frames?.images.first == nil
        saved.isHidden = !pictureLayer.isHidden
        initial.isHidden = !pictureLayer.isHidden || saved.image != nil
        layer?.backgroundColor = (pictureLayer.isHidden && saved.image != nil ? NSColor.clear : AppKitKit.raised).cgColor
        layer?.cornerRadius = corner ?? (pictureLayer.isHidden ? bounds.width / 2 : ProfilePicturePolicy.cornerRadius(side: bounds.width))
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
        } + [1] // Discrete segments need an end time as well as each frame's start.
        animation.calculationMode = .discrete
        animation.duration = total
        animation.repeatCount = .infinity
        pictureLayer.add(animation, forKey: "frames")
    }
}

/// A group DM's picture: two of its other members overlapping, the front one
/// ringed in the surface colour so it cuts the back one (web's GroupAvatar).
/// A single face fills the whole frame.
@MainActor public final class AppKitGroupAvatar: NSView {
    private let single = AppKitAvatar(), back = AppKitAvatar(), front = AppKitAvatar()

    public override var isFlipped: Bool { true }

    public init() {
        super.init(frame: .zero)
        [single, back, front].forEach { addSubview($0) }
        front.layer?.borderWidth = 1.5
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// `faces`: front first, as `DirectMessageConversation.pictured(accountID:)` orders them.
    public func show(_ faces: [DirectMessagePeer], ring: NSColor) {
        let pair = faces.count > 1
        single.isHidden = pair; back.isHidden = !pair; front.isHidden = !pair
        front.layer?.borderColor = ring.cgColor
        if pair {
            front.update(name: faces[0].displayName, avatarId: faces[0].avatarId, picture: faces[0].avatarPicture)
            back.update(name: faces[1].displayName, avatarId: faces[1].avatarId, picture: faces[1].avatarPicture)
        } else if let face = faces.first {
            single.update(name: face.displayName, avatarId: face.avatarId, picture: face.avatarPicture)
        }
        needsLayout = true
    }

    public override func layout() {
        super.layout()
        let small = (bounds.width * 0.72).rounded()
        single.frame = bounds
        back.frame = NSRect(x: 0, y: 0, width: small, height: small)
        front.frame = NSRect(x: bounds.width - small, y: bounds.height - small, width: small, height: small)
    }
}
#endif
