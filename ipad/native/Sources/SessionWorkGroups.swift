import Foundation

struct SessionWorkGroupRef: Decodable, Hashable {
    let source: String
    let sessionId: String
}

struct SessionWorkGroup: Decodable, Identifiable {
    struct Evidence: Decodable {
        let session: SessionWorkGroupRef
        let observedAt: Date
        let kind: String
    }

    struct Member: Decodable {
        struct Presence: Decodable {
            let observedAt: Date
            let expiresAt: Date

            func isCurrent(at now: Date) -> Bool {
                observedAt <= now && now < expiresAt
            }
        }

        let session: SessionWorkGroupRef
        let displayName: String?
        let registrationRef: String?
        let presence: Presence?
        let lifecycle: String
        let outcome: String
        let humanDecision: String
        let membershipEvidence: [Evidence]
    }

    struct Decision: Decodable {
        let status: String
        let evidence: [Evidence]
    }

    let id: String
    let summary: String?
    let memberCount: Int
    let members: [Member]
    let decisions: [Decision]
}

struct SessionWorkGroupsPage: Decodable {
    static let version = "session-intel-work-groups/1"

    let contract: String
    let workspace: String
    let snapshotId: String
    let asOf: String
    let groups: [SessionWorkGroup]
    let nextCursor: String?

    static func decode(_ data: Data) throws -> Self {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { decoder in
            let container = try decoder.singleValueContainer()
            let timestamp = try container.decode(String.self)
            if let date = (try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(timestamp))
                ?? (try? Date.ISO8601FormatStyle().parse(timestamp)) {
                return date
            }
            throw DecodingError.dataCorruptedError(in: container, debugDescription: "Invalid work-group timestamp")
        }
        return try decoder.decode(Self.self, from: data)
    }
}

enum SessionWorkGroupsReader {
    enum PageError: Error {
        case staleCursor
        case unavailable
        case denied

        static func forHTTPStatus(_ status: Int?) -> Self? {
            switch status {
            case 409: .staleCursor
            case 404, 405, 501: .unavailable
            case 401, 403: .denied
            default: nil
            }
        }
    }

    enum Result {
        case groups([SessionWorkGroup])
        case unavailable
        case denied
    }

    struct InconsistentSnapshot: Error {}

    private static let pageLimit = 20

    static func path(workspaceID: String, cursor: String?) -> String {
        // Cloud workspace IDs are UUIDs. Use unreserved query characters so
        // a form-style server cannot interpret a cursor's literal + as space.
        let route = "/workspaces/\(workspaceID)/session-intel/work-groups"
        let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
        guard let cursor, let encoded = cursor.addingPercentEncoding(withAllowedCharacters: unreserved) else { return route }
        return route + "?cursor=" + encoded
    }

    static func read(workspaceID: String, fetch: (String?) async throws -> SessionWorkGroupsPage) async throws -> Result {
        do {
            do {
                return try await traverse(workspaceID: workspaceID, fetch: fetch)
            } catch PageError.staleCursor {
                // A continuation is bound to its snapshot. Start at page one
                // and discard every group from the abandoned traversal.
                return try await traverse(workspaceID: workspaceID, fetch: fetch)
            }
        } catch PageError.staleCursor {
            return .unavailable
        } catch PageError.unavailable {
            return .unavailable
        } catch PageError.denied {
            return .denied
        }
    }

    private static func traverse(workspaceID: String, fetch: (String?) async throws -> SessionWorkGroupsPage) async throws -> Result {
        var cursor: String?
        var cursors = Set<String>()
        var snapshot: (id: String, asOf: String)?
        var groupIDs = Set<String>()
        var groups: [SessionWorkGroup] = []

        for _ in 0..<pageLimit {
            try Task.checkCancellation()
            let page = try await fetch(cursor)
            try Task.checkCancellation()
            guard page.contract == SessionWorkGroupsPage.version else { return .unavailable }
            guard page.workspace == workspaceID, !page.snapshotId.isEmpty, !page.asOf.isEmpty else {
                throw InconsistentSnapshot()
            }
            if let snapshot {
                guard page.snapshotId == snapshot.id, page.asOf == snapshot.asOf else { throw InconsistentSnapshot() }
            } else {
                snapshot = (page.snapshotId, page.asOf)
            }
            for group in page.groups {
                let members = Set(group.members.map(\.session))
                guard !group.id.isEmpty, groupIDs.insert(group.id).inserted,
                      group.memberCount > 0, group.memberCount == group.members.count,
                      members.count == group.memberCount,
                      members.allSatisfy({ !$0.source.isEmpty && !$0.sessionId.isEmpty }) else {
                    throw InconsistentSnapshot()
                }
                groups.append(group)
            }
            guard let next = page.nextCursor, !next.isEmpty else { return .groups(groups) }
            guard cursors.insert(next).inserted else { return .unavailable }
            cursor = next
        }
        return .unavailable
    }
}
