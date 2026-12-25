import Foundation

/// What the Agent overview says when it has no saved summary to show.
enum AgentOverviewState {
    /// Only an explicit session failure proves History has no copy. A generic
    /// 404 can mean a missing route, workspace, or proxy, so it stays retryable.
    static func isMissingFromHistory(status: Int?, code: String, message: String = "") -> Bool {
        status == 404 && code.lowercased() == "session_not_found" &&
            message.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() != "route not found"
    }

    static let missingFromHistory =
        "This agent's session isn't in Cloud History, so it can't be summarized yet. " +
        "It can be once the agent's machine shares the session with History."

    /// The line under the objective and original request when no brief exists.
    static func hint(hasSessionID: Bool, hasObjective: Bool, canLoadSummaries: Bool,
                     loading: Bool, missingFromHistory: Bool, site: RelaySite = .current) -> String {
        if !hasSessionID {
            return hasObjective ? "No Cloud session summary is linked to this chat."
                                : "This agent has not published a session summary."
        }
        guard canLoadSummaries else { return "Cloud access needs approval. Enable summaries once in Settings." }
        if missingFromHistory { return Self.missingFromHistory }
        if loading { return "Checking for a saved summary…" }
        if site == .staging { return "No recorded summary yet. Refresh to check for an updated summary." }
        return hasObjective ? "Generate a Cloud summary for more detail."
                            : "Generate a short summary to see what this agent is working on."
    }

    /// Whether the overview offers Generate or Regenerate.
    static func offersGenerate(hasSessionID: Bool, canLoadSummaries: Bool, missingFromHistory: Bool) -> Bool {
        hasSessionID && canLoadSummaries && !missingFromHistory
    }
}
