import CaperCore
import UIKit

/// Switches between sign-in, onboarding and the workspace as the model's phase
/// changes. At launch it paints the last session's workspace from the startup
/// cache while the model restores the live one.
final class RootViewController: UIViewController {
    let model: AppModel
    private var cached: StartupSnapshot?
    private var current: UIViewController?
    private var currentKind: Kind?
    private let observer = ModelObserver()
    private let saver = ModelObserver()
    private let deliveries = ModelObserver()
    private var saveWork: DispatchWorkItem?
    /// Mounted once the live workspace is ready, after first paint.
    private var whatsNew: UIViewController?

    private enum Kind: Equatable { case loading, signIn, onboarding, firstSpace, spacesUnavailable, workspace }

    init(model: AppModel, cached: StartupSnapshot?) {
        self.model = model
        self.cached = cached
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.blackout
        observer.start { [weak self] in self?.render() }
        saver.start { [weak self] in self?.scheduleSave() }
        deliveries.start { [weak self] in self?.deliver() }
        // An official space offer that arrived under another dialog shows once it closes.
        NotificationCenter.default.addObserver(self, selector: #selector(presentationClosed), name: CaperFocus.presentationClosed, object: nil)
    }

    @objc private func presentationClosed() {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.model.officialSpaceOffer != nil, self.presentedViewController == nil else { return }
            self.deliver()
        }
    }

    /// As CaperView does: an opened invite link, or a tapped invitation
    /// notification, replaces whatever dialog is open with its own.
    private func deliver() {
        let item: WorkspaceSheet
        if model.deliverableInviteLink != nil, let link = model.takeInviteLink() { item = .joinInvite(link) }
        else if let invitation = model.notificationInvitation { model.notificationInvitation = nil; item = .invitation(invitation) }
        else if let invitation = model.notificationChannelInvitation { model.notificationChannelInvitation = nil; item = .channelInvitation(invitation) }
        // The official space offer never replaces an open dialog; it waits for that dialog to close.
        else if let offer = model.officialSpaceOffer, presentedViewController == nil { model.officialSpaceOffer = nil; item = .officialSpace(offer) }
        else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let dialog = UIKitHosting.workspaceDialog(model: self.model, item)
            if self.presentedViewController != nil { self.dismiss(animated: false) { self.present(dialog, animated: false) } }
            else { self.present(dialog, animated: false) }
        }
    }

    override var preferredStatusBarStyle: UIStatusBarStyle { CaperThemeStore.isLightTheme ? .darkContent : .lightContent }

    private func render() {
        let kind: Kind
        // As CaperRootView: a DM, a visit or open navigation still shows the
        // workspace to an account in no spaces.
        let noSpaces = model.spaces.isEmpty && model.invitations.isEmpty && model.selectedDirectMessageID == nil
            && model.visit == nil && !model.navigationOpen
        switch model.phase {
        case .loading: kind = .loading
        case .signedOut: kind = .signIn
        case .onboarding: kind = .onboarding
        case .ready:
            if model.restoringWorkspace { kind = .loading }
            else if noSpaces && model.spacesLoaded { kind = .firstSpace }
            // Try again clears the error while it retries; the page stays.
            else if noSpaces && (model.spacesError != nil || (currentKind == .spacesUnavailable && !model.spacesLoaded)) {
                kind = .spacesUnavailable
            }
            else { kind = .workspace }
        }
        if model.phase == .signedOut || (model.phase == .ready && model.account?.id != cached?.accountID && cached != nil) {
            // Another account, or none: the last session's content never shows again.
            if model.phase == .signedOut { StartupCache.clear() }
            cached = nil
            (current as? WorkspaceViewController)?.cached = nil
        }
        if whatsNew == nil, model.phase == .ready, !model.restoringWorkspace, model.account != nil {
            let host = UIKitWhatsNew.presenter(model: model)
            addChild(host)
            host.view.frame = .zero
            view.addSubview(host.view)
            host.didMove(toParent: self)
            whatsNew = host
        }
        guard kind != currentKind else { return }
        let wasLoading = currentKind == .loading
        currentKind = kind
        let next: UIViewController
        switch kind {
        case .loading: next = LoadingViewController(api: model.api)
        case .signIn: next = SignInViewController(model: model)
        case .onboarding: next = UIKitHosting.profile(model: model)
        case .firstSpace: next = UIKitHosting.firstSpace(model: model)
        case .spacesUnavailable: next = UIKitHosting.spacesUnavailable(model: model)
        case .workspace: next = WorkspaceViewController(model: model, cached: nil)
        }
        show(next, crossFade: wasLoading && kind == .workspace)
    }

    private func show(_ next: UIViewController, crossFade: Bool = false) {
        let outgoing = current
        addChild(next)
        next.view.frame = view.bounds
        next.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.insertSubview(next.view, at: 0)
        next.didMove(toParent: self)
        current = next
        if let outgoing {
            if crossFade && !UIKitStyle.reduceMotion {
                next.view.layoutIfNeeded()
                outgoing.view.isUserInteractionEnabled = false
                UIView.animate(withDuration: 0.2, delay: 0, options: [.curveEaseOut]) {
                    outgoing.view.alpha = 0
                } completion: { _ in
                    outgoing.willMove(toParent: nil)
                    outgoing.view.removeFromSuperview()
                    outgoing.removeFromParent()
                }
            } else {
                outgoing.willMove(toParent: nil)
                outgoing.view.removeFromSuperview()
                outgoing.removeFromParent()
            }
        }
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    // MARK: Startup cache

    /// Saves shortly after the open conversation settles, and on backgrounding.
    private func scheduleSave() {
        // Read what should trigger a save; the save itself reads the rest.
        _ = (model.phase, model.restoringWorkspace, model.selectedChannelID, model.chat.loading)
        saveWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.saveNow() }
        saveWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5, execute: work)
    }

    func saveNow() {
        guard model.phase == .ready, !model.restoringWorkspace, CaperUIKitLaunch.cacheEnabled else { return }
        StartupCache.save(model)
    }
}

final class LoadingViewController: UIViewController {
    private let api: APIClient

    init(api: APIClient) {
        self.api = api
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.blackout
        let wordmark = UIImageView(image: UIImage(named: "CaperWordmark"))
        wordmark.contentMode = .scaleAspectFit
        let mascot = UIKitSquishyCaperView()
        mascot.translatesAutoresizingMaskIntoConstraints = false
        let api = self.api
        mascot.onReportSquishes = { squishes, flings in
            Task { await api.reportSquishes(squishes: squishes, flings: flings, client: "ios") }
        }
        let label = UIKitStyle.label("Loading your spaces…", size: 12, weight: .medium, color: UIKitStyle.muted)
        let subLabel = UIKitStyle.label("psst — squish me", size: 12, weight: .medium, color: UIKitStyle.muted)
        subLabel.alpha = 0
        mascot.onCaptionChange = { caption, hintAlpha in
            if let caption {
                subLabel.text = caption
                subLabel.textColor = UIKitStyle.terracottaBright
                subLabel.alpha = 1
            } else {
                subLabel.text = "psst — squish me"
                subLabel.textColor = UIKitStyle.muted
                subLabel.alpha = hintAlpha
            }
        }
        let stack = UIStackView(arrangedSubviews: [wordmark, mascot, label, subLabel])
        stack.axis = .vertical
        stack.spacing = 10
        stack.alignment = .center
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            wordmark.widthAnchor.constraint(equalToConstant: 132), wordmark.heightAnchor.constraint(equalToConstant: 35),
            mascot.widthAnchor.constraint(equalToConstant: 156), mascot.heightAnchor.constraint(equalToConstant: 156),
            stack.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
        ])
        wordmark.isAccessibilityElement = true
        wordmark.accessibilityLabel = "Caper"
    }
}
