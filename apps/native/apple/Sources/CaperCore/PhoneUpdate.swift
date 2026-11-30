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

    public static var installed: Int64? {
        installedBuild(version: Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String,
                       revision: Bundle.main.object(forInfoDictionaryKey: "CaperSourceRevision") as? String)
    }
}
