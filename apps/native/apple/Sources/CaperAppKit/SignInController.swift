import AppKit
import CaperCore
import SwiftUI

@MainActor final class SignInController: NSViewController, NSTextFieldDelegate {
    private let model: AppModel
    private let observation = NativeObservation()
    private let heading = NativeStyle.label("Welcome to Caper", size: 30, bold: true)
    private let subtitle = NativeStyle.label("", size: 13)
    private let email = SignInController.field()
    private let code = SignInController.field()
    private let username = SignInController.field()
    private let name = SignInController.field()
    /// Web's sign-in input: surface fill on the blackout page, 16-point text.
    private static func field() -> AppKitKitField { AppKitKitField(height: 48, size: 16, fill: NativeStyle.surface) }
    private let error = NativeStyle.label("")
    private lazy var submit = NativeButton("Continue", primary: true) { [weak self] in self?.submitForm() }
    private lazy var resend: NativeButton = NativeButton("Resend code") { [weak self] in
        guard let self, self.resend.isEnabled else { return }
        self.sendNewCode()
    }
    /// In place of Resend code while no more codes can be requested yet.
    private let limitNote = NativeStyle.label("")
    /// Whether Resend code was offered at the last full update.
    private var resendShownAllowed: Bool?
    private lazy var changeEmail = NativeButton("Use a different email") { [weak self] in
        self?.errorStale = false
        self?.model.challengeID = nil; self?.model.error = nil; self?.code.stringValue = ""
    }
    private lazy var logOut = NativeButton("Log out") { [weak self] in
        guard let model = self?.model else { return }
        Task { await model.logout() }
    }
    private lazy var clickerButton: NativeButton = {
        let button = NativeButton("Caper Clicker") { [weak self] in self?.openClicker() }
        button.setAccessibilityIdentifier("wordmark-caper-clicker")
        return button
    }()
    private var timer: Timer?
    /// A field changed since the error was shown. An outdated error stays in
    /// place, dimmed, until the next result replaces it, so the form never jumps.
    private var errorStale = false
    /// The step whose first field has focus: typing goes there without a click.
    private var focusedStep: Int?

    init(model: AppModel) { self.model = model; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { timer?.invalidate() }

    override func loadView() { view = NativeView(NativeStyle.blackout) }
    override func viewDidLoad() {
        super.viewDidLoad()
        for (field, placeholder) in [(email, "Email address"), (code, "Sign-in code"),
                                     (username, "Username"), (name, "Display name")] {
            field.placeholderString = placeholder
            field.setAccessibilityLabel(placeholder)
            field.delegate = self
            field.target = self; field.action = #selector(enterPressed)
            view.addSubview(field)
        }
        code.contentType = .oneTimeCode
        subtitle.textColor = NativeStyle.muted
        subtitle.maximumNumberOfLines = 3
        subtitle.lineBreakMode = .byWordWrapping
        error.textColor = NativeStyle.error
        error.maximumNumberOfLines = 4
        error.lineBreakMode = .byWordWrapping
        error.setAccessibilityIdentifier("sign-in-error")
        limitNote.textColor = NativeStyle.muted
        limitNote.maximumNumberOfLines = 3
        limitNote.lineBreakMode = .byWordWrapping
        limitNote.setAccessibilityIdentifier("login-resend-limit")
        [heading, subtitle, error, submit, resend, limitNote, changeEmail, logOut, clickerButton].forEach { view.addSubview($0) }
        observation.start { [weak self] in self?.update() }
    }
    override func viewDidAppear() {
        super.viewDidAppear()
        update()
    }
    override func viewDidLayout() {
        super.viewDidLayout()
        let width = min(360, max(0, view.bounds.width - 48))
        let x = (view.bounds.width - width) / 2
        let fields = [email, code, username, name].filter { !$0.isHidden }
        // The limit note takes Resend code's place, with room for two lines.
        let controls = ([resend, limitNote, changeEmail, logOut] as [NSView]).filter { !$0.isHidden }
        func controlHeight(_ control: NSView) -> CGFloat { control === limitNote ? 40 : 32 }
        let controlsHeight = controls.reduce(CGFloat(0)) { $0 + controlHeight($1) + 10 }
        let submitHeight: CGFloat = submit.isHidden ? 0 : 52
        let subtitleHeight: CGFloat = subtitle.isHidden ? 0 : 40
        let height = 52 + subtitleHeight + CGFloat(fields.count) * 60 + submitHeight + controlsHeight + 80
        var y = max(40, (view.bounds.height - height) / 2)
        heading.frame = NSRect(x: x, y: y, width: min(400, view.bounds.width - x - 24), height: 44)
        y += 48
        if !subtitle.isHidden {
            subtitle.frame = NSRect(x: x, y: y, width: width, height: subtitleHeight)
            y += subtitleHeight + 8
        } else {
            y += 16
        }
        for field in fields {
            field.frame = NSRect(x: x, y: y, width: width, height: 48)
            y += 60
        }
        if !submit.isHidden {
            submit.frame = NSRect(x: x, y: y, width: width, height: 40)
            y += 52
        }
        for control in controls {
            control.frame = NSRect(x: x, y: y, width: width, height: controlHeight(control))
            y += controlHeight(control) + 10
        }
        error.frame = NSRect(x: x, y: y, width: width, height: 80)
        clickerButton.frame = NSRect(x: (view.bounds.width - 130) / 2, y: max(y + 84, view.bounds.height - 48), width: 130, height: 30)
    }
    private var clickerSheet: AppKitCaperClickerSheet?
    private func openClicker() {
        guard clickerSheet == nil, let window = view.window else { return }
        CaperClickerEngine.isEasterEggUnlocked = true
        let sheet = AppKitCaperClickerSheet(model: model) { [weak self] in
            self?.closeClicker()
        }
        clickerSheet = sheet
        window.beginSheet(sheet) { [weak self] _ in
            self?.clickerSheet = nil
        }
    }
    private func closeClicker() {
        guard let sheet = clickerSheet else { return }
        clickerSheet = nil
        view.window?.endSheet(sheet)
        sheet.orderOut(nil)
    }
    private func update() {
        let onboarding = model.phase == .onboarding
        let challenge = model.challengeID != nil
        heading.stringValue = onboarding ? "Make yourself at home" : challenge ? "Check your email" : "Welcome to Caper"
        let trimmedEmail = email.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        subtitle.stringValue = onboarding
            ? "3–32 lowercase letters, numbers, or underscores. Must be unique."
            : challenge
                ? (trimmedEmail.isEmpty
                    ? "Enter the 6-character code we emailed you. It expires in 10 minutes."
                    : "We sent a 6-character code to \(trimmedEmail). It expires in 10 minutes.")
                : "Enter your email to sign in or create an account."
        subtitle.isHidden = subtitle.stringValue.isEmpty
        email.isHidden = onboarding || challenge
        code.isHidden = onboarding || !challenge
        username.isHidden = !onboarding; name.isHidden = !onboarding
        let exhausted = challenge && model.loginAttemptsRemaining == 0
        let resendState = NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: Date())
        resendShownAllowed = resendState.allowed
        changeEmail.isHidden = onboarding || !challenge
        logOut.isHidden = !onboarding
        logOut.isEnabled = !model.busy
        resend.isHidden = changeEmail.isHidden || exhausted || !resendState.allowed
        limitNote.isHidden = changeEmail.isHidden || resendState.note == nil
        // Email me a new code gives way to the limit note while no code can be requested.
        submit.isHidden = exhausted && !resendState.allowed
        submit.title = model.busy ? "Please wait…" : onboarding ? "Save profile" : exhausted ? "Email me a new code" : challenge ? "Sign in" : "Send code"
        submit.setAccessibilityLabel(submit.title)
        let valid = onboarding ? !username.stringValue.isEmpty && !name.stringValue.isEmpty
            : exhausted ? resendState.allowed
            : challenge ? NativePresentation.signInCode(code.stringValue).count == 6 : !email.stringValue.isEmpty
        submit.isEnabled = !model.busy && valid
        for field in [email, code, username, name] { field.isEnabled = !model.busy }
        code.isEnabled = !model.busy && !exhausted
        changeEmail.isEnabled = !model.busy
        error.alphaValue = 1
        if let message = model.error {
            error.textColor = NativeStyle.error
            let suffix = challenge && model.loginAttemptsRemaining == 1
                ? "\nOne try left — double-check your code before continuing."
                : ""
            error.stringValue = message + suffix
            // Edited since, or a request in flight: dimmed until a new result.
            if errorStale || model.busy { error.alphaValue = 0.55 }
        } else if challenge, model.loginAttemptsRemaining == 1 {
            error.textColor = NativeStyle.text
            error.stringValue = "One try left — double-check your code before continuing."
        } else if challenge, let notice = model.codeNotice {
            error.textColor = NativeStyle.muted
            error.stringValue = notice
        } else {
            error.textColor = NativeStyle.error
            error.stringValue = ""
        }
        view.needsLayout = true
        updateResend()
        let step = onboarding ? 2 : challenge ? 1 : 0
        if step != focusedStep, let window = view.window {
            focusedStep = step
            window.makeFirstResponder(onboarding ? username : challenge ? code : email)
        }
    }
    private func updateResend() {
        let state = NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: Date())
        // The wait ended (or began): Resend code and Email me a new code reappear.
        if state.allowed != resendShownAllowed { update(); return }
        if resend.title != state.label {
            resend.title = state.label
            resend.setAccessibilityLabel(state.label)
        }
        resend.isEnabled = state.enabled && !model.busy
        let note = state.note ?? ""
        if limitNote.stringValue != note { limitNote.stringValue = note }
        let needsTicker = model.phase != .onboarding && model.challengeID != nil && state.waiting
        if needsTicker {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.updateResend() }
                }
            }
        } else {
            timer?.invalidate()
            timer = nil
        }
    }
    func controlTextDidChange(_ notification: Notification) {
        guard !model.busy else { return }
        if model.loginAttemptsRemaining != 0, model.error != nil { errorStale = true }
        if let field = notification.object as? NSTextField, field === code {
            let normalized = NativePresentation.signInCode(code.stringValue)
            if normalized != code.stringValue {
                DispatchQueue.main.async { [weak self] in
                    guard let self, !self.model.busy else { return }
                    self.code.stringValue = normalized
                    self.update()
                }
            }
        }
        update()
    }
    @objc private func enterPressed() { submitForm() }
    private func submitForm() {
        guard submit.isEnabled else { return }
        // The request dims the error until its result replaces it.
        errorStale = false
        if model.phase == .onboarding {
            Task { await model.saveProfile(username: username.stringValue, displayName: name.stringValue) }
        } else if model.challengeID == nil {
            Task { await model.requestCode(email: email.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)) }
        } else if model.loginAttemptsRemaining == 0 {
            sendNewCode()
        } else {
            let normalized = NativePresentation.signInCode(code.stringValue)
            guard normalized.count == 6 else { return }
            Task { await model.verify(code: normalized) }
        }
    }
    private func sendNewCode() {
        errorStale = false
        let sent = model.codesSent
        Task {
            await model.requestCode(email: email.stringValue.trimmingCharacters(in: .whitespacesAndNewlines))
            if model.codesSent > sent { code.stringValue = ""; update() }
        }
    }
}
