import Foundation

/// Bridge targets contain both the T3 environment and the thread. Only a
/// currently listed local thread can produce an app link.
public enum T3ThreadLink {
    public static func url(for session: LocalSession?) -> URL? {
        guard let session, session.target.kind == .t3, session.live, session.running != false else { return nil }
        let parts = session.target.id.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2, parts.allSatisfy(validPart) else { return nil }
        return URL(string: "t3code://threads/\(parts[0])/\(parts[1])")
    }

    private static func validPart(_ part: Substring) -> Bool {
        (1...128).contains(part.utf8.count) && part != "." && part != ".." && part.utf8.allSatisfy {
            switch $0 {
            case 48...57, 65...90, 97...122, 45, 46, 58, 95: true
            default: false
            }
        }
    }
}
