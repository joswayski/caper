import Foundation

/// "Joined the space" messages, which the server posts for a newcomer
/// (`content.event == "joined"`; `content.text` is the fallback older clients
/// show). Each join renders as its own quiet line ("Ana joined the space.")
/// with normal message interactions (reactions, replies, threads, pins and
/// actions, except editing). They never group with neighbouring messages and
/// never take the "New messages" line.
public enum JoinRuns {
    public static let joinedEvent = "joined"
    public static let suffix = " joined the space."

    /// The whole sentence, as VoiceOver reads it.
    public static func sentence(_ name: String) -> String {
        "\(name)\(suffix)"
    }
}
