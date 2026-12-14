#if os(iOS)
import UIKit

/// A child controller that reports its preferred height inside `UIKitWorkspaceFrame`.
@MainActor protocol UIKitFittedContent: AnyObject {
    func fittingHeight(width: CGFloat) -> CGFloat
    func stop()
}

/// A native workspace overlay, sized like the former dialog: content height
/// up to 680 points, with its scroll area shrinking above the keyboard.
@MainActor final class UIKitWorkspaceFrame: UIViewController, UIGestureRecognizerDelegate {
    private var content: UIViewController
    private let maximumWidth: CGFloat
    private let onDismiss: (() -> Void)?
    private let card = UIView()
    private var closing = false
    private var appeared = false
    init(content: UIViewController, width: CGFloat, onDismiss: (() -> Void)? = nil) {
        self.content = content; maximumWidth = width; self.onDismiss = onDismiss; super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .overFullScreen; overrideUserInterfaceStyle = CaperTheme.interfaceStyle
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); view.backgroundColor = UIColor.black.withAlphaComponent(0.55); view.accessibilityViewIsModal = true
        card.backgroundColor = UIColor(CaperTheme.surface); card.layer.cornerRadius = CaperTheme.Radius.dialog
        card.layer.borderWidth = 1; card.layer.borderColor = UIColor(CaperTheme.border).cgColor; card.clipsToBounds = true
        view.addSubview(card); addChild(content); card.addSubview(content.view); content.didMove(toParent: self)
        let backdrop = UITapGestureRecognizer(target: self, action: #selector(requestClose)); backdrop.delegate = self; view.addGestureRecognizer(backdrop)
        for name in [UIResponder.keyboardDidShowNotification, UIResponder.keyboardDidChangeFrameNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(revealFocus), name: name, object: nil)
        }
    }
    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        guard !appeared, !CaperAccessibility.reduceMotion else { return }
        view.backgroundColor = UIColor.black.withAlphaComponent(0)
        card.alpha = 0
        card.transform = CGAffineTransform(translationX: 0, y: 10)
    }
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let bounds = view.bounds
        let safe = view.safeAreaInsets
        let safeWidth = max(1, bounds.width - safe.left - safe.right)
        let width = max(1, min(maximumWidth, safeWidth - 32))
        let top = safe.top + 16
        let bottom = min(bounds.maxY - safe.bottom, view.keyboardLayoutGuide.layoutFrame.minY) - 16
        let availableHeight = max(1, bottom - top)
        let ideal: CGFloat
        if let fitted = content as? UIKitFittedContent { ideal = fitted.fittingHeight(width: width) }
        else if let form = content as? UIKitMessageDialog { ideal = form.fittingHeight(width: width) }
        else if let profile = content as? UIKitProfilePresentation { ideal = profile.fittingHeight(width: width) }
        else { ideal = 560 }
        let height = max(1, min(ideal, 680, availableHeight))
        let x = safe.left + floor((safeWidth - width) / 2)
        let y = top + floor(max(0, availableHeight - height) / 2)
        // Set bounds + center so an entrance transform never distorts layout.
        card.bounds = CGRect(origin: .zero, size: CGSize(width: width, height: height))
        card.center = CGPoint(x: x + width / 2, y: y + height / 2)
        content.view.frame = card.bounds
    }
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !appeared else { return }; appeared = true
        guard !CaperAccessibility.reduceMotion else { return }
        UIView.animate(withDuration: CaperMotion.fast, delay: 0, options: [.curveEaseOut]) {
            self.view.backgroundColor = UIColor.black.withAlphaComponent(0.55)
            self.card.alpha = 1
            self.card.transform = .identity
        }
    }
    override var keyCommands: [UIKeyCommand]? { [UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(requestClose))] }
    override func accessibilityPerformEscape() -> Bool { requestClose(); return true }
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        !card.frame.contains(touch.location(in: view))
    }
    @objc private func requestClose() {
        if let profile = content as? UIKitProfilePresentation { profile.requestClose() }
        else if (content as? UIKitMessageDialog)?.dismissDisabled != true { close() }
    }
    func close() {
        guard !closing else { return }; closing = true
        (content as? UIKitFittedContent)?.stop()
        (content as? UIKitProfilePresentation)?.stop(); (content as? UIKitMessageDialog)?.stop()
        let finish: () -> Void = { [onDismiss] in
            CaperFocus.presentationDidClose()
            onDismiss?()
        }
        // From the presenter, so a confirmation or full-screen editor shown over it closes with the frame.
        // Without one (its presenter already went, as Settings can under What's new) there is nothing to dismiss.
        if !isBeingDismissed, let presenter = presentingViewController {
            presenter.dismiss(animated: false, completion: finish)
        } else {
            finish()
        }
    }
    func replace(with next: UIViewController) {
        (content as? UIKitMessageDialog)?.stop()
        content.willMove(toParent: nil); content.view.removeFromSuperview(); content.removeFromParent()
        content = next; addChild(next); card.addSubview(next.view); next.didMove(toParent: self)
        view.setNeedsLayout()
    }
    @objc private func revealFocus() {
        view.setNeedsLayout(); view.layoutIfNeeded()
        guard let field = firstResponder(in: content.view) else { return }
        var candidate = field.superview
        while let next = candidate, !(next is UIScrollView) { candidate = next.superview }
        if let scroll = candidate as? UIScrollView {
            scroll.scrollRectToVisible(field.convert(field.bounds, to: scroll).insetBy(dx: 0, dy: -12), animated: !CaperAccessibility.reduceMotion)
        }
    }
    private func firstResponder(in view: UIView) -> UIView? {
        if view.isFirstResponder { return view }
        for child in view.subviews { if let found = firstResponder(in: child) { return found } }; return nil
    }
}
#endif
