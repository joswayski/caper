import CaperCore
import SwiftUI
import UIKit

/// Email sign-in, the same two steps as web and the SwiftUI app: request a
/// six-character code, then enter it.
final class SignInViewController: UIViewController, UITextFieldDelegate {
    private let model: AppModel
    private let scroll = UIScrollView()
    private let stack = UIStackView()
    private let heading = UIKitStyle.label(size: 52, weight: .black)
    private let lede = UIKitStyle.label(size: 16, color: UIKitStyle.muted)
    private let fieldTitle = UIKitStyle.label(size: 12, weight: .bold)
    private let field = CaperTextField()
    private let errorBox = UIView()
    private let errorLabel = UIKitStyle.label(size: 14)
    private let note = UIKitStyle.label(size: 14)
    private lazy var primary = CaperButton("Email me a code", icon: "arrow-right") { [weak self] in self?.submit() }
    private lazy var differentEmail = CaperButton("Use a different email", kind: .plain, size: 14) { [weak self] in self?.useDifferentEmail() }
    private lazy var resend = CaperButton("Resend code", kind: .plain, size: 14) { [weak self] in self?.sendNewCode() }
    private let observer = ModelObserver()
    private var email = ""
    private var ticker: Timer?
    /// The field changed since the error was shown. An outdated error stays in
    /// place, dimmed, until the next result replaces it, so the form never jumps.
    private var errorStale = false
    /// The shown error was already announced at full strength.
    private var errorAnnounced = false
    /// Holds the primary button's width while its busy label is shown, so it doesn't shrink.
    private lazy var busyWidth = primary.widthAnchor.constraint(greaterThanOrEqualToConstant: 0)

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.blackout
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.keyboardDismissMode = .interactive
        view.addSubview(scroll)
        stack.axis = .vertical
        stack.alignment = .fill
        stack.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(stack)

        let wordmark = UIImageView(image: UIImage(named: "CaperWordmark"))
        wordmark.contentMode = .scaleAspectFit
        wordmark.isAccessibilityElement = true
        wordmark.accessibilityLabel = "Caper"
        wordmark.accessibilityTraits = .image
        wordmark.translatesAutoresizingMaskIntoConstraints = false
        let wordmarkRow = UIView()
        wordmarkRow.addSubview(wordmark)
        // The mascot dot opens the Caper Clicker, like web: a 30pt target centred on (122.9, 19.9) in the mark.
        let clicker = UIButton(type: .custom)
        clicker.translatesAutoresizingMaskIntoConstraints = false
        clicker.accessibilityLabel = "Caper Clicker"
        clicker.accessibilityIdentifier = "wordmark-caper-clicker"
        clicker.toolTip = "Caper Clicker"
        clicker.addAction(UIAction { [weak self] _ in self?.openClicker() }, for: .touchUpInside)
        wordmarkRow.addSubview(clicker)
        NSLayoutConstraint.activate([
            wordmark.widthAnchor.constraint(equalToConstant: 132), wordmark.heightAnchor.constraint(equalToConstant: 35),
            wordmark.leadingAnchor.constraint(equalTo: wordmarkRow.leadingAnchor),
            wordmark.topAnchor.constraint(equalTo: wordmarkRow.topAnchor),
            wordmark.bottomAnchor.constraint(equalTo: wordmarkRow.bottomAnchor),
            clicker.widthAnchor.constraint(equalToConstant: 30), clicker.heightAnchor.constraint(equalToConstant: 30),
            clicker.centerXAnchor.constraint(equalTo: wordmark.leadingAnchor, constant: 122.9),
            clicker.centerYAnchor.constraint(equalTo: wordmark.topAnchor, constant: 19.9),
        ])

        heading.numberOfLines = 0
        heading.accessibilityTraits = .header
        lede.numberOfLines = 0
        note.numberOfLines = 0
        field.delegate = self
        field.addAction(UIAction { [weak self] _ in self?.edited() }, for: .editingChanged)

        errorBox.backgroundColor = UIKitStyle.surface
        errorBox.layer.cornerRadius = CaperTheme.Radius.control
        errorBox.layer.borderWidth = 1
        errorBox.layer.borderColor = UIKitStyle.error.cgColor
        errorLabel.numberOfLines = 0
        errorBox.addSubview(errorLabel)
        NSLayoutConstraint.activate([
            errorLabel.leadingAnchor.constraint(equalTo: errorBox.leadingAnchor, constant: 14),
            errorLabel.trailingAnchor.constraint(equalTo: errorBox.trailingAnchor, constant: -14),
            errorLabel.topAnchor.constraint(equalTo: errorBox.topAnchor, constant: 14),
            errorLabel.bottomAnchor.constraint(equalTo: errorBox.bottomAnchor, constant: -14),
        ])
        errorBox.isAccessibilityElement = true
        errorBox.accessibilityIdentifier = "login-error"

        let primaryRow = UIView()
        primaryRow.addSubview(primary)
        NSLayoutConstraint.activate([
            primary.trailingAnchor.constraint(equalTo: primaryRow.trailingAnchor),
            primary.topAnchor.constraint(equalTo: primaryRow.topAnchor),
            primary.bottomAnchor.constraint(equalTo: primaryRow.bottomAnchor),
            primary.heightAnchor.constraint(equalToConstant: 58),
            primary.widthAnchor.constraint(greaterThanOrEqualToConstant: 200),
            primary.leadingAnchor.constraint(greaterThanOrEqualTo: primaryRow.leadingAnchor),
        ])
        primary.accessibilityIdentifier = "login-primary"
        resend.accessibilityIdentifier = "login-resend-code"
        let links = UIStackView(arrangedSubviews: [differentEmail, resend, UIView()])
        links.spacing = 24
        links.alignment = .firstBaseline

        for (view, gap) in [(wordmarkRow, 58.0), (heading, 4), (lede, 20), (fieldTitle, 7), (field, 18), (errorBox, 12),
                            (note, 12), (primaryRow, 18), (links, 0)] as [(UIView, CGFloat)] {
            stack.addArrangedSubview(view)
            stack.setCustomSpacing(gap, after: view)
        }
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
            stack.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor, constant: 32),
            stack.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor, constant: -32),
            stack.centerXAnchor.constraint(equalTo: scroll.frameLayoutGuide.centerXAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 440),
            stack.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor, constant: -40).withPriority(.required - 1),
            field.heightAnchor.constraint(equalToConstant: 42),
        ])
        observer.start { [weak self] in self?.render() }
    }

    deinit { ticker?.invalidate() }

    /// Presented like the Settings egg; the clicker saves locally and works signed out.
    private func openClicker() {
        guard presentedViewController == nil else { return }
        CaperClickerEngine.isEasterEggUnlocked = true
        let host = UIHostingController(rootView: CaperClickerView(model: model) { [weak self] in
            self?.dismiss(animated: !CaperAccessibility.reduceMotion)
        })
        host.modalPresentationStyle = .pageSheet
        present(host, animated: !CaperAccessibility.reduceMotion)
    }

    /// Wraps between words like SwiftUI's Text instead of truncating.
    private static let headingParagraph: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byWordWrapping
        return style
    }()

    private var codeStep: Bool { model.challengeID != nil }
    /// Resend code now: `allowed` is false while resends are used up and the
    /// server's wait runs, when `note` takes its place.
    private var resendState: (label: String, enabled: Bool, allowed: Bool, note: String?, waiting: Bool) {
        NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: Date())
    }

    private func render() {
        let busy = model.busy
        let code = codeStep
        // The display heading's tight tracking, as on web and SwiftUI.
        heading.attributedText = NSAttributedString(string: code ? "Check your email." : "Welcome to Caper",
                                                    attributes: [.kern: -2.5, .font: heading.font as Any, .paragraphStyle: Self.headingParagraph])
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines)
        lede.text = code ? "We sent a 6-character code to \(address). It expires in 10 minutes."
            : "Enter your email to sign in or create an account."
        fieldTitle.text = code ? "Sign-in code" : "Email address"
        if field.step != code {
            field.step = code
            field.text = ""
            field.placeholder = code ? "e.g. ABC234" : "you@example.com"
            field.keyboardType = code ? .asciiCapable : .emailAddress
            field.textContentType = code ? .oneTimeCode : .emailAddress
            field.autocapitalizationType = code ? .allCharacters : .none
            field.autocorrectionType = .no
            field.returnKeyType = code ? .go : .send
            field.accessibilityLabel = code ? "Sign-in code" : "Email address"
            field.accessibilityIdentifier = code ? "login-code" : "login-email"
            field.reloadInputViews()
            if field.isFirstResponder || view.window != nil { field.becomeFirstResponder() }
        }
        let exhausted = code && model.loginAttemptsRemaining == 0
        field.isEnabled = !exhausted
        if let error = model.error {
            errorLabel.text = error
            errorBox.accessibilityLabel = error
            errorBox.isHidden = false
        } else { errorBox.isHidden = true }
        renderErrorStrength()

        let title: String, busyTitle: String
        if !code { (title, busyTitle) = ("Email me a code", "Sending…") }
        else if exhausted { (title, busyTitle) = ("Email me a new code", "Sending…") }
        else { (title, busyTitle) = ("Continue", "Checking…") }
        if busy, !busyWidth.isActive {
            busyWidth.constant = primary.bounds.width
            busyWidth.isActive = true
        } else if !busy { busyWidth.isActive = false }
        primary.setTitle(busy ? busyTitle : title)
        primary.configuration?.showsActivityIndicator = busy
        differentEmail.isHidden = !code
        differentEmail.isEnabled = !busy
        renderPrimaryEnabled()
        renderResend()
    }

    /// The notes under the field, and what depends on the resend wait; the
    /// ticker reruns this each second while a wait runs.
    private func renderResend() {
        let code = codeStep
        let state = resendState
        var notes: [String] = []
        if code && model.loginAttemptsRemaining == 1 { notes.append("One try left — double-check your code before continuing.") }
        if code, let notice = model.codeNotice, model.error == nil { notes.append(notice) }
        if code, let limit = state.note { notes.append(limit) }
        let text = notes.joined(separator: "\n\n")
        if note.text != text { note.text = text }
        note.isHidden = notes.isEmpty
        // Email me a new code gives way to the note while no code can be requested.
        primary.isHidden = code && model.loginAttemptsRemaining == 0 && !state.allowed

        let visible = code && state.allowed && model.loginAttemptsRemaining != 0
        resend.isHidden = !visible
        resend.setTitle(state.label)
        resend.isEnabled = state.enabled && !model.busy
        if code && state.waiting {
            if ticker == nil {
                ticker = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.renderResend() }
                }
            }
        } else {
            ticker?.invalidate()
            ticker = nil
        }
    }

    /// An edited-since or in-flight error is dimmed in place; a new result shows it at full strength.
    private func renderErrorStrength() {
        let current = model.error != nil && !errorStale && !model.busy
        errorBox.alpha = model.error == nil || current ? 1 : 0.55
        if current, !errorAnnounced, let error = model.error {
            UIAccessibility.post(notification: .announcement, argument: error)
        }
        errorAnnounced = current
    }

    private func renderPrimaryEnabled() {
        let text = field.text ?? ""
        if model.busy { primary.isEnabled = false }
        else if !codeStep { primary.isEnabled = !text.isEmpty }
        else if model.loginAttemptsRemaining == 0 { primary.isEnabled = true }
        else { primary.isEnabled = text.count == 6 }
    }

    private func edited() {
        if codeStep {
            // The unambiguous code alphabet, uppercased, six characters.
            let filtered = NativePresentation.signInCode(field.text ?? "")
            if field.text != filtered { field.text = filtered }
        } else {
            email = field.text ?? ""
        }
        if model.error != nil, !(codeStep && model.loginAttemptsRemaining == 0) {
            errorStale = true
            renderErrorStrength()
        }
        renderPrimaryEnabled()
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        submit()
        return false
    }

    /// A request in flight keeps focus but takes no edits, like web's read-only input.
    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
        !model.busy
    }

    private func submit() {
        guard !model.busy else { return }
        if !codeStep {
            guard !email.isEmpty else { return }
            errorStale = false
            Task { await model.requestCode(email: email) }
        } else if model.loginAttemptsRemaining == 0 {
            sendNewCode()
        } else {
            let code = field.text ?? ""
            guard code.count == 6 else { return }
            errorStale = false
            Task { await model.verify(code: code) }
        }
    }

    private func useDifferentEmail() {
        errorStale = false
        model.challengeID = nil
        model.error = nil
    }

    private func sendNewCode() {
        guard !model.busy, codeStep, resendState.allowed else { return }
        // Dimmed by the request until its result replaces the error.
        errorStale = false
        let sent = model.codesSent
        Task {
            await model.requestCode(email: email)
            guard model.codesSent > sent, model.challengeID != nil, model.error == nil else { return }
            field.text = ""
            render()
        }
    }
}

final class CaperTextField: UITextField {
    var step = false
    override init(frame: CGRect) {
        super.init(frame: frame)
        font = UIKitStyle.font(14)
        adjustsFontForContentSizeCategory = true
        textColor = UIKitStyle.text
        tintColor = UIKitStyle.terracottaBright
        backgroundColor = UIKitStyle.composer
        layer.cornerRadius = CaperTheme.Radius.control
        layer.borderWidth = 1
        layer.borderColor = UIKitStyle.border.cgColor
        keyboardAppearance = .default
        placeholder = "you@example.com"
        keyboardType = .emailAddress
        textContentType = .emailAddress
        autocapitalizationType = .none
        autocorrectionType = .no
        returnKeyType = .send
        accessibilityLabel = "Email address"
        accessibilityIdentifier = "login-email"
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var placeholder: String? {
        didSet {
            attributedPlaceholder = placeholder.map {
                NSAttributedString(string: $0, attributes: [.foregroundColor: UIKitStyle.muted.withAlphaComponent(0.6), .font: UIKitStyle.font(14)])
            }
        }
    }
    override func textRect(forBounds bounds: CGRect) -> CGRect { bounds.insetBy(dx: 11, dy: 0) }
    override func editingRect(forBounds bounds: CGRect) -> CGRect { bounds.insetBy(dx: 11, dy: 0) }
}
