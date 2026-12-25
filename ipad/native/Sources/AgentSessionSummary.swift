import Foundation
import RelaySessionOverview

/// Control serves recorded short summaries. Hosted production still serves
/// the legacy analysis reader and generation POST; keep that contract there.
enum AgentSessionSummary {
    static func source(canonical: String?, harness: String) -> String? {
        if let canonical = SessionSummaryRequest.usableSource(canonical) { return canonical }
        switch harness.lowercased() {
        case "claudecode", "claude-code": return "claude"
        default: return SessionSummaryRequest.usableSource(harness)
        }
    }

    static func path(workspaceID: String, sessionID: String, source: String?, site: RelaySite) -> String? {
        guard UUID(uuidString: workspaceID) != nil, !sessionID.isEmpty, sessionID.count <= 512,
              let encoded = sessionID.addingPercentEncoding(withAllowedCharacters:
                CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")) else { return nil }
        let base = "/workspaces/\(workspaceID)"
        if site == .production { return "\(base)/reflex/sessions/\(encoded)/analysis" }
        guard let source = SessionSummaryRequest.usableSource(source) else { return nil }
        var query = URLComponents()
        query.queryItems = [URLQueryItem(name: "source", value: source), URLQueryItem(name: "kind", value: "short")]
        guard let encodedQuery = query.percentEncodedQuery else { return nil }
        return "\(base)/sessions/\(encoded)/summary?\(encodedQuery.replacingOccurrences(of: "+", with: "%2B"))"
    }

    static func decode(_ response: JSONObject, sessionID: String, site: RelaySite) throws -> SessionOverview {
        if site == .production {
            return try SessionOverview.decode(JSONSerialization.data(withJSONObject: response), sessionID: sessionID)
        }
        // An unsupported/empty recorded summary does not mean a missing session.
        if let summary = response["summary"] as? JSONObject, summary["status"] as? String == "unsupported" {
            return SessionOverview(status: .idle)
        }
        let summary = try SessionSummary(response)
        guard summary.kind == .short else { throw SessionSummary.Malformed() }
        return SessionOverview(status: summary.text == nil ? .idle : .completed,
                               title: response["title"] as? String ?? "", description: summary.text ?? "")
    }
}

extension SessionOverview {
    /// A short projection without a title still has displayable summary text;
    /// row titles can independently use the published provider title/objective.
    var hasSummary: Bool { !description.isEmpty }
}
