import Foundation

/// "Update available" on iPhone: release.yml records the newest build
/// TestFlight hands to testers, and the app offers it when that is newer than
/// the installed one. Development builds never check.
public enum PhoneUpdate {
    /// The public TestFlight link; with the app installed it opens Caper's page
    /// in TestFlight, where the update is.
    public static let testFlight = URL(string: "https://testflight.apple.com/join/khGQMuYP")!

    /// This release build's number: CFBundleVersion "2026111903.1" (build and
    /// upload attempt) is 2026111903. Nil without a release source revision.
    public static func installedBuild(version: String?, revision: String?) -> Int64? {
        guard let revision, WhatsNewSnapshot.validRevision(revision),
              let first = version?.split(separator: ".", omittingEmptySubsequences: false).first,
              let build = Int64(first), build > 0 else { return nil }
        return build
    }

    /// Whether TestFlight has a newer build for this phone. `newest` is the
    /// build every tester can install; `internalBuild`, the newest one internal
    /// testers have. Only internal testers can run a build newer than `newest`,
    /// so only those phones are offered `internalBuild`: public-link testers never
    /// see an update TestFlight doesn't show them.
    public static func available(installed: Int64, newest: Int64, internalBuild: Int64?) -> Bool {
        if installed > newest, let internalBuild { return internalBuild > installed }
        return newest > installed
    }

    public static var installed: Int64? {
        installedBuild(version: Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String,
                       revision: Bundle.main.object(forInfoDictionaryKey: "CaperSourceRevision") as? String)
    }
}
