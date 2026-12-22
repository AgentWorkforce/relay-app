import Foundation
import RelayDesktopCore

/// What Home asks the core's session index for before a question
/// (`skip_panel.evidence`): the chosen period, the chosen sessions, what is
/// hidden, and the tasks the app shows. `gtk/src/models/skip_panel/evidence.rs`
/// asks the same.
enum SkipEvidenceRequest {
    static let periods = ["Today", "This week", "This month"]
    /// A local answer that has written nothing by then gives way to the
    /// session index's own list (`SkipEvidence.fallback`).
    static let fallbackAfter: Duration = .seconds(45)

    /// The chosen Time scope's period, else today; its start in local time.
    static func period(_ scopes: [OrchestratorScope], now: Date = Date()) -> (label: String, since: Date) {
        let label = scopes.last(where: { $0.kind == "Time" && periods.contains($0.title) })?.title ?? "Today"
        var calendar = Calendar(identifier: .iso8601)
        calendar.timeZone = .current
        let component: Calendar.Component = label == "This week" ? .weekOfYear : (label == "This month" ? .month : .day)
        return (label, calendar.dateInterval(of: component, for: now)?.start ?? now)
    }

    /// The sessions a chosen Session, Person, Agent or Task scope names; nil
    /// when none narrows the question.
    static func keys(_ scopes: [OrchestratorScope], captured: [String: Set<String>], topics: [WorkGroupTopic]?) -> [String]? {
        var keys = Set<String>()
        var narrowed = false
        for scope in scopes {
            if SkipEvidenceRequest.namesSessions(scope), let ids = captured[scope.id] {
                narrowed = true
                keys.formUnion(ids)
            } else if scope.kind == "Task", scope.reference.hasPrefix("work-group:") {
                narrowed = true
                let id = String(scope.reference.dropFirst("work-group:".count))
                if let topic = topics?.first(where: { $0.id == id }) { keys.formUnion(members(topic)) }
            }
        }
        return narrowed ? keys.sorted() : nil
    }

    /// Scopes whose chosen sessions are the question's evidence: a session,
    /// or the sessions of one person's or one agent's agents.
    static func namesSessions(_ scope: OrchestratorScope) -> Bool {
        ["Session", "Person", "Agent"].contains(scope.kind)
    }

    /// Whether a chosen scope still applies: one whose captured text names a
    /// session hidden since is dropped. A period or a task names none; its
    /// text is read again when the question is sent.
    static func applies(_ scope: OrchestratorScope, captured: [String: Set<String>], hidden: Set<String>) -> Bool {
        captured[scope.id, default: []].isDisjoint(with: hidden)
    }

    static func members(_ topic: WorkGroupTopic) -> [String] {
        topic.members.flatMap(\.flattened).map { "\($0.session.source):\($0.session.sessionId)" }
    }

    static func task(_ topic: WorkGroupTopic) -> SkipEvidenceTask {
        var state: [String] = []
        if topic.state != .unknown { state.append(topic.state == .completed ? "completed" : "open") }
        if topic.openRequests > 0 { state.append(topic.openRequests == 1 ? "1 open request" : "\(topic.openRequests) open requests") }
        var summary = topic.generatedSummary
        if !topic.pullRequests.isEmpty {
            summary += (summary.isEmpty ? "" : " ") + "PRs: " + topic.pullRequests.prefix(6).map(\.text).joined(separator: ", ") + "."
        }
        return SkipEvidenceTask(keys: members(topic), state: state.isEmpty ? nil : state.joined(separator: ", "),
                                summary: summary, title: topic.label)
    }

    static func params(
        scopes: [OrchestratorScope], captured: [String: Set<String>], hidden: Set<String>,
        rows: [LocalSessionRow], topics: [WorkGroupTopic]?,
        references: [String: SkipEvidenceReference], now: Date = Date()
    ) -> SkipEvidenceParams {
        let (label, since) = period(scopes, now: now)
        let tasks = (topics ?? []).filter { $0.expiresAt.map { now < $0 } ?? true }.prefix(12).map(task)
        return SkipEvidenceParams(
            handles: references.values.sorted { $0.handle < $1.handle },
            hidden: hidden.sorted(),
            keys: keys(scopes, captured: captured, topics: topics),
            period: label,
            sinceMs: Int64(since.timeIntervalSince1970 * 1000),
            tasks: Array(tasks),
            titles: rows.filter { !hidden.contains($0.id) }.map {
                SkipEvidenceReference(handle: "", key: $0.id, title: $0.title)
            },
            untilMs: nil
        )
    }
}

/// Skip's `[S3]` citations as links that open the session.
enum SkipCitations {
    static let scheme = "agentrelay-skip"

    /// `text` with each known handle, alone or in a list such as
    /// `[S1, S4]`, turned into Markdown links labelled with the session's
    /// title. Unknown handles stay as written; code spans are left alone.
    static func linked(_ text: String, references: [String: SkipEvidenceReference]) -> String {
        guard !references.isEmpty, let pattern = try? NSRegularExpression(
            pattern: #"\[(S\d+(?:\s*,\s*S\d+)*)\](?!\()"#) else { return text }
        var result = ""
        var inCode = false
        for (index, part) in text.components(separatedBy: "`").enumerated() {
            if index > 0 { result += "`" }
            defer { inCode.toggle() }
            if inCode { result += part; continue }
            let ns = part as NSString
            var cursor = 0
            for match in pattern.matches(in: part, range: NSRange(location: 0, length: ns.length)) {
                result += ns.substring(with: NSRange(location: cursor, length: match.range.location - cursor))
                let handles = ns.substring(with: match.range(at: 1)).split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
                let links = handles.map { handle -> String in
                    guard let reference = references[handle] else { return "[\(handle)]" }
                    return "[\(label(reference.title))](\(url(reference.key).absoluteString))"
                }
                result += links.joined(separator: ", ")
                cursor = match.range.location + match.range.length
            }
            result += ns.substring(from: cursor)
        }
        return result
    }

    static func url(_ key: String) -> URL {
        var components = URLComponents()
        components.scheme = scheme
        components.host = "session"
        components.queryItems = [URLQueryItem(name: "key", value: key)]
        return components.url!
    }

    /// The session key a citation link names.
    static func key(_ url: URL) -> String? {
        guard url.scheme == scheme, url.host == "session" else { return nil }
        return URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "key" }?.value
    }

    private static func label(_ title: String) -> String {
        let flat = title.split(whereSeparator: \.isNewline).joined(separator: " ")
            .replacingOccurrences(of: "[", with: "(").replacingOccurrences(of: "]", with: ")")
        let short = flat.count <= 48 ? flat : String(flat.prefix(47)) + "…"
        return short.isEmpty ? "session" : short
    }
}
