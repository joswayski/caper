#if os(iOS)
import UIKit

/// Shared by the UIKit timeline and native profile cards.
@MainActor public final class UIKitAvatar: UIView {
    private let imageView = UIImageView()
    private let initial = UILabel()
    private let side: CGFloat
    private var pictureKey: String?
    /// Held while shown, so the loader finds it again for other rows.
    private var frames: ProfilePictureFrames?
    private var loading: Task<Void, Never>?
    private var currentName = ""
    private var currentAvatarID: Int?
    private var currentPicture: CaperPicture?

    public init(side: CGFloat, corner: CGFloat? = nil) {
        self.side = side
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer.cornerRadius = corner ?? side / 2; layer.cornerCurve = .continuous
        clipsToBounds = true; backgroundColor = UIColor(CaperTheme.raised)
        imageView.contentMode = .scaleAspectFit
        imageView.frame = CGRect(x: 0, y: 0, width: side, height: side)
        initial.font = UIFont(name: "Figtree-Black", size: side * 0.36) ?? .systemFont(ofSize: side * 0.36)
        initial.textColor = UIColor(CaperTheme.text); initial.textAlignment = .center
        initial.frame = imageView.frame
        addSubview(imageView); addSubview(initial)
        isAccessibilityElement = false
        NSLayoutConstraint.activate([widthAnchor.constraint(equalToConstant: side), heightAnchor.constraint(equalToConstant: side)])
        // iOS drops a view's animations while the app is in the background
        // (a locked phone, another app), freezing a GIF on one frame; Reduce
        // Motion switches between the still and the animation.
        for name in [UIApplication.willEnterForegroundNotification, UIAccessibility.reduceMotionStatusDidChangeNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(replay), name: name, object: nil)
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { loading?.cancel() }

    /// Sets the shown picture's frames again, which restarts its animation.
    @objc private func replay() {
        guard let frames, let image = Self.image(frames, scale: window?.screen.scale ?? UIScreen.main.scale) else { return }
        imageView.image = nil
        showPicture(image, frames: frames)
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            loading?.cancel(); loading = nil
            frames = nil
            if pictureKey != nil {
                pictureKey = nil
                imageView.image = nil
                imageView.contentMode = .scaleAspectFit
            }
        } else if frames == nil, loading == nil, let currentPicture {
            show(name: currentName, avatarID: currentAvatarID, picture: currentPicture)
        }
    }

    public func cancel() { loading?.cancel(); loading = nil }

    public func show(name: String, avatarID: Int?, picture: CaperPicture? = nil) {
        currentName = name
        currentAvatarID = avatarID
        currentPicture = picture
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let pixelSize = ProfilePicturePolicy.displayPixelSize(points: side, scale: scale)
        let key = picture.map { ProfilePictureLoader.key(asset: $0.asset, pixelSize: pixelSize) }
        if let key, key == pictureKey, imageView.contentMode == .scaleAspectFill, frames != nil { return }
        loading?.cancel(); loading = nil; pictureKey = key
        if let key, let frames = ProfilePictureLoader.shared.cached(key), let image = Self.image(frames, scale: scale) {
            showPicture(image, frames: frames); return
        }
        frames = nil
        let mascot = CaperAvatar.image(for: avatarID, side: side)
        imageView.contentMode = .scaleAspectFit; imageView.image = mascot
        backgroundColor = mascot == nil ? UIColor(CaperTheme.raised) : .clear
        initial.text = mascot == nil ? String(name.prefix(1)).uppercased() : nil
        guard let picture, let key else { return }
        loading = Task { @MainActor [weak self] in
            guard let frames = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: pixelSize),
                  !Task.isCancelled, let self, self.pictureKey == key, let image = Self.image(frames, scale: scale) else { return }
            self.showPicture(image, frames: frames)
        }
    }

    private func showPicture(_ image: UIImage, frames: ProfilePictureFrames) {
        self.frames = frames
        imageView.contentMode = .scaleAspectFill; imageView.image = image
        backgroundColor = UIColor(CaperTheme.raised); initial.text = nil
    }
    private static func image(_ frames: ProfilePictureFrames, scale: CGFloat) -> UIImage? {
        guard let first = frames.images.first else { return nil }
        guard frames.animated, !CaperAccessibility.reduceMotion else { return UIImage(cgImage: first, scale: scale, orientation: .up) }
        return UIImage.animatedImage(with: frames.images.map { UIImage(cgImage: $0, scale: scale, orientation: .up) },
                                     duration: frames.durations.reduce(0, +))
    }
}

/// A group DM's picture: two of its other members overlapping, the front one
/// ringed in the surface colour so it cuts the back one (web's GroupAvatar).
/// A single face fills the whole side.
@MainActor public final class UIKitGroupAvatar: UIView {
    private let single: UIKitAvatar
    private let back: UIKitAvatar
    private let front: UIKitAvatar

    public init(side: CGFloat, ring: UIColor) {
        let small = (side * 0.72).rounded()
        single = UIKitAvatar(side: side); back = UIKitAvatar(side: small); front = UIKitAvatar(side: small)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isUserInteractionEnabled = false; isAccessibilityElement = false
        front.layer.borderWidth = 1.5; front.layer.borderColor = ring.cgColor
        [single, back, front].forEach(addSubview)
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: side), heightAnchor.constraint(equalToConstant: side),
            single.leadingAnchor.constraint(equalTo: leadingAnchor), single.topAnchor.constraint(equalTo: topAnchor),
            back.leadingAnchor.constraint(equalTo: leadingAnchor), back.topAnchor.constraint(equalTo: topAnchor),
            front.trailingAnchor.constraint(equalTo: trailingAnchor), front.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// `faces`: front first, as `DirectMessageConversation.pictured(accountID:)` orders them.
    public func show(_ faces: [DirectMessagePeer]) {
        let pair = faces.count > 1
        single.isHidden = pair; back.isHidden = !pair; front.isHidden = !pair
        if pair {
            front.show(name: faces[0].displayName, avatarID: faces[0].avatarId, picture: faces[0].avatarPicture)
            back.show(name: faces[1].displayName, avatarID: faces[1].avatarId, picture: faces[1].avatarPicture)
        } else if let face = faces.first {
            single.show(name: face.displayName, avatarID: face.avatarId, picture: face.avatarPicture)
        }
    }
}
#endif
