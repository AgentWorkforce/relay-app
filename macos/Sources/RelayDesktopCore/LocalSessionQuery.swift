import Foundation

/// One entry of Sessions' Filter menu: a search tag it toggles.
public struct SessionQuickFilter: Identifiable, Equatable {
    public let title: String
    public let field: String
    public let value: String
    public var id: String { field + ":" + value }

    /// The spec's Filter menu, as far as this computer's sessions can answer
    /// it: no read state or other machines yet, so no Unread or machines.
    public static let all = [
        SessionQuickFilter(title: "Active", field: "is", value: "active"),
        SessionQuickFilter(title: "On the relay", field: "is", value: "on-relay"),
        SessionQuickFilter(title: "Local only", field: "upload", value: "local"),
    ]
    public static let menuTitle = "Filter"

    /// How many of these the search has on, for the Filter button's badge.
    public static func selectedCount(in search: String) -> Int {
        let query = LocalSessionQuery(search)
        return all.filter { query.containsSelection($0.field, value: $0.value) }.count
    }
}

/// A small, local-only search language. Menu choices edit this same query.
public struct LocalSessionQuery {
    public struct Term {
        public let raw: String
        public let field: String?
        public let value: String
        public let excluded: Bool
        public var displayTitle: String {
            if field == "agent", !excluded {
                return AgentFilter(value).tooShort ? raw + " (too short)" : raw
            }
            let value = value.lowercased()
            if field == "is", ["on-relay", "off-relay"].contains(value) {
                return (value == "on-relay") != excluded ? "On the relay" : "Not on the relay"
            }
            if field == "harness" || field == "source" {
                let name = HarnessName.of(self.value)
                return excluded ? "Not " + name : name
            }
            guard let field, let title = Self.titles[field]?[value] else { return raw }
            return excluded ? "Not " + title.prefix(1).lowercased() + title.dropFirst() : title
        }
        /// Filters as the search suggestions name them, shown in the tag.
        static let titles: [String: [String: String]] = [
            "is": ["active": "Active", "inactive": "Inactive"],
            "upload": ["uploaded": "Uploaded", "in-progress": "Waiting to upload",
                       "local": "Local only", "discovering": "Indexing"],
        ]
        fileprivate let dates: (Date, Date)?
    }
    public let terms: [Term]
    /// When `is:active` judges a Devin Cloud session's activity: when the
    /// query was made, unless a caller judges a whole snapshot at its time.
    public var nowMs = currentTimeMs()
    private static let fields: Set<String> = ["title", "project", "harness", "source", "path", "id", "agent", "is", "upload", "updated", "after", "before"]

    public init(_ query: String) {
        var words: [String] = [], word = "", quoted = false, escaped = false
        for char in query {
            if char.isWhitespace && !quoted {
                if !word.isEmpty { words.append(word); word = "" }
            } else {
                word.append(char)
                if char == "\"" && !escaped { quoted.toggle() }
            }
            escaped = char == "\\" && !escaped
        }
        if !word.isEmpty { words.append(word) }
        var index = 0, terms: [Term] = []
        while index < words.count {
            var raw = words[index]
            // Accept `title: Foo` as well as `title:Foo`.
            if raw.hasSuffix(":"), index + 1 < words.count, (!words[index + 1].contains(":") || words[index + 1].hasPrefix("\"")) {
                index += 1; raw += words[index]
            }
            if let value = Self.agentToken(raw) {
                terms.append(Term(raw: raw, field: "agent", value: value, excluded: false, dates: nil))
                index += 1
                continue
            }
            let excluded = raw.hasPrefix("-") && raw.count > 1
            let body = excluded ? String(raw.dropFirst()) : raw
            let parts = body.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
            var field = parts.count == 2 && Self.fields.contains(parts[0].lowercased()) ? parts[0].lowercased() : nil
            var value = field == nil ? body : String(parts[1])
            if value.hasPrefix("\""), value.hasSuffix("\""), value.count >= 2 {
                value = String(value.dropFirst().dropLast())
            }
            value = value.replacingOccurrences(of: "\\\"", with: "\"")
            // `agent:@x` and `agent:x` name the same agent as `@x`.
            if field == "agent" {
                value = Self.agentValue(value.hasPrefix("@") ? String(value.dropFirst()) : value)
                if value.utf8.count > Self.agentMaxLength { field = nil; value = body }
            }
            terms.append(Term(raw: raw, field: field, value: value, excluded: excluded, dates: ["updated", "after", "before"].contains(field ?? "") ? Self.dateBounds(value, field: field!) : nil))
            index += 1
        }
        self.terms = terms
    }

    public func value(for field: String) -> String? {
        terms.last { $0.field == field && !$0.excluded }?.value
    }

    /// Remove one visible query term without changing other filters or search words.
    public func removingTerm(at index: Int) -> String {
        terms.enumerated().filter { $0.offset != index }.map { $0.element.raw }.joined(separator: " ")
    }

    public func setting(_ field: String, to value: String?) -> String {
        var parts = terms.filter { $0.field != field }.map(\.raw)
        let agent = (value.map { $0.hasPrefix("@") ? String($0.dropFirst()) : $0 } ?? "").lowercased()
        if field == "agent", Self.agentToken("@" + agent) != nil {
            // Agents are written the way people type them: `@name`.
            parts.append("@" + agent)
        } else if let value, !value.isEmpty {
            let escaped = value.replacingOccurrences(of: "\"", with: "\\\"")
            parts.append(field + ":" + (value.contains(where: \.isWhitespace) ? "\"\(escaped)\"" : escaped))
        }
        return parts.joined(separator: " ")
    }

    /// Menu edits clear equivalent qualifiers so typed and clicked filters agree.
    public func applyingFilter(_ field: String, to value: String?) -> String {
        let aliases = field == "harness" ? ["source"] : field == "updated" ? ["after", "before"] : []
        var query = self
        for alias in aliases { query = LocalSessionQuery(query.setting(alias, to: nil)) }
        return query.setting(field, to: value)
    }

    private static func selectionField(_ field: String) -> String { field == "source" ? "harness" : field }

    public func containsSelection(_ field: String, value: String) -> Bool {
        terms.contains { !$0.excluded && Self.selectionField($0.field ?? "") == Self.selectionField(field) && $0.value.lowercased() == value.lowercased() }
    }

    private static func opposite(_ field: String, _ left: String, _ right: String) -> Bool {
        guard field == "is" || field == "upload" else { return false }
        let pair = Set([left.lowercased(), right.lowercased()])
        if field == "is" { return pair == ["active", "inactive"] || pair == ["on-relay", "off-relay"] }
        if field == "upload" {
            return pair == ["local", "in-progress"] || (left.lowercased() != right.lowercased() && (pair.contains("none") || pair.contains("discovering")))
        }
        return false
    }

    private func conflictsWithSelection(_ field: String, value: String) -> Bool {
        terms.contains { Self.selectionField($0.field ?? "") == Self.selectionField(field)
            && (($0.excluded && $0.value.lowercased() == value.lowercased()) || (!$0.excluded && Self.opposite(field, $0.value, value))) }
    }

    /// Commit a highlighted completion, replacing only its matching trailing fragment.
    public static func completingSuggestion(_ text: String, field: String, value: String, title: String) -> String {
        let terms = LocalSessionQuery(text).terms
        let matches: (String) -> Bool = { fragment in
            !fragment.isEmpty && (value.localizedCaseInsensitiveContains(fragment) || title.localizedCaseInsensitiveContains(fragment))
        }
        var removed = 0
        if let last = terms.last, !last.excluded {
            if let lastField = last.field, Self.selectionField(lastField) == Self.selectionField(field) {
                if last.value.lowercased() != value.lowercased() && (last.value.isEmpty || matches(last.value)) { removed = 1 }
            } else if last.field == nil {
                var suffix: [String] = []
                for term in terms.reversed() {
                    guard term.field == nil, !term.excluded else { break }
                    suffix.insert(term.value, at: 0)
                    if matches(suffix.joined(separator: " ")) { removed = suffix.count }
                }
            }
        }
        let base = removed == 0 ? text : terms.dropLast(removed).map(\.raw).joined(separator: " ")
        return selectingSuggestion(base, field: field, value: value, selected: true)
    }

    /// Directional keyboard selection is idempotent: Right adds, Left removes.
    public static func selectingSuggestion(_ text: String, field: String, value: String, selected: Bool) -> String {
        let query = LocalSessionQuery(text)
        if selected && query.containsSelection(field, value: value) && query.conflictsWithSelection(field, value: value) {
            let kept = query.terms.filter { term in
                Self.selectionField(term.field ?? "") != Self.selectionField(field)
                    || !(term.excluded ? term.value.lowercased() == value.lowercased() : Self.opposite(field, term.value, value))
            }.map(\.raw).joined(separator: " ")
            return kept + " "
        }
        guard query.containsSelection(field, value: value) != selected else { return text }
        return suggesting(text, field: field, value: value)
    }

    /// Toggle a choice, completing only an unfinished qualifier prefix.
    public static func suggesting(_ text: String, field: String, value: String) -> String {
        let query = LocalSessionQuery(text)
        guard !value.isEmpty else { return query.applyingFilter(field, to: nil) }
        var parts = query.terms.map(\.raw)
        if text.last?.isWhitespace != true, let last = query.terms.last {
            let token = last.raw.lowercased()
            let suggestion = field == "agent"
                ? LocalSessionQuery("").setting(field, to: value).lowercased()
                : field.lowercased() + ":" + value.lowercased()
            let qualifierPrefix = last.field == nil && !token.isEmpty && field.lowercased().hasPrefix(token)
            let valuePrefix = (last.field == field || (field == "agent" && token == "@"))
                && token != suggestion && suggestion.hasPrefix(token)
            if !last.excluded && (qualifierPrefix || valuePrefix) { parts.removeLast() }
        }
        let base = LocalSessionQuery(parts.joined(separator: " "))
        if base.containsSelection(field, value: value) {
            parts = base.terms.filter {
                $0.excluded || Self.selectionField($0.field ?? "") != Self.selectionField(field) || $0.value.lowercased() != value.lowercased()
            }.map(\.raw)
        } else {
            parts = base.terms.filter { term in
                Self.selectionField(term.field ?? "") != Self.selectionField(field)
                    || !(term.excluded ? term.value.lowercased() == value.lowercased() : Self.opposite(field, term.value, value))
            }.map(\.raw)
            parts.append(LocalSessionQuery("").setting(field, to: value))
        }
        if parts.isEmpty { return "" }
        return parts.joined(separator: " ") + " "
    }

    private var oppositeSelectionError: String? {
        for term in terms where !term.excluded {
            if let field = term.field, ["is", "upload"].contains(field), terms.contains(where: { !$0.excluded && $0.field == field && Self.opposite(field, term.value, $0.value) }) {
                return field == "is" ? (["on-relay", "off-relay"].contains(term.value.lowercased()) ? "Choose either receives messages or does not receive messages." : "Choose either is:active or is:inactive.") : "Choose compatible upload filters; opposite states cannot be combined."
            }
        }
        return nil
    }

    public var error: String? {
        if let error = oppositeSelectionError { return error }
        for term in terms {
            guard let field = term.field else { continue }
            if term.value.isEmpty { return "Add a value after \(field):" }
            if ["updated", "after", "before"].contains(field), term.dates == nil {
                return "Use a date like updated:2026-10-01, updated:>=2026-10-01, or updated:2026-10-01..2026-10-11 (UTC)."
            }
            if field == "is", !["active", "inactive", "on-relay", "off-relay"].contains(term.value.lowercased()) {
                return "Use is:active, is:inactive, is:on-relay, or is:off-relay."
            }
            if field == "upload", !(["in-progress", "none"] + SessionUploadState.allCases.map(\.rawValue)).contains(term.value.lowercased()) {
                return "Use upload:uploaded, upload:local, upload:in-progress, or upload:discovering."
            }
        }
        return nil
    }

    public func matches(_ row: LocalSessionRow, uploadState: SessionUploadState? = nil) -> Bool {
        guard oppositeSelectionError == nil else { return false }
        // Discovery can lead the catalog; absence alone is not an upload failure.
        let state = uploadState ?? row.upload.map { SessionUploadState(session: $0, status: nil) } ?? .discovering
        let text = [row.title, row.source, row.project, row.directory, row.id, row.agentNames].joined(separator: " ")
        // An alias, the name it points at and the address all find the session.
        let agentNames = row.agentNameList
        let filter = agentFilter
        var alternatives: [String: Bool] = [:]
        for term in terms {
            let value = term.value.lowercased()
            let match: Bool
            switch term.field {
            case "title": match = row.title.localizedCaseInsensitiveContains(value)
            case "project": match = row.project.localizedCaseInsensitiveContains(value)
            case "harness", "source": match = row.source.lowercased() == value
            case "path": match = row.directory.localizedCaseInsensitiveContains(value)
            case "id": match = row.id.localizedCaseInsensitiveContains(value)
            // Only the first agent filters; later ones are shown, not applied.
            case "agent":
                if term.excluded { match = AgentFilter(value).matches(agentNames) }
                else { match = filter.map { $0.value != value || $0.matches(agentNames) } ?? true }
            case "is":
                switch value {
                case "active": match = row.relay?.isActive(nowMs: nowMs) == true
                case "inactive": match = row.relay?.isActive(nowMs: nowMs) != true
                case "on-relay": match = row.relay?.registration != nil
                case "off-relay": match = row.relay?.registration == nil
                default: match = false
                }
            case "upload":
                if value == "none" { match = row.upload == nil }
                else if value == "in-progress" { match = state.isPending }
                else { match = state.rawValue == value }
            case "updated", "after", "before":
                if let date = row.updatedAt, let bounds = term.dates {
                    match = date >= bounds.0 && date < bounds.1
                } else { match = false }
            default: match = text.localizedCaseInsensitiveContains(value)
            }
            if term.excluded {
                if match { return false }
            } else if let field = term.field, ["harness", "source", "project", "upload"].contains(field) {
                let key = Self.selectionField(field)
                alternatives[key] = (alternatives[key] ?? false) || match
            } else if !match { return false }
        }
        return alternatives.values.allSatisfy { $0 }
    }

    private static func dateBounds(_ value: String, field: String) -> (Date, Date)? {
        func day(_ text: String) -> Date? {
            guard text.count == 10 else { return nil }
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: "en_US_POSIX")
            formatter.calendar = Calendar(identifier: .gregorian)
            formatter.timeZone = TimeZone(secondsFromGMT: 0)
            formatter.dateFormat = "yyyy-MM-dd"
            formatter.isLenient = false
            guard let date = formatter.date(from: text), formatter.string(from: date) == text else { return nil }
            return date
        }
        if field == "after", let date = day(value) { return (date.addingTimeInterval(86400), .distantFuture) }
        if field == "before", let date = day(value) { return (.distantPast, date) }
        if field != "updated" { return nil }
        if value.contains("..") {
            let parts = value.components(separatedBy: "..")
            guard parts.count == 2 else { return nil }
            let start = parts[0].isEmpty || parts[0] == "*" ? Date.distantPast : day(parts[0])
            let end = parts[1].isEmpty || parts[1] == "*" ? Date.distantFuture : day(parts[1])?.addingTimeInterval(86400)
            guard let start, let end, start < end else { return nil }
            return (start, end)
        }
        for op in [">=", "<=", ">", "<"] where value.hasPrefix(op) {
            guard let date = day(String(value.dropFirst(op.count))) else { return nil }
            switch op {
            case ">=": return (date, .distantFuture)
            case ">": return (date.addingTimeInterval(86400), .distantFuture)
            case "<=": return (.distantPast, date.addingTimeInterval(86400))
            default: return (.distantPast, date)
            }
        }
        return day(value).map { ($0, $0.addingTimeInterval(86400)) }
    }
}

/// The note shown beside the chips when a query names more than one agent.
public let oneAgentAtATime = "One agent at a time"

/// The agent a session search is narrowed to: the first `@name` (or
/// `agent:name`) in the query. The read-API v1 mapping is documented on the
/// core's `AgentFilter` (desktop-core `session_query.rs`): one exact value per
/// request, no leading `@`, `@node` kept, at most 200 characters; a trailing
/// `*` is sent only after the server answered `agentMatch = "prefix"`; agent
/// and free text are never combined on the wire; refusals map through
/// `LocalSessionQuery.agentRefusal`.
public struct AgentFilter: Equatable {
    /// A prefix needs at least this many letters or digits before the `*`.
    public static let minPrefix = 3
    /// The lowercased value, star included when `prefix` is set.
    public let value: String
    /// The value ends in `*`: a prefix match on the same names.
    public let prefix: Bool

    public init(_ value: String) {
        self.value = LocalSessionQuery.agentValue(value)
        prefix = self.value.hasSuffix("*")
    }

    /// The value without the prefix star.
    public var stem: String { prefix ? String(value.dropLast()) : value }

    /// A prefix with fewer than `minPrefix` letters or digits before the star
    /// matches nothing.
    public var tooShort: Bool {
        prefix && stem.unicodeScalars.filter { $0.isASCII && CharacterSet.alphanumerics.contains($0) }.count < Self.minPrefix
    }

    /// Whether any of a session's agent names (name, alias, address) is this
    /// agent: equal ignoring case, or starting with the stem for a prefix.
    public func matches(_ names: [String]) -> Bool {
        guard !tooShort else { return false }
        return names.contains { name in
            let name = name.lowercased()
            return prefix ? name.hasPrefix(stem) : name == value
        }
    }
}

/// What to show when the read API refuses a query's agent filter.
public struct AgentRefusal: Equatable {
    /// The notice for the user.
    public let notice: String
    /// The free text to run instead, without the agent filter; `nil` means no
    /// results at all (an agent-only query never falls back to text, local or
    /// buffered rows).
    public let freeText: String?
}

public extension LocalSessionQuery {
    /// The longest agent value (without the `@`, star included) the read API
    /// accepts; it answers a longer one with 400 `invalid_request`. A longer
    /// `@word` is free text.
    static let agentMaxLength = 200
    static let agentFilterUnavailable = "Agent filter unavailable"
    static let agentPrefixUnavailable = "Prefix search is not available yet"
    static let agentPrefixTooShort = "Agent prefix too short: type at least 3 letters or digits before *"
    static let agentPrefixTooBroad = "Agent prefix matches too many agents: type more of the name"

    /// The agent value of an `@name` word, lowercased, or `nil` for free text.
    /// A word is an agent token iff it matches
    /// `^@([a-z0-9._-]+(?:@[a-z0-9._-]+)?\*?)$`, case-insensitively, with at
    /// most `agentMaxLength` characters after the `@`. The whole trailing run
    /// of `*` and whitespace is first reduced to one star (or none, without a
    /// star; see `agentValue`), so `@a**` is `@a*`. The star stays.
    /// Agent-search contract: sessions-pipeline revision `317fa2f7` (pipeline PR #420).
    static func agentToken(_ word: String) -> String? {
        guard word.hasPrefix("@") else { return nil }
        let rest = agentValue(String(word.dropFirst()))
        guard rest.utf8.count <= agentMaxLength else { return nil }
        let body = rest.hasSuffix("*") ? String(rest.dropLast()) : rest
        func part(_ part: Substring) -> Bool {
            !part.isEmpty && part.utf8.allSatisfy { byte in
                (48...57).contains(byte) || (65...90).contains(byte) || (97...122).contains(byte)
                    || byte == UInt8(ascii: ".") || byte == UInt8(ascii: "_") || byte == UInt8(ascii: "-")
            }
        }
        let parts = body.split(separator: "@", maxSplits: 1, omittingEmptySubsequences: false)
        let valid = parts.count == 1 ? part(parts[0]) : part(parts[0]) && part(parts[1])
        return valid ? rest : nil
    }

    /// An agent value, lowercased, with its whole trailing run of `*` and
    /// whitespace replaced by one `*` when the run holds a star and removed
    /// otherwise: `a**` and `abc* ` are prefixes `a*` and `abc*`, `abc ` is
    /// exact. This decides exact or prefix before anything else looks at the
    /// value (contract revision `317fa2f7`, delta 1).
    static func agentValue(_ value: String) -> String {
        var stem = Substring(value)
        while let last = stem.last, last == "*" || last.isWhitespace { stem = stem.dropLast() }
        let star = value[stem.endIndex...].contains("*") ? "*" : ""
        return (String(stem) + star).lowercased()
    }

    /// Each agent named (not excluded), lowercased, without repeats, in the
    /// order typed.
    var agents: [String] {
        var agents: [String] = []
        for term in terms where term.field == "agent" && !term.excluded && !term.value.isEmpty && !agents.contains(term.value) {
            agents.append(term.value)
        }
        return agents
    }

    /// The agent filter: the first agent named.
    var agentFilter: AgentFilter? { agents.first.map(AgentFilter.init) }

    /// Further agents named: the read API's `ignoredAgents`. They stay in the
    /// query and as chips but are not applied (v1 filters one agent at a time).
    var extraAgents: [String] { Array(agents.dropFirst()) }

    /// "One agent at a time" when the query names more than one agent.
    var agentNote: String? { agents.count > 1 ? oneAgentAtATime : nil }

    /// The query without its agent terms, words joined by single spaces. On the
    /// wire this is never sent together with an agent filter; locally both apply.
    var freeText: String { terms.filter { $0.field != "agent" }.map(\.raw).joined(separator: " ") }

    /// The query is only an agent filter: it lists that agent's sessions in the
    /// chosen order, newest first by default.
    var agentOnly: Bool { !terms.isEmpty && terms.allSatisfy { $0.field == "agent" && !$0.excluded } }

    /// What to show when the read API refuses this query's agent filter, from
    /// the response status, its `code`, its `reason` (if any) and its message.
    /// `nil` when the query has no agent filter or the refusal is not about one.
    /// 501s (including `param_agentMatch` and `agent_match_not_migrated`: prefix
    /// search not available yet) drop the agent filter: the free text runs
    /// alone, an agent-only query shows no results. A 400 about the agent shows
    /// its notice (`invalid_request`: the server's message as-is), no results.
    func agentRefusal(status: Int, code: String, reason: String?, message: String) -> AgentRefusal? {
        guard agentFilter != nil else { return nil }
        let reason = reason ?? code
        let notice: String
        switch (status, reason) {
        case (501, "agent_prefix_not_supported"), (501, "param_agentMatch"), (501, "agent_match_not_migrated"):
            notice = Self.agentPrefixUnavailable
        case (501, _): notice = Self.agentFilterUnavailable
        case (400, "agent_prefix_too_short"): notice = Self.agentPrefixTooShort
        case (400, "agent_prefix_too_broad"): notice = Self.agentPrefixTooBroad
        case (400, "invalid_request"): notice = message
        default: return nil
        }
        let free = freeText
        return AgentRefusal(notice: notice, freeText: status == 501 && !free.isEmpty ? free : nil)
    }

    /// Roster agents to offer for the word being typed: every name while no
    /// word is typed, names starting with what follows a typed `@`, none for
    /// other words. Distinct ignoring case, sorted.
    static func agentSuggestions(_ text: String, roster: [String]) -> [String] {
        let token = text.last?.isWhitespace == true ? "" : text.split(whereSeparator: \.isWhitespace).last.map(String.init) ?? ""
        let prefix: String
        if token.hasPrefix("@") { prefix = String(token.dropFirst()).lowercased() }
        else if token.isEmpty { prefix = "" }
        else { return [] }
        // A stable sort: the first spelling of a name in the roster is kept.
        let names = roster.filter { agentToken("@" + $0) != nil && $0.lowercased().hasPrefix(prefix) }
            .enumerated()
            .sorted { ($0.element.lowercased(), $0.offset) < ($1.element.lowercased(), $1.offset) }
            .map(\.element)
        var seen = Set<String>()
        return names.filter { seen.insert($0.lowercased()).inserted }
    }
}
