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
