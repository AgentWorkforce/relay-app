import Foundation

/// Which builds show beta features: Home's direct messages with Skip, the
/// Skip call button and Your work (`docs/beta-features.md`).
///
/// The build's own version decides, never a preference. A beta release is
/// `YYYY.M.N-beta.K`, the channel `desktop-release.yml` publishes it on; a
/// stable release has no suffix, so a stable build can never show a beta
/// feature. Local and CI builds (`0.0.0`, no bundle version, `-dev`) count
/// as beta. `gtk/src/beta_features.rs` decides the same; both test
/// `shared/beta-features/cases.json`. The app's `BetaFeatures.enabled`
/// reads its own bundle version; check it in views only, so a feature
/// graduates by deleting its checks and its stable path.
public enum BetaFeatures {
    /// Whether a build of `version` shows beta features: a beta release
    /// (`-beta.K`) or a development build (`-dev`, `0.0.0`, `development
    /// build`). Anything else is stable, an unknown version included.
    public static func isBeta(version: String) -> Bool {
        let version = version.trimmingCharacters(in: .whitespacesAndNewlines)
        if version == "0.0.0" || version == "development build" { return true }
        let release = version.split(separator: "+", maxSplits: 1, omittingEmptySubsequences: false).first ?? ""
        guard let dash = release.firstIndex(of: "-") else { return false }
        let pre = release[release.index(after: dash)...]
        if pre == "dev" { return true }
        guard pre.hasPrefix("beta.") else { return false }
        let number = pre.dropFirst("beta.".count)
        return !number.isEmpty && number.allSatisfy { $0.isASCII && $0.isNumber }
    }
}

/// What Home shows on a build, from its version: every beta feature's
/// decision in one value, so the views follow it and a test can check a
/// stable and a beta version (`BetaFeaturesTests`). `gtk/src/ui/skip_panel.rs`
/// and `gtk/src/ui/personal_work.rs` decide the same.
public struct BetaHome: Equatable, Sendable {
    /// Home's conversation with Skip.
    public enum Conversation: Equatable, Sendable {
        /// The person's direct messages with Skip on Agent Relay (beta).
        case skipDirectMessages
        /// Skip summarizes Home and answers questions about it, as in
        /// v2026.12.4 (stable).
        case pageSummary
    }

    public let conversation: Conversation
    /// Whether Home shows, and reads, Your work.
    public let showsYourWork: Bool
    /// Whether Home has the Skip call button.
    public let showsCallButton: Bool
    /// Whether the page shown is summarized on its own
    /// (`SkipPanelModel.summarizesPages`).
    public let summarizesPages: Bool

    public init(conversation: Conversation, showsYourWork: Bool, showsCallButton: Bool, summarizesPages: Bool) {
        self.conversation = conversation
        self.showsYourWork = showsYourWork
        self.showsCallButton = showsCallButton
        self.summarizesPages = summarizesPages
    }
}

extension BetaFeatures {
    /// Home on a build of `version`: a beta or development build has the
    /// Skip direct messages, the call button and Your work; a stable one has
    /// v2026.12.4's Home, where Skip summarizes the page.
    public static func home(version: String) -> BetaHome {
        let beta = isBeta(version: version)
        return BetaHome(
            conversation: beta ? .skipDirectMessages : .pageSummary,
            showsYourWork: beta,
            showsCallButton: beta,
            summarizesPages: !beta
        )
    }
}
