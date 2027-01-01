import Foundation

/// An explicitly uploaded Chat's shared copy, never a provider-auth fallback.
public enum UploadedChatHistory {
    public static let action = "Read uploaded copy"
    public static let localAction = "Read local transcript"
    public static let title = "Uploaded copy from Agent Relay"
    public static let detail = "Newer changes appear after upload. This is the shared copy, not a fresh read from Claude."
    public static let unavailable = "No uploaded transcript is available yet. Refresh after this chat finishes uploading."
    public static let scopeChanged = "Your account or workspace changed. Reopen this session to read its uploaded copy."

    public static func sessionID(for row: LocalSessionRow) -> String? {
        guard let upload = row.upload, upload.source == "claude", upload.included,
              upload.status == .uploaded, upload.originator == "claude-desktop",
              validID(upload.sessionId), row.relay?.registration?.spawn == nil else { return nil }
        if let relay = row.relay {
            guard relay.target.kind == .claudeCloud, relay.target.id == upload.sessionId else { return nil }
        }
        return upload.sessionId
    }

    private static func validID(_ id: String) -> Bool {
        guard id.hasPrefix("cse_") else { return false }
        let body = id.dropFirst(4)
        return (16...128).contains(body.utf8.count) && body.utf8.allSatisfy {
            (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0)
        }
    }
}

/// Cloud cursors are opaque; its pages are newest first and continue backwards.
public struct UploadedChatPages {
    public private(set) var entries: [LocalTranscriptEntry] = []
    public private(set) var cursor: String?
    public private(set) var complete = false
    private var cursors = Set<String>()
    private var pages = 0

    public init() {}

    public mutating func append(_ page: CloudTranscriptPage) throws {
        guard pages < 200 else { throw Failure("The uploaded transcript reached its page limit. The displayed copy is incomplete.") }
        guard entries.count + page.entries.count <= 10_000,
              entries.reduce(0, { $0 + $1.text.utf8.count }) + page.entries.reduce(0, { $0 + $1.text.utf8.count }) <= 16 * 1024 * 1024 else {
            throw Failure("The uploaded transcript reached its size limit. The displayed copy is incomplete.")
        }
        if let next = page.nextCursor, !cursors.insert(next).inserted {
            throw Failure("The uploaded transcript stopped advancing. The displayed copy is incomplete.")
        }
        var known = Dictionary(entries.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var older: [LocalTranscriptEntry] = []
        for entry in page.entries.reversed() {
            if let previous = known[entry.id] {
                guard previous == entry else { throw Failure("The uploaded transcript changed while it was being read. Refresh this session.") }
            } else {
                known[entry.id] = entry
                older.append(entry)
            }
        }
        entries = older + entries
        cursor = page.nextCursor
        complete = cursor == nil
        pages += 1
    }

    private struct Failure: LocalizedError {
        let message: String
        init(_ message: String) { self.message = message }
        var errorDescription: String? { message }
    }
}
