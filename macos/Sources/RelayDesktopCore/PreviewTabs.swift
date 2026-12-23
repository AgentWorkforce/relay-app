import Foundation

/// The header's Chat and Agents tabs are still in preview: beta, alpha and
/// development builds show them, stable builds do not.
public enum PreviewTabs {
    /// Whether a build of `version` shows the tabs. A stable release is
    /// `major.minor.patch` with no prerelease label; everything else (a
    /// `-beta.N` version, `0.0.0`, a development build's placeholder) is a
    /// preview build.
    public static func shown(version: String) -> Bool {
        let core = version.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: "+", maxSplits: 1, omittingEmptySubsequences: false)[0]
        let numbers = core.split(separator: ".", omittingEmptySubsequences: false).map { piece in
            piece.allSatisfy(\.isASCIIDigit) ? Int(piece) : nil
        }
        guard numbers.count == 3, let parsed = numbers as? [Int] else { return true }
        return parsed == [0, 0, 0]
    }
}

private extension Character {
    var isASCIIDigit: Bool { isASCII && isNumber }
}
