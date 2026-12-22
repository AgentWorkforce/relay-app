import Foundation

/// How long the Orchestrator has been answering, as the design writes it:
/// "Thinking 3s" while it works, then "Worked for 1m 05s".
public enum OrchestratorTiming {
    public static let thinking = "Thinking"

    public static func duration(_ seconds: TimeInterval) -> String {
        let total = seconds.isFinite ? max(0, Int(seconds.rounded(.down))) : 0
        if total < 60 { return "\(total)s" }
        let minutes = total / 60
        if minutes < 60 { return "\(minutes)m \(String(format: "%02d", total % 60))s" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h \(String(format: "%02d", minutes % 60))m" }
        return "\(hours / 24)d \(hours % 24)h"
    }

    public static func workedFor(_ seconds: TimeInterval) -> String {
        "Worked for \(duration(seconds))"
    }
}
