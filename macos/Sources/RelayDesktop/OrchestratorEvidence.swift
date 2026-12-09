import Foundation
import RelayDesktopCore

/// Evidence already visible to this owner; no transcript or roster lookup occurs.
enum OrchestratorEvidence {
    /// The reader supplies its own row and visible lines. A Chat selection
    /// never borrows a different session selected on the Sessions page.
    static func reader(_ row: LocalSessionRow, entries: [LocalTranscriptEntry]) -> (OrchestratorScope, String) {
        let scope = OrchestratorScope(kind: "Session", title: String(row.title.prefix(160)), reference: "session:\(row.id)")
        return (scope, String(SkipPageDescriber.session(row, entries: entries).text.prefix(10_000)))
    }

    static func metadata(_ rows: [LocalSessionRow], period: String? = nil, now: Date = Date()) -> String {
        let date = ISO8601DateFormatter()
        var lines = ["Visible session metadata snapshot: \(date.string(from: now))"]
        var selected = rows
        if let period {
            lines.append("Requested time filter: \(period). Use only the timestamps below; unknown timestamps are not evidence of activity in that period.")
            var calendar = Calendar(identifier: .iso8601)
            calendar.timeZone = .current
            let component: Calendar.Component = period == "This week" ? .weekOfYear : (period == "This month" ? .month : .day)
            if let start = calendar.dateInterval(of: component, for: now)?.start {
                selected = rows.filter { row in [row.updatedAt, row.createdAt].compactMap { $0 }.contains { start <= $0 && $0 <= now } }
                lines.append("Local period starts at \(date.string(from: start)); snapshot ends at \(date.string(from: now)).")
            }
        }
        if selected.isEmpty { lines.append("No matching visible session evidence. Reference only; no additional sessions were read.") }
        for row in selected.prefix(60) {
            lines.append("- \(row.title.prefix(160)) [\(row.source):\(row.sessionID)]; updated_at=\(row.updatedAt.map { date.string(from: $0) } ?? "unknown"); created_at=\(row.createdAt.map { date.string(from: $0) } ?? "unknown")")
        }
        return String(lines.joined(separator: "\n").prefix(10_000))
    }

    static func rosterRows(_ subject: RosterAgent, roster: [RosterAgent], visible: [LocalSessionRow]) -> [LocalSessionRow] {
        let agents: [RosterAgent]
        if subject.kind == "human" {
            agents = roster.filter { agent in agent.kind == "agent" && subject.ownerHash.map { !$0.isEmpty && agent.ownerHash == $0 } == true }
        } else { agents = [subject] }
        return Array(visible.filter { row in agents.contains { agent in
            (agent.address.map { !$0.isEmpty && row.relay?.registration?.address == $0 } == true)
                || (agent.provider == row.source && agent.sessionId == row.sessionID)
        } }.prefix(60))
    }

    static func task(_ group: WorkGroupTopic, visible: [LocalSessionRow], now: Date = Date()) -> (OrchestratorScope, String)? {
        guard group.expiresAt.map({ now < $0 }) ?? true else { return nil }
        let group = group.refreshed(at: now)
        let rows = visible.filter { row in group.members.flatMap(\.flattened).contains { $0.session.source == row.source && $0.session.sessionId == row.sessionID } }
        let summary = group.generatedSummary.isEmpty ? "No current generated summary is available." : group.generatedSummary
        return (OrchestratorScope(kind: "Task", title: group.label, reference: "work-group:\(group.id)"), String("Task summary: \(summary)\n\(metadata(rows, now: now))".prefix(10_000)))
    }
}
