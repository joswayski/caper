#if os(macOS)
import AppKit
import Foundation
import Observation

/// Self-updates through `caper-updater` (apps/native/updater), which release
/// builds carry in Contents/MacOS. It checks the signed release manifest shortly
/// after launch and every 15 minutes; when the user accepts, the updater waits
/// for Caper to quit, swaps in the new notarized app and reopens it.
///
/// Once a check finds an update it can install, `caper-updater prepare`
/// downloads, verifies and unpacks it beside the app while Caper keeps running,
/// so Restart to update only swaps it in. Quitting Caper normally installs a
/// prepared update without reopening (`installOnQuit`).
///
/// Update reviews live in the main window; operational failures remain alerts.
@MainActor @Observable public final class AppUpdater {
    public typealias Update = DesktopUpdate
    public typealias ChangelogEntry = DesktopUpdate.ChangelogEntry

    private let updater: URL?
    private let build: Int
    private let version: String?
    private let sourceRevision: String?
    private var timer: Timer?
    private var firstCheckTask: Task<Void, Never>?
    public private(set) var checking = false
    private var availableUpdate: Update?
    public private(set) var offeredUpdate: Update?
    public private(set) var reviewRequest = 0
    public private(set) var lastSuccessfulCheck: Date?
    private var manualCheck = false
    /// The background `prepare`, stopped before the updater swaps the app.
    private var preparing: Process?
    /// The available update is prepared beside the app.
    private var prepared = false
    /// Restart to update or install on quit already started the updater.
    private var applying = false
    /// A quit during shutdown or logout never starts the swap.
    private var poweringOff = false

    static let firstCheckDelay: TimeInterval = 20
    static let checkInterval: TimeInterval = 15 * 60

    // Match the running app's architecture, including Intel builds under Rosetta.
    #if arch(arm64)
    public static let downloadURL = URL(string: "https://github.com/joswayski/caper/releases/download/native-latest/Caper-macOS-Apple-Silicon.dmg")!
    #else
    public static let downloadURL = URL(string: "https://github.com/joswayski/caper/releases/download/native-latest/Caper-macOS-Intel.dmg")!
    #endif

    public init(bundle: Bundle = .main, environment: [String: String] = ProcessInfo.processInfo.environment) {
        let updater = bundle.bundleURL.appendingPathComponent("Contents/MacOS/caper-updater")
        let build = Int(bundle.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "") ?? 0
        let revision = bundle.object(forInfoDictionaryKey: "CaperSourceRevision") as? String
        // Only signed release builds ship the updater; tests never check.
        let enabled = environment["CAPER_TEST_MODE"] == nil
            && build > 0
            && FileManager.default.isExecutableFile(atPath: updater.path)
        self.updater = enabled ? updater : nil
        self.build = build
        version = bundle.caperVersion
        sourceRevision = revision.flatMap { WhatsNewSnapshot.validRevision($0) ? $0 : nil }
        if environment["CAPER_TEST_MODE"] == "parity", environment["CAPER_UI_FIXTURE"] == "update",
           let rawURL = environment["CAPER_API_BASE_URL"], let url = URL(string: rawURL),
           ["localhost", "127.0.0.1", "::1"].contains(url.host?.lowercased() ?? "") {
            availableUpdate = Update(version: "0.1.42", notes: "TEST FIXTURE — local update preview. No update will be installed.",
                                     changelog: [], historyComplete: true, canApply: true, lastError: nil,
                                     downloadSize: 1_259_034)
        }
    }

    isolated deinit {
        firstCheckTask?.cancel()
        timer?.invalidate()
    }

    public var isAvailable: Bool { updater != nil }

    /// Identify this app even when there is no newer published release.
    public var installedVersion: String {
        let label = version.map { "Caper \($0) (build \(build))" } ?? "Development build"
        return "Installed: \(label)"
    }

    public var controls: DesktopUpdateControls {
        // Built step by step: optional closures in ternaries defeat the type checker.
        var checkNow: (@MainActor () -> Void)?
        if isAvailable { checkNow = { self.check(manual: true) } }
        var reviewNow: (@MainActor () -> Void)?
        if availableUpdate != nil { reviewNow = { self.review() } }
        return DesktopUpdateControls(isChecking: checking, canApply: availableUpdate?.canApply == true,
                                     lastSuccessfulCheck: lastSuccessfulCheck, installedVersion: installedVersion,
                                     sourceRevision: sourceRevision,
                                     check: checkNow, review: reviewNow)
    }

    /// Later closes the review; the update button can reopen it without a network check.
    private func review() {
        guard let update = availableUpdate else { return }
        offer(update)
    }

    public func dismissReview() { offeredUpdate = nil }

    public func download() {
        dismissReview()
        NSWorkspace.shared.open(Self.downloadURL)
    }

    public func applyReviewedUpdate() {
        guard offeredUpdate?.canApply == true else { return }
        dismissReview()
        restart()
    }

    /// Signed downloads must be installed before opening the account UI. Finder
    /// owns the move and Gatekeeper handling; never strip quarantine or guess
    /// the original path of an app running from a translocated read-only copy.
    public func prepareInstallation() -> Bool {
        guard isAvailable else { return true } // Development and UI fixtures.
        let manager = FileManager.default
        let bundle = Bundle.main.bundleURL
        // Like caper-updater's eligibility check, test an actual write in the
        // parent that must hold the staged replacement, not just permission bits.
        let probe = bundle.deletingLastPathComponent()
            .appendingPathComponent(".caper-install-probe-\(UUID().uuidString)")
        let parentWritable = manager.createFile(atPath: probe.path, contents: Data())
        if parentWritable { try? manager.removeItem(at: probe) }
        guard !Self.needsInstallation(bundle, home: manager.homeDirectoryForCurrentUser,
                                      parentWritable: parentWritable) else {
            let alert = NSAlert()
            alert.messageText = "Install Caper before opening it"
            alert.informativeText = "Open the Caper disk image and drag Caper onto Applications. Eject the disk image, then open Caper from Applications. This keeps you on the installed copy that can receive updates.\n\nIf Applications requires administrator access, use your home folder's Applications instead."
            alert.addButton(withTitle: "Open Applications")
            alert.addButton(withTitle: "Download Installer")
            alert.addButton(withTitle: "Quit")
            NSApp.activate(ignoringOtherApps: true)
            switch alert.runModal() {
            case .alertFirstButtonReturn:
                var destination = URL(fileURLWithPath: "/Applications", isDirectory: true)
                if !manager.isWritableFile(atPath: destination.path) {
                    destination = manager.homeDirectoryForCurrentUser.appendingPathComponent("Applications", isDirectory: true)
                    do {
                        try manager.createDirectory(at: destination, withIntermediateDirectories: true)
                    } catch {
                        inform("Could not open Applications", error.localizedDescription)
                        NSApp.terminate(nil)
                        return false
                    }
                }
                NSWorkspace.shared.open(destination)
            case .alertSecondButtonReturn:
                NSWorkspace.shared.open(Self.downloadURL)
            default:
                break
            }
            NSApp.terminate(nil)
            return false
        }
        return true
    }

    public nonisolated static func needsInstallation(_ bundle: URL, home: URL, parentWritable: Bool) -> Bool {
        let path = bundle.standardizedFileURL.resolvingSymlinksInPath().pathComponents
        let locations = [URL(fileURLWithPath: "/Applications", isDirectory: true),
                         home.appendingPathComponent("Applications", isDirectory: true)]
        let installed = locations.contains { location in
            let root = location.standardizedFileURL.resolvingSymlinksInPath().pathComponents
            return path.count > root.count && path.starts(with: root)
        }
        return !installed || !parentWritable
    }

    public func start() {
        guard isAvailable, timer == nil else { return }
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.willPowerOffNotification,
                                                          object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.poweringOff = true }
        }
        firstCheckTask?.cancel()
        firstCheckTask = Task { @MainActor [weak self] in
            do { try await Task.sleep(for: .seconds(Self.firstCheckDelay)) } catch { return }
            self?.firstCheckTask = nil
            self?.check(manual: false)
        }
        timer = Timer.scheduledTimer(withTimeInterval: Self.checkInterval, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.check(manual: false) }
        }
    }

    public func check(manual: Bool) {
        guard let updater else { return }
        // A manual request can share a running automatic check, but must still
        // report its result and offer a version previously declined with Later.
        manualCheck = manualCheck || manual
        guard !checking else { return }
        checking = true
        var arguments = ["check", "--current-build", String(build), "--install", Bundle.main.bundleURL.path]
        if let sourceRevision { arguments += ["--current-revision", sourceRevision] }
        Task.detached(priority: .utility) { [arguments] in
            let result = Self.run(updater, arguments)
            await MainActor.run { self.finish(result) }
        }
    }

    /// Receives the subprocess result on the main actor, independently of presentation.
    func finish(_ result: Result<Data, Error>) {
        let manual = manualCheck
        manualCheck = false
        // Operational alerts still run nested event loops; keep checks fenced there.
        defer {
            checking = false
            manualCheck = false
        }
        switch result {
        case let .success(data):
            struct Status: Decodable {
                let update: Bool
                let deferred: Bool?
            }
            guard let status = try? JSONDecoder().decode(Status.self, from: data) else {
                if manual { inform("Update failed", UpdateCheckError().localizedDescription) }
                return
            }
            // Rate limiting is not a successful check or evidence that an
            // already discovered release has disappeared. Check for Updates…
            // still answers: with the release it knows, or a retry.
            if status.deferred == true {
                if manual, let update = availableUpdate { offer(update) }
                else if manual { inform("Couldn’t check for updates", "Try again in a few minutes.") }
                return
            }
            let parsed = Self.parse(data)
            guard !status.update || parsed != nil else {
                if manual { inform("Update failed", UpdateCheckError().localizedDescription) }
                return
            }
            lastSuccessfulCheck = Date()
            availableUpdate = parsed
            // Checked again by prepare, which is a no-op once this release is ready.
            if parsed?.canApply == true { prepareInBackground() } else { prepared = false }
            guard let update = availableUpdate else {
                offeredUpdate = nil
                if manual { inform("Caper is up to date", "\(installedVersion)\n\nNo newer published release is available.") }
                return
            }
            if manual { offer(update) }
            else if offeredUpdate != nil { offeredUpdate = update }
        case let .failure(error):
            if manual { inform("Update failed", error.localizedDescription) }
        }
    }

    private func offer(_ update: Update) {
        offeredUpdate = update
        reviewRequest += 1
        NSApp?.activate(ignoringOtherApps: true)
    }

    private func inform(_ title: String, _ detail: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        alert.runModal()
    }

    /// Saved when Caper was the active app at Restart to update.
    static let reopenInFrontKey = "reopen-in-front-v1"

    /// Whether this launch is the copy a restart to update reopened while
    /// Caper was in front (read once). macOS may refuse focus to an app the
    /// background updater opened, so the caller still orders its window
    /// above the others. A record older than 10 minutes is a restart that
    /// never reopened.
    public static func takeReopenInFront(defaults: UserDefaults = .standard) -> Bool {
        let savedAt = defaults.double(forKey: reopenInFrontKey)
        defaults.removeObject(forKey: reopenInFrontKey)
        let age = Date().timeIntervalSince1970 - savedAt
        return savedAt > 0 && age >= 0 && age < 10 * 60
    }

    private func prepareInBackground() {
        guard let updater, preparing == nil, !applying else { return }
        let process = Process()
        process.executableURL = updater
        process.arguments = ["prepare", "--current-build", String(build), "--install", Bundle.main.bundleURL.path]
        process.standardOutput = Pipe()
        process.standardError = FileHandle.nullDevice
        process.terminationHandler = { [weak self] finished in
            let data = (finished.standardOutput as? Pipe)?.fileHandleForReading.readDataToEndOfFile() ?? Data()
            let ready = finished.terminationStatus == 0 && Self.preparedOutput(data)
            let pid = finished.processIdentifier
            let owner = self
            Task { @MainActor in owner?.finishPreparing(pid: pid, ready: ready) }
        }
        do { try process.run() } catch { return }
        preparing = process
    }

    private func finishPreparing(pid: Int32, ready: Bool) {
        guard preparing?.processIdentifier == pid else { return }
        preparing = nil
        prepared = ready
    }

    nonisolated static func preparedOutput(_ data: Data) -> Bool {
        struct Output: Decodable { let prepared: Bool }
        let line = data.split(separator: UInt8(ascii: "\n")).first ?? Data()
        return (try? JSONDecoder().decode(Output.self, from: Data(line)))?.prepared == true
    }

    /// Ends a running prepare so it never touches the app while it is swapped.
    private func stopPreparing() {
        guard let process = preparing else { return }
        preparing = nil
        if process.isRunning {
            process.terminate()
            process.waitUntilExit()
        }
    }

    /// Caper is quitting normally (not restarting to update): when an update is
    /// prepared, the updater installs it once Caper exits, without reopening it.
    public func installOnQuit() {
        guard let updater, prepared, !applying, !poweringOff else { return }
        stopPreparing()
        let process = Process()
        process.executableURL = updater
        process.arguments = [
            "apply", "--current-build", String(build),
            "--install", Bundle.main.bundleURL.path,
            "--wait-pid", String(ProcessInfo.processInfo.processIdentifier),
            "--on-quit",
        ]
        applying = (try? process.run()) != nil
    }

    /// Starts the updater, which waits for this process to exit, then quits.
    private func restart() {
        guard let updater else { return }
        stopPreparing()
        let process = Process()
        process.executableURL = updater
        process.arguments = [
            "apply", "--current-build", String(build),
            "--install", Bundle.main.bundleURL.path,
            "--wait-pid", String(ProcessInfo.processInfo.processIdentifier),
        ]
        do {
            try process.run()
            applying = true
            if NSApp.isActive {
                UserDefaults.standard.set(Date().timeIntervalSince1970, forKey: Self.reopenInFrontKey)
                // Lets the reopened copy take focus, if macOS still honors it
                // once this one has quit.
                if let id = Bundle.main.bundleIdentifier { NSApp.yieldActivation(toApplicationWithBundleIdentifier: id) }
            }
            NSApp.terminate(nil)
        } catch {
            inform("Update failed", "Could not start the update: \(error.localizedDescription)")
        }
    }

    nonisolated static func parse(_ data: Data) -> Update? {
        struct Output: Decodable {
            let update: Bool
            let version: String?
            let notes: String?
            let changelog: [ChangelogEntry]?
            let history_complete: Bool?
            let can_apply: Bool?
            let last_error: String?
            let highlights: [DesktopUpdate.Highlight]?
            let released: String?
            let revision: String?
            let sequence: Int64?
            let download_size: Int64?
        }
        guard let output = try? JSONDecoder().decode(Output.self, from: data), output.update else { return nil }
        return Update(version: output.version ?? "", notes: output.notes ?? "",
                      changelog: output.changelog ?? [], historyComplete: output.history_complete ?? false,
                      canApply: output.can_apply ?? false, lastError: output.last_error,
                      highlights: output.highlights, released: output.released,
                      revision: output.revision, sequence: output.sequence,
                      downloadSize: output.download_size)
    }

    private nonisolated static func run(_ executable: URL, _ arguments: [String]) -> Result<Data, Error> {
        let process = Process()
        let output = Pipe()
        process.executableURL = executable
        process.arguments = arguments
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
            let data = output.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else {
                return .failure(UpdateCheckError())
            }
            return .success(data)
        } catch {
            return .failure(error)
        }
    }
}

private struct UpdateCheckError: LocalizedError {
    var errorDescription: String? { "Caper could not check for updates. Try again later." }
}
#endif
