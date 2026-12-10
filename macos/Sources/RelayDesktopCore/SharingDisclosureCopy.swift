import Foundation

/// What a person is told before choosing what to share, in sign-in and in
/// Settings › Session sharing. Matches desktop-core's `sharing_disclosure`
/// word for word; the GTK test
/// `sharing_disclosure::tests::the_copy_matches_the_mac_word_for_word` reads
/// this file.
public enum SharingDisclosureCopy {
    public static let title = "Before you choose what to share"
    public static let cliSessionsTitle = "Interactive CLI sessions"
    public static let cliSessionsDetail = "Agent Relay reads the sessions you run in coding CLIs on this computer, such as Claude Code and Codex, from their local transcripts: your prompts, the agent's replies and its tool activity. Sharing a session uploads that content to your workspace."
    public static let policyTitle = "Your upload policy"
    public static let signInPolicyNote = "Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another."
    /// The disclosure's whole text behind it, closed at first, in a site
    /// build's sign-in, under `signInPolicyNote` alone.
    public static let details = "Details"
    public static let relayNotUploaded = "Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
    public static let antigravityTitle = "Antigravity"
    public static let antigravityDetail = "Antigravity conversations include your requests, Antigravity's replies and the step records it saves with them, such as tool calls and reasoning, along with conversation titles and the subagent conversations it started."
    public static let selectionsTitle = "Your choices are kept"
    public static let selectionsDetail = "Sessions you turned Upload session on or off for keep that choice when the upload policy changes. Changing the policy never deletes anything already uploaded."
    public static let relayMetadataTitle = "Sessions on the relay"
    public static let relayMetadataDetail = "With Automatically connect sessions to Relay on, sessions you run on this computer join your workspace's relay by themselves so its agents can message them. Your workspace sees each one's name, title, repository and computer. That is not an upload: a session's conversation uploads only as your upload policy says. Hide a chat, or turn the setting off in Settings, to keep sessions off the relay."
    public static let hideDeleteTitle = "Hidden chats and Delete from Cloud"
    public static let hideDeleteDetail = "A chat you hid has stopped sharing and keeps any copy already in Cloud; Unhide shows it again without turning its sharing back on. Delete from Cloud removes a session's cloud copies and stops future uploads; your local history stays on this computer."
    /// The Mac's `OrganizationPolicy.managed`, after a policy the
    /// organization sets.
    public static let managed = "Managed by your organization."

    public struct Point: Equatable, Hashable, Sendable {
        public let title: String
        public let detail: String
    }

    /// The policy in effect, by its title, and whether the organization
    /// sets it.
    public static func policyLine(_ mode: SharingMode, managed: Bool) -> String {
        let line = "Your upload policy is “\(mode.title)”."
        return managed ? "\(line) \(Self.managed)" : line
    }

    /// The upload policy's detail in Settings.
    public static func settingsPolicy(_ mode: SharingMode, managed: Bool) -> String {
        "\(policyLine(mode, managed: managed)) \(relayNotUploaded)"
    }

    /// The upload policy's detail in sign-in, which always shares only
    /// chosen sessions.
    public static var signInPolicy: String {
        "\(policyLine(.selected, managed: false)) \(signInPolicyNote) \(relayNotUploaded)"
    }

    /// The points, in order, with `policy` as the upload policy's detail.
    public static func points(policy: String) -> [Point] {
        [
            Point(title: cliSessionsTitle, detail: cliSessionsDetail),
            Point(title: policyTitle, detail: policy),
            Point(title: antigravityTitle, detail: antigravityDetail),
            Point(title: selectionsTitle, detail: selectionsDetail),
            Point(title: hideDeleteTitle, detail: hideDeleteDetail),
            Point(title: relayMetadataTitle, detail: relayMetadataDetail),
        ]
    }
}
