import Foundation

public struct WorkGroupLabelsState: Decodable, Equatable, Sendable { public let state: String }

/// Display metadata never changes membership, group ids or access. These
/// checks mirror the published /2 contract at pipeline 839cd327.
enum WorkGroupV2 {
    static func validate(_ group: JSONValue) throws {
        let labelKeys = ["title", "titleSource", "generatedSummary", "generation", "labelFallback"]
        try require(labelKeys.allSatisfy { !group.has($0) || group[$0] != .null })
        let title = group["title"].text
        let source = group["titleSource"].text
        try require((title == nil) == (source == nil) && group.has("title") == (title != nil) && group.has("titleSource") == (source != nil))
        if let title { try require(text(title, maximum: 80) && ["model", "task_title", "spawn_root"].contains(source ?? "")) }
        let summary = group["generatedSummary"]["text"].text
        if group.has("generatedSummary") { try require(summary.map { text($0, maximum: 600) } == true) }
        let model = source == "model" || group.has("generatedSummary")
        try require(model == group.has("generation") && !(model && group.has("labelFallback")))
        if let title, let summary { try require(!normalized(summary).hasPrefix(normalized(title))) }
        if group.has("labelFallback") {
            let fallback = group["labelFallback"].text ?? ""
            try require(["labels_off", "pending", "model_failed", "unsafe_output", "budget", "expired", "inputs_unavailable"].contains(fallback))
        }
        if model { try generation(group["generation"], members: group["memberCount"].integer) }
        switch group["kind"].text {
        case "explicit": try exact(group)
        case "semantic": try semantic(group)
        default: throw WorkGroupsTraversal.Invalid.metadata
        }
    }

    private static func generation(_ value: JSONValue, members: Int?) throws {
        try require(["model", "promptVersion", "schemaVersion"].allSatisfy { value[$0].text?.isEmpty == false })
        try require(hash(value["inputsFingerprint"].text) && value["inputMemberCount"].integer == members && (members ?? 0) > 0)
        try require(["fresh", "stale"].contains(value["state"].text ?? ""))
        try times(value)
    }

    private static func exact(_ group: JSONValue) throws {
        for member in group["members"].items {
            guard member.has("membershipOrigin") else { continue }
            let origin = member["membershipOrigin"].text
            try require(origin == "spawn" || origin == "task_title")
            let kind = origin == "spawn" ? "spawn" : "declaration"
            try require(member["membershipEvidence"].items.contains { $0["kind"].text == kind })
        }
    }

    private static func semantic(_ group: JSONValue) throws {
        let id = group["id"].text ?? ""
        let suffix = id.dropFirst("wg_semantic_".count)
        try require(id.hasPrefix("wg_semantic_") && !suffix.isEmpty && suffix.count <= 200 && suffix.allSatisfy { "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-".contains($0) })
        try require(!group.has("summary") && (group["titleSource"].text == nil || group["titleSource"].text == "model"))
        let members = group["members"].items
        try require((2...12).contains(members.count) && members.count == group["memberCount"].integer)
        try score(group["confidence"])
        try times(group["freshness"])
        try require(date(group["freshness"]["through"]) != nil)
        try require(["ownerSessions", "edges", "decisions", "pullRequests"].allSatisfy { group[$0].isEmptyArray })
        try require(group["outcome"]["state"].text == "unknown" && group["outcome"]["reason"] == .null && group["outcome"]["evidence"].isEmptyArray)
        let sessions = Set(members.map { $0["session"] })
        for member in members {
            try require(member["membershipOrigin"].text == "semantic" && member["role"].text == "unknown")
            try score(member["confidence"])
            let evidence = member["membershipEvidence"].items
            try require(!evidence.isEmpty)
            for item in evidence { try recorded(item); try require(item["session"] == member["session"]) }
        }
        let evidence = group["evidence"].items
        try require(!evidence.isEmpty)
        for item in evidence { try recorded(item); try require(sessions.contains(item["session"])) }
    }

    private static func recorded(_ value: JSONValue) throws {
        try require(value["kind"].text == "recorded_summary" && date(value["summaryVersion"]) != nil)
        try require(hash(value["summarySha256"].text) && hash(value["candidateFingerprint"].text))
        try require(value["session"]["source"].text?.isEmpty == false && value["session"]["sessionId"].text?.isEmpty == false)
    }
    private static func score(_ value: JSONValue) throws {
        try require(value["score"].double.map { $0.isFinite && (0...1).contains($0) } == true && value["version"].text?.isEmpty == false)
    }
    private static func times(_ value: JSONValue) throws {
        guard let generated = date(value["generatedAt"]), let expires = date(value["expiresAt"]), generated < expires else { throw WorkGroupsTraversal.Invalid.metadata }
    }
    private static func require(_ valid: Bool) throws { if !valid { throw WorkGroupsTraversal.Invalid.metadata } }
    private static func text(_ value: String, maximum: Int) -> Bool { !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && value.count <= maximum }
    private static func normalized(_ value: String) -> String { value.precomposedStringWithCompatibilityMapping.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ") }
    private static func hash(_ value: String?) -> Bool {
        guard let value, value.hasPrefix("sha256:"), value.utf8.count == 71 else { return false }
        return value.dropFirst(7).allSatisfy { "0123456789abcdef".contains($0) }
    }
    private static func date(_ value: JSONValue) -> Date? { value.text.flatMap(WorkTopicDates.parse) }
    static func expiry(_ group: JSONValue) -> Date? { date(group["freshness"]["expiresAt"]) }
    static func isModelTitle(_ group: JSONValue) -> Bool { group["titleSource"].text == "model" }
    static func labelExpiry(_ group: JSONValue) -> Date? { date(group["generation"]["expiresAt"]) }

    static func display(_ group: JSONValue, at now: Date) -> (title: String?, summary: String?) {
        let generation = group["generation"]
        let fresh = generation["state"].text == "fresh" && date(generation["generatedAt"]).map { $0 <= now } == true && date(generation["expiresAt"]).map { now < $0 } == true
        let title = group["titleSource"].text == "model" && !fresh ? nil : group["title"].text
        return (title, fresh ? group["generatedSummary"]["text"].text : nil)
    }
}

private extension JSONValue {
    subscript(_ key: String) -> JSONValue { if case .object(let values) = self { values[key] ?? .null } else { .null } }
    func has(_ key: String) -> Bool { if case .object(let values) = self { values[key] != nil } else { false } }
    var text: String? { if case .string(let value) = self { value } else { nil } }
    var items: [JSONValue] { if case .array(let value) = self { value } else { [] } }
    var isEmptyArray: Bool { if case .array(let value) = self { value.isEmpty } else { false } }
    var integer: Int? { if case .integer(let value) = self { Int(exactly: value) } else { nil } }
    var double: Double? { switch self { case .number(let value): value; case .integer(let value): Double(value); default: nil } }
}
